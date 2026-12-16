//! The commit marker selects one side of the entire prepared plan.
//! Validate every pair before recovery moves even the first inode.
use super::{
    Directory,
    history::{Change, CompanionVersion, Group, Version, content_paths, images},
    io_error,
};
use crate::{
    Error,
    domain::{checksum, digest, random_hex_id, valid_library_id},
    format::companion::CheckedJson,
};
use rustix::fs::{self, RenameFlags};
use serde_json::json;
use std::{collections::BTreeMap, ffi::OsStr, io};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

struct Target<'a> {
    change: &'a Change,
    dir: Directory,
    name: &'a OsStr,
    part: String,
    new: String,
    old: String,
}

struct Pair<'a> {
    published: bool,
    slot: Option<&'a str>,
}

impl<'a> Target<'a> {
    // Targets are library.json or validated note paths. Walk with NOFOLLOW.
    fn open(
        root: &Directory,
        change: &'a Change,
        operation: &str,
        ordinal: usize,
    ) -> Result<Self, Error> {
        let mut parts = change.path.split('/');
        let name = parts.next_back().unwrap();
        let mut dir = root.child(if change.path == "library.json" {
            "."
        } else {
            "notes"
        })?;
        for component in parts.skip(1) {
            dir = dir.child(component)?;
        }
        let stem = format!(".mn-{operation}-{ordinal}");
        Ok(Self {
            change,
            dir,
            name: name.as_ref(),
            part: format!("{stem}.part"),
            new: format!("{stem}.new"),
            old: format!("{stem}.old"),
        })
    }

    fn image(&self, name: &OsStr) -> Result<Option<String>, Error> {
        if self.dir.exists(name)? {
            Ok(Some(checksum(&self.dir.read(name)?)))
        } else {
            Ok(None)
        }
    }

    fn conflict(&self) -> Error {
        Error::conflict(format!(
            "compare {} with {} and retained slots in {}",
            self.dir.path.join(self.name).display(),
            self.new,
            self.dir.path.display()
        ))
    }

    fn stage(&self, after: &[u8]) -> Result<(), Error> {
        let permissions = if let Some(expected) = &self.change.before {
            let (current, meta) = self.dir.read_with_meta(self.name)?;
            if checksum(&current) != *expected {
                return Err(self.conflict());
            }
            Some(meta.permissions())
        } else {
            if self.dir.exists(self.name)? {
                return Err(self.conflict());
            }
            None
        };
        self.dir.write_new(self.part.as_ref(), after, permissions)?;
        self.dir.sync()
    }

    // The displaced file may itself have a writer. Missing, additional and
    // unrelated inodes are conflicts even if the live path already matches.
    fn inspect(&self) -> Result<Pair<'_>, Error> {
        let live = self.image(self.name)?;
        let mut slot = None;
        for name in [&self.part, &self.new, &self.old] {
            if let Some(image) = self.image(name.as_ref())?
                && slot.replace((name.as_str(), image)).is_some()
            {
                return Err(self.conflict());
            }
        }
        let retained = slot.as_ref().map(|(_, image)| image.as_str());
        let before = self.change.before.as_deref();
        let after = Some(self.change.after.as_str());
        let pair = (live.as_deref(), retained);
        if pair != (before, after) && pair != (after, before) {
            return Err(self.conflict());
        }
        Ok(Pair {
            published: pair == (after, before),
            slot: slot.map(|(name, _)| name),
        })
    }

    fn verify(&self, committed: bool) -> Result<(), Error> {
        let pair = self.inspect()?;
        if pair.published != committed || pair.slot.is_some_and(|s| s != self.old) {
            return Err(self.conflict());
        }
        Ok(())
    }

    fn publish(&self, before: Option<&[u8]>, after: &[u8]) -> Result<(), Error> {
        let pair = self.inspect()?;
        if pair.published || pair.slot != Some(self.new.as_str()) {
            return Err(self.conflict());
        }
        if let Some(base) = before {
            self.dir.exchange(
                self.name,
                self.new.as_ref(),
                self.old.as_ref(),
                &digest(base),
                &digest(after),
            )?;
        } else {
            self.dir
                .rename_absent(self.new.as_ref(), self.name)
                .map_err(|error| {
                    if error.is_io(io::ErrorKind::AlreadyExists) {
                        self.conflict()
                    } else {
                        error
                    }
                })?;
            self.dir.sync()?;
        }
        self.verify(true)
    }

    fn select(&self, committed: bool) -> Result<(), Error> {
        let pair = self.inspect()?;
        let mut slot = pair.slot;
        if pair.published != committed {
            match (self.change.before.is_some(), slot) {
                (true, Some(name)) => self.dir.swap(name.as_ref(), self.name)?,
                (false, Some(name)) => {
                    self.dir.rename_absent(name.as_ref(), self.name)?;
                    slot = None;
                }
                (false, None) => self.dir.rename_absent(self.name, self.old.as_ref())?,
                _ => return Err(self.conflict()),
            }
            self.dir.sync()?;
            #[cfg(test)]
            super::crash_tests::barrier("restored");
        }
        if let Some(name) = slot
            && name != self.old
        {
            self.dir.rename_absent(name.as_ref(), self.old.as_ref())?;
        }
        self.dir.sync()?;
        self.verify(committed)
    }
}

