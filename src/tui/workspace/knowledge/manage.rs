use super::*;
use mnemode::{
    BranchEdit, ExternalReference, NavigationImpact, PropertyType, RelatedAction, RelatedEdit,
    TagAction, TrashAction, TrashNote,
};
use serde::de::DeserializeOwned;
use std::{path::Path, rc::Rc};

#[derive(Clone)]
pub(in crate::tui) struct Version {
    id: String,
    digest: String,
}

impl Version {
    pub(super) fn new(note: &Note) -> Self {
        Self {
            id: note.id().into(),
            digest: digest(note),
        }
    }

    pub(super) fn read(&self, library: &Library) -> Result<Note, Error> {
        let note = library.read_note(&self.id)?;
        require_version(&note, &self.digest)?;
        Ok(note)
    }
}

#[derive(Clone, Copy)]
pub(in crate::tui) enum FolderOp {
    Rename,
    Move,
    Delete,
    Demote,
}

#[derive(Clone)]
pub(in crate::tui) struct Branch {
    id: String,
    op: FolderOp,
    value: String,
    name: String,
}

impl Branch {
    fn edit(&self) -> BranchEdit<'_> {
        match self.op {
            FolderOp::Rename => BranchEdit::Rename(&self.value),
            FolderOp::Move => BranchEdit::Move {
                parent: &self.value,
                name: nonempty(&self.name),
            },
            FolderOp::Delete => BranchEdit::Delete {
                refile_to: nonempty(&self.value),
            },
            FolderOp::Demote => BranchEdit::Demote {
                destination: &self.value,
            },
        }
    }
}

#[derive(Clone)]
pub(in crate::tui) struct Trash {
    id: String,
    purge: bool,
}

impl Trash {
    fn action(&self) -> TrashAction<'_> {
        if self.purge {
            TrashAction::Purge(Some(&self.id))
        } else {
            TrashAction::Move(&self.id)
        }
    }
}

#[derive(Clone)]
pub(in crate::tui) enum Action {
    FolderMenu(String),
    NewFolder(String),
    NewNote(String),
    Branch(String, FolderOp),
    ApplyBranch(Branch, String),
    Overview(String),
    SetOverview(String, Option<String>),
    FolderTags(String),
    NoteField(String, Field),
    RetryTitle(Version),
    MergeTitle(Version, Box<mnemode::TitleCollision>),
    RelatedAdd(String),
    RelatedRemove(String, String),
    ApplyRelated(Rc<RelatedEdit>, RelatedAction, bool, bool),
    Reference(Version, Option<usize>),
    TrashMenu(String),
    Restore(String),
    PreviewTrash(Trash),
    ApplyTrash(Trash, String),
    TagChange(TagAction),
    ApplyTag(TagAction, String, String, String),
}

#[derive(Clone)]
pub(in crate::tui) enum Field {
    Title,
    Move,
    Description,
    Aliases,
    AddTag,
    RemoveTag(String),
    Property(String),
}

pub(super) enum Submit {
    NewFolder,
    NewNote(String),
    Branch(String, FolderOp),
    Field(Version, Field),
    DefineProperty,
    Reference(Version, Option<usize>),
    Trash(Trash, String),
    Restore(String),
    TagChange(TagAction),
}

impl Workspace {
    pub(super) fn manage_command(&mut self, command: Command) -> Result<(), Error> {
        use Command::*;
        if !self.flush() {
            return Ok(());
        }
        let id = || self.active_note().base.id().to_owned();
        match command {
            Folders => self.open_content(Content::View(folders(self.library())?)),
            CreateFolder => return self.manage_action(Action::NewFolder("/".into())),
            Metadata => self.menu("Metadata form", metadata_rows(self.library(), &id())?),
            Related | References => self.open_content(Content::View(refreshed_management(
                self.library(),
                views::Command::Knowledge(command),
                &id(),
            )?)),
            Backlinks => self.open_content(Content::View(View::new(
                "Backlinks",
                backlink_rows(self.library(), &id())?,
            ))),
            DefineProperty => self.define_property_form(),
            TrashNote => self.preview_trash(Trash {
                id: id(),
                purge: false,
            })?,
            Bookmark => {
                let id = id();
                let bookmarked = self
                    .library()
                    .bookmarks()?
                    .iter()
                    .any(|entry| entry.id == id);
                self.library().set_bookmark(&id, !bookmarked)?;
                self.message = if bookmarked {
                    "Removed bookmark"
                } else {
                    "Bookmarked note"
                }
                .into();
            }
            _ => unreachable!("command belongs to another workspace operation"),
        }
        Ok(())
    }

