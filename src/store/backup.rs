//! Directory archives. Inventory the actual tree independently of the manifest.
//! All file opens and copies stay relative to no-follow directory handles.
use super::{Directory, attachments::file_checksum, io_error};
use crate::{
    Error,
    app::is_stage,
    domain::{random_hex_id, valid_digest, valid_library_id, valid_short_id},
};
use rustix::fs::{FileType, OFlags};
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::{Path, PathBuf},
};

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackupFile {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}

fn components(path: &str) -> Result<Vec<&str>, Error> {
    let parts: Vec<_> = path.split('/').collect();
    if parts.len() > 128
        || parts.iter().any(|part| {
            matches!(*part, "" | "." | "..")
                || part.contains(['\\', '\0'])
                || part.contains(char::is_control)
        })
    {
        return Err(unsafe_path(path));
    }
    Ok(parts)
}

fn unsafe_path(path: &str) -> Error {
    Error::invalid(None, format!("unsafe or unexpected backup path {path:?}"))
}

pub(crate) fn check_file(path: &str) -> Result<(), Error> {
    let valid = match components(path)?.as_slice() {
        ["library", "library.json"] => true,
        ["library", "notes", .., name] => Path::new(name).extension() == Some("md".as_ref()),
        ["library", "trash", "notes", name] => name.strip_suffix(".md").is_some_and(valid_short_id),
        ["library", "files", key] | ["library", "trash", "files", key] => valid_digest(key),
        ["library", "history", op, "revision.json"] => valid_library_id(op),
        ["library", "history", op, "objects", key] => valid_library_id(op) && valid_digest(key),
        [
            "private",
            "scratch.md"
            | "scratch-conversion.json"
            | "settings.json"
            | "discovery.json"
            | "terminal-tabs"
            | "related-add"
            | "related-remove",
        ] => true,
        [
            "private",
            "drafts",
            session,
            id,
            "draft.json" | "base.md" | "proposed.md",
        ] => valid_library_id(session) && valid_short_id(id),
        [
            "private",
            "external-edits",
            session,
            "base.md" | "Note body.md",
        ] => valid_library_id(session),
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(unsafe_path(path))
    }
}

fn check_directory(path: &str) -> Result<(), Error> {
    let valid = match components(path)?.as_slice() {
        ["library", "notes", ..]
        | ["library", "files" | "history" | "trash"]
        | ["library", "trash", "files" | "notes"]
        | ["private", "drafts" | "external-edits"] => true,
        ["library", "history", op] | ["library", "history", op, "objects"] => valid_library_id(op),
        ["private", "drafts" | "external-edits", session] => valid_library_id(session),
        ["private", "drafts", session, id] => valid_library_id(session) && valid_short_id(id),
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(unsafe_path(path))
    }
}

// Select only durable v1 files. In an archive even unlisted files are errors.
fn excluded(parent: &str, name: &str, kind: FileType) -> bool {
    match parent {
        "library" => !matches!(
            name,
            "library.json" | "notes" | "files" | "trash" | "history"
        ),
        "private" => {
            !matches!(name, "drafts" | "external-edits")
                && check_file(&format!("private/{name}")).is_err()
        }
        _ if parent.starts_with("private/drafts/") => name == "lock" || name.starts_with('.'),
        _ if kind == FileType::RegularFile
            && parent.starts_with("library/")
            && !parent.starts_with("library/history") =>
        {
            is_stage(name.as_ref(), ".old") || is_stage(name.as_ref(), ".part")
        }
        _ => false,
    }
}

fn collect(
    dir: &Directory,
    prefix: &str,
    strict: bool,
    files: &mut Vec<BackupFile>,
) -> Result<(), Error> {
    for (name, kind) in dir.entries()? {
        let name = name
            .to_str()
            .ok_or_else(|| Error::invalid(Some(&dir.path), "non-UTF-8 backup path"))?;
        if !strict && excluded(prefix, name, kind) {
            continue;
        }
        let path = format!("{prefix}/{name}");
        match kind {
            FileType::Directory => {
                check_directory(&path)?;
                let start = files.len();
                collect(&dir.child(name)?, &path, strict, files)?;
                if start == files.len()
                    && (strict
                        || path.starts_with("library/history/")
                        || prefix.starts_with("private/drafts/")
                        || prefix == "private/external-edits")
                {
                    return Err(Error::invalid(
                        None,
                        format!("empty or incomplete backup path {path:?}"),
                    ));
                }
            }
            FileType::RegularFile => {
                check_file(&path)?;
                let (file, meta) = dir.open_regular(name.as_ref(), OFlags::RDONLY)?;
                let sha256 = file_checksum(file, &dir.path.join(name))?;
                files.push(BackupFile {
                    path,
                    bytes: meta.len(),
                    sha256,
                });
            }
            _ => return Err(unsafe_path(&path)),
        }
    }
    Ok(())
}

