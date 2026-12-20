use super::*;
use mnemode::{Transfer, TransferRange};

#[derive(Clone)]
pub(in crate::tui) enum Action {
    Parent(Jump, Jump, Option<usize>),
    Review(Jump, Jump, Option<usize>, bool),
    Apply(String, Transfer, String),
    Undo(String),
}

pub(super) enum Submit {
    Promote(Jump),
    Extract(Jump, TransferRange),
}

fn row(label: impl Into<String>, action: Action) -> Row {
    Row::knowledge(label, super::Action::Transfer(action))
}

fn yes(text: &str) -> Result<bool, Error> {
    match text.trim().to_ascii_lowercase().as_str() {
        "y" | "yes" => Ok(true),
        "" | "n" | "no" => Ok(false),
        _ => Err(invalid("Enter y for yes or leave blank for no.")),
    }
}

impl Workspace {
    pub(super) fn transfer_command(&mut self, command: Command) -> Result<(), Error> {
        if command == Command::UndoTransfer {
            let op = self
                .transfers
                .last()
                .ok_or_else(|| invalid("No transfer to undo in this workspace."))?
                .clone();
            let revision = self.library().preview_revision(&op)?;
            let mut rows = vec![row("Undo entire transfer", Action::Undo(op))];
            for entry in revision.entries {
                let effect = if entry.before.is_none() {
                    "Withdraw"
                } else {
                    "Restore"
                };
                rows.push(Row::text(format!(
                    "{effect} · {} [{}]",
                    entry.after.title(),
                    entry.after.id()
                )));
            }
            if revision.companion.is_some() {
                rows.push(Row::text("Restore folder structure"));
            }
            self.menu("Review undo", rows);
            return Ok(());
        }
        let editor = self.active_note();
        if editor.read_only() || editor.reviewing() {
            return Err(invalid("Choose an editable note before transferring."));
        }
        if editor.dirty() {
            return Err(invalid("Save this note before transferring."));
        }
        let note = &editor.base;
        let mut source = Jump {
            id: note.id().into(),
            digest: digest(note),
            at: 0,
        };
        if command == Command::PromoteNote {
            self.form(
                "Promote note to folder",
                [("Folder name", note.title().into())],
                super::Submit::Transfer(Submit::Promote(source)),
            );
            return Ok(());
        }
        let range = if command == Command::ExtractSelection {
            TransferRange::Selection(
                editor
                    .transfer_selection()
                    .ok_or_else(|| invalid("Select visible text to extract."))?,
            )
        } else {
            source.at = editor
                .section_byte()
                .ok_or_else(|| invalid("Move the cursor into a section."))?;
            if command == Command::Refile {
                self.note_picker(NoteIntent::Refile(source), String::new());
                return Ok(());
            }
            TransferRange::Section(source.at)
        };
        self.form(
            "Extract to a new note",
            [
                ("Note title", String::new()),
                ("Folder (blank for current)", String::new()),
                ("Create child folder with overview? y/N", String::new()),
                ("Leave a link? y/N", String::new()),
            ],
            super::Submit::Transfer(Submit::Extract(source, range)),
        );
        Ok(())
    }

    pub(super) fn submit_transfer(
        &mut self,
        submit: &Submit,
        values: &[&str],
    ) -> Result<(), Error> {
        match submit {
            Submit::Promote(source) => self.review_transfer(
                source,
                None,
                Transfer::Promote {
                    name: Some(values[0].into()),
                },
            ),
            Submit::Extract(source, range) => self.review_transfer(
                source,
                None,
                Transfer::Extract {
                    range: range.clone(),
                    title: values[0].into(),
                    folder: (!values[1].is_empty()).then(|| values[1].into()),
                    overview: yes(values[2])?,
                    link: yes(values[3])?,
                },
            ),
        }
    }

    pub(super) fn refile_target(&mut self, source: Jump, id: &str) -> Result<(), Error> {
        if source.id == id {
            return Err(invalid("Choose another note."));
        }
        let note = self.library().read_note(id)?;
        let dest = Jump {
            id: id.into(),
            digest: digest(&note),
            at: 0,
        };
        let option = |under| Action::Parent(source.clone(), dest.clone(), under);
        let mut rows = vec![row("End of note", option(None))];
        let map = SourceMap::new(note.body());
        let parsed = note.markdown();
        for heading in parsed.headings.iter().filter(|h| h.section.is_some()) {
            let at = parsed.nodes[heading.node].span.start;
            let line = map.position(at - note.body_range().start).unwrap().line + 1;
            let title = parsed.heading_text(heading, note.source());
            rows.push(row(format!("Line {line} · {title}"), option(Some(at))));
        }
        self.menu(format!("Refile under · {}", note.title()), rows);
        Ok(())
    }

