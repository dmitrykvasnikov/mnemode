use super::{manage::Version, *};
use mnemode::{Attachment, AttachmentAction, AttachmentInput, AttachmentTarget};
use std::path::Path;

#[derive(Clone, Copy)]
pub(in crate::tui) enum Add {
    Import,
    Link,
    Image,
}

impl Add {
    fn label(self) -> &'static str {
        match self {
            Self::Import => "Import attachment file",
            Self::Link => "Link external file",
            Self::Image => "Paste image from clipboard",
        }
    }
}

#[derive(Clone)]
pub(in crate::tui) enum Action {
    Add(Add),
    Open(Version, usize),
    Detach(Version, usize, bool),
    Trash(Version),
    File(Version, String),
    Restore(Version, String),
    Review(Removal),
    Confirm(Removal, String),
}

#[derive(Clone)]
pub(in crate::tui) enum Removal {
    Purge(String),
    Expire(String),
}

impl Removal {
    fn action(&self) -> AttachmentAction<'_> {
        match self {
            Self::Purge(key) => AttachmentAction::Purge(key),
            Self::Expire(id) => AttachmentAction::Expire(id),
        }
    }

    fn id(&self) -> &str {
        match self {
            Self::Purge(key) | Self::Expire(key) => key,
        }
    }
}

pub(super) enum Submit {
    Add(Add, Version),
    Restore(Version, String),
    Remove(Removal, String),
}

fn row(label: impl Into<String>, action: Action) -> Row {
    Row::knowledge(label, super::Action::Attachment(action))
}

impl Workspace {
    pub(super) fn attachments_menu(&mut self) -> Result<(), Error> {
        if !self.flush() {
            return Ok(());
        }
        let note = self.library().read_note(self.active_note().base.id())?;
        let mut rows = controls();
        let version = Version::new(&note);
        match self.library().attachment_rows(&note) {
            Ok(entries) => rows.extend(entries.iter().map(|row| {
                open_row(
                    &row.attachment,
                    &version,
                    row.number,
                    Some(row.status.label()),
                )
            })),
            Err(error) => rows.push(Row::text(format!(
                "Read failed. {}",
                safe_line(&error.to_string())
            ))),
        }
        for (index, item) in note.attachments().iter().enumerate() {
            if let Ok(attachment) = item {
                rows.push(row(
                    format!(
                        "Detach {}. {}",
                        index + 1,
                        safe_line(attachment.target.name())
                    ),
                    Action::Detach(version.clone(), index + 1, false),
                ));
            }
        }
        rows.push(row("File Trash", Action::Trash(version)));
        self.menu("Attachments", rows);
        Ok(())
    }

