//! Immutable format-v1 revision groups. A group is published or retired by
//! moving one directory. Its manifest describes content only, never history.
use super::{Directory, lifecycle::trash_path};
use crate::{
    Error,
    domain::{checksum, valid_digest, valid_library_id},
    format::{
        companion::{CheckedJson, Companion},
        note::Document,
    },
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Change {
    pub path: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

impl Change {
    pub fn json(&self) -> Value {
        json!({"path": self.path, "before": self.before, "after": self.after})
    }

    pub fn parse(plan: &Value, library: &str, operation: &str) -> Result<Vec<Self>, Error> {
        if plan["format"] != 1 || plan["library_id"] != library || plan["operation"] != operation {
            return Err(invalid());
        }
        let changes = plan["changes"]
            .as_array()
            .filter(|a| !a.is_empty())
            .ok_or_else(invalid)?;
        let mut paths = HashSet::new();
        changes
            .iter()
            .map(|value| {
                let path = value["path"].as_str().ok_or_else(invalid)?;
                let before = match value.get("before") {
                    Some(Value::Null) => None,
                    Some(Value::String(s)) if valid_digest(s) => Some(s.clone()),
                    _ => return Err(invalid()),
                };
                let after = match value.get("after") {
                    Some(Value::Null) => None,
                    Some(Value::String(s)) if valid_digest(s) => Some(s.clone()),
                    _ => return Err(invalid()),
                };
                if before == after || !paths.insert(path) {
                    return Err(invalid());
                }
                Ok(Self {
                    path: path.into(),
                    before,
                    after,
                })
            })
            .collect()
    }
}

fn invalid() -> Error {
    Error::conflict("invalid or unsupported revision or transaction")
}

pub(crate) fn note_path(path: &Path) -> Result<String, Error> {
    path.to_str()
        .filter(|p| {
            p.starts_with("notes/")
                && p.ends_with(".md")
                && !p.contains('\0')
                && !p.split('/').any(|s| matches!(s, "" | "." | ".."))
        })
        .map(str::to_owned)
        .ok_or_else(|| Error::invalid(Some(path), "unsafe or non-UTF-8 note path"))
}

pub(crate) struct Version {
    pub path: String,
    pub before: Option<Document>,
    pub after: Document,
}

impl Version {
    pub(super) fn change(&self) -> Change {
        Change {
            path: self.path.clone(),
            before: self
                .before
                .as_ref()
                .map(|doc| checksum(doc.source.as_bytes())),
            after: Some(checksum(self.after.source.as_bytes())),
        }
    }

    pub(super) fn read(changes: &[Change], objects: &Directory) -> Result<Vec<Self>, Error> {
        let mut ids = HashMap::<String, &Change>::new();
        changes
            .iter()
            .map(|change| {
                let read = |key: &str| {
                    let bytes = objects.read(key.as_ref())?;
                    if checksum(&bytes) != key {
                        return Err(Error::conflict(format!(
                            "damaged image at {}",
                            objects.path.join(key).display()
                        )));
                    }
                    Document::parse(&objects.path.join(key), bytes)
                };
                // A withdrawal stores its only image in the same slot as
                // the creation it reverses. Group::read checks the direction.
                let (before, after) = match &change.after {
                    Some(key) => (change.before.as_deref().map(read).transpose()?, read(key)?),
                    None => (None, read(change.before.as_deref().ok_or_else(invalid)?)?),
                };
                let trash = change.path == trash_path(&after.id);
                let path = if trash {
                    change.path.clone()
                } else {
                    note_path(Path::new(&change.path))?
                };
                if before
                    .as_ref()
                    .is_some_and(|doc| doc.id != after.id || doc.created != after.created)
                {
                    return Err(invalid());
                }
                if let Some(first) = ids.insert(after.id.clone(), change)
                    && (!trash
                        || !first.path.starts_with("notes/")
                        || first.before != change.after
                        || first.after != change.before
                        || (first.before.is_some() && first.after.is_some()))
                {
                    return Err(invalid());
                }
                Ok(Self {
                    path,
                    before,
                    after,
                })
            })
            .collect()
    }
}

pub(crate) struct CompanionVersion {
    pub before: Vec<u8>,
    pub after: Vec<u8>,
}

impl CompanionVersion {
    pub(super) fn change(&self) -> Change {
        Change {
            path: "library.json".into(),
            before: Some(checksum(&self.before)),
            after: Some(checksum(&self.after)),
        }
    }

    pub(super) fn read(change: &Change, objects: &Directory, library: &str) -> Result<Self, Error> {
        let read = |key: &str| {
            let bytes = objects.read(key.as_ref())?;
            if checksum(&bytes) != key
                || Companion::parse(Path::new("library.json"), bytes.clone())?.id != library
            {
                return Err(invalid());
            }
            Ok(bytes)
        };
        Ok(Self {
            before: read(change.before.as_deref().ok_or_else(invalid)?)?,
            after: read(change.after.as_deref().ok_or_else(invalid)?)?,
        })
    }
}

pub(super) fn content_paths(changes: &[Change]) -> (usize, usize) {
    let notes = changes
        .iter()
        .take_while(|c| c.path.starts_with("notes/") || c.path.starts_with("trash/notes/"))
        .count();
    let total = notes + usize::from(changes.get(notes).is_some_and(|c| c.path == "library.json"));
    (notes, total)
}

pub(super) fn images(versions: &[Version]) -> BTreeMap<String, &[u8]> {
    versions
        .iter()
        .flat_map(|v| v.before.iter().chain([&v.after]))
        .map(|doc| (checksum(doc.source.as_bytes()), doc.source.as_bytes()))
        .collect()
}

const WINDOW_NS: i128 = 30_000_000_000;

/// Transfers are exact inverses. The guard covers the sources outside
/// the group that were checked for additional incoming links.
#[derive(Debug)]
pub(crate) struct TransferGuard {
    pub unaffected: String,
    pub withdraw: bool,
    /// One exact active image also travels to or from canonical Trash.
    pub trash: Option<String>,
}

pub(crate) struct Group {
    pub transfer: Option<TransferGuard>,
    pub operation: String,
    pub saved: String,
    pub versions: Vec<Version>,
    pub companion: Option<CompanionVersion>,
    pub autosave: bool,
    instant: i128,
    coalesces: Option<String>,
}

fn timestamp(saved: &str) -> Result<i128, Error> {
    OffsetDateTime::parse(saved, &Rfc3339)
        .ok()
        .filter(|_| saved.ends_with('Z'))
        .map(|t| t.unix_timestamp_nanos())
        .ok_or_else(invalid)
}

impl Group {
    pub(super) fn new(
        operation: String,
        saved: String,
        versions: Vec<Version>,
        companion: Option<CompanionVersion>,
        autosave: bool,
    ) -> Result<Self, Error> {
        let instant = timestamp(&saved)?;
        Ok(Self {
            operation,
            saved,
            versions,
            companion,
            autosave,
            instant,
            coalesces: None,
            transfer: None,
        })
    }

    // Only successive idle saves to the very same base form a burst.
    // The transaction still rolls back to the immediate predecessor.
    pub(super) fn coalesce(&mut self, prior: &Self) {
        if self.autosave
            && prior.autosave
            && (1..=WINDOW_NS).contains(&(self.instant - prior.instant))
            && let ([next], [last]) = (&mut self.versions[..], &prior.versions[..])
            && next.path == last.path
            && next
                .before
                .as_ref()
                .is_some_and(|d| d.source == last.after.source)
            && last
                .before
                .as_ref()
                .is_some_and(|d| d.source != next.after.source)
        {
            next.before = last.before.clone();
            self.coalesces = Some(prior.operation.clone());
        }
    }

    pub(crate) fn manifest(&self, library: &str) -> Vec<u8> {
        let mut value = json!({
            "format": 1, "library_id": library, "operation": self.operation, "saved": self.saved,
            "notes": self.versions.iter().map(|v| &v.after.id).collect::<Vec<_>>(),
            "changes": self.changes().iter().map(Change::json).collect::<Vec<_>>(),
        });
        if let Some(guard) = &self.transfer {
            value["transfer"] = json!({"unaffected":guard.unaffected,"withdraw":guard.withdraw});
            if let Some(id) = &guard.trash {
                value["transfer"]["trash"] = json!(id);
            }
        }
        if self.autosave {
            value["autosave"] = true.into();
        }
        if let Some(id) = &self.coalesces {
            value["coalesces"] = id.clone().into();
        }
        value.to_string().into_bytes()
    }

    pub(super) fn changes(&self) -> Vec<Change> {
        let mut trash = None;
        let mut changes = self
            .versions
            .iter()
            .map(|v| {
                let mut change = v.change();
                if v.before.is_none() && self.transfer.as_ref().is_some_and(|g| g.withdraw) {
                    std::mem::swap(&mut change.before, &mut change.after);
                }
                if self.transfer.as_ref().and_then(|g| g.trash.as_deref()) == Some(&v.after.id) {
                    trash = Some(Change {
                        path: trash_path(&v.after.id),
                        before: change.after.clone(),
                        after: change.before.clone(),
                    });
                }
                change
            })
            .collect::<Vec<_>>();
        changes.extend(trash);
        changes.extend(self.companion.iter().map(CompanionVersion::change));
        changes
    }

    pub(super) fn images(&self) -> BTreeMap<String, &[u8]> {
        let mut data = images(&self.versions);
        if let Some(companion) = &self.companion {
            for bytes in [&companion.before, &companion.after] {
                data.insert(checksum(bytes), bytes);
            }
        }
        data
    }

    pub(super) fn stage(&self, journal: &Directory, manifest: &[u8]) -> Result<(), Error> {
        let dir = journal.mkdir("revision")?;
        let objects = dir.mkdir("objects")?;
        for (key, bytes) in self.images() {
            objects.write_new(key.as_ref(), bytes, None)?;
        }
        objects.sync()?;
        dir.write_new("revision.json".as_ref(), manifest, None)?;
        dir.sync()
    }

    pub(super) fn read(dir: &Directory, library: &str, operation: &str) -> Result<Self, Error> {
        let raw = dir.read("revision.json".as_ref())?;
        let CheckedJson(value) = serde_json::from_slice(&raw).map_err(|_| invalid())?;
        let changes = Change::parse(&value, library, operation)?;
        let objects = dir.child("objects")?;
        let (notes, total) = content_paths(&changes);
        if total != changes.len() {
            return Err(invalid());
        }
        let versions = Version::read(&changes[..notes], &objects)?;
        let companion = changes
            .get(notes)
            .map(|change| CompanionVersion::read(change, &objects, library))
            .transpose()?;
        let saved = value["saved"].as_str().ok_or_else(invalid)?;
        let autosave = value.get("autosave").is_some_and(|v| v == true);
        let mut group = Self::new(
            operation.into(),
            saved.into(),
            versions,
            companion,
            autosave,
        )?;
        if let Some(transfer) = value.get("transfer") {
            let unaffected = transfer["unaffected"]
                .as_str()
                .filter(|s| valid_digest(s))
                .ok_or_else(invalid)?;
            let withdraw = transfer["withdraw"].as_bool().ok_or_else(invalid)?;
            let trash = transfer
                .get("trash")
                .map(|id| id.as_str().ok_or_else(invalid).map(str::to_owned))
                .transpose()?;
            if let Some(id) = &trash {
                let archived = group.versions.pop().ok_or_else(invalid)?;
                if archived.path != trash_path(id)
                    || &archived.after.id != id
                    || archived.before.is_some()
                    || !group.versions.iter().any(|v| {
                        &v.after.id == id && v.before.is_none() && v.path.starts_with("notes/")
                    })
                {
                    return Err(invalid());
                }
            }
            let creations = group.versions.iter().filter(|v| v.before.is_none()).count();
            if autosave
                || creations > 1
                || (withdraw && creations != 1)
                || group
                    .versions
                    .iter()
                    .any(|v| v.before.is_none() && v.path.starts_with("trash/"))
                || !group
                    .versions
                    .iter()
                    .any(|v| v.before.is_some() && v.path.starts_with("notes/"))
            {
                return Err(invalid());
            }
            group.transfer = Some(TransferGuard {
                unaffected: unaffected.into(),
                withdraw,
                trash,
            });
        } else if changes
            .iter()
            .any(|c| c.path.starts_with("trash/") || c.after.is_none())
        {
            return Err(invalid());
        }
        if let Some(id) = value.get("coalesces") {
            let id = id
                .as_str()
                .filter(|id| valid_library_id(id) && *id != operation && autosave)
                .ok_or_else(invalid)?;
            group.coalesces = Some(id.into());
        }
        // Never garbage-collect unknown fields, encodings or extra files.
        if (autosave
            && (group.companion.is_some()
                || group.versions.len() != 1
                || group.versions[0]
                    .before
                    .as_ref()
                    .is_none_or(|before| before.folder != group.versions[0].after.folder)))
            || dir.entries()?.len() != 2
            || objects.entries()?.len() != group.images().len()
            || value.to_string().as_bytes() != group.manifest(library)
        {
            return Err(invalid());
        }
        Ok(group)
    }

    fn verify_predecessor(&self, prior: &Self) -> Result<(), Error> {
        if !self.autosave
            || !prior.autosave
            || !(1..=WINDOW_NS).contains(&(self.instant - prior.instant))
            || self.versions[0].path != prior.versions[0].path
            || self.versions[0].change().before != prior.versions[0].change().before
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub(super) fn verify_content(
        &self,
        changes: &[Change],
        history: &Directory,
        library: &str,
    ) -> Result<(), Error> {
        let mut actual = self.changes();
        if let Some(id) = &self.coalesces {
            let prior = Self::read(&history.child(id)?, library, id)?;
            self.verify_predecessor(&prior)?;
            actual[0].before = prior.versions[0].change().after;
        }
        if actual != changes {
            return Err(invalid());
        }
        Ok(())
    }

    // The manifest and every object are explicit creation entries in the
    // prepared plan. One guarded directory rename publishes them together.
    pub(super) fn history_changes(&self, manifest: &[u8]) -> Vec<Change> {
        let root = format!("history/{}", self.operation);
        let mut changes = vec![Change {
            path: format!("{root}/revision.json"),
            before: None,
            after: Some(checksum(manifest)),
        }];
        for key in self.images().into_keys() {
            changes.push(Change {
                path: format!("{root}/objects/{key}"),
                before: None,
                after: Some(key),
            });
        }
        changes
    }

    pub(crate) fn backup(&self, destination: &Directory, library: &str) -> Result<(), Error> {
        let manifest = self.manifest(library);
        self.stage(destination, &manifest)?;
        let copy = Self::read(&destination.child("revision")?, library, &self.operation)?;
        if copy.manifest(library) != manifest {
            return Err(invalid());
        }
        Ok(())
    }

    pub(crate) fn expire(
        &self,
        root: &Directory,
        history: &Directory,
        library: &str,
    ) -> Result<(), Error> {
        let state = root.child(".mnemode")?;
        let name = format!("{}.expired", self.operation);
        history.move_to(&self.operation, &state, &name)?;
        let dir = state.child(&name)?;
        let displaced = Self::read(&dir, library, &self.operation)?;
        if displaced.manifest(library) != self.manifest(library) {
            return Err(invalid());
        }
        let objects = dir.child("objects")?;
        for key in self.images().into_keys() {
            objects.remove(&key, false)?;
        }
        dir.remove("objects", true)?;
        dir.remove("revision.json", false)?;
        state.remove(&name, true)
    }
}

impl Directory {
    pub(crate) fn all_groups(&self, library: &str) -> Result<Vec<Group>, Error> {
        let Some(history) = self.optional_child("history")? else {
            return Ok(Vec::new());
        };
        let mut groups = Vec::new();
        for (name, _) in history.entries()? {
            let id = name
                .to_str()
                .filter(|s| valid_library_id(s))
                .ok_or_else(invalid)?;
            let dir = history.child(&name)?;
            groups.push(Group::read(&dir, library, id).map_err(|e| {
                Error::conflict(format!("cannot validate {}: {e}", dir.path.display()))
            })?);
        }
        groups.sort_by_key(|g| std::cmp::Reverse(g.instant));
        let by_id: HashMap<_, _> = groups.iter().map(|g| (&g.operation, g)).collect();
        for group in &groups {
            if let Some(id) = &group.coalesces
                && let Some(prior) = by_id.get(id)
            {
                group.verify_predecessor(prior)?;
            }
        }
        Ok(groups)
    }

    pub(crate) fn history(&self, library: &str) -> Result<Vec<Group>, Error> {
        // Retirement can be interrupted before physical expiry. Readers
        // still see one undo for the burst from the moment it commits.
        let mut groups = self.all_groups(library)?;
        let superseded: HashSet<_> = groups.iter().filter_map(|g| g.coalesces.clone()).collect();
        groups.retain(|g| !superseded.contains(&g.operation));
        Ok(groups)
    }

    // Keep an entire group if even one member needs it. Scan newest first.
    // The caller has already retired the journal and still holds the lock.
    pub(super) fn prune(&self, library: &str, limit: usize, latest: &str) -> Result<(), Error> {
        let groups = self.all_groups(library)?;
        // A backwards or ambiguous clock must not expire the latest save.
        if groups.first().is_none_or(|g| g.operation != latest)
            || groups
                .windows(2)
                .any(|pair| pair[0].instant == pair[1].instant)
        {
            return Ok(());
        }
        let history = self.child("history")?;
        let mut counts: HashMap<&str, HashSet<String>> = HashMap::new();
        let superseded: HashSet<_> = groups.iter().filter_map(|g| g.coalesces.as_ref()).collect();
        let mut expired = Vec::new();
        let mut companion_count = 0;
        for group in &groups {
            let mut keep = false;
            if !superseded.contains(&group.operation) {
                if group.companion.is_some() && companion_count < limit {
                    companion_count += 1;
                    keep = true;
                }
                for v in &group.versions {
                    let seen = counts.entry(&v.after.id).or_default();
                    // Exact transfer inverses can reproduce a predecessor's bytes.
                    // Keep the predecessor available for the next grouped undo.
                    let saved = if group.transfer.is_some() {
                        group.operation.clone()
                    } else {
                        checksum(v.after.source.as_bytes())
                    };
                    if seen.len() < limit && seen.insert(saved) {
                        keep = true;
                    }
                }
            }
            if !keep {
                expired.push(group);
            }
        }
        for group in expired.into_iter().rev() {
            group.expire(self, &history, library)?;
        }
        Ok(())
    }
}
