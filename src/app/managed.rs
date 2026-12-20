//! Manage one immutable object per digest. Active membership controls location.
//! Both images of a retained revision protect bytes in either location.
use super::{Inventory, Library, ManagedUsage, TrashSource, read_companion, trash};
use crate::{
    Error,
    domain::checksum,
    format::{companion::Companion, note::Document},
    store::{Directory, history::Group, managed::ManagedMove},
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub(super) fn pins(doc: &Document) -> Result<&[String], Error> {
    doc.managed.as_deref().map_err(|detail| {
        Error::conflict(format!(
            "cannot count managed references for {}. {detail}",
            doc.id
        ))
    })
}

pub(crate) fn group_pins(group: &Group) -> Result<BTreeSet<&str>, Error> {
    let mut keys = BTreeSet::new();
    for version in &group.versions {
        for doc in version.before.iter().chain([&version.after]) {
            keys.extend(pins(doc)?.iter().map(String::as_str));
        }
    }
    Ok(keys)
}

#[derive(Default)]
struct Delta<'a> {
    removed: BTreeSet<&'a str>,
    added: BTreeSet<&'a str>,
}

impl<'a> Delta<'a> {
    fn for_group(group: &'a Group) -> Result<Self, Error> {
        let mut delta = Self::default();
        for v in group
            .versions
            .iter()
            .filter(|v| v.path.starts_with("notes/"))
        {
            let (before, after) =
                if v.before.is_none() && group.transfer.as_ref().is_some_and(|g| g.withdraw) {
                    (Some(&v.after), None)
                } else {
                    (v.before.as_ref(), Some(&v.after))
                };
            // Independent body edits can preserve opaque, malformed metadata.
            if before.map(|d| &d.managed) == after.map(|d| &d.managed) {
                continue;
            }
            let old = before.map(pins).transpose()?.unwrap_or_default();
            let new = after.map(pins).transpose()?.unwrap_or_default();
            let mut counts = BTreeMap::<&str, (usize, usize)>::new();
            for key in old {
                counts.entry(key).or_default().0 += 1;
            }
            for key in new {
                counts.entry(key).or_default().1 += 1;
            }
            for (key, (before, after)) in counts {
                if after == 0 {
                    delta.removed.insert(key);
                } else if after > before {
                    delta.added.insert(key);
                }
            }
        }
        Ok(delta)
    }
}

pub(crate) fn revision_moves(
    root: &Directory,
    group: &Group,
    installs: &BTreeMap<String, Vec<u8>>,
) -> Result<Vec<ManagedMove>, Error> {
    let delta = Delta::for_group(group)?;
    let mut moves = Vec::new();
    if !delta.removed.is_empty() {
        let inventory = Inventory::load(root, &read_companion(root)?, true)?;
        let mut removed = delta.removed;
        for entry in &inventory.active {
            if let Some(version) = group
                .versions
                .iter()
                .find(|v| v.path.starts_with("notes/") && v.after.id == entry.doc.id)
            {
                if version.before.is_none() && group.transfer.as_ref().is_some_and(|g| g.withdraw) {
                    continue;
                }
                for key in pins(&version.after)? {
                    removed.remove(key.as_str());
                }
            } else {
                for key in pins(&entry.doc)? {
                    removed.remove(key.as_str());
                }
            }
        }
        for key in removed.difference(&delta.added) {
            if root.managed_locations(key)?.0 {
                moves.push(ManagedMove::Trash((*key).into()));
            }
        }
    }
    for key in delta.added {
        match root.managed_locations(key)? {
            (false, false) if installs.contains_key(key) => {
                moves.push(ManagedMove::Install(key.into()))
            }
            (false, true) => moves.push(ManagedMove::Restore(key.into())),
            (true, false) => root.child("files")?.verify_attachment(key)?,
            _ => {
                return Err(Error::conflict(format!(
                    "missing or duplicated managed attachment {key}"
                )));
            }
        }
    }
    Ok(moves)
}

pub(crate) fn validate_revision_moves(group: &Group, moves: &[ManagedMove]) -> Result<(), Error> {
    if moves.is_empty() {
        return Ok(());
    }
    let delta = Delta::for_group(group)?;
    for movement in moves {
        match movement {
            ManagedMove::Trash(k) if delta.removed.contains(k.as_str()) => (),
            ManagedMove::Restore(k) if delta.added.contains(k.as_str()) => (),
            ManagedMove::Install(k)
                if delta.added.contains(k.as_str())
                    && group
                        .versions
                        .iter()
                        .all(|v| v.before.is_none() && v.path.starts_with("notes/"))
                    && group.transfer.is_none() => {}
            _ => return Err(Error::conflict("file move disagrees with revision")),
        }
    }
    Ok(())
}

