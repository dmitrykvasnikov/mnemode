use super::{
    AttachmentStatus, Entry, Inventory, Library, Note,
    managed::{group_pins, pins},
    now,
};
use crate::{
    Error,
    domain::{checksum, name_key, slug, valid_short_id},
    format::{
        companion::Companion,
        markdown::{Markdown, NativeTarget},
    },
    store::{
        Directory,
        history::{CompanionVersion, Group, note_path},
        lifecycle::{Lifecycle, LifecycleFile, trash_path},
    },
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy)]
pub enum TrashAction<'a> {
    Move(&'a str),
    /// A target ID or prefix, or all trashed notes with None.
    Purge(Option<&'a str>),
}

#[derive(Serialize)]
pub struct TrashNote {
    pub id: String,
    pub title: String,
    pub home: String,
    pub home_path: Option<String>,
    pub sha256: String,
}

#[derive(Serialize)]
pub struct TrashSource {
    pub id: String,
    pub title: String,
    pub role: &'static str,
    pub inline_occurrences: usize,
    pub related: bool,
    pub properties: Vec<String>,
}

#[derive(Serialize)]
pub struct TrashImpact {
    pub note: TrashNote,
    pub incoming_count: usize,
    pub incoming_sources: Vec<TrashSource>,
    pub clear_overviews: Vec<String>,
    pub clear_template_defaults: Vec<String>,
    pub retained_revisions: Vec<String>,
}

#[derive(Serialize)]
pub struct ManagedUsage {
    pub sha256: String,
    pub active_notes: usize,
    pub trashed_notes: usize,
    pub retained_revisions: usize,
    pub in_files: bool,
    pub in_trash: bool,
    pub status: AttachmentStatus,
}

#[derive(Serialize)]
pub struct TrashPreview {
    pub expected: String,
    pub action: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup_option: Option<&'static str>,
    pub notes: Vec<TrashImpact>,
    pub managed_files: Vec<ManagedUsage>,
    pub move_to_trash: Vec<String>,
}

pub struct TrashRestore {
    pub operation: String,
    pub note: Note,
    /// Managed references whose live file is unavailable.
    pub unavailable_files: Vec<ManagedUsage>,
}

struct Plan<'a> {
    preview: TrashPreview,
    selected: Vec<&'a Entry>,
    kind: Lifecycle,
}

impl Library {
    pub fn trashed_notes(&self) -> Result<Vec<TrashNote>, Error> {
        let (_, _guard, companion, inventory) = self.scan(false)?;
        inventory.validate_ids(&companion)?;
        inventory.trash_entries().map(|entries| {
            entries
                .into_iter()
                .map(|entry| describe(entry, &companion))
                .collect()
        })
    }

    pub fn preview_trash(&self, action: TrashAction<'_>) -> Result<TrashPreview, Error> {
        let (root, _guard, companion, inventory) = self.scan(false)?;
        Ok(self
            .plan_trash(&root, &companion, &inventory, action)?
            .preview)
    }

    /// Recheck the reviewed scope under the library lock before writing a
    /// backup or publishing any change.
    pub fn apply_trash(
        &self,
        action: TrashAction<'_>,
        expected: &str,
        backup: Option<&Path>,
    ) -> Result<String, Error> {
        let (root, _guard, companion, inventory) = self.scan(true)?;
        let plan = self.plan_trash(&root, &companion, &inventory, action)?;
        if plan.preview.expected != expected {
            return Err(Error::conflict("Trash preview changed. Review it again"));
        }
        let ids = plan
            .selected
            .iter()
            .map(|entry| entry.doc.id.as_str())
            .collect::<Vec<_>>();
        let proposed = plan.kind.companion_after(&companion, &ids)?;
        let companion = companion_change(companion, proposed);
        let mut files = Vec::new();
        if plan.kind == Lifecycle::Trash {
            if backup.is_some() {
                return Err(Error::invalid(None, "the Trash backup option is for purge"));
            }
            let entry = plan.selected[0];
            let destination = root.ensure_child("trash")?.ensure_child("notes")?;
            let name = format!("{}.md", entry.doc.id);
            if destination.exists(name.as_ref())? {
                return Err(Error::conflict("Trash destination already exists"));
            }
            files.push(LifecycleFile::Remove(
                note_path(&entry.path)?,
                entry.doc.source.as_bytes(),
            ));
            files.push(LifecycleFile::Create(
                trash_path(&entry.doc.id),
                entry.doc.source.as_bytes(),
            ));
        } else {
            if let Some(path) = backup {
                write_backup(&root, path, &plan)?;
            }
            for entry in plan.selected {
                files.push(LifecycleFile::Remove(
                    trash_path(&entry.doc.id),
                    entry.doc.source.as_bytes(),
                ));
            }
        }
        let moves = plan
            .preview
            .move_to_trash
            .into_iter()
            .map(crate::store::managed::ManagedMove::Trash)
            .collect();
        root.publish_lifecycle(self.id(), plan.kind, moves, files, companion)
    }