    pub(in crate::tui::workspace) fn open_folder(&mut self, id: &str) {
        if self.flush() {
            self.show_view(folder_view(self.library(), id));
        }
    }

    pub(super) fn manage_action(&mut self, action: Action) -> Result<(), Error> {
        if !self.flush() {
            return Ok(());
        }
        match action {
            Action::FolderMenu(id) => self.menu(
                "Folder actions",
                vec![
                    row("Create child folder", Action::NewFolder(id.clone())),
                    row("New note here", Action::NewNote(id.clone())),
                    row("Choose overview", Action::Overview(id.clone())),
                    row("Clear overview", Action::SetOverview(id.clone(), None)),
                    row(
                        "Rename folder",
                        Action::Branch(id.clone(), FolderOp::Rename),
                    ),
                    row("Move folder", Action::Branch(id.clone(), FolderOp::Move)),
                    row(
                        "Remove folder",
                        Action::Branch(id.clone(), FolderOp::Delete),
                    ),
                    row(
                        "Demote folder",
                        Action::Branch(id.clone(), FolderOp::Demote),
                    ),
                    row("Filter tags in this branch", Action::FolderTags(id)),
                ],
            ),
            Action::NewFolder(parent) => {
                let parent = if parent == "/" {
                    parent
                } else {
                    folder(self.library(), &parent)?.path
                };
                self.form(
                    "Create folder",
                    [("Folder name", String::new()), ("Parent path", parent)],
                    super::Submit::Manage(Submit::NewFolder),
                );
            }
            Action::NewNote(id) => self.form(
                "New note here",
                [("Note title", String::new())],
                super::Submit::Manage(Submit::NewNote(id)),
            ),
            Action::Branch(id, op) => {
                let current = folder(self.library(), &id)?;
                let submit = super::Submit::Manage(Submit::Branch(id, op));
                match op {
                    FolderOp::Rename => self.form(
                        format!("Rename {}", current.path),
                        [("New name", String::new())],
                        submit,
                    ),
                    FolderOp::Move => self.form(
                        format!("Move {}", current.path),
                        [
                            ("New parent path", "/".into()),
                            ("New name (optional)", String::new()),
                        ],
                        submit,
                    ),
                    FolderOp::Delete => self.form(
                        format!("Remove {}", current.path),
                        [("Refile to (required if populated)", String::new())],
                        submit,
                    ),
                    FolderOp::Demote => self.form(
                        format!("Demote {}", current.path),
                        [("Move notes and children to folder", String::new())],
                        submit,
                    ),
                }
            }
            Action::ApplyBranch(branch, token) => {
                let operation =
                    self.library()
                        .apply_branch(&branch.id, branch.edit(), &[], &token)?;
                if matches!(branch.op, FolderOp::Delete | FolderOp::Demote)
                    && matches!(&self.active().content, Content::View(view)
                        if matches!(&view.context, ViewContext::Folder(id) if *id == branch.id))
                {
                    self.active_mut().content = Content::View(folders(self.library())?);
                }
                if matches!(branch.op, FolderOp::Demote) {
                    self.transfers.extend(operation);
                    self.reload_transfer();
                } else {
                    self.refresh_view();
                }
                self.message = "Saved folder change".into();
            }
            Action::Overview(id) => {
                let folder = folder(self.library(), &id)?;
                let rows = folder
                    .notes
                    .iter()
                    .map(|note| {
                        row(
                            note.title(),
                            Action::SetOverview(id.clone(), Some(note.id().into())),
                        )
                    })
                    .collect();
                self.menu("Choose folder overview", rows);
            }
            Action::SetOverview(id, note) => {
                self.library().set_overview(&id, note.as_deref())?;
                self.refresh_view();
                self.message = "Updated folder overview".into();
            }
            Action::FolderTags(id) => {
                let path = folder(self.library(), &id)?.path;
                self.folder_tag_search(&path)?;
            }
            Action::RetryTitle(source) => self.form(
                "Choose a different title",
                [("Title", String::new())],
                super::Submit::Manage(Submit::Field(source, Field::Title)),
            ),
            Action::MergeTitle(source, collision) => {
                let base = source.read(self.library())?;
                self.review_merge(
                    &Jump {
                        id: base.id().into(),
                        digest: digest(&base),
                        at: 0,
                    },
                    &Jump {
                        id: collision.id,
                        digest: collision.digest,
                        at: 0,
                    },
                    mnemode::MergeChoices::default(),
                )?;
            }
            Action::NoteField(id, field) => self.note_field(&id, field)?,
            Action::RelatedAdd(id) => {
                let source = Version::new(&self.library().read_note(&id)?);
                self.note_picker(NoteIntent::Related(source), String::new());
            }
            Action::RelatedRemove(id, target) => {
                self.prepare_related(&id, &target, RelatedAction::Remove)?
            }
            Action::ApplyRelated(edit, action, reciprocal, remember) => {
                self.library().apply_related(&edit, reciprocal)?;
                if remember {
                    self.library()
                        .remember_related_preference(action, reciprocal)?;
                }
                self.management_saved("Saved related notes");
            }
            Action::Reference(version, entry) => {
                let note = version.read(self.library())?;
                let fields = if let Some(entry) = entry {
                    let references = note.external_references()?;
                    let reference = references
                        .get(entry)
                        .ok_or_else(|| invalid("Reference list changed. Reopen it."))?;
                    [
                        ("Title", reference.title.clone()),
                        ("URL (blank removes entry)", reference.url.clone()),
                        ("Comment", reference.comment.clone().unwrap_or_default()),
                    ]
                } else {
                    [
                        ("Title", String::new()),
                        ("URL", String::new()),
                        ("Comment", String::new()),
                    ]
                };
                self.form(
                    "Edit external reference",
                    fields,
                    super::Submit::Manage(Submit::Reference(version, entry)),
                );
            }
            Action::TrashMenu(id) => self.menu(
                format!("Trash · {id}"),
                vec![
                    row("Restore note", Action::Restore(id.clone())),
                    row(
                        "Preview permanent removal",
                        Action::PreviewTrash(Trash { id, purge: true }),
                    ),
                ],
            ),
            Action::Restore(id) => self.form(
                "Restore note",
                [
                    ("Destination (blank uses original)", String::new()),
                    ("New title (optional)", String::new()),
                ],
                super::Submit::Manage(Submit::Restore(id)),
            ),
            Action::PreviewTrash(trash) => self.preview_trash(trash)?,
            Action::ApplyTrash(trash, token) => {
                if trash.purge {
                    self.form(
                        "Permanently remove note",
                        [
                            ("Type note ID to confirm", String::new()),
                            ("Backup path (optional)", String::new()),
                        ],
                        super::Submit::Manage(Submit::Trash(trash, token)),
                    );
                } else {
                    self.apply_trash(&trash, &token, None)?;
                }
            }
            Action::TagChange(action) => self.form(
                "Preview tag change",
                [
                    ("Current tag", String::new()),
                    ("Destination tag", String::new()),
                ],
                super::Submit::Manage(Submit::TagChange(action)),
            ),
            Action::ApplyTag(action, from, to, token) => {
                self.library().apply_tag(action, &from, &to, &token)?;
                self.management_saved("Saved tag change");
            }
        }
        Ok(())
    }