    pub(super) fn attachment_action(&mut self, action: Action) -> Result<(), Error> {
        match action {
            Action::Add(choice) => {
                if !self.flush() {
                    return Ok(());
                }
                let version = Version::new(&self.active_note().base);
                let submit = super::Submit::Attachment(Submit::Add(choice, version));
                let metadata = [
                    ("Title (optional)", String::new()),
                    ("Description (optional)", String::new()),
                ];
                if matches!(choice, Add::Image) {
                    self.form(choice.label(), metadata, submit);
                } else {
                    let [title, description] = metadata;
                    self.form(
                        choice.label(),
                        [("File path", String::new()), title, description],
                        submit,
                    );
                }
            }
            Action::Detach(version, number, confirm) => {
                let note = version.read(self.library())?;
                if confirm {
                    self.library().detach_attachment(&note, number)?;
                    self.attachment_saved("Attachment detached")?;
                } else {
                    let attachment = note.attachments()[number - 1].as_ref().map_err(invalid)?;
                    let consequence = match attachment.target {
                        AttachmentTarget::External { .. } => {
                            "Only the link is removed. The original stays in place."
                        }
                        AttachmentTarget::Managed { .. } => {
                            "Removing the last active reference moves the file to Trash."
                        }
                    };
                    self.menu(
                        format!("Detach {}", safe_line(attachment.target.name())),
                        vec![
                            row("Confirm detach", Action::Detach(version, number, true)),
                            Row::text(consequence),
                        ],
                    );
                }
            }
            Action::Trash(version) => {
                let mut rows = Vec::new();
                for file in self.library().attachment_trash()? {
                    rows.push(row(
                        file.sha256.clone(),
                        Action::File(version.clone(), file.sha256),
                    ));
                    rows.push(Row::text(format!(
                        "{} active notes · {} in Trash · {} revisions",
                        file.active_notes, file.trashed_notes, file.retained_revisions
                    )));
                }
                if rows.is_empty() {
                    rows.push(Row::text("No files in Trash"));
                }
                self.menu("File Trash", rows);
            }
            Action::File(version, key) => {
                self.menu(
                    key.clone(),
                    vec![
                        row(
                            "Restore to this note",
                            Action::Restore(version, key.clone()),
                        ),
                        row(
                            "Review permanent removal",
                            Action::Review(Removal::Purge(key)),
                        ),
                    ],
                );
            }
            Action::Restore(version, key) => {
                let note = version.read(self.library())?;
                if note.attachments().iter().flatten().any(
                    |a| matches!(&a.target,AttachmentTarget::Managed{sha256,..} if sha256 == &key),
                ) {
                    self.library().restore_attachment(&note, &key, None)?;
                    self.attachment_saved("Attachment restored")?;
                } else {
                    self.form(
                        "Restore to this note",
                        [("Basename", String::new())],
                        super::Submit::Attachment(Submit::Restore(version, key)),
                    );
                }
            }
            Action::Review(removal) => self.review_removal(removal)?,
            Action::Confirm(removal, expected) => {
                self.form(
                    removal.id().to_owned(),
                    [
                        ("Type ID above to confirm", String::new()),
                        ("Backup path (optional)", String::new()),
                    ],
                    super::Submit::Attachment(Submit::Remove(removal, expected)),
                );
            }
            Action::Open(version, number) => {
                let note = version.read(self.library())?;
                let child = crate::attachment_open::open(self.library(), &note, number)?;
                self.attachment_openers.push(child);
                self.message = "Opening attachment".into();
            }
        }
        Ok(())
    }

    fn review_removal(&mut self, removal: Removal) -> Result<(), Error> {
        let plan = self.library().preview_attachment(removal.action())?;
        let mut rows = Vec::new();
        if matches!(removal, Removal::Expire(_)) {
            rows.push(Row::text(
                "Permanently lose undo and restore for the entire revision.",
            ));
            if plan.companion {
                rows.push(Row::text("Includes library structure or settings changes."));
            }
            for id in plan.revision_notes {
                rows.push(Row::text(format!("Revision note {id}")));
            }
            rows.push(Row::text(
                "Each file loses one revision pin. All file bytes remain.",
            ));
        } else {
            rows.push(Row::text(
                "Permanently delete the file. Trash notes will lose access.",
            ));
            rows.push(Row::text("Existing note links stay intact."));
        }
        for file in plan.managed_files {
            rows.push(Row::text(file.sha256));
            rows.push(Row::text(format!(
                "Protected by {} revisions",
                file.retained_revisions
            )));
        }
        for id in plan.active_notes {
            rows.push(Row::text(format!("Active note {id}")));
        }
        for id in plan.trashed_notes {
            rows.push(Row::text(format!("Trash note {id}")));
        }
        for (id, sources) in plan.incoming {
            for source in sources {
                rows.push(Row::text(format!("Incoming from {} to {id}", source.id)));
            }
        }
        if plan.blocked.is_some() {
            rows.push(Row::text(
                "Blocked until all active references and revision pins are gone.",
            ));
            for op in plan.revisions {
                rows.push(row(
                    format!("Review expiry of {op}"),
                    Action::Review(Removal::Expire(op)),
                ));
            }
        } else {
            rows.push(row(
                "Continue to confirmation and optional backup",
                Action::Confirm(removal, plan.expected),
            ));
        }
        self.menu(format!("Review {}", plan.action), rows);
        Ok(())
    }