    pub fn restore_trashed(
        &self,
        id: &str,
        folder: Option<&str>,
        title: Option<&str>,
    ) -> Result<TrashRestore, Error> {
        let (root, _guard, companion, inventory) = self.scan(true)?;
        let entry = select_trash(&inventory.trash_entries()?, id)?;
        let home = match folder {
            Some(target) => companion.resolve_folder(target)?,
            None if companion.folders.contains_key(&entry.doc.folder) => &entry.doc.folder,
            None => {
                return Err(Error::conflict(
                    "the original folder is gone. Choose a destination with --folder or cancel",
                ));
            }
        };
        let title = title.unwrap_or(&entry.doc.title);
        let key = name_key(title).map_err(|detail| Error::invalid(None, detail))?;
        if inventory.check_title(&companion, home, &key, None).is_err() {
            return Err(Error::conflict(format!(
                "title {title:?} already exists in {:?}. Choose --title, --folder or cancel",
                companion.folder_path(home),
            )));
        }
        let notes = root.child("notes")?;
        let path = restore_path(&notes, title, &entry.doc.id)?;
        let doc = if home == entry.doc.folder && title == entry.doc.title {
            entry.doc.clone()
        } else {
            entry.doc.edit_in_folder(
                &root.path.join(&path),
                title,
                entry.doc.body(),
                home,
                &now()?,
            )?
        };
        let unavailable_files =
            managed_usage(&root, &inventory, &root.all_groups(self.id())?, &[entry])?
                .into_iter()
                .filter(|file| file.status != AttachmentStatus::Available)
                .collect();
        let operation = root.publish_lifecycle(
            self.id(),
            Lifecycle::Restore,
            vec![],
            vec![
                LifecycleFile::Remove(trash_path(&entry.doc.id), entry.doc.source.as_bytes()),
                LifecycleFile::Create(note_path(&path)?, doc.source.as_bytes()),
            ],
            None,
        )?;
        Ok(TrashRestore {
            operation,
            note: self.snapshot(Entry { path, doc }),
            unavailable_files,
        })
    }

    fn plan_trash<'a>(
        &self,
        root: &Directory,
        companion: &Companion,
        inventory: &'a Inventory,
        action: TrashAction<'_>,
    ) -> Result<Plan<'a>, Error> {
        inventory.validate_ids(companion)?;
        let (kind, selected) = match action {
            TrashAction::Move(id) => {
                let entry = &inventory.active[inventory.lookup_index(id, companion)?];
                if entry.doc.id == companion.inbox_note {
                    return Err(Error::conflict("the Inbox note is required"));
                }
                (Lifecycle::Trash, vec![entry])
            }
            TrashAction::Purge(id) => {
                let entries = inventory.trash_entries()?;
                let entries = match id {
                    Some(id) => vec![select_trash(&entries, id)?],
                    None if entries.is_empty() => return Err(Error::missing("Trash has no notes")),
                    None => entries,
                };
                (Lifecycle::Purge, entries)
            }
        };
        let history = root.all_groups(self.id())?;
        let managed_files = managed_usage(root, inventory, &history, &selected)?;
        let ids = selected.iter().map(|e| e.doc.id.as_str()).collect();
        let mut incoming = incoming_sources(inventory, companion, &ids)?;
        let notes = selected
            .iter()
            .map(|entry| {
                let id = &entry.doc.id;
                let incoming_sources = incoming.remove(id.as_str()).unwrap_or_default();
                TrashImpact {
                    note: describe(entry, companion),
                    incoming_count: incoming_sources.len(),
                    incoming_sources,
                    clear_overviews: roles(companion, id, |folder| folder.overview.as_deref()),
                    clear_template_defaults: roles(companion, id, |folder| {
                        folder.default_template.as_deref()
                    }),
                    retained_revisions: history
                        .iter()
                        .filter(|group| {
                            group.versions.iter().any(|version| version.after.id == *id)
                        })
                        .map(|group| group.operation.clone())
                        .collect(),
                }
            })
            .collect();
        let mut preview = TrashPreview {
            expected: String::new(),
            action: if kind == Lifecycle::Trash {
                "move"
            } else {
                "purge"
            },
            warning: (kind == Lifecycle::Purge).then_some(
                "Permanent removal ends Trash recovery, breaks incoming links and leaves retained revisions intact.",
            ),
            backup_option: (kind == Lifecycle::Purge).then_some("--backup NEW_DIRECTORY"),
            notes,
            move_to_trash: managed_files.iter()
                .filter(|file| kind == Lifecycle::Trash && file.active_notes == 1 && file.in_files)
                .map(|file| file.sha256.clone()).collect(),
            managed_files,
        };
        // Include source paths and identities so equal-looking plans in copied
        // libraries, or plans after a direct file move, require fresh approval.
        let sources = inventory
            .active
            .iter()
            .chain(&inventory.trash)
            .map(|entry| (&entry.path, checksum(entry.doc.source.as_bytes())))
            .collect::<BTreeMap<_, _>>();
        let encoded = serde_json::to_vec(&(
            self.id(),
            self.scope.directory,
            checksum(&companion.source),
            sources,
            &preview,
        ))
        .map_err(|error| Error::invalid(None, format!("cannot encode Trash preview: {error}")))?;
        preview.expected = checksum(&encoded);
        Ok(Plan {
            preview,
            selected,
            kind,
        })
    }
}