    pub(super) fn submit_manage(&mut self, submit: &Submit, values: &[&str]) -> Result<(), Error> {
        if !self.flush() {
            return Ok(());
        }
        match submit {
            Submit::NewFolder => {
                let id = self.library().create_folder(values[1], values[0])?;
                self.open_folder(&id);
                self.management_saved("Created folder");
            }
            Submit::NewNote(folder) => {
                self.create_default_note(values[0], Some(folder))?;
            }
            Submit::Branch(id, op) => {
                let branch = Branch {
                    id: id.clone(),
                    op: *op,
                    value: values[0].into(),
                    name: values.get(1).copied().unwrap_or_default().into(),
                };
                let preview = self.library().preview_branch(id, branch.edit(), &[])?;
                if matches!(op, FolderOp::Demote) {
                    let moving = preview
                        .impacts
                        .iter()
                        .filter_map(|impact| match impact {
                            NavigationImpact::Note { id, from, to, .. } if from != to => {
                                Some(id.clone())
                            }
                            _ => None,
                        })
                        .collect::<Vec<_>>();
                    self.check_participants(&moving)?;
                }
                let mut rows = vec![match preview.blocked {
                    Some(reason) => Row::text(format!("Blocked · {reason}")),
                    None => row(
                        "Apply reviewed folder change",
                        Action::ApplyBranch(branch, preview.expected),
                    ),
                }];
                rows.extend(
                    preview
                        .impacts
                        .into_iter()
                        .map(|impact| Row::text(impact_text(impact))),
                );
                self.menu("Review folder change", rows);
            }
            Submit::Field(version, field) => {
                let base = version.read(self.library())?;
                let text = values[0];
                match field {
                    Field::Title => {
                        match self.library().move_note(&base, base.folder(), Some(text)) {
                            Err(Error::TitleCollision(collision)) => {
                                let heading = format!(
                                    "Title already exists · {} · {} [{}]",
                                    collision.folder_path, collision.title, collision.id
                                );
                                let mut rows = vec![row(
                                    "Choose a different title",
                                    Action::RetryTitle(version.clone()),
                                )];
                                if collision.can_merge {
                                    rows.push(row(
                                        "Review explicit merge",
                                        Action::MergeTitle(version.clone(), collision),
                                    ));
                                }
                                self.menu(heading, rows);
                                return Ok(());
                            }
                            result => result?,
                        }
                    }
                    Field::Move => self.library().move_note(&base, text, nonempty(values[1]))?,
                    Field::Aliases => self
                        .library()
                        .set_aliases(&base, &json::<Vec<String>>(text)?)?,
                    Field::Description => self
                        .library()
                        .set_description(&base, (!text.is_empty()).then_some(text))?,
                    Field::AddTag => self.library().add_tag(&base, text)?,
                    Field::RemoveTag(tag) => {
                        if text != "yes" {
                            return Err(invalid("Type yes to remove this tag, or Esc to cancel."));
                        }
                        self.library().remove_tag(&base, tag)?
                    }
                    Field::Property(name) => {
                        let value = nonempty(text).map(json::<serde_json::Value>).transpose()?;
                        self.library().set_property(&base, name, value.as_ref())?
                    }
                };
                self.management_saved("Saved metadata");
            }
            Submit::DefineProperty => {
                let kind = values[1].parse::<PropertyType>().map_err(invalid)?;
                self.library().define_property(values[0], kind)?;
                self.management_saved("Saved property definition");
            }
            Submit::Reference(version, entry) => {
                let note = version.read(self.library())?;
                let mut references = note.external_references()?.to_vec();
                let reference = ExternalReference {
                    title: values[0].into(),
                    url: values[1].into(),
                    comment: (!values[2].is_empty()).then(|| values[2].into()),
                };
                match entry {
                    Some(index) if *index >= references.len() => {
                        return Err(invalid("Reference list changed. Reopen it."));
                    }
                    Some(index) if reference.url.is_empty() => {
                        references.remove(*index);
                    }
                    Some(index) => references[*index] = reference,
                    None => references.push(reference),
                }
                self.library().set_external_references(&note, &references)?;
                self.management_saved("Saved References");
            }
            Submit::Trash(trash, token) => {
                if values[0].trim() != trash.id {
                    return Err(invalid(format!(
                        "Type {} to confirm permanent removal.",
                        trash.id
                    )));
                }
                self.apply_trash(trash, token, nonempty(values[1]).map(Path::new))?;
            }
            Submit::Restore(id) => {
                let restored =
                    self.library()
                        .restore_trashed(id, nonempty(values[0]), nonempty(values[1]))?;
                self.refresh_view();
                self.open_note(restored.note);
                self.message = if restored.unavailable_files.is_empty() {
                    "Restored note".into()
                } else {
                    format!(
                        "Restored note. {} unavailable. Check Attachments for recovery.",
                        restored.unavailable_files.len()
                    )
                };
            }
            Submit::TagChange(action) => {
                let (from, to) = (values[0], values[1]);
                let preview = self.library().preview_tag(*action, from, to)?;
                let mut rows = vec![row(
                    "Apply reviewed tag change",
                    Action::ApplyTag(*action, from.into(), to.into(), preview.expected),
                )];
                rows.extend(
                    preview
                        .affected
                        .iter()
                        .map(|note| Row::text(format!("{} · {}", note.folder_path, note.title))),
                );
                self.menu(format!("Review tag change · {}", preview.destination), rows);
            }
        }
        Ok(())
    }