    fn review_transfer(
        &mut self,
        source: &Jump,
        dest: Option<&Jump>,
        action: Transfer,
    ) -> Result<(), Error> {
        let p = self.library().preview_transfer(&source.id, &action)?;
        if p.source_digest != source.digest
            || dest.is_some_and(|d| p.destination_digest.as_ref() != Some(&d.digest))
        {
            return Err(invalid(
                "A selected note changed. Select the passage again.",
            ));
        }
        self.check_participants(&p.affected)?;
        let mut rows = vec![
            row(
                "Apply reviewed transfer",
                Action::Apply(source.id.clone(), action, p.expected),
            ),
            Row::text(format!(
                "To · {} · {} [{}]",
                p.folder_path, p.title, p.destination
            )),
            Row::text(format!(
                "From · {} · bytes {}..{}",
                p.source, p.span.start, p.span.end
            )),
        ];
        if p.overview {
            rows.push(Row::text("Create folder and set overview"));
        }
        if p.clear_overview {
            rows.push(Row::text("Clear former overview"));
        }
        if let (Some(parent), Some(at)) = (p.parent, p.parent_byte) {
            rows.push(Row::text(format!("Under · {parent} · byte {at}")));
        }
        if let Some(link) = p.source_link {
            rows.push(Row::text(format!("Leave · {link}")));
        }
        for (old, new) in p.anchors {
            rows.push(Row::text(format!("#{old} → #{new}")));
        }
        for (id, count) in p.referrers {
            rows.push(Row::text(format!("Update {count} link(s) in {id}")));
        }
        rows.extend(p.markdown.lines().map(Row::text));
        self.menu("Review transfer", rows);
        Ok(())
    }

    fn check_participants(&self, ids: &[String]) -> Result<(), Error> {
        for buffer in self.buffers.values() {
            if let Content::Note(note) = &buffer.content
                && ids.iter().any(|id| id == note.base.id())
                && (note.dirty() || note.reviewing())
            {
                return Err(invalid(format!(
                    "Resolve edits in {} before transferring.",
                    note.base.title()
                )));
            }
        }
        Ok(())
    }

    pub(super) fn transfer_action(&mut self, action: Action) -> Result<(), Error> {
        match action {
            Action::Parent(source, dest, under) => {
                let review = |link| Action::Review(source.clone(), dest.clone(), under, link);
                self.menu(
                    "Source after refile",
                    vec![
                        row("Move without a link", review(false)),
                        row("Leave a link", review(true)),
                    ],
                );
            }
            Action::Review(source, dest, under, link) => self.review_transfer(
                &source,
                Some(&dest),
                Transfer::Refile {
                    section: source.at,
                    destination: dest.id.clone(),
                    under,
                    link,
                },
            )?,
            Action::Apply(id, transfer, expected) => {
                let saved = self.library().apply_transfer(&id, &transfer, &expected)?;
                self.transfers.push(saved.operation);
                self.reload_transfer();
                let note = self.library().read_note(&saved.destination)?;
                let cursor = SourceMap::new(note.body())
                    .position(saved.offset)
                    .map(|p| DataCursor(p.line, p.column));
                self.visit(note, cursor, None);
                self.message = "Transfer saved".into();
            }
            Action::Undo(op) => {
                let group = self.library().preview_revision(&op)?;
                self.check_participants(&group.revision.notes)?;
                self.library().undo_revision(&op)?;
                self.transfers.pop();
                for entry in group.entries {
                    if entry.before.is_none()
                        && let Some(id) = self.note_id(entry.after.id())
                    {
                        self.remove(id);
                        if self.active == id {
                            self.activate(self.recent[0]);
                        }
                    }
                }
                self.reload_transfer();
                self.message = "Transfer undone".into();
            }
        }
        Ok(())
    }

    fn reload_transfer(&mut self) {
        let library = self.library.as_ref().unwrap();
        for buffer in self.buffers.values_mut() {
            if let Content::Note(note) = &mut buffer.content
                && !note.reviewing()
                && !note.dirty()
            {
                note.refresh(library);
            }
        }
        self.refresh_view();
    }
}
