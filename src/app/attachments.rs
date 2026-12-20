use super::{Entry, Library, Note, now};
use crate::{
    Error,
    domain::digest,
    format::note::{Attachment, AttachmentTarget, MetadataEdit, valid_basename},
    local::preference_scope,
    store::{
        Directory,
        attachments::StagedAttachment,
        history::{Version, note_path},
    },
};
use rustix::fs::OFlags;
use serde::Serialize;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub enum AttachmentInput<'a> {
    Import(&'a Path),
    External(&'a Path),
    Bytes { name: &'a str, bytes: &'a [u8] },
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AttachmentStatus {
    Available,
    Missing,
    Unavailable,
}

impl AttachmentStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::Missing => "missing",
            Self::Unavailable => "unavailable",
        }
    }
}

#[derive(Serialize)]
pub struct AttachmentRow {
    pub number: usize,
    pub attachment: Attachment,
    pub status: AttachmentStatus,
}

impl Library {
    pub fn add_attachment(
        &self,
        base: &Note,
        source: AttachmentInput<'_>,
        title: Option<String>,
        description: Option<String>,
    ) -> Result<Note, Error> {
        if base.scope != self.scope {
            return Err(Error::conflict(
                "note snapshot belongs to another local library",
            ));
        }
        let (root, _guard, companion, mut inventory) = self.scan(true)?;
        let current = inventory.lookup(base.id(), &companion)?;
        if digest(current.doc.source.as_bytes()) != base.digest {
            return Err(Error::conflict(
                "the note changed before the attachment could be added",
            ));
        }
        let (target, staged) = match source {
            AttachmentInput::Import(path) => {
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .ok_or_else(|| Error::invalid(Some(path), "expected a UTF-8 filename"))?;
                stage(name, || StagedAttachment::from_path(&root, path))?
            }
            AttachmentInput::Bytes { name, bytes } => {
                stage(name, || StagedAttachment::new(&root, bytes))?
            }
            AttachmentInput::External(path) => {
                let absolute = std::path::absolute(path)
                    .map_err(|err| crate::store::io_error("resolve attachment path", path, err))?;
                let path = absolute
                    .to_str()
                    .filter(|path| !path.contains('\0'))
                    .ok_or_else(|| Error::invalid(Some(&absolute), "expected a UTF-8 file path"))?;
                (AttachmentTarget::External { path: path.into() }, None)
            }
        };
        let attachment = Attachment {
            target,
            title,
            description,
        };
        let after = current.doc.edit_metadata(
            &root.path.join(&current.path),
            MetadataEdit::Attach(&attachment),
            &companion.property_types,
            &now()?,
        )?;
        // Publish the complete immutable object before committing any reference.
        // An interruption can leave an unreferenced object which an identical retry reuses.
        if let Some(staged) = staged {
            staged.publish(&root)?;
        }
        let Some(after) = after else {
            return Ok(self.snapshot(current));
        };
        root.publish(
            self.id(),
            vec![Version {
                path: note_path(&current.path)?,
                before: Some(current.doc),
                after: after.clone(),
            }],
            false,
            self.revision_limit,
        )?;
        Ok(self.snapshot(Entry {
            path: current.path,
            doc: after,
        }))
    }

    /// Check attachment paths on explicit inspection. Search uses only authored metadata.
    pub fn attachment_rows(&self, base: &Note) -> Result<Vec<AttachmentRow>, Error> {
        let (root, _guard, note) = self.review_attachments(base)?;
        note.doc
            .attachments
            .into_iter()
            .enumerate()
            .map(|(index, entry)| {
                let attachment =
                    entry.map_err(|detail| Error::invalid(Some(&note.path), detail))?;
                let status = match &attachment.target {
                    AttachmentTarget::Managed { sha256, .. } => {
                        managed_file(&root, sha256).map(drop)
                    }
                    AttachmentTarget::External { path } => check_external(Path::new(path)),
                };
                Ok(AttachmentRow {
                    number: index + 1,
                    attachment,
                    status: match status {
                        Ok(()) => AttachmentStatus::Available,
                        Err(Error::Missing { .. }) => AttachmentStatus::Missing,
                        Err(_) => AttachmentStatus::Unavailable,
                    },
                })
            })
            .collect()
    }

    /// Give an external path or a verified, private named copy to a client opener.
    pub fn attachment_open_path(&self, base: &Note, number: usize) -> Result<PathBuf, Error> {
        let (root, _guard, note) = self.review_attachments(base)?;
        let attachment = number
            .checked_sub(1)
            .and_then(|index| note.doc.attachments.get(index))
            .ok_or_else(|| Error::missing(format!("no attachment number {number}")))?
            .as_ref()
            .map_err(|detail| Error::invalid(Some(&note.path), detail))?;
        match &attachment.target {
            AttachmentTarget::External { path } => {
                check_external(Path::new(path))?;
                Ok(PathBuf::from(path))
            }
            AttachmentTarget::Managed { sha256, name } => {
                let source = managed_file(&root, sha256)?;
                let scope =
                    preference_scope(self.path(), self.id(), true)?.expect("private scope created");
                scope
                    .private_child("attachment-opens")?
                    .attachment_open_copy(name, sha256, source)
            }
        }
    }

    fn review_attachments(&self, base: &Note) -> Result<(Directory, fs::File, Entry), Error> {
        if base.scope != self.scope {
            return Err(Error::conflict(
                "note snapshot belongs to another local library",
            ));
        }
        let (root, guard, companion, mut inventory) = self.scan(false)?;
        let current = inventory.lookup(base.id(), &companion)?;
        if digest(current.doc.source.as_bytes()) != base.digest {
            return Err(Error::conflict(
                "the note changed; reopen its attachment list",
            ));
        }
        Ok((root, guard, current))
    }
}

fn stage(
    name: &str,
    stage: impl FnOnce() -> Result<StagedAttachment, Error>,
) -> Result<(AttachmentTarget, Option<StagedAttachment>), Error> {
    if !valid_basename(name) {
        return Err(Error::invalid(None, "attachment name must be a basename"));
    }
    let staged = stage()?;
    Ok((
        AttachmentTarget::Managed {
            sha256: staged.digest.clone(),
            name: name.into(),
        },
        Some(staged),
    ))
}

fn managed_file(root: &Directory, sha256: &str) -> Result<fs::File, Error> {
    root.child("files")
        .and_then(|files| files.open_regular(sha256.as_ref(), OFlags::RDONLY))
        .map(|(file, _)| file)
        .map_err(|error| {
            if error.is_io(io::ErrorKind::NotFound) {
                Error::missing(format!("missing managed attachment {sha256}"))
            } else {
                error
            }
        })
}

fn check_external(path: &Path) -> Result<(), Error> {
    match fs::metadata(path) {
        Ok(meta) if meta.is_file() => Ok(()),
        Ok(_) => Err(Error::invalid(
            Some(path),
            "external attachment is not a regular file",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Err(Error::missing(format!(
            "missing external attachment {path:?}"
        ))),
        Err(error) => Err(crate::store::io_error(
            "inspect external attachment",
            path,
            error,
        )),
    }
}
