//! A compact view of a fully verified index for discovery. A miss always
//! returns to normal reconciliation or direct, checked library reads.
use super::{Db, NoteKind, Report, Snapshot, State, db, index_cache};
use crate::{
    Error,
    app::{is_stage, read_companion},
    domain::{checksum, name_key},
    format::companion::Companion,
    store::Directory,
};
use rustix::fs::FileType;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    ffi::OsString,
    path::{Path, PathBuf},
    thread,
};

#[derive(Serialize, Deserialize)]
pub(crate) struct SwitchFields {
    pub id: String,
    pub title: String,
    pub folder_path: String,
    pub title_key: String,
    pub fields: Vec<String>,
}

impl SwitchFields {
    pub fn new(id: &str, title: &str, folder_path: String, aliases: &[String]) -> Self {
        let fields = aliases
            .iter()
            .chain([&folder_path])
            .map(|field| name_key(field).expect("validated alias or folder path"))
            .collect();
        Self {
            id: id.into(),
            title: title.into(),
            folder_path,
            title_key: name_key(title).expect("validated title"),
            fields,
        }
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct Catalog {
    files: HashMap<PathBuf, String>,
    names: Vec<SwitchFields>,
    templates: usize,
    trash: usize,
}

pub(super) fn publish(db: &Db, snapshot: &Snapshot) -> Result<(), Error> {
    let report = &snapshot.report;
    // Incomplete coverage and diagnostics need the full inventory. JSON
    // object keys also cannot represent every Unix filename.
    let payload = if report.complete && report.issues.is_empty() {
        let catalog = Catalog {
            files: snapshot
                .notes
                .iter()
                .map(|note| (note.path.clone(), note.digest.clone()))
                .collect(),
            names: snapshot
                .notes
                .iter()
                .filter(|note| note.kind == NoteKind::Active)
                .map(|note| {
                    SwitchFields::new(
                        &note.data.id,
                        &note.data.title,
                        note.folder_path.clone().expect("active note has a folder"),
                        &note.data.metadata.aliases,
                    )
                })
                .collect(),
            templates: report.templates,
            trash: report.trash,
        };
        serde_json::to_vec(&catalog).ok()
    } else {
        None
    };
    let digest = payload.as_deref().map(checksum);
    db.result(db.conn.execute(
        "UPDATE scope SET catalog = ?1, catalog_digest = ?2 WHERE singleton = 1",
        (payload, digest),
    ))?;
    Ok(())
}

impl Catalog {
    pub(super) fn report(&self) -> Report {
        Report {
            state: State::Current,
            complete: true,
            active: self.names.len(),
            templates: self.templates,
            trash: self.trash,
            files: self.files.len(),
            pending_recovery: false,
            conflicted_ids: Default::default(),
            issues: Vec::new(),
        }
    }

    fn current(&self, root: &Directory) -> Result<bool, Error> {
        let mut count = 0;
        if !self.directory(&root.child("notes")?, Path::new("notes"), &mut count)? {
            return Ok(false);
        }
        if let Some(trash) = root.optional_child("trash")?
            && let Some(notes) = trash.optional_child("notes")?
            && !self.directory(&notes, Path::new("trash/notes"), &mut count)?
        {
            return Ok(false);
        }
        Ok(count == self.files.len())
    }

    fn directory(&self, dir: &Directory, path: &Path, count: &mut usize) -> Result<bool, Error> {
        let entries = dir.entry_hints()?;
        let mut files = Vec::with_capacity(entries.len());
        for (name, kind) in entries {
            if is_stage(&name, ".new") {
                return Ok(false);
            }
            if kind == FileType::Directory {
                if !self.directory(&dir.child(&name)?, &path.join(name), count)? {
                    return Ok(false);
                }
            } else if kind != FileType::RegularFile {
                return Ok(false);
            } else if let Some(expected) = self.files.get(&path.join(&name)) {
                files.push((name, expected.as_str()));
            } else if !is_stage(&name, ".old") && !is_stage(&name, ".part") {
                return Ok(false);
            }
        }
        *count += files.len();
        // Keep the opened directory and the library lock through all reads.
        // Bound the number of open files and buffers even on large machines.
        let matches = |chunk: &[(OsString, &str)]| {
            chunk.iter().all(|(name, digest)| {
                dir.read(name)
                    .is_ok_and(|bytes| checksum(&bytes) == *digest)
            })
        };
        if files.len() < 256 {
            return Ok(matches(&files));
        }
        Ok(thread::scope(|scope| {
            let mut chunks = files.chunks(files.len().div_ceil(4));
            let first = chunks.next().expect("nonempty directory");
            let mut workers = Vec::new();
            for chunk in chunks {
                let Ok(worker) = thread::Builder::new().spawn_scoped(scope, move || matches(chunk))
                else {
                    return false;
                };
                workers.push(worker);
            }
            matches(first)
                && workers
                    .into_iter()
                    .all(|worker| worker.join().unwrap_or(false))
        }))
    }
}

/// The caller holds the recovered library lock. Keep the index lease and
/// SQLite snapshot through the read. A cache miss or error falls back to
/// checked source reads, including the usual upgrade path for old schemas.
pub(super) fn read<T>(
    root: &Directory,
    companion: &Companion,
    use_catalog: impl FnOnce(&Db, Catalog) -> T,
) -> Option<T> {
    let dir = index_cache(&root.path, &companion.id, false).ok()??;
    let _lease = db::lease(&dir, false, || Ok(())).ok()??;
    let db = Db::existing(&dir, &companion.id, false).ok()??;
    let _tx = db.conn.unchecked_transaction().ok()?;
    let (payload, digest): (Vec<u8>, String) = db.conn.query_row(
        "SELECT catalog, catalog_digest FROM scope WHERE singleton = 1 AND companion = ?1 AND catalog IS NOT NULL",
        [checksum(&companion.source)],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ).ok()?;
    if checksum(&payload) != digest {
        return None;
    }
    let catalog: Catalog = serde_json::from_slice(&payload).ok()?;
    if !catalog.current(root).ok()?
        || root.has_pending().ok()?
        || read_companion(root).ok()?.source != companion.source
        || Directory::open(&root.path).ok()?.identity().ok()? != root.identity().ok()?
    {
        return None;
    }
    Some(use_catalog(&db, catalog))
}

pub(crate) fn switch_names(root: &Directory, companion: &Companion) -> Option<Vec<SwitchFields>> {
    read(root, companion, |_, catalog| catalog.names)
}
