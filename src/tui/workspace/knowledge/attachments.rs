use super::{manage::Version, *};
use mnemode::{Attachment, AttachmentInput, AttachmentTarget};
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
}

pub(super) struct Submit(Add, Version);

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
                let submit = super::Submit::Attachment(Submit(choice, version));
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
            Action::Open(version, number) => {
                let note = version.read(self.library())?;
                let child = crate::attachment_open::open(self.library(), &note, number)?;
                self.attachment_openers.push(child);
                self.message = "Opening attachment".into();
            }
        }
        Ok(())
    }

    pub(super) fn submit_attachment(
        &mut self,
        submit: &Submit,
        values: &[&str],
    ) -> Result<(), Error> {
        let note = submit.1.read(self.library())?;
        let image;
        let (source, metadata) = match submit.0 {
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
        self.reload_active_note();
        self.refresh_view();
        self.attachments_menu()?;
        self.message = "Attachment saved".into();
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