impl Inventory {
    pub(super) fn trash_entries(&self) -> Result<Vec<&Entry>, Error> {
        let mut entries = self.trash.iter().collect::<Vec<_>>();
        entries.sort_by_key(|entry| &entry.doc.id);
        for entry in &entries {
            if entry.path != Path::new(&trash_path(&entry.doc.id)) {
                return Err(Error::conflict(format!(
                    "expected Trash note {} at its format-v1 path. Check {}",
                    entry.doc.id,
                    entry.path.display(),
                )));
            }
        }
        Ok(entries)
    }
}

fn select_trash<'a>(entries: &[&'a Entry], id: &str) -> Result<&'a Entry, Error> {
    if !id.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        || id.len() > 8
        || !id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        || (id.len() == 8 && !valid_short_id(id))
    {
        return Err(Error::invalid(
            None,
            "expected a full note ID or a nonempty ID prefix",
        ));
    }
    let candidates = entries
        .iter()
        .copied()
        .filter(|entry| entry.doc.id.starts_with(id))
        .collect::<Vec<_>>();
    match candidates.as_slice() {
        [] => Err(Error::missing(format!("no trashed note matches {id:?}"))),
        [entry] => Ok(entry),
        _ => Err(Error::conflict(format!(
            "ambiguous Trash ID {id:?}. Candidates are {}",
            candidates
                .iter()
                .map(|entry| entry.doc.id.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        ))),
    }
}

fn describe(entry: &Entry, companion: &Companion) -> TrashNote {
    TrashNote {
        id: entry.doc.id.clone(),
        title: entry.doc.title.clone(),
        home: entry.doc.folder.clone(),
        home_path: companion
            .folders
            .contains_key(&entry.doc.folder)
            .then(|| companion.folder_path(&entry.doc.folder)),
        sha256: checksum(entry.doc.source.as_bytes()),
    }
}

fn roles(
    companion: &Companion,
    id: &str,
    target: impl Fn(&crate::format::companion::Folder) -> Option<&str>,
) -> Vec<String> {
    companion
        .folders
        .iter()
        .filter(|(_, folder)| target(folder) == Some(id))
        .map(|(folder, _)| companion.folder_path(folder))
        .collect()
}

pub(super) fn incoming_sources<'a>(
    inventory: &Inventory,
    companion: &Companion,
    ids: &BTreeSet<&'a str>,
) -> Result<BTreeMap<&'a str, Vec<TrashSource>>, Error> {
    let mut incoming = BTreeMap::<_, Vec<_>>::new();
    for entry in inventory.active.iter().chain(&inventory.trash) {
        let doc = &entry.doc;
        let problem = |detail: &str| {
            Error::conflict(format!(
                "cannot count all incoming references from {}. Check {detail}",
                entry.path.display(),
            ))
        };
        let metadata = doc.metadata.as_ref().map_err(|detail| problem(detail))?;
        let mut references = BTreeMap::<&str, (usize, bool, Vec<String>)>::new();
        let markdown = Markdown::parse(doc.body());
        for link in &markdown.native_links {
            if let NativeTarget::Note { id, .. } = &link.target
                && let Some(&id) = ids.get(id.as_str())
            {
                references.entry(id).or_default().0 += 1;
            }
        }
        for id in &metadata.related {
            if let Some(&id) = ids.get(id.as_str()) {
                references.entry(id).or_default().1 = true;
            }
        }
        for (field, value) in doc.typed_properties(&companion.property_types) {
            // Undeclared fields are opaque YAML, without note-reference semantics.
            if !companion.property_types.contains_key(&field) {
                continue;
            }
            let value = value.map_err(|_| problem(&field))?;
            for id in value
                .note_ids()
                .filter_map(|id| ids.get(id).copied())
                .collect::<BTreeSet<_>>()
            {
                references.entry(id).or_default().2.push(field.clone());
            }
        }
        let role = if entry.path.starts_with("trash") {
            "trash"
        } else if companion.template_folders.contains(&doc.folder) {
            "template"
        } else {
            "ordinary"
        };
        for (target, (inline_occurrences, related, properties)) in references {
            incoming.entry(target).or_default().push(TrashSource {
                id: doc.id.clone(),
                title: doc.title.clone(),
                role,
                inline_occurrences,
                related,
                properties,
            });
        }
    }
    for sources in incoming.values_mut() {
        sources.sort_by(|first, second| first.id.cmp(&second.id));
    }
    Ok(incoming)
}