    fn note_field(&mut self, id: &str, field: Field) -> Result<(), Error> {
        let base = self.library().read_note(id)?;
        let metadata = self.library().inspect_metadata(id, 0)?;
        let title = format!("Metadata · {}", base.title());
        let submit = super::Submit::Manage(Submit::Field(Version::new(&base), field.clone()));
        match field {
            Field::Title => self.form(title, [("Title", base.title().into())], submit),
            Field::Move => self.form(
                title,
                [
                    (
                        "Destination folder",
                        folder(self.library(), base.folder())?.path,
                    ),
                    ("New title (optional)", String::new()),
                ],
                submit,
            ),
            Field::Description => self.form(
                title,
                [(
                    "Description",
                    metadata.metadata.description.unwrap_or_default(),
                )],
                submit,
            ),
            Field::Aliases => self.form(
                title,
                [(
                    "Aliases (JSON string array)",
                    serde_json::to_string(&metadata.metadata.aliases)
                        .expect("serializable aliases"),
                )],
                submit,
            ),
            Field::AddTag => self.form(title, [("New tag", String::new())], submit),
            Field::RemoveTag(tag) => self.form(
                format!("Remove tag · {tag}"),
                [("Type yes to confirm", String::new())],
                submit,
            ),
            Field::Property(name) => {
                let kind = self
                    .library()
                    .property_types()?
                    .remove(&name)
                    .ok_or_else(|| invalid("Property definition changed."))?;
                let value = metadata
                    .properties
                    .get(&name)
                    .map(|value| value.edit_value().to_string())
                    .unwrap_or_default();
                self.form(
                    format!("{name} · {kind}"),
                    [("JSON value (blank clears)", value)],
                    submit,
                );
            }
        }
        Ok(())
    }

