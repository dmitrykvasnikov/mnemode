use super::*;
use mnemode::{
    HeadingSelection, LinkChoice, LinkEdit, LinkSelection,
    index::{LinkOccurrence, LinkStatus, LinkTarget},
    markdown::Span,
};

#[derive(Clone)]
pub(in crate::tui) struct Occurrence {
    jump: Jump,
    span: Span,
}

impl Occurrence {
    fn new(link: &LinkOccurrence<'_>) -> Self {
        Self {
            jump: Jump {
                id: link.source.id.into(),
                digest: link.source.digest.into(),
                at: link.span.start,
            },
            span: link.span.clone(),
        }
    }

    fn selection(&self) -> LinkSelection<'_> {
        LinkSelection {
            source: &self.jump.id,
            digest: &self.jump.digest,
            span: self.span.clone(),
        }
    }
}

#[derive(Clone, Copy)]
enum Mode {
    Insert,
    Bind,
    Retarget,
}

#[derive(Clone)]
pub(in crate::tui) struct Pick {
    source: Occurrence,
    mode: Mode,
}

#[derive(Clone)]
pub(in crate::tui) struct Destination {
    id: String,
    heading: Option<(usize, String)>,
}

#[derive(Clone)]
pub(in crate::tui) enum Action {
    OpenTopic(String),
    Inspect(Occurrence),
    Choose(Pick, String),
    Apply(Pick, Destination),
    Remove(Occurrence),
    Convert(Occurrence),
    CreateTarget(String),
}

pub(super) enum Submit {
    Convert(Occurrence),
    Remove(Occurrence),
    CreateTarget,
}

impl Workspace {
    pub(super) fn link_command(&mut self, command: Command) -> Result<(), Error> {
        if self.active_note().read_only() && command != Command::FollowLink {
            return Err(invalid("Read only. Choose Styled edit or Raw edit."));
        }
        if self.active_note().reviewing() || !self.flush() {
            return Ok(());
        }
        let editor = self.active_note();
        let base = &editor.base;
        let DataCursor(line, column) = editor.cursor();
        let at = SourceMap::new(base.body())
            .offset(mnemode::markdown::Position { line, column })
            .ok_or_else(|| invalid("The cursor is outside the saved note body."))?
            + base.body_range().start;
        if command == Command::InsertLink {
            let source = Occurrence {
                jump: Jump {
                    id: base.id().into(),
                    digest: digest(base),
                    at,
                },
                span: at..at,
            };
            self.note_picker(
                NoteIntent::Link(Pick {
                    source,
                    mode: Mode::Insert,
                }),
                String::new(),
            );
            return Ok(());
        }
        let snapshot = index::refresh(self.library().path())?;
        let links = snapshot.references().outgoing(base.id())?;
        let link = links
            .iter()
            .find(|link| link.span.contains(&at))
            .or_else(|| links.iter().find(|link| link.span.end == at))
            .ok_or_else(|| invalid("Move the cursor onto a native link."))?;
        require_version(base, link.source.digest)?;
        if command == Command::FollowLink && link.status == LinkStatus::Resolved {
            let destination = link.destination.as_ref().expect("resolved destination");
            if let Some(heading) = link.heading {
                self.open_passage(&Jump {
                    id: destination.id.into(),
                    digest: destination.digest.into(),
                    at: heading.start,
                })?;
            } else {
                let note = self.library().read_note(destination.id)?;
                self.visit(note, Some(DataCursor(0, 0)), None);
            }
        } else {
            self.link_menu(link);
        }
        Ok(())
    }