    pub(super) fn submit_attachment(
        &mut self,
        submit: &Submit,
        values: &[&str],
    ) -> Result<(), Error> {
        let (choice, version) = match submit {
            Submit::Add(choice, version) => (*choice, version),
            Submit::Restore(version, key) => {
                let note = version.read(self.library())?;
                self.library()
                    .restore_attachment(&note, key, Some(values[0]))?;
                return self.attachment_saved("Attachment restored");
            }
            Submit::Remove(removal, expected) => {
                if values[0] != removal.id() {
                    return Err(invalid("Type the full displayed ID to confirm."));
                }
                let backup = (!values[1].is_empty()).then(|| Path::new(values[1]));
                self.library()
                    .apply_attachment(removal.action(), expected, backup)?;
                return self.attachment_saved(match removal {
                    Removal::Expire(_) => "Revision expired. File bytes retained.",
                    Removal::Purge(_) => "File permanently removed",
                });
            }
        };
        let note = version.read(self.library())?;
        let image;
        let (source, metadata) = match choice {
            Add::Image => {
                image = crate::clipboard::read_image().map_err(invalid)?;
                (
                    AttachmentInput::Bytes {
                        name: "clipboard.png",
                        bytes: &image,
                    },
                    values,
                )
            }
            choice => {
                let path = Path::new(values[0]);
                if path.as_os_str().is_empty() {
                    return Err(invalid("Enter a file path."));
                }
                let source = if matches!(choice, Add::Import) {
                    AttachmentInput::Import(path)
                } else {
                    AttachmentInput::External(path)
                };
                (source, &values[1..])
            }
        };
        let optional = |value: &str| (!value.is_empty()).then(|| value.to_owned());
        self.library().add_attachment(
            &note,
            source,
            optional(metadata[0]),
            optional(metadata[1]),
        )?;
        self.attachment_saved("Attachment saved")
    }

    fn attachment_saved(&mut self, message: &str) -> Result<(), Error> {
        self.reload_active_note();
        self.refresh_view();
        self.attachments_menu()?;
        self.message = message.into();
        Ok(())
    }
}

pub(in crate::tui) fn attachment_inspector_rows(note: &Note) -> Vec<Row> {
    let mut rows = controls();
    let version = Version::new(note);
    rows.extend(
        note.attachments()
            .iter()
            .enumerate()
            .map(|(index, entry)| match entry {
                Ok(attachment) => open_row(attachment, &version, index + 1, None),
                Err(detail) => Row::text(safe_line(detail)),
            }),
    );
    rows
}

fn controls() -> Vec<Row> {
    [Add::Import, Add::Link, Add::Image]
        .into_iter()
        .map(|choice| {
            Row::knowledge(
                choice.label(),
                super::Action::Attachment(Action::Add(choice)),
            )
        })
        .collect()
}

fn open_row(
    attachment: &Attachment,
    version: &Version,
    number: usize,
    status: Option<&str>,
) -> Row {
    let kind = match attachment.target {
        AttachmentTarget::Managed { .. } => "managed",
        AttachmentTarget::External { .. } => "external",
    };
    let name = safe_line(attachment.target.name());
    let label = attachment.title.as_deref().map_or_else(
        || name.clone(),
        |title| format!("{} ({name})", safe_line(title)),
    );
    if status == Some("trashed")
        && let AttachmentTarget::Managed { sha256, .. } = &attachment.target
    {
        return row(
            format!("Restore {number}. {label} [in Trash]"),
            Action::Restore(version.clone(), sha256.clone()),
        );
    }
    let mut label = format!("Open {number}. {label} [{kind}]");
    if let Some(status) = status.filter(|status| *status != "available") {
        label.push_str(&format!(" [{status}]"));
    }
    if let Some(description) = &attachment.description {
        label.push_str(&format!("  {}", safe_line(description)));
    }
    Row::knowledge(
        label,
        super::Action::Attachment(Action::Open(version.clone(), number)),
    )
}
