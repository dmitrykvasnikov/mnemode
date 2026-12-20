use super::{Entry, Inventory, Library, Note, NoteEdit, navigation::parse_proposal, now};
use crate::{
    Error,
    domain::{checksum, valid_library_id},
    format::companion::Companion,
    store::{
        Directory,
        history::{Group, TransferGuard, Version, note_path},
    },
};
use std::collections::BTreeSet;

#[derive(Debug)]
pub struct Revision {
    pub operation: String,
    pub saved: String,
    pub notes: Vec<String>,
    pub autosave: bool,
    pub companion: bool,
    pub transfer: bool,
}

impl From<&Group> for Revision {
    fn from(group: &Group) -> Self {
        Self {
            operation: group.operation.clone(),
            saved: group.saved.clone(),
            notes: group.versions.iter().map(|v| v.after.id.clone()).collect(),
            autosave: group.autosave,
            companion: group.companion.is_some(),
            transfer: group.transfer.is_some(),
        }
    }
}

#[derive(Debug)]
pub struct RevisionEntry {
    /// A withdrawn note has only one active image, stored in `after`.
    /// Use original() and saved() for directional history.
    pub withdrawn: bool,
    /// The note's other location is canonical Trash.
    pub trash_move: bool,
    pub before: Option<Note>,
    pub after: Note,
    pub current: Option<Note>,
}

impl RevisionEntry {
    pub fn original(&self) -> Option<&Note> {
        if self.withdrawn {
            Some(&self.after)
        } else {
            self.before.as_ref()
        }
    }

    pub fn saved(&self) -> Option<&Note> {
        (!self.withdrawn).then_some(&self.after)
    }
}

#[derive(Debug)]
pub struct RevisionPreview {
    pub(super) transfer: Option<TransferGuard>,
    pub revision: Revision,
    pub entries: Vec<RevisionEntry>,
    pub companion: Option<RevisionCompanion>,
    /// Binds confirmation to this library, operation, sources and live bases.
    pub expected: String,
}

#[derive(Debug)]
pub struct RevisionCompanion {
    pub before: Vec<u8>,
    pub after: Vec<u8>,
    pub current: Vec<u8>,
}

impl RevisionCompanion {
    pub fn digests(&self) -> [String; 3] {
        [&self.before, &self.after, &self.current].map(|bytes| checksum(bytes))
    }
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
        self.preview(&root, &companion, &inventory, operation)
    }

    fn preview(
        &self,
        root: &Directory,
        companion: &Companion,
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
        let companion = group.companion.map(|change| {
            token.extend(checksum(&companion.source).as_bytes());
            RevisionCompanion {
                before: change.before,
                after: change.after,
                current: companion.source.clone(),
            }
        });
        for v in group.versions {
            let trash_move = group.transfer.as_ref().and_then(|g| g.trash.as_deref())
                == Some(v.after.id.as_str());
            let current = inventory
                .active
                .iter()
                .chain(&inventory.trash)
                .find(|e| {
                    e.doc.id == v.after.id
                        && (trash_move
                            || e.path.starts_with("trash") == v.path.starts_with("trash/"))
                })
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
                withdrawn: v.before.is_none()
                    && group.transfer.as_ref().is_some_and(|g| g.withdraw),
                trash_move,
                before: v.before.map(historical),
                after: historical(v.after),
                current,
            });
        }
        Ok(RevisionPreview {
            transfer: group.transfer,
            revision,
            entries,
            companion,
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
        let mut preview = self.preview(&root, &companion, &inventory, operation)?;
        if let Action::Restore(token) | Action::RestoreBefore(token) = action
            && token != preview.expected
        {
            return Err(Error::conflict(
                "revision preview has changed. Preview the group again",
            ));
        }
        if let Some(guard) = preview.transfer.take() {
            return self.restore_transfer(
                &root,
                &companion,
                inventory,
                preview,
                guard,
                matches!(action, Action::Restore(_)),
            );
        }
        if preview.companion.is_some()
            || preview.entries.iter().any(|entry| {
                entry.before.as_ref().is_some_and(|before| {
                    before.folder() != entry.after.folder()
                        || before.doc.metadata_source() != entry.after.doc.metadata_source()
                })
            })
        {
            return self.apply_navigation_revision(&root, companion, inventory, preview, action);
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
        let change =
            self.apply_edits(&root, &companion, inventory, &edits, super::EditMode::Exact)?;
        change
            .operation
            .ok_or_else(|| Error::conflict("the selected content is already current"))
    }

    fn apply_navigation_revision(
        &self,
        root: &Directory,
        companion: Companion,
        inventory: Inventory,
        preview: RevisionPreview,
        action: Action<'_>,
    ) -> Result<String, Error> {
        let undo = matches!(action, Action::Undo);
        let use_after = matches!(action, Action::Restore(_));
        let proposed = if let Some(images) = preview.companion {
            if (undo || images.current != images.before) && images.current != images.after {
                return Err(Error::conflict(
                    "library.json changed since this operation. Review its current structure before editing it",
                ));
            }
            if use_after {
                images.after
            } else {
                images.before
            }
        } else {
            companion.source.clone()
        };
        let timestamp = now()?;
        let mut versions = Vec::new();
        for entry in preview.entries {
            let before = entry
                .before
                .ok_or_else(|| Error::conflict("no original note version"))?;
            let current = entry
                .current
                .ok_or_else(|| Error::conflict("a revision note is no longer active"))?;
            let after = entry.after;
            if current.created() != after.created()
                || (current.folder() != before.folder() && current.folder() != after.folder())
                || (undo && current.digest() != after.digest())
            {
                return Err(Error::conflict(format!(
                    "note {} changed since this operation",
                    current.id()
                )));
            }
            let before_metadata = before.doc.metadata_source();
            let after_metadata = after.doc.metadata_source();
            let current_metadata = current.doc.metadata_source();
            if before_metadata != after_metadata
                && current_metadata != before_metadata
                && current_metadata != after_metadata
            {
                return Err(Error::conflict(format!(
                    "metadata for note {} changed since this operation",
                    current.id()
                )));
            }
            let target = if use_after { after } else { before };
            let metadata_changed = before_metadata != after_metadata
                && current_metadata != target.doc.metadata_source();
            if current.folder() == target.folder()
                && current.title() == target.title()
                && current.body() == target.body()
                && !metadata_changed
            {
                continue;
            }
            versions.push(Version {
                path: note_path(&current.path)?,
                after: (if metadata_changed {
                    &target.doc
                } else {
                    &current.doc
                })
                .edit_in_folder(
                    &root.path.join(&current.path),
                    target.title(),
                    target.body(),
                    target.folder(),
                    &timestamp,
                )?,
                before: Some(current.doc),
            });
        }
        let next = parse_proposal(root, &proposed)?;
        inventory.validate_property_definitions(root, &companion, &next, &versions)?;
        for version in &versions {
            let before = version
                .before
                .as_ref()
                .expect("revision restoration has a current note");
            if version.after.metadata_source() != before.metadata_source() {
                let prior = before.typed_properties(&next.property_types);
                for (field, result) in version.after.typed_properties(&next.property_types) {
                    if let Err(detail) = result
                        && next.property_types.contains_key(&field)
                        && !matches!(prior.get(&field), Some(Err(_)))
                    {
                        return Err(Error::invalid(Some(&root.path.join(&version.path)), detail));
                    }
                }
            }
        }
        inventory.validate_navigation(&next, &versions)?;
        self.publish_navigation(root, companion, proposed, versions)?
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