    fn link_menu(&mut self, link: &LinkOccurrence<'_>) {
        let source = Occurrence::new(link);
        let mut rows = vec![];
        match (link.status, link.target) {
            (LinkStatus::Topic, LinkTarget::Topic(topic)) => rows.extend([
                row(
                    "Choose existing target",
                    Action::Choose(
                        Pick {
                            source: source.clone(),
                            mode: Mode::Bind,
                        },
                        topic.clone(),
                    ),
                ),
                row("Create target note", Action::CreateTarget(topic.clone())),
            ]),
            (LinkStatus::Trashed, LinkTarget::Note { .. }) => rows.push(Row::new(
                "Open Trash to restore target",
                Target::Command(views::Command::Trash),
            )),
            (_, LinkTarget::Note { .. }) => rows.push(row(
                "Choose replacement target",
                Action::Choose(
                    Pick {
                        source: source.clone(),
                        mode: Mode::Retarget,
                    },
                    String::new(),
                ),
            )),
            _ => {}
        }
        rows.push(Row::new(
            "Jump to source passage",
            Target::Jump(source.jump.clone()),
        ));
        if !matches!(link.target, LinkTarget::Topic(_)) {
            rows.push(row(
                "Convert to unresolved topic",
                Action::Convert(source.clone()),
            ));
        }
        rows.push(row("Remove inline link", Action::Remove(source)));
        self.menu(format!("Link · {} · {:?}", link.label, link.status), rows);
    }

    pub(super) fn link_action(&mut self, action: Action) -> Result<(), Error> {
        match action {
            Action::OpenTopic(name) => {
                if !self.flush() {
                    return Ok(());
                }
                self.open_content(Content::View(topic_view(self.library(), &name)?));
            }
            Action::Inspect(source) => {
                let snapshot = index::refresh(self.library().path())?;
                let links = snapshot.references().outgoing(&source.jump.id)?;
                let link = links
                    .iter()
                    .find(|link| {
                        link.source.digest == source.jump.digest && *link.span == source.span
                    })
                    .ok_or_else(|| invalid("The occurrence changed. Reopen its list."))?;
                self.link_menu(link);
            }
            Action::Choose(pick, query) => self.note_picker(NoteIntent::Link(pick), query),
            Action::Apply(pick, destination) => {
                let choice = LinkChoice {
                    id: &destination.id,
                    heading: destination
                        .heading
                        .as_ref()
                        .map(|(byte, digest)| HeadingSelection {
                            byte: *byte,
                            digest,
                        }),
                };
                let edit = match pick.mode {
                    Mode::Insert => LinkEdit::Insert(choice),
                    Mode::Bind => LinkEdit::Bind(choice),
                    Mode::Retarget => LinkEdit::Retarget(choice),
                };
                self.publish_link(&pick.source, edit)?;
            }
            Action::Convert(source) => self.form(
                "Convert to unresolved topic",
                [("Topic", String::new())],
                super::Submit::Link(Submit::Convert(source)),
            ),
            Action::Remove(source) => self.form(
                "Remove inline link",
                [("Type yes to confirm", String::new())],
                super::Submit::Link(Submit::Remove(source)),
            ),
            Action::CreateTarget(topic) => self.form(
                "Create target note",
                [
                    ("Note title", topic),
                    ("Folder (blank uses Inbox)", String::new()),
                ],
                super::Submit::Link(Submit::CreateTarget),
            ),
        }
        Ok(())
    }

    pub(super) fn link_destination(&mut self, pick: Pick, id: &str) -> Result<(), Error> {
        let target = self.library().read_note(id)?;
        let mut rows = vec![row(
            "Whole note",
            Action::Apply(
                pick.clone(),
                Destination {
                    id: id.into(),
                    heading: None,
                },
            ),
        )];
        let markdown = target.markdown();
        let source_digest = digest(&target);
        let map = SourceMap::new(target.source());
        rows.extend(markdown.headings.iter().map(|heading| {
            let at = markdown.nodes[heading.node].span.start;
            let position = map.position(at).expect("parsed heading boundary");
            row(
                format!(
                    "L{} · {}",
                    position.line + 1,
                    &target.source()[heading.title.clone()]
                ),
                Action::Apply(
                    pick.clone(),
                    Destination {
                        id: id.into(),
                        heading: Some((at, source_digest.clone())),
                    },
                ),
            )
        }));
        self.menu(format!("Link target · {}", target.title()), rows);
        Ok(())
    }

    pub(super) fn submit_link(&mut self, submit: &Submit, values: &[&str]) -> Result<(), Error> {
        match submit {
            Submit::Convert(source) => self.publish_link(source, LinkEdit::ToTopic(values[0])),
            Submit::Remove(source) => {
                if values[0] != "yes" {
                    return Err(invalid(
                        "Type yes to remove this occurrence, or Esc to cancel.",
                    ));
                }
                self.publish_link(source, LinkEdit::Remove)
            }
            Submit::CreateTarget => {
                let folder = (!values[1].trim().is_empty()).then_some(values[1]);
                let note = self.library().create_note(values[0], folder, "")?;
                self.message = format!(
                    "Created {}. Choose it from the topic to bind the link.",
                    note.title()
                );
                self.refresh_view();
                Ok(())
            }
        }
    }