pub(crate) fn validate_trash_moves(doc: &Document, moves: &[ManagedMove]) -> Result<(), Error> {
    let keys = pins(doc)?;
    if moves
        .iter()
        .any(|m| !matches!(m, ManagedMove::Trash(k) if keys.contains(k)))
    {
        return Err(Error::conflict("file move disagrees with trashed note"));
    }
    Ok(())
}

// Recheck after publication, before the commit marker. A new external
// referrer must not lose its bytes on the strength of the earlier scan.
pub(crate) fn check_removals(
    root: &Directory,
    library: &str,
    moves: &[ManagedMove],
) -> Result<(), Error> {
    let removed = moves
        .iter()
        .filter(|m| matches!(m, ManagedMove::Trash(_) | ManagedMove::Purge(_)))
        .map(ManagedMove::key)
        .collect::<BTreeSet<_>>();
    if removed.is_empty() {
        return Ok(());
    }
    let inventory = Inventory::load(root, &read_companion(root)?, true)?;
    for entry in &inventory.active {
        if pins(&entry.doc)?
            .iter()
            .any(|k| removed.contains(k.as_str()))
        {
            return Err(Error::conflict(format!(
                "note {} still needs a managed file",
                entry.doc.id
            )));
        }
    }
    if let [ManagedMove::Purge(key)] = moves {
        if root.managed_locations(key)?.0 {
            return Err(Error::conflict("managed file is live"));
        }
        for group in root.all_groups(library)? {
            if group_pins(&group)?.contains(key.as_str()) {
                return Err(Error::conflict(format!(
                    "retained revision {} still needs this file",
                    group.operation
                )));
            }
        }
    }
    Ok(())
}

impl Library {
    /// Recount active, trashed and historical references from durable sources.
    pub fn attachment_trash(&self) -> Result<Vec<ManagedUsage>, Error> {
        let (root, _guard, companion, inventory) = self.scan(false)?;
        inventory.validate_ids(&companion)?;
        let mut keys = BTreeSet::new();
        if let Some(trash) = root.optional_child("trash")?
            && let Some(files) = trash.optional_child("files")?
        {
            for (name, _) in files.entries()? {
                if let Some(key) = name.to_str().filter(|s| crate::domain::valid_digest(s)) {
                    files.open_regular(&name, rustix::fs::OFlags::RDONLY)?;
                    keys.insert(key.to_owned());
                }
            }
        }
        trash::usage_for_keys(&root, &inventory, &root.all_groups(self.id())?, keys)
    }
}

