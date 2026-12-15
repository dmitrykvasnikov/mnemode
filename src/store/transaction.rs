//! Single-note format-v1 transactions. A replacement always has two inodes.
//! Before commit, an exchange in either direction is itself restartable.
use super::{Directory, io_error};
use crate::{
    Error,
    domain::{checksum, digest, random_hex_id, valid_library_id},
    format::{companion::CheckedJson, note::Document},
};
use rustix::fs::{self, RenameFlags};
use serde_json::{Value, json};
use std::{ffi::OsStr, io, path::Path};

struct Target<'a> {
    dir: Directory,
    name: &'a OsStr,
    part: String,
    new: String,
    old: String,
}

impl<'a> Target<'a> {
    fn open(root: &Directory, path: &'a str, operation: &str) -> Result<Self, Error> {
        let invalid = || Error::conflict(format!("unsafe note path {path:?}"));
        let mut parts = path.split('/');
        if parts.next() != Some("notes") || !path.ends_with(".md") || path.contains('\0') {
            return Err(invalid());
        }
        let name = parts.next_back().ok_or_else(invalid)?;
        let mut dir = root.child("notes")?;
        for component in parts {
            if matches!(component, "" | "." | "..") {
                return Err(invalid());
            }
            dir = dir.child(component)?;
        }
        let stem = format!(".mn-{operation}-0");
        Ok(Self {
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

    // Only the two exact permutations of the prepared images are legal.
    // Unknown bytes, duplicate slots and missing displaced inodes all stop here.
    fn select(&self, before: Option<&str>, after: &str, committed: bool) -> Result<(), Error> {
        let conflict = || {
            Error::conflict(format!(
                "compare {} with {} and retained slots in {}",
                self.dir.path.join(self.name).display(),
                self.new,
                self.dir.path.display()
            ))
        };
        let live = self.image(self.name)?;
        let mut slot = None;
        for name in [&self.part, &self.new, &self.old] {
            if let Some(image) = self.image(name.as_ref())?
                && slot.replace((name, image)).is_some()
            {
                return Err(conflict());
            }
        }
        let desired = if committed { Some(after) } else { before };
        let other = if committed { before } else { Some(after) };
        let retained = slot.as_ref().map(|(_, image)| image.as_str());
        if (live.as_deref(), retained) == (other, desired) {
            match (desired, slot.as_ref()) {
                (Some(_), Some((name, _))) => {
                    if other.is_some() {
                        self.dir.swap(name.as_ref(), self.name)?;
                    } else {
                        self.dir.rename_absent(name.as_ref(), self.name)?;
                    }
                }
                (None, None) => self.dir.rename_absent(self.name, self.old.as_ref())?,
                _ => return Err(conflict()),
            }
            self.dir.sync()?;
            #[cfg(test)]
            super::crash_tests::barrier("restored");
        } else if (live.as_deref(), retained) != (desired, other) {
            return Err(conflict());
        }
        if other.is_some()
            && let Some((name, _)) = slot
            && name != &self.old
        {
            self.dir.rename_absent(name.as_ref(), self.old.as_ref())?;
        }
        self.dir.sync()?;
        if self.image(self.name)?.as_deref() != desired
            || self.image(self.old.as_ref())?.as_deref() != other
        {
            return Err(conflict());
        }
        Ok(())
    }
}

impl Directory {
    pub fn has_pending(&self) -> Result<bool, Error> {
        Ok(
            match self.child(".mnemode")?.optional_child("transactions")? {
                Some(pending) => !pending.entries()?.is_empty(),
                None => false,
            },
        )
    }

    pub fn publish(
        &self,
        library: &str,
        path: &Path,
        base: Option<&[u8; 32]>,
        bytes: &[u8],
    ) -> Result<(), Error> {
        let operation = random_hex_id()?;
        let path = path
            .to_str()
            .ok_or_else(|| Error::invalid(Some(path), "cannot journal a non-UTF-8 path"))?;
        let target = Target::open(self, path, &operation)?;
        let dir = &target.dir;
        let name = target.name;
        let (current, permissions) = if let Some(expected) = base {
            let (current, meta) = dir.read_with_meta(name)?;
            if &digest(&current) != expected {
                return Err(Error::conflict(format!("{path} changed before save")));
            }
            (Some(current), Some(meta.permissions()))
        } else {
            if dir.exists(name)? {
                return Err(Error::conflict(format!("{path} appeared before creation")));
            }
            (None, None)
        };
        let before = current.as_deref().map(checksum);
        let after = checksum(bytes);
        let plan = json!({
            "format": 1, "library_id": library, "operation": operation,
            "changes": [{"path": path, "before": before, "after": after}]
        })
        .to_string();
        let state = self.child(".mnemode")?;
        let pending = state.ensure_child("transactions")?;
        let building = format!("{operation}.building");
        let journal = state.mkdir(&building)?;
        let objects = journal.mkdir("objects")?;
        if let (Some(key), Some(data)) = (&before, current) {
            objects.write_new(key.as_ref(), &data, None)?;
        }
        objects.write_new(after.as_ref(), bytes, None)?;
        objects.sync()?;
        dir.write_new(target.part.as_ref(), bytes, permissions)?;
        dir.sync()?;
        journal.write_new("prepared.json".as_ref(), plan.as_bytes(), None)?;
        journal.sync()?;
        // Publish the whole prepared directory at once. Unclaimed .part and
        // .building files cannot authorize a write, even on a later open.
        state.move_to(&building, &pending, &operation)?;
        #[cfg(test)]
        super::crash_tests::barrier("staged");
        dir.rename_absent(target.part.as_ref(), target.new.as_ref())?;
        dir.sync()?;
        #[cfg(test)]
        super::crash_tests::barrier("prepared");
        if target.image(name)? != before
            || target.image(target.new.as_ref())?.as_ref() != Some(&after)
        {
            return Err(Error::conflict(format!(
                "changed during preparation: {path} and {}",
                target.new
            )));
        }
        if let Some(expected) = base {
            dir.exchange(
                name,
                target.new.as_ref(),
                target.old.as_ref(),
                expected,
                &digest(bytes),
            )?;
        } else {
            dir.rename_absent(target.new.as_ref(), name)
                .map_err(|error| {
                    if error.is_io(io::ErrorKind::AlreadyExists) {
                        Error::conflict(format!(
                            "{path} appeared during creation. Compare with {}",
                            target.new
                        ))
                    } else {
                        error
                    }
                })?;
            dir.sync()?;
        }
        #[cfg(test)]
        super::crash_tests::barrier("published");
        if target.image(name)?.as_ref() != Some(&after)
            || target.image(target.old.as_ref())? != before
        {
            return Err(Error::conflict(format!(
                "changed during publication: {path} and {}",
                target.old
            )));
        }
        let marker = format!("{}\n", checksum(plan.as_bytes()));
        journal.write_new("marker.tmp".as_ref(), marker.as_bytes(), None)?;
        journal.rename_absent("marker.tmp".as_ref(), "committed".as_ref())?;
        journal.sync()?;
        #[cfg(test)]
        super::crash_tests::barrier("committed");
        pending.retire(&state, &operation, before.as_deref(), &after)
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
        let invalid = || Error::conflict("invalid or unsupported single-note transaction");
        let journal = pending.child(operation)?;
        let raw = journal.read("prepared.json".as_ref())?;
        let CheckedJson(plan) = serde_json::from_slice(&raw).map_err(|_| invalid())?;
        let [change] = plan["changes"].as_array().ok_or_else(invalid)?.as_slice() else {
            return Err(invalid());
        };
        if plan["format"] != 1 || plan["library_id"] != library || plan["operation"] != operation {
            return Err(invalid());
        }
        let path = change["path"].as_str().ok_or_else(invalid)?;
        let target = Target::open(self, path, operation)?;
        let before = match change.get("before") {
            Some(Value::Null) => None,
            Some(Value::String(key)) => Some(key.as_str()),
            _ => return Err(invalid()),
        };
        let after = change["after"].as_str().ok_or_else(invalid)?;
        if before == Some(after) {
            return Err(invalid());
        }
        let objects = journal.child("objects")?;
        let verify = |key: &str| {
            if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(invalid());
            }
            let bytes = objects.read(key.as_ref())?;
            if checksum(&bytes) != key {
                return Err(Error::conflict(format!("damaged recovery image {key}")));
            }
            Document::parse(&objects.path.join(key), bytes)
        };
        let proposed = verify(after)?;
        if let Some(key) = before
            && verify(key)?.id != proposed.id
        {
            return Err(invalid());
        }
        let committed = journal.exists("committed".as_ref())?;
        if committed
            && journal.read("committed".as_ref())? != format!("{}\n", checksum(&raw)).as_bytes()
        {
            return Err(Error::conflict("damaged commit marker"));
        }
        target.select(before, after, committed)?;
        pending.retire(&self.child(".mnemode")?, operation, before, after)
    }

    fn move_to(&self, name: &str, destination: &Self, to: &str) -> Result<(), Error> {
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
        before: Option<&str>,
        after: &str,
    ) -> Result<(), Error> {
        let retired = format!("{operation}.retired");
        self.move_to(operation, state, &retired)?;
        // Cleanup is optional once retirement is durable. Never turn a
        // committed capture into a retry because garbage collection failed.
        let _ = state.clean_retired(&retired, before, after);
        Ok(())
    }

    fn clean_retired(&self, name: &str, before: Option<&str>, after: &str) -> Result<(), Error> {
        let journal = self.child(name)?;
        let objects = journal.child("objects")?;
        for key in before.into_iter().chain([after]) {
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