pub(crate) fn inventory(
    library: &Directory,
    private: Option<&Directory>,
    strict: bool,
) -> Result<Vec<BackupFile>, Error> {
    let mut files = Vec::new();
    collect(library, "library", strict, &mut files)?;
    if let Some(dir) = private {
        collect(dir, "private", strict, &mut files)?;
    }
    files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

pub(crate) fn copy_payloads(
    files: &[BackupFile],
    library: &Directory,
    private: Option<&Directory>,
    target: &Directory,
    local: &Directory,
) -> Result<(), Error> {
    for file in files {
        check_file(&file.path)?;
        let (source, dest, path) = match file.path.split_once('/') {
            Some(("library", path)) => (library, target, path),
            Some(("private", path)) => {
                (private.ok_or_else(|| unsafe_path(&file.path))?, local, path)
            }
            _ => return Err(unsafe_path(&file.path)),
        };
        let mut from = source.child(".")?;
        let mut to = dest.child(".")?;
        let mut parts = path.split('/');
        let name = parts.next_back().expect("checked filename");
        for part in parts {
            from = from.child(part)?;
            to = to.ensure_child(part)?;
        }
        let (mut input, _) = from.open_regular(name.as_ref(), OFlags::RDONLY)?;
        let (mut output, _) = to.open_regular(
            name.as_ref(),
            OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY,
        )?;
        let path = to.path.join(name);
        io::copy(&mut input, &mut output)
            .map_err(|error| io_error("copy payload", &path, error))?;
        output
            .sync_all()
            .map_err(|error| io_error("sync payload", &path, error))?;
        to.sync()?;
    }
    target.sync()?;
    local.sync()
}

pub(crate) struct Stage {
    parent: Directory,
    pub destination: PathBuf,
    pub root: Directory,
}

impl Stage {
    pub fn new(destination: PathBuf, source: &Directory, action: &str) -> Result<Self, Error> {
        let path = &destination;
        let name = destination
            .file_name()
            .ok_or_else(|| Error::invalid(Some(path), "choose a fresh directory"))?;
        let parent = Directory::open(destination.parent().unwrap())?;
        if parent.path.starts_with(&source.path) || parent.identity()? == source.identity()? {
            return Err(Error::invalid(
                Some(path),
                "choose a destination outside the source",
            ));
        }
        if parent.exists(name)? {
            return Err(Error::conflict(format!(
                "destination already exists: {destination:?}"
            )));
        }
        // Another library's recursive scan must never adopt the recovered
        // Markdown. Likewise, publishing inside any backup would invalidate it.
        for ancestor in parent.path.ancestors() {
            let dir = Directory::open(ancestor)?;
            if dir.exists("library.json".as_ref())?
                || (dir.exists("manifest.json".as_ref())?
                    && dir.exists("manifest.sha256".as_ref())?)
            {
                return Err(Error::invalid(
                    Some(path),
                    "choose a destination outside existing libraries and backups",
                ));
            }
        }
        let root = parent.mkdir(&format!(".mn-{action}-{}.new", random_hex_id()?))?;
        Ok(Self {
            parent,
            destination,
            root,
        })
    }

    pub fn publish(&self) -> Result<(), Error> {
        let name = self.root.path.file_name().unwrap();
        self.root.sync()?;
        if self.parent.child(name)?.identity()? != self.root.identity()?
            || Directory::open(&self.parent.path)?.identity()? != self.parent.identity()?
        {
            return Err(Error::conflict(
                "staging directory changed during publication",
            ));
        }
        self.parent
            .rename_absent(name, self.destination.file_name().unwrap())?;
        self.parent.sync()
    }
}

const PENDING: &str = "restore-pending";

impl Stage {
    pub(crate) fn publish_restore(
        &self,
        bind: impl FnOnce() -> Result<(), Error>,
    ) -> Result<(), Error> {
        // The root and private registry can be on different filesystems. Block
        // ordinary opens until both no-replace publications have been synced.
        let _guard = self.root.lock(true)?;
        let state = self.root.child(".mnemode")?;
        state.write_new(PENDING.as_ref(), b"1\n", None)?;
        state.sync()?;
        #[cfg(test)]
        super::crash_tests::barrier("restore-staged");
        self.publish()?;
        #[cfg(test)]
        super::crash_tests::barrier("restore-published");
        bind()?;
        state.remove(PENDING, false)?;
        state.sync()?;
        #[cfg(test)]
        super::crash_tests::barrier("restore-bound");
        Ok(())
    }
}

impl Directory {
    pub(crate) fn check_restore(&self) -> Result<(), Error> {
        if let Some(state) = self.optional_child(".mnemode")?
            && state.exists(PENDING.as_ref())?
        {
            return Err(Error::conflict(format!(
                "interrupted restore at {:?}. Keep this copy isolated and restore the verified archive to a fresh path",
                self.path
            )));
        }
        Ok(())
    }
}

pub(crate) fn write_manifest(stage: &Directory, bytes: &[u8]) -> Result<(), Error> {
    stage.write_new("manifest.json".as_ref(), bytes, None)?;
    stage.sync()?;
    #[cfg(test)]
    super::crash_tests::barrier("backup-payload");
    let seal = format!("{}\n", crate::domain::checksum(bytes));
    stage.write_new("manifest.sha256".as_ref(), seal.as_bytes(), None)?;
    stage.sync()
}