fn managed_usage(
    root: &Directory,
    inventory: &Inventory,
    history: &[Group],
    selected: &[&Entry],
) -> Result<Vec<ManagedUsage>, Error> {
    let mut keys = BTreeSet::new();
    for entry in selected {
        keys.extend(pins(&entry.doc)?.iter().cloned());
    }
    usage_for_keys(root, inventory, history, keys)
}

pub(super) fn usage_for_keys(
    root: &Directory,
    inventory: &Inventory,
    history: &[Group],
    keys: BTreeSet<String>,
) -> Result<Vec<ManagedUsage>, Error> {
    let mut usage = BTreeMap::new();
    for sha256 in keys {
        usage.insert(
            sha256.clone(),
            ManagedUsage {
                sha256,
                active_notes: 0,
                trashed_notes: 0,
                retained_revisions: 0,
                in_files: false,
                in_trash: false,
                status: AttachmentStatus::Missing,
            },
        );
    }
    if usage.is_empty() {
        return Ok(Vec::new());
    }
    for (entries, is_trash) in [(&inventory.active, false), (&inventory.trash, true)] {
        for entry in entries {
            for digest in pins(&entry.doc)?.iter().collect::<BTreeSet<_>>() {
                if let Some(file) = usage.get_mut(digest) {
                    if is_trash {
                        file.trashed_notes += 1;
                    } else {
                        file.active_notes += 1;
                    }
                }
            }
        }
    }
    for group in history {
        for digest in group_pins(group)? {
            if let Some(file) = usage.get_mut(digest) {
                file.retained_revisions += 1;
            }
        }
    }
    for file in usage.values_mut() {
        (file.in_files, file.in_trash) = root.managed_locations(&file.sha256)?;
        file.status = AttachmentStatus::managed(root, &file.sha256);
    }
    Ok(usage.into_values().collect())
}

fn restore_path(notes: &Directory, title: &str, id: &str) -> Result<PathBuf, Error> {
    let slug = slug(title);
    for sequence in 1..=128 {
        let name = if sequence == 1 {
            format!("{slug}--{id}.md")
        } else {
            format!("{slug}-{sequence}--{id}.md")
        };
        if !notes.exists(name.as_ref())? {
            return Ok(Path::new("notes").join(name));
        }
    }
    Err(Error::conflict(
        "no unused filename. Choose another title or cancel",
    ))
}

fn companion_change(companion: Companion, after: Vec<u8>) -> Option<CompanionVersion> {
    (companion.source != after).then_some(CompanionVersion {
        before: companion.source,
        after,
    })
}

fn write_backup(root: &Directory, path: &Path, plan: &Plan<'_>) -> Result<(), Error> {
    let (parent, backup) = backup_directory(root, path)?;
    for entry in &plan.selected {
        backup.write_new(
            format!("{}.md", entry.doc.id).as_ref(),
            entry.doc.source.as_bytes(),
            None,
        )?;
    }
    for entry in &plan.selected {
        let name = format!("{}.md", entry.doc.id);
        if backup.read(name.as_ref())? != entry.doc.source.as_bytes() {
            return Err(Error::conflict(format!(
                "backup copy {name} changed during verification"
            )));
        }
    }
    finish_backup(path, &parent, &backup, &plan.preview)
}

pub(super) fn backup_directory(
    root: &Directory,
    path: &Path,
) -> Result<(Directory, Directory), Error> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| Error::invalid(Some(path), "expected a new backup directory name"))?;
    let parent = Directory::open(
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?;
    if parent.path.starts_with(&root.path) {
        return Err(Error::invalid(
            Some(path),
            "place the backup outside this library",
        ));
    }
    let backup = parent.mkdir(name)?;
    Ok((parent, backup))
}

pub(super) fn finish_backup(
    path: &Path,
    parent: &Directory,
    backup: &Directory,
    preview: &impl Serialize,
) -> Result<(), Error> {
    let manifest = serde_json::to_vec_pretty(preview).map_err(|error| {
        Error::invalid(
            Some(path),
            format!("cannot encode backup manifest: {error}"),
        )
    })?;
    backup.write_new("preview.json".as_ref(), &manifest, None)?;
    backup.sync()?;
    parent.sync()
}
