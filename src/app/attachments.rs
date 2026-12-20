use super::{Entry, Library, Note, now};
use crate::{
    Error,
    domain::digest,
    format::{
        companion::Companion,
        note::{Attachment, AttachmentTarget, Document, MetadataEdit, valid_basename},
    },
    local::preference_scope,
    store::{
        Directory,
        attachments::StagedAttachment,
        history::{Version, note_path},
        managed::ManagedMove,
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

#[derive(Clone, Copy, Serialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum AttachmentStatus {
    Available,
    Trashed,
    Missing,
    Unavailable,
}

impl AttachmentStatus {
    pub(crate) fn managed(root: &Directory, key: &str) -> Self {
        match root.managed_locations(key) {
            Ok((true, false))
                if root
                    .child("files")
                    .and_then(|d| d.verify_attachment(key))
                    .is_ok() =>
            {
                Self::Available
            }
            Ok((false, true))
                if root
                    .child("trash")
                    .and_then(|d| d.child("files"))
                    .and_then(|d| d.verify_attachment(key))
                    .is_ok() =>
            {
                Self::Trashed
            }
            Ok((false, false)) => Self::Missing,
            _ => Self::Unavailable,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::Trashed => "trashed",
            Self::Missing => "missing",
            Self::Unavailable => "unavailable",
        }
    }
}

#[derive(Serialize)]
pub struct AttachmentRow {
    pub note_sha256: String,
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
        let (root, _guard, companion, current) = self.attachment_target(base, true)?;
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
        // A new import is durable before publishing its reference. When
        // reusing Trash, a changed note shares the move with its revision.
        let restore = staged
            .map(|file| file.publish(&root))
            .transpose()?
            .flatten();
        let Some(after) = after else {
            if let Some(key) = restore {
                root.publish_file(self.id(), ManagedMove::Restore(key))?;
            }
            return Ok(self.snapshot(current));
        };
        self.publish_attachment(&root, current, after)
    }

    fn attachment_target(
        &self,
        base: &Note,
        write: bool,
    ) -> Result<(Directory, fs::File, Companion, Entry), Error> {
        let (root, guard, companion, mut inventory) = self.scan(write)?;
        let current = inventory.lookup(base.id(), &companion)?;
        if base.scope != self.scope
            || base.path != current.path
            || digest(current.doc.source.as_bytes()) != base.digest
        {
            return Err(Error::conflict(
                "the note changed; reopen its attachment list",
            ));
        }
        Ok((root, guard, companion, current))
    }

    /// Remove one one-based entry from a checked snapshot. Return the revision ID.
    pub fn detach_attachment(&self, base: &Note, number: usize) -> Result<String, Error> {
        let (root, _guard, companion, current) = self.attachment_target(base, true)?;
        let index = number
            .checked_sub(1)
            .filter(|i| *i < current.doc.attachments.len())
            .ok_or_else(|| Error::missing(format!("no attachment number {number}")))?;
        let after = current
            .doc
            .edit_metadata(
                &root.path.join(&current.path),
                MetadataEdit::Detach(index),
                &companion.property_types,
                &now()?,
            )?
            .ok_or_else(|| Error::conflict("attachment unchanged"))?;
        root.publish(
            self.id(),
            vec![Version {
                path: note_path(&current.path)?,
                before: Some(current.doc),
                after,
            }],
            false,
            self.revision_limit,
        )
    }

    /// Reuse an existing entry or attach the recovered digest under a new basename.
    pub fn restore_attachment(
        &self,
        base: &Note,
        key: &str,
        name: Option<&str>,
    ) -> Result<Note, Error> {
        let (root, _guard, companion, current) = self.attachment_target(base, true)?;
        match root.managed_locations(key)? {
            (false, true) => (),
            (true, true) => {
                return Err(Error::conflict(
                    "duplicate managed object in files and Trash",
                ));
            }
            _ => {
                return Err(Error::missing(format!(
                    "no such managed file in Trash: {key}"
                )));
            }
        }
        let keys = current.doc.managed.as_ref().map_err(Error::conflict)?;
        if keys.iter().any(|k| k == key) {
            root.publish_file(self.id(), ManagedMove::Restore(key.into()))?;
            return Ok(self.snapshot(current));
        }
        let name = name.filter(|name| valid_basename(name)).ok_or_else(|| {
            Error::invalid(
                None,
                "choose --name BASENAME to attach the restored file to this note",
            )
        })?;
        let attachment = Attachment {
            target: AttachmentTarget::Managed {
                sha256: key.into(),
                name: name.into(),
            },
            title: None,
            description: None,
        };
        let after = current
            .doc
            .edit_metadata(
                &root.path.join(&current.path),
                MetadataEdit::Attach(&attachment),
                &companion.property_types,
                &now()?,
            )?
            .ok_or_else(|| Error::conflict("attachment unchanged"))?;
        self.publish_attachment(&root, current, after)
    }

    fn publish_attachment(
        &self,
        root: &Directory,
        current: Entry,
        after: Document,
    ) -> Result<Note, Error> {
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
        let (root, _guard, _, note) = self.attachment_target(base, false)?;
        note.doc
            .attachments
            .into_iter()
            .enumerate()
            .map(|(index, entry)| {
                let attachment =
                    entry.map_err(|detail| Error::invalid(Some(&note.path), detail))?;
                let status = match &attachment.target {
                    AttachmentTarget::Managed { sha256, .. } => {
                        AttachmentStatus::managed(&root, sha256)
                    }
                    AttachmentTarget::External { path } => match check_external(Path::new(path)) {
                        Ok(()) => AttachmentStatus::Available,
                        Err(Error::Missing { .. }) => AttachmentStatus::Missing,
                        Err(_) => AttachmentStatus::Unavailable,
                    },
                };
                Ok(AttachmentRow {
                    note_sha256: crate::domain::hex_digest(&base.digest),
                    number: index + 1,
                    attachment,
                    status,
                })
            })
            .collect()
    }

    /// Give an external path or a verified, private named copy to a client opener.
    pub fn attachment_open_path(&self, base: &Note, number: usize) -> Result<PathBuf, Error> {
        let (root, _guard, _, note) = self.attachment_target(base, false)?;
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