    fn publish_link(&mut self, source: &Occurrence, edit: LinkEdit<'_>) -> Result<(), Error> {
        if !self.flush() {
            return Ok(());
        }
        self.library().edit_link(source.selection(), edit)?;
        self.reload_active_note();
        self.refresh_view();
        self.message = "Saved link change".into();
        Ok(())
    }
}

fn passage_row(link: &LinkOccurrence<'_>) -> Row {
    Row::new(
        format!(
            "{} · {} L{}:{}  {}",
            link.source.folder_path.unwrap_or(""),
            link.source.title,
            link.context.line + 1,
            link.context.column + 1,
            link.context.excerpt
        ),
        Target::Jump(Occurrence::new(link).jump),
    )
}

fn row(label: impl Into<String>, action: Action) -> Row {
    Row::knowledge(label, super::Action::Link(action))
}

pub(in crate::tui) fn missing_rows(library: &Library) -> Result<Vec<Row>, Error> {
    Ok(index::refresh(library.path())?
        .references()
        .missing()
        .into_iter()
        .map(|topic| {
            row(
                format!(
                    "{} · {} occurrences / {} sources",
                    topic.topic,
                    topic.occurrences.len(),
                    topic.source_count
                ),
                Action::OpenTopic(topic.topic.into()),
            )
        })
        .collect())
}

pub(in crate::tui) fn broken_rows(library: &Library) -> Result<Vec<Row>, Error> {
    Ok(index::refresh(library.path())?
        .references()
        .broken()
        .iter()
        .map(|link| {
            row(
                format!(
                    "{:?} · {} in {} L{}",
                    link.status,
                    link.label,
                    link.source.title,
                    link.context.line + 1
                ),
                Action::Inspect(Occurrence::new(link)),
            )
        })
        .collect())
}

pub(in crate::tui) fn backlink_rows(library: &Library, id: &str) -> Result<Vec<Row>, Error> {
    let snapshot = index::refresh(library.path())?;
    let backlinks = snapshot.references().backlinks(id)?;
    let mut rows = Vec::new();
    if !snapshot.report.complete {
        rows.push(Row::text("Partial coverage. Run doctor for details."));
    }
    for entry in backlinks.sources {
        let mut kinds = Vec::new();
        if !entry.occurrences.is_empty() {
            kinds.push(format!("{} inline", entry.occurrences.len()));
        }
        if entry.related {
            kinds.push("related".into());
        }
        if !entry.properties.is_empty() {
            kinds.push(format!(
                "properties {}",
                entry.properties.into_iter().collect::<Vec<_>>().join(", ")
            ));
        }
        rows.push(Row::new(
            format!(
                "{} · {} · {}",
                entry.source.folder_path.unwrap_or(""),
                entry.source.title,
                kinds.join(", ")
            ),
            Target::Note(entry.source.id.into()),
        ));
        rows.extend(entry.occurrences.iter().map(passage_row));
    }
    Ok(rows)
}

pub(super) fn topic_view(library: &Library, name: &str) -> Result<View, Error> {
    let snapshot = index::refresh(library.path())?;
    let queries = snapshot.references();
    let mut rows = Vec::new();
    if let Some(topic) = queries
        .missing()
        .into_iter()
        .find(|topic| topic.topic == name)
    {
        for occurrence in &topic.occurrences {
            let source = Occurrence::new(occurrence);
            rows.push(row(
                format!(
                    "Resolve in {} · {}",
                    occurrence.source.title, occurrence.context.excerpt
                ),
                Action::Inspect(source),
            ));
            rows.push(passage_row(occurrence));
        }
        rows.push(row("Create target note", Action::CreateTarget(name.into())));
    } else {
        rows.push(Row::text("No unresolved occurrences remain"));
    }
    Ok(View::new(format!("Topic · {name}"), rows).with_context(ViewContext::Topic(name.into())))
}
