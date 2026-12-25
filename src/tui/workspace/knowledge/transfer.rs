use super::*;
use crate::tui::workspace::capture::Dialog as CaptureDialog;
use mnemode::{
    AppliedTransfer, MergeChoices, MergeOverview, MergePreview, MergeSide, Transfer, TransferRange,
};
use std::rc::Rc;

#[derive(Clone)]
pub(in crate::tui) enum Action {
    Parent(Jump, Jump, Option<usize>),
    Review(Jump, Jump, Option<usize>, bool),
    Apply(String, Transfer, String),
    ReviewMerge(Jump, Jump, MergeChoices),
    ApplyMerge(String, String, MergeChoices, String),
    ReviewCaptureMerge(Rc<CaptureDialog>, MergeChoices),
    ApplyCaptureMerge(Rc<CaptureDialog>, MergeChoices, String, Vec<String>),
    BackToCapture(Rc<CaptureDialog>),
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
                let effect = if entry.withdrawn {
                    "Restore"
                } else if entry.before.is_none() {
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
        if command == Command::MergeNote {
            self.note_picker(NoteIntent::Merge(source), String::new());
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

    pub(super) fn merge_target(&mut self, source: &Jump, id: &str) -> Result<(), Error> {
        let note = self.library().read_note(id)?;
        let dest = Jump {
            id: id.into(),
            digest: digest(&note),
            at: 0,
        };
        self.review_merge(source, &dest, MergeChoices::default())
    }

    pub(super) fn review_merge(
        &mut self,
        source: &Jump,
        dest: &Jump,
        choices: MergeChoices,
    ) -> Result<(), Error> {
        let preview = self
            .library()
            .preview_merge(&source.id, &dest.id, &choices)?;
        if preview.source.digest != source.digest || preview.destination.digest != dest.digest {
            return Err(invalid("A selected note changed. Choose the notes again."));
        }
        self.check_participants(&preview.affected)?;
        let apply = Action::ApplyMerge(
            source.id.clone(),
            dest.id.clone(),
            choices.clone(),
            preview.expected.clone(),
        );
        let rows = merge_rows(preview, choices, apply, |choices| {
            Action::ReviewMerge(source.clone(), dest.clone(), choices)
        });
        self.menu("Review merge", rows);
        Ok(())
    }

    pub(in crate::tui::workspace) fn review_capture_merge(
        &mut self,
        dialog: Rc<CaptureDialog>,
        choices: MergeChoices,
    ) -> Result<(), Error> {
        let target = dialog.collision.as_ref().expect("capture collision");
        let preview =
            self.library()
                .preview_capture_merge(dialog.request(), &target.id, &choices)?;
        if preview.destination.digest != target.digest {
            return Err(invalid(
                "The existing note changed. Return to the form or cancel.",
            ));
        }
        self.check_participants(&preview.affected)?;
        let apply = Action::ApplyCaptureMerge(
            dialog.clone(),
            choices.clone(),
            preview.expected.clone(),
            preview.affected.clone(),
        );
        let mut rows = merge_rows(preview, choices, apply, |choices| {
            Action::ReviewCaptureMerge(dialog.clone(), choices)
        });
        rows.insert(
            1,
            row("Back to title choices", Action::BackToCapture(dialog)),
        );
        self.menu("Review merge", rows);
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

    pub(super) fn check_participants(&self, ids: &[String]) -> Result<(), Error> {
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
            Action::ReviewMerge(source, dest, choices) => {
                self.review_merge(&source, &dest, choices)?
            }
            Action::ApplyMerge(source, dest, choices, expected) => {
                let saved = self
                    .library()
                    .apply_merge(&source, &dest, &choices, &expected)?;
                self.finish_merge(saved)?;
                if let Some(id) = self.note_id(&source) {
                    self.remove(id);
                }
                self.message = "Merge saved · source moved to Trash".into();
            }
            Action::ReviewCaptureMerge(dialog, choices) => {
                if let Err(error) = self.review_capture_merge(dialog.clone(), choices) {
                    self.restore_capture_collision(&dialog);
                    return Err(error);
                }
            }
            Action::BackToCapture(dialog) => self.restore_capture_collision(&dialog),
            Action::ApplyCaptureMerge(dialog, choices, expected, affected) => {
                let target = dialog.collision.as_ref().expect("capture collision");
                match self.check_participants(&affected).and_then(|()| {
                    self.library().apply_capture_merge(
                        dialog.request(),
                        &target.id,
                        &choices,
                        &expected,
                    )
                }) {
                    Ok(saved) => {
                        self.finish_merge(saved)?;
                        self.message = "Merge saved".into();
                    }
                    Err(error) => {
                        self.restore_capture_collision(&dialog);
                        return Err(error);
                    }
                }
            }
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
                    if !entry.withdrawn
                        && entry.before.is_none()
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

    fn restore_capture_collision(&mut self, dialog: &CaptureDialog) {
        self.overlay = Some(Overlay::Capture(Box::new(dialog.clone())));
    }

    fn finish_merge(&mut self, saved: AppliedTransfer) -> Result<(), Error> {
        self.transfers.push(saved.operation);
        self.reload_transfer();
        let note = self.library().read_note(&saved.destination)?;
        let cursor = SourceMap::new(note.body())
            .position(saved.offset)
            .map(|p| DataCursor(p.line, p.column));
        self.visit(note, cursor, None);
        Ok(())
    }

    pub(super) fn reload_transfer(&mut self) {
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

fn merge_rows(
    preview: MergePreview,
    choices: MergeChoices,
    apply: Action,
    review: impl Fn(MergeChoices) -> Action,
) -> Vec<Row> {
    let mut rows = vec![
        if preview.conflicts.iter().all(|field| field.choice.is_some()) {
            row("Apply reviewed merge", apply)
        } else {
            Row::text("Choose a value for every conflicting field")
        },
    ];
    let source = if preview.source.id.is_empty() {
        format!(
            "Proposed note · {} · {}",
            preview.source.folder_path, preview.source.title
        )
    } else {
        format!(
            "Source → Trash · {} · {} [{}]",
            preview.source.folder_path, preview.source.title, preview.source.id
        )
    };
    rows.extend([
        Row::text(source),
        Row::text(format!(
            "Keep destination · {} · {} [{}]",
            preview.destination.folder_path, preview.destination.title, preview.destination.id,
        )),
    ]);
    for conflict in preview.conflicts {
        let selection = match conflict.choice {
            Some(MergeSide::Source) => "source selected",
            Some(MergeSide::Destination) => "destination selected",
            None => "choose a value",
        };
        rows.push(Row::text(format!("{} · {selection}", conflict.field)));
        for (side, label, value) in [
            (MergeSide::Source, "Source", conflict.source),
            (MergeSide::Destination, "Destination", conflict.destination),
        ] {
            let mut next = choices.clone();
            next.fields.insert(conflict.field.clone(), side);
            rows.push(row(format!("Use {label} · {value}"), review(next)));
        }
    }
    for (overview, label) in [
        (MergeOverview::Keep, "Keep destination overview designation"),
        (MergeOverview::Set, "Make destination the folder overview"),
        (
            MergeOverview::Clear,
            "Clear destination overview designation",
        ),
    ] {
        if choices.overview == overview {
            rows.push(Row::text(format!("Selected · {label}")));
        } else {
            let next = MergeChoices {
                overview,
                ..choices.clone()
            };
            rows.push(row(label, review(next)));
        }
    }
    rows.extend(preview.companion_changes.into_iter().map(Row::text));
    for (old, new) in preview.anchors {
        rows.push(Row::text(format!("#{old} → #{new}")));
    }
    for (id, count) in preview.inline_referrers {
        rows.push(Row::text(format!("Redirect {count} link(s) in {id}")));
    }
    for (id, fields) in preview.metadata_referrers {
        rows.push(Row::text(format!("Redirect {} in {id}", fields.join(", "))));
    }
    rows.extend(preview.markdown.lines().map(Row::text));
    rows
}