    pub(super) fn pick_related(&mut self, source: &Version, id: &str) -> Result<(), Error> {
        source.read(self.library())?;
        self.prepare_related(&source.id, id, RelatedAction::Add)
    }

    fn prepare_related(
        &mut self,
        source: &str,
        target: &str,
        action: RelatedAction,
    ) -> Result<(), Error> {
        let edit = self.library().prepare_related(source, target, action)?;
        let preference = if edit.needs_choice() {
            self.library().related_preference(action)?
        } else {
            Some(false)
        };
        let edit = Rc::new(edit);
        if let Some(reciprocal) = preference {
            return self.manage_action(Action::ApplyRelated(edit, action, reciprocal, false));
        }
        let (source, target) = edit.titles();
        let verb = if action == RelatedAction::Add {
            "Add"
        } else {
            "Remove"
        };
        self.menu(
            format!("{verb} reciprocal link · {target} → {source}?"),
            vec![
                row(
                    "No · this direction only",
                    Action::ApplyRelated(Rc::clone(&edit), action, false, false),
                ),
                row(
                    "Yes · both directions",
                    Action::ApplyRelated(Rc::clone(&edit), action, true, false),
                ),
                row(
                    "No · remember preference",
                    Action::ApplyRelated(Rc::clone(&edit), action, false, true),
                ),
                row(
                    "Yes · remember preference",
                    Action::ApplyRelated(Rc::clone(&edit), action, true, true),
                ),
            ],
        );
        Ok(())
    }

    fn preview_trash(&mut self, trash: Trash) -> Result<(), Error> {
        let preview = self.library().preview_trash(trash.action())?;
        let impact = &preview.notes[0];
        let title = format!(
            "{} · {} · {} referring notes",
            if trash.purge {
                "Permanent removal"
            } else {
                "Move to Trash"
            },
            impact.note.title,
            impact.incoming_count
        );
        let mut rows = vec![row(
            if trash.purge {
                "Continue to permanent removal"
            } else {
                "Confirm move to Trash"
            },
            Action::ApplyTrash(trash, preview.expected),
        )];
        if let Some(warning) = preview.warning {
            rows.push(Row::text(warning));
        }
        for source in &impact.incoming_sources {
            rows.push(Row::text(format!(
                "{} [{}] · {} inline · related {} · properties {}",
                source.title,
                source.id,
                source.inline_occurrences,
                source.related,
                source.properties.join(", ")
            )));
        }
        for folder in &impact.clear_overviews {
            rows.push(Row::text(format!("Clear overview of {folder}")));
        }
        for folder in &impact.clear_template_defaults {
            rows.push(Row::text(format!("Clear template default of {folder}")));
        }
        rows.push(Row::text(format!(
            "{} retained revisions · {} managed files",
            impact.retained_revisions.len(),
            preview.managed_files.len()
        )));
        for digest in preview.move_to_trash {
            rows.push(Row::text(format!("To Trash · {digest}")));
        }
        self.menu(title, rows);
        Ok(())
    }