#[derive(Clone, Copy)]
pub enum AttachmentAction<'a> {
    Purge(&'a str),
    Expire(&'a str),
}

#[derive(Serialize)]
pub struct AttachmentPreview {
    pub expected: String,
    pub action: &'static str,
    pub warning: &'static str,
    pub backup_option: &'static str,
    pub blocked: Option<&'static str>,
    pub active_notes: Vec<String>,
    pub trashed_notes: Vec<String>,
    pub incoming: BTreeMap<String, Vec<TrashSource>>,
    pub managed_files: Vec<ManagedUsage>,
    pub revisions: Vec<String>,
    pub revision_notes: Vec<String>,
    pub companion: bool,
}

impl Library {
    pub fn preview_attachment(
        &self,
        action: AttachmentAction<'_>,
    ) -> Result<AttachmentPreview, Error> {
        let (root, _guard, companion, inventory) = self.scan(false)?;
        let history = root.all_groups(self.id())?;
        self.attachment_plan(&root, &companion, &inventory, &history, action)
    }

    fn attachment_plan(
        &self,
        root: &Directory,
        companion: &Companion,
        inventory: &Inventory,
        history: &[Group],
        action: AttachmentAction<'_>,
    ) -> Result<AttachmentPreview, Error> {
        inventory.validate_ids(companion)?;
        inventory.trash_entries()?;
        let mut revisions = Vec::new();
        let mut revision_notes = Vec::new();
        let mut changes_companion = false;
        let mut keys = BTreeSet::new();
        let mut manifests = BTreeMap::new();
        let (name, warning) = match action {
            AttachmentAction::Purge(key) => {
                match root.managed_locations(key)? {
                    (false, true) => (),
                    (true, true) => {
                        return Err(Error::conflict(
                            "duplicate managed file in live storage and Trash",
                        ));
                    }
                    _ => return Err(Error::missing(format!("no managed file in Trash: {key}"))),
                }
                root.child("trash")?
                    .child("files")?
                    .verify_attachment(key)?;
                keys.insert(key.to_owned());
                for group in history {
                    if group_pins(group)?.contains(key) {
                        revisions.push(group.operation.clone());
                        manifests.insert(&group.operation, checksum(&group.manifest(self.id())));
                    }
                }
                (
                    "purge",
                    "Permanently deletes these managed bytes. Listed Trash notes will have a missing file on restore. Incoming note links remain intact.",
                )
            }
            AttachmentAction::Expire(id) => {
                let group = history
                    .iter()
                    .find(|g| g.operation == id)
                    .ok_or_else(|| Error::missing(format!("no retained revision {id}")))?;
                keys.extend(group_pins(group)?.into_iter().map(str::to_owned));
                if keys.is_empty() {
                    return Err(Error::conflict("revision has no managed attachment pins"));
                }
                revisions.push(group.operation.clone());
                manifests.insert(&group.operation, checksum(&group.manifest(self.id())));
                revision_notes.extend(group.versions.iter().map(|v| v.after.id.clone()));
                changes_companion = group.companion.is_some();
                (
                    "expire",
                    "Permanently removes undo and restore for this entire revision, including all listed notes and any companion changes. Releases one revision pin on each listed file. No managed bytes are deleted.",
                )
            }
        };
        let mut active_notes = Vec::new();
        let mut trashed_notes = Vec::new();
        let mut sources = BTreeMap::new();
        for (entries, ids) in [
            (&inventory.active, &mut active_notes),
            (&inventory.trash, &mut trashed_notes),
        ] {
            for entry in entries {
                sources.insert(&entry.path, checksum(entry.doc.source.as_bytes()));
                if pins(&entry.doc)?.iter().any(|key| keys.contains(key)) {
                    ids.push(entry.doc.id.clone());
                }
            }
        }
        let affected = active_notes
            .iter()
            .chain(&trashed_notes)
            .chain(&revision_notes)
            .map(String::as_str)
            .collect();
        let incoming = trash::incoming_sources(inventory, companion, &affected)?
            .into_iter()
            .map(|(id, rows)| (id.to_owned(), rows))
            .collect();
        let blocked = match action {
            AttachmentAction::Purge(_) if !active_notes.is_empty() => Some(
                "Active notes still reference this file. Restore it or detach those references first.",
            ),
            AttachmentAction::Purge(_) if !revisions.is_empty() => Some(
                "Retained revisions protect this file. Review attachment preview expire OP for each group before purging.",
            ),
            _ => None,
        };
        let mut preview = AttachmentPreview {
            expected: String::new(),
            action: name,
            warning,
            backup_option: "--backup NEW_DIRECTORY",
            blocked,
            active_notes,
            trashed_notes,
            incoming,
            managed_files: trash::usage_for_keys(root, inventory, history, keys)?,
            revisions,
            revision_notes,
            companion: changes_companion,
        };
        let token = serde_json::to_vec(&(
            self.id(),
            self.scope.directory,
            checksum(&companion.source),
            sources,
            manifests,
            &preview,
        ))
        .map_err(|e| Error::invalid(None, format!("cannot encode attachment preview: {e}")))?;
        preview.expected = checksum(&token);
        Ok(preview)
    }

    /// Call only after explicit confirmation of the reviewed purge or expiry.
    pub fn apply_attachment(
        &self,
        action: AttachmentAction<'_>,
        expected: &str,
        backup: Option<&Path>,
    ) -> Result<String, Error> {
        let (root, _guard, companion, inventory) = self.scan(true)?;
        let history = root.all_groups(self.id())?;
        let plan = self.attachment_plan(&root, &companion, &inventory, &history, action)?;
        if plan.expected != expected {
            return Err(Error::conflict(
                "attachment preview changed. Review it again",
            ));
        }
        if let Some(reason) = plan.blocked {
            return Err(Error::conflict(reason));
        }
        let group = |id: &str| {
            history
                .iter()
                .find(|g| g.operation == id)
                .expect("validated revision")
        };
        if let Some(path) = backup {
            let (parent, dir) = trash::backup_directory(&root, path)?;
            match action {
                AttachmentAction::Purge(key) => root
                    .child("trash")?
                    .child("files")?
                    .backup_attachment(key, &dir)?,
                AttachmentAction::Expire(id) => group(id).backup(&dir, self.id())?,
            }
            trash::finish_backup(path, &parent, &dir, &plan)?;
        }
        match action {
            AttachmentAction::Purge(key) => {
                root.publish_file(self.id(), ManagedMove::Purge(key.into()))
            }
            AttachmentAction::Expire(id) => {
                group(id).expire(&root, &root.child("history")?, self.id())?;
                Ok(id.to_owned())
            }
        }
    }
}