// One immutable revision directory represents all history file creations.
// Exactly one location must hold all of its verified contents.
struct RevisionSlot<'a> {
    history: Directory,
    journal: &'a Directory,
    operation: &'a str,
    library: &'a str,
    changes: &'a [Change],
}

impl RevisionSlot<'_> {
    fn inspect(&self, changes: &[Change]) -> Result<(bool, Group, Vec<u8>), Error> {
        let live = self.history.exists(self.operation.as_ref())?;
        if live == self.journal.exists("revision".as_ref())? {
            return Err(Error::conflict("missing or duplicate revision directory"));
        }
        let dir = if live {
            self.history.child(self.operation)?
        } else {
            self.journal.child("revision")?
        };
        let group = Group::read(&dir, self.library, self.operation)?;
        let manifest = dir.read("revision.json".as_ref())?;
        if group.history_changes(&manifest) != self.changes {
            return Err(Error::conflict(
                "revision files disagree with prepared plan",
            ));
        }
        group.verify_content(changes, &self.history, self.library)?;
        Ok((live, group, manifest))
    }

    fn select(&self, live: bool, committed: bool) -> Result<(), Error> {
        if live != committed {
            if committed {
                self.journal
                    .move_to("revision", &self.history, self.operation)?;
            } else {
                self.history
                    .move_to(self.operation, self.journal, "revision")?;
            }
        }
        self.history.sync()?;
        self.journal.sync()
    }
}

impl Directory {
    pub fn has_pending(&self) -> Result<bool, Error> {
        let Some(state) = self.optional_child(".mnemode")? else {
            return Ok(false);
        };
        Ok(match state.optional_child("transactions")? {
            Some(pending) => !pending.entries()?.is_empty(),
            None => false,
        })
    }

    pub(crate) fn publish(
        &self,
        library: &str,
        versions: Vec<Version>,
        autosave: bool,
        limit: usize,
    ) -> Result<String, Error> {
        self.publish_changes(library, versions, None, autosave, limit)
    }