    fn apply_trash(
        &mut self,
        trash: &Trash,
        token: &str,
        backup: Option<&Path>,
    ) -> Result<(), Error> {
        self.library().apply_trash(trash.action(), token, backup)?;
        if let Some(buffer) = self.note_id(&trash.id) {
            self.remove(buffer);
            if buffer == self.active {
                self.activate(self.recent[0]);
            }
        }
        self.refresh_view();
        self.message = if trash.purge {
            "Permanently removed note"
        } else {
            "Moved note to Trash"
        }
        .into();
        Ok(())
    }

    pub(super) fn reload_active_note(&mut self) {
        if let Content::Note(note) = &mut self
            .buffers
            .get_mut(&self.active)
            .expect("active buffer")
            .content
        {
            note.refresh(self.library.as_ref().expect("active library"));
        }
    }

    fn management_saved(&mut self, message: &str) {
        self.reload_active_note();
        self.refresh_view();
        self.message = message.into();
    }

    pub(in crate::tui) fn define_property_form(&mut self) {
        self.form(
            "Define property",
            [("Name", String::new()), ("Type", String::new())],
            super::Submit::Manage(Submit::DefineProperty),
        );
    }
}

fn row(label: impl Into<String>, action: Action) -> Row {
    Row::knowledge(label, super::Action::Manage(action))
}

fn nonempty(text: &str) -> Option<&str> {
    (!text.trim().is_empty()).then_some(text)
}

fn json<T: DeserializeOwned>(text: &str) -> Result<T, Error> {
    serde_json::from_str(text).map_err(|error| invalid(format!("Enter a JSON value. {error}")))
}

fn folder(library: &Library, id: &str) -> Result<mnemode::FolderView, Error> {
    Ok(library
        .tree(Some(id))?
        .into_iter()
        .next()
        .expect("resolved subtree has a root folder"))
}

fn folders(library: &Library) -> Result<View, Error> {
    let mut rows = vec![row("Create folder", Action::NewFolder("/".into()))];
    rows.extend(
        library
            .tree(None)?
            .into_iter()
            .map(|folder| Row::new(folder.path, Target::Folder(folder.id))),
    );
    Ok(View::new("Folders", rows))
}

pub(super) fn folder_view(library: &Library, id: &str) -> Result<View, Error> {
    let mut tree = library.tree(Some(id))?.into_iter();
    let folder = tree.next().expect("resolved subtree has a root folder");
    let mut rows = Vec::new();
    if let Some(id) = &folder.overview
        && let Some(note) = folder.notes.iter().find(|note| note.id() == id)
    {
        rows.push(Row::new(
            format!("Overview · {}", note.title()),
            Target::Note(id.clone()),
        ));
    }
    rows.push(row("Folder actions", Action::FolderMenu(id.into())));
    rows.extend(
        tree.filter(|child| child.depth == folder.depth + 1)
            .map(|child| Row::new(child.path, Target::Folder(child.id))),
    );
    rows.extend(
        folder
            .notes
            .iter()
            .filter(|note| folder.overview.as_deref() != Some(note.id()))
            .map(|note| Row::new(note.title(), Target::Note(note.id().into()))),
    );
    Ok(View::new(format!("Folder · {}", folder.path), rows)
        .with_context(ViewContext::Folder(id.into())))
}

fn impact_text(impact: NavigationImpact) -> String {
    match impact {
        NavigationImpact::Folder { from, to, .. } => {
            format!("{from} → {}", to.as_deref().unwrap_or("removed"))
        }
        NavigationImpact::Overview {
            folder,
            note,
            retained,
        } => format!("Overview {folder} · {note} · retained {retained}"),
        NavigationImpact::DefaultTemplate {
            folder,
            note,
            retained,
        } => format!("Default template {folder} · {note} · retained {retained}"),
        NavigationImpact::TemplateDestination { note, from, to } => {
            format!("Template {note} destination · {from} → {to}")
        }
        NavigationImpact::Note {
            title,
            from,
            to,
            was_template,
            is_template,
            ..
        } => {
            format!("{title} · {from} → {to} · template {was_template} → {is_template}")
        }
        NavigationImpact::SavedSearch { name, query, .. } => {
            format!("Review saved search {name} · {query}")
        }
    }
}

