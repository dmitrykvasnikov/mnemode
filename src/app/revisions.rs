use super::{Entry, Inventory, Library, Note, NoteEdit};
use crate::{
    Error,
    domain::{checksum, valid_library_id},
    store::{Directory, history::Group},
};
use std::collections::BTreeSet;

#[derive(Debug)]
pub struct Revision {
    pub operation: String,
    pub saved: String,
    pub notes: Vec<String>,
    pub autosave: bool,
}

impl From<&Group> for Revision {
    fn from(group: &Group) -> Self {
        Self {
            operation: group.operation.clone(),
            saved: group.saved.clone(),
            notes: group.versions.iter().map(|v| v.after.id.clone()).collect(),
            autosave: group.autosave,
        }
    }
}

#[derive(Debug)]
pub struct RevisionEntry {
    pub before: Option<Note>,
    pub after: Note,
    pub current: Option<Note>,
}

#[derive(Debug)]
pub struct RevisionPreview {
    pub revision: Revision,
    pub entries: Vec<RevisionEntry>,
    /// Binds confirmation to this library, operation, sources and live bases.
    pub expected: String,
}

enum Action<'a> {
    Undo,
    Restore(&'a str),
    RestoreBefore(&'a str),
}

impl Library {
    pub fn revisions(&self) -> Result<Vec<Revision>, Error> {
        let (root, _guard, _, _) = self.scan(false)?;
        Ok(root
            .history(self.id())?
            .iter()
            .map(Revision::from)
            .collect())
    }

    pub fn preview_revision(&self, operation: &str) -> Result<RevisionPreview, Error> {
        let (root, _guard, companion, inventory) = self.scan(false)?;
        inventory.validate_ids(&companion)?;
        self.preview(&root, &inventory, operation)
    }

    fn preview(
        &self,
        root: &Directory,
        inventory: &Inventory,
        operation: &str,
    ) -> Result<RevisionPreview, Error> {
        if !valid_library_id(operation) {
            return Err(Error::invalid(
                None,
                "expected a full 32-digit hexadecimal operation ID",
            ));
        }
        let group = root
            .history(self.id())?
            .into_iter()
            .find(|g| g.operation == operation)
            .ok_or_else(|| Error::missing(format!("no retained revision {operation}")))?;
        let revision = Revision::from(&group);
        let mut entries = Vec::new();
        let mut token = group.manifest(self.id());
        let (device, inode) = self.scope.directory;
        token.extend(device.to_be_bytes());
        token.extend(inode.to_be_bytes());
        token.extend(self.scope.path.as_os_str().as_encoded_bytes());
        token.push(0);
        for v in group.versions {
            let current = inventory
                .active
                .iter()
                .find(|e| e.doc.id == v.after.id)
                .map(|entry| {
                    self.snapshot(Entry {
                        path: entry.path.clone(),
                        doc: entry.doc.clone(),
                    })
                });
            if let Some(note) = &current {
                token.push(1);
                token.extend(note.digest());
                token.extend(note.path.as_os_str().as_encoded_bytes());
                token.push(0);
            } else {
                token.push(0);
            }
            let historical = |doc| {
                self.snapshot(Entry {
                    path: v.path.clone().into(),
                    doc,
                })
            };
            entries.push(RevisionEntry {
                before: v.before.map(historical),
                after: historical(v.after),
                current,
            });
        }
        Ok(RevisionPreview {
            revision,
            entries,
            expected: checksum(&token),
        })
    }

    /// Restore the saved titles and bodies after reviewing the current group.
    pub fn restore_revision(&self, operation: &str, expected: &str) -> Result<String, Error> {
        self.apply_revision(operation, Action::Restore(expected))
    }

    /// Restore the original titles and bodies after reviewing intervening edits.
    pub fn restore_before(&self, operation: &str, expected: &str) -> Result<String, Error> {
        self.apply_revision(operation, Action::RestoreBefore(expected))
    }

    /// Invert an edit only while every member still matches the saved result.
    pub fn undo_revision(&self, operation: &str) -> Result<String, Error> {
        self.apply_revision(operation, Action::Undo)
    }

    fn apply_revision(&self, operation: &str, action: Action<'_>) -> Result<String, Error> {
        let (root, _guard, companion, inventory) = self.scan(true)?;
        let preview = self.preview(&root, &inventory, operation)?;
        if let Action::Restore(token) | Action::RestoreBefore(token) = action
            && token != preview.expected
        {
            return Err(Error::conflict(
                "revision preview has changed. Preview the group again",
            ));
        }
        let mut edits = Vec::new();
        for entry in &preview.entries {
            let current = entry.current.as_ref().ok_or_else(|| {
                Error::conflict(format!("note {} is no longer active", entry.after.id()))
            })?;
            if current.created() != entry.after.created()
                || current.folder() != entry.after.folder()
            {
                return Err(Error::conflict(format!(
                    "note {} changed identity or home",
                    current.id()
                )));
            }
            let target = if matches!(action, Action::Restore(_)) {
                &entry.after
            } else {
                if matches!(action, Action::Undo) && current.digest() != entry.after.digest() {
                    return Err(Error::conflict(format!(
                        "note {} changed since this operation. Preview before restoring",
                        current.id()
                    )));
                }
                entry.before.as_ref().ok_or_else(|| {
                    Error::conflict("no earlier version exists for a newly created note")
                })?
            };
            edits.push((
                current,
                NoteEdit {
                    title: Some(target.title()),
                    body: Some(target.body()),
                },
            ));
        }
        let change = self.apply_edits(&root, &companion, inventory, &edits, false)?;
        change
            .operation
            .ok_or_else(|| Error::conflict("the selected content is already current"))
    }

    /// Managed bytes needed by either side of retained operations. A caller
    /// must never interpret an error as permission to collect files.
    pub fn revision_pins(&self) -> Result<BTreeSet<String>, Error> {
        let (root, _guard, _, _) = self.scan(false)?;
        let mut pins = BTreeSet::new();
        for group in root.history(self.id())? {
            for version in group.versions {
                for doc in version.before.into_iter().chain([version.after]) {
                    pins.extend(doc.managed.map_err(|detail| {
                        Error::conflict(format!(
                            "cannot determine attachment pins for {} in {}: {detail}",
                            doc.id, group.operation
                        ))
                    })?);
                }
            }
        }
        Ok(pins)
    }
}