    pub(crate) fn publish_changes(
        &self,
        library: &str,
        versions: Vec<Version>,
        companion: Option<CompanionVersion>,
        autosave: bool,
        limit: usize,
    ) -> Result<String, Error> {
        let operation = random_hex_id()?;
        let saved = match versions.first() {
            Some(version) => version.after.modified.clone(),
            None => OffsetDateTime::now_utc()
                .format(&Rfc3339)
                .map_err(|error| {
                    Error::invalid(None, format!("cannot encode current time: {error}"))
                })?,
        };
        let prior = self.history(library)?;
        let mut group = Group::new(operation.clone(), saved, versions, companion, autosave)?;
        let mut changes = group.changes();
        let count = changes.len();
        if count == 0 {
            return Err(Error::invalid(None, "empty transaction"));
        }
        let state = self.child(".mnemode")?;
        let pending = state.ensure_child("transactions")?;
        let building = format!("{operation}.building");
        let journal = state.mkdir(&building)?;
        let objects = journal.mkdir("objects")?;
        let history = self.ensure_child("history")?;
        if history.exists(operation.as_ref())? {
            return Err(Error::conflict("revision ID already exists"));
        }
        // Capture immediate before images before extending an autosave burst.
        let mut data = group
            .images()
            .into_iter()
            .map(|(key, bytes)| (key, bytes.to_owned()))
            .collect::<BTreeMap<_, _>>();
        if autosave && let Some(last) = prior.first() {
            group.coalesce(last);
        }
        let manifest = group.manifest(library);
        changes.extend(group.history_changes(&manifest));
        let plan = json!({
            "format": 1, "library_id": library, "operation": operation,
            "changes": changes.iter().map(Change::json).collect::<Vec<_>>(),
        })
        .to_string();
        data.insert(checksum(&manifest), manifest.clone());
        for (key, bytes) in group.images() {
            data.entry(key).or_insert_with(|| bytes.to_owned());
        }
        for (key, bytes) in &data {
            objects.write_new(key.as_ref(), bytes, None)?;
        }
        objects.sync()?;
        group.stage(&journal, &manifest)?;
        let (notes, _) = content_paths(&changes);
        Version::read(&changes[..notes], &objects)?;
        if notes < count {
            CompanionVersion::read(&changes[notes], &objects, library)?;
        }
        let targets = changes[..count]
            .iter()
            .enumerate()
            .map(|(i, c)| Target::open(self, c, &operation, i))
            .collect::<Result<Vec<_>, _>>()?;
        for target in &targets {
            target.stage(&data[&target.change.after])?;
            #[cfg(test)]
            super::crash_tests::barrier("staging");
        }
        journal.write_new("prepared.json".as_ref(), plan.as_bytes(), None)?;
        journal.sync()?;
        #[cfg(test)]
        super::crash_tests::barrier("building");
        state.move_to(&building, &pending, &operation)?;
        #[cfg(test)]
        super::crash_tests::barrier("staged");
        for target in &targets {
            target
                .dir
                .rename_absent(target.part.as_ref(), target.new.as_ref())?;
            target.dir.sync()?;
            #[cfg(test)]
            super::crash_tests::barrier("prepared");
        }
        let revision = RevisionSlot {
            history,
            journal: &journal,
            operation: &operation,
            library,
            changes: &changes[count..],
        };
        if revision.inspect(&changes[..count])?.0 {
            return Err(Error::conflict("revision already published"));
        }
        for target in &targets {
            target.inspect()?;
        }
        for target in &targets {
            let before = target
                .change
                .before
                .as_ref()
                .map(|key| data[key].as_slice());
            target.publish(before, &data[&target.change.after])?;
            #[cfg(test)]
            super::crash_tests::barrier("published");
        }
        revision.select(false, true)?;
        #[cfg(test)]
        super::crash_tests::barrier("history");
        if !revision.inspect(&changes[..count])?.0 {
            return Err(Error::conflict("missing published revision"));
        }
        for target in &targets {
            target.verify(true)?;
        }
        if journal.read("prepared.json".as_ref())? != plan.as_bytes() {
            return Err(Error::conflict("prepared plan changed during publication"));
        }
        for (key, bytes) in &data {
            if objects.read(key.as_ref())? != *bytes {
                return Err(Error::conflict(format!(
                    "recovery image {key} changed during publication"
                )));
            }
        }
        let marker = format!("{}\n", checksum(plan.as_bytes()));
        journal.write_new("marker.tmp".as_ref(), marker.as_bytes(), None)?;
        #[cfg(test)]
        super::crash_tests::barrier("marker");
        journal.rename_absent("marker.tmp".as_ref(), "committed".as_ref())?;
        #[cfg(test)]
        super::crash_tests::barrier("marked");
        journal.sync()?;
        #[cfg(test)]
        super::crash_tests::barrier("committed");
        pending.retire(&state, &operation, &data.keys().collect::<Vec<_>>(), None)?;
        // A cleanup error must never make a committed append look retryable.
        let _ = self.prune(library, limit, &operation);
        Ok(operation)
    }

    pub fn recover(&self, library: &str) -> Result<(), Error> {
        let state = self.child(".mnemode")?;
        let Some(pending) = state.optional_child("transactions")? else {
            return Ok(());
        };
        let entries = pending.entries()?;
        if entries.is_empty() {
            return Ok(());
        }
        // There can be only one operation in flight under the library lock.
        let [(name, _)] = entries.as_slice() else {
            return Err(Error::conflict(format!(
                "multiple pending operations in {}",
                pending.path.display()
            )));
        };
        let operation = name
            .to_str()
            .filter(|s| valid_library_id(s))
            .ok_or_else(|| {
                Error::conflict(format!("unknown transaction in {}", pending.path.display()))
            })?;
        self.recover_one(&pending, library, operation).map_err(|error| Error::conflict(format!(
            "recovery stopped at {}: {error}. Preserve the library and compare versions before retrying",
            pending.path.join(operation).display()
        )))
    }