pub(in crate::tui) fn metadata_rows(library: &Library, id: &str) -> Result<Vec<Row>, Error> {
    let data = library.inspect_metadata(id, 0)?;
    let field = |label: String, field| row(label, Action::NoteField(id.into(), field));
    let mut rows = vec![
        field(format!("Title · {}", data.title), Field::Title),
        field("Move note".into(), Field::Move),
        field(
            format!(
                "Description · {}",
                data.metadata.description.as_deref().unwrap_or("none")
            ),
            Field::Description,
        ),
        field(
            format!("Aliases · {}", data.metadata.aliases.join(", ")),
            Field::Aliases,
        ),
        field("Add tag".into(), Field::AddTag),
    ];
    rows.extend(
        data.metadata
            .tags
            .into_iter()
            .map(|tag| field(format!("Remove tag · {tag}"), Field::RemoveTag(tag))),
    );
    for (name, kind) in library.property_types()? {
        let value = data
            .properties
            .get(&name)
            .map(|value| value.edit_value().to_string())
            .unwrap_or_else(|| "unset".into());
        rows.push(field(
            format!("{name} · {kind} · {value}"),
            Field::Property(name),
        ));
    }
    rows.push(Row::new(
        "Define property",
        Target::Command(views::Command::Knowledge(Command::DefineProperty)),
    ));
    Ok(rows)
}

pub(in crate::tui) fn related_rows(library: &Library, id: &str) -> Result<Vec<Row>, Error> {
    let mut rows = vec![row("Add related note", Action::RelatedAdd(id.into()))];
    let related = library.related_notes(id)?;
    if related.is_empty() {
        return Ok(rows);
    }
    let snapshot = index::refresh(library.path())?;
    let references = snapshot.references();
    for target in related {
        let (status, _) = references.target_label(&target, None);
        if status == index::LinkStatus::Resolved {
            let note = snapshot
                .notes
                .iter()
                .find(|note| note.data.id == target)
                .expect("resolved note");
            rows.push(Row::note(
                &note.data.title,
                &target,
                note.folder_path.as_deref().unwrap_or(""),
            ));
            rows.push(row(
                format!("Remove related · {}", note.data.title),
                Action::RelatedRemove(id.into(), target),
            ));
        } else {
            let (label, command) = match status {
                index::LinkStatus::Trashed => ("Deleted · Open Trash", views::Command::Trash),
                _ => ("Unavailable · Broken links", views::Command::Broken),
            };
            rows.push(Row::new(
                format!("{label} [{target}]"),
                Target::Command(command),
            ));
        }
    }
    Ok(rows)
}

fn related_view(library: &Library, id: &str) -> Result<View, Error> {
    Ok(
        View::new("Related notes", related_rows(library, id)?).with_context(
            ViewContext::Management(views::Command::Knowledge(Command::Related), id.into()),
        ),
    )
}

pub(in crate::tui) fn reference_rows(library: &Library, id: &str) -> Result<Vec<Row>, Error> {
    let note = library.read_note(id)?;
    let version = Version::new(&note);
    let mut rows = vec![row(
        "Add external reference",
        Action::Reference(version.clone(), None),
    )];
    for (index, reference) in note.external_references()?.iter().enumerate() {
        let label = format!(
            "{} · {} · {}",
            reference.title,
            reference.url,
            reference.comment.as_deref().unwrap_or("")
        );
        rows.push(row(label, Action::Reference(version.clone(), Some(index))));
    }
    Ok(rows)
}

pub(in crate::tui) fn trash_row(note: TrashNote) -> Row {
    row(
        format!(
            "{} · {} [{}]",
            note.home_path.as_deref().unwrap_or("Folder unavailable"),
            note.title,
            note.id
        ),
        Action::TrashMenu(note.id),
    )
}

pub(in crate::tui) fn tag_actions() -> Vec<Row> {
    vec![
        row("Rename tag", Action::TagChange(TagAction::Rename)),
        row("Merge tags", Action::TagChange(TagAction::Merge)),
    ]
}

pub(super) fn refreshed_management(
    library: &Library,
    command: views::Command,
    id: &str,
) -> Result<View, Error> {
    match command {
        views::Command::Knowledge(Command::Related) => related_view(library, id),
        views::Command::Knowledge(Command::References) => {
            Ok(View::new("References", reference_rows(library, id)?)
                .with_context(ViewContext::Management(command, id.into())))
        }
        _ => unreachable!("management view"),
    }
}