    fn recover_one(&self, pending: &Self, library: &str, operation: &str) -> Result<(), Error> {
        let journal = pending.child(operation)?;
        let raw = journal.read("prepared.json".as_ref())?;
        let CheckedJson(plan) = serde_json::from_slice(&raw)
            .map_err(|_| Error::conflict("invalid transaction JSON"))?;
        let changes = Change::parse(&plan, library, operation)?;
        let (notes, count) = content_paths(&changes);
        if count == 0 {
            return Err(Error::conflict("missing authored changes"));
        }
        let objects = journal.child("objects")?;
        let versions = Version::read(&changes[..notes], &objects)?;
        let companion = if notes < count {
            Some(CompanionVersion::read(&changes[notes], &objects, library)?)
        } else {
            None
        };
        let targets = changes[..count]
            .iter()
            .enumerate()
            .map(|(i, c)| Target::open(self, c, operation, i))
            .collect::<Result<Vec<_>, _>>()?;
        let committed = journal.exists("committed".as_ref())?;
        if committed
            && journal.read("committed".as_ref())? != format!("{}\n", checksum(&raw)).as_bytes()
        {
            return Err(Error::conflict("damaged commit marker"));
        }
        let mut keys = images(&versions).into_keys().collect::<Vec<_>>();
        if let Some(companion) = &companion {
            keys.extend([checksum(&companion.before), checksum(&companion.after)]);
        }
        let revision = if count < changes.len() {
            let slot = RevisionSlot {
                history: self.child("history")?,
                journal: &journal,
                operation,
                library,
                changes: &changes[count..],
            };
            let (live, group, manifest) = slot.inspect(&changes[..count])?;
            let mut required = group.images();
            required.insert(checksum(&manifest), &manifest);
            for (key, bytes) in required {
                if objects.read(key.as_ref())? != bytes {
                    return Err(Error::conflict(format!("damaged recovery image {key}")));
                }
                keys.push(key);
            }
            Some((slot, live, group))
        } else {
            // Task 07 journals have no revision directory.
            if companion.is_some()
                || versions.iter().any(|v| {
                    v.before
                        .as_ref()
                        .is_some_and(|before| before.folder != v.after.folder)
                })
                || journal.exists("revision".as_ref())?
            {
                return Err(Error::conflict("unclaimed revision in journal"));
            }
            None
        };
        keys.sort_unstable();
        keys.dedup();
        if objects.entries()?.len() != keys.len() {
            return Err(Error::conflict("unexpected recovery images"));
        }
        for target in &targets {
            target.inspect()?;
        }
        #[cfg(test)]
        super::crash_tests::barrier("classified");
        for target in &targets {
            target.select(committed)?;
            #[cfg(test)]
            super::crash_tests::barrier("selected");
        }
        if let Some((slot, live, _)) = &revision {
            slot.select(*live, committed)?;
            #[cfg(test)]
            super::crash_tests::barrier("recovered-history");
            if slot.inspect(&changes[..count])?.0 != committed {
                return Err(Error::conflict("revision recovery failed"));
            }
        }
        for target in &targets {
            target.verify(committed)?;
        }
        let aborted = revision
            .as_ref()
            .filter(|_| !committed)
            .map(|(_, _, group)| group);
        pending.retire(
            &self.child(".mnemode")?,
            operation,
            &keys.iter().collect::<Vec<_>>(),
            aborted,
        )?;
        if committed && revision.is_some() {
            // Complete coalescing without assuming the interrupted writer's
            // private limit. Otherwise leave expiry to the next normal save.
            let _ = self.prune(library, usize::MAX, operation);
        }
        Ok(())
    }

    pub(super) fn move_to(&self, name: &str, destination: &Self, to: &str) -> Result<(), Error> {
        fs::renameat_with(
            &self.file,
            name,
            &destination.file,
            to,
            RenameFlags::NOREPLACE,
        )
        .map_err(|source| io_error("move transaction", &self.path.join(name), source))?;
        destination.sync()?;
        self.sync()
    }

    fn retire(
        &self,
        state: &Self,
        operation: &str,
        keys: &[&String],
        aborted: Option<&Group>,
    ) -> Result<(), Error> {
        let retired = format!("{operation}.retired");
        self.move_to(operation, state, &retired)?;
        #[cfg(test)]
        super::crash_tests::barrier("retired");
        let _ = state.clean_retired(&retired, keys, aborted);
        Ok(())
    }

    fn clean_retired(
        &self,
        name: &str,
        keys: &[&String],
        aborted: Option<&Group>,
    ) -> Result<(), Error> {
        let journal = self.child(name)?;
        if let Some(group) = aborted {
            let revision = journal.child("revision")?;
            let objects = revision.child("objects")?;
            for key in group.images().into_keys() {
                objects.remove(&key, false)?;
            }
            revision.remove("objects", true)?;
            revision.remove("revision.json", false)?;
            journal.remove("revision", true)?;
        }
        let objects = journal.child("objects")?;
        for key in keys {
            objects.remove(key, false)?;
        }
        journal.remove("objects", true)?;
        for file in ["prepared.json", "committed", "marker.tmp"] {
            if journal.exists(file.as_ref())? {
                journal.remove(file, false)?;
            }
        }
        self.remove(name, true)
    }
}
