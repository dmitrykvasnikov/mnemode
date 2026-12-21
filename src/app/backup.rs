//! Verified, offline backups of one recovered library and its local scope.
use super::{Inventory, Library, managed::pins, read_companion};
use crate::{
    AttachmentTarget, Error,
    domain::{checksum, valid_digest},
    format::{companion::CheckedJson, note::Document},
    index::{self, NoteData},
    local::{self, backup::RestoreScope},
    store::{
        Directory,
        backup::{self, BackupFile, Stage},
    },
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackupCounts {
    pub active: usize,
    pub templates: usize,
    pub trash: usize,
    pub folders: usize,
    pub searches: usize,
    pub bookmarks: usize,
    pub revisions: usize,
    pub managed: usize,
    pub trashed_files: usize,
    pub tasks: usize,
    pub links: usize,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackupManifest {
    pub backup_format: u64,
    pub library_format: u64,
    pub library_id: String,
    pub files: Vec<BackupFile>,
    pub private_state: Vec<String>,
    pub external_dependencies: Vec<String>,
    pub counts: BackupCounts,
}

struct Verified {
    manifest: BackupManifest,
    notes: BTreeMap<PathBuf, NoteData>,
}

#[derive(Default)]
struct Dependencies {
    managed: BTreeSet<String>,
    external: BTreeSet<String>,
}

impl Dependencies {
    fn include(&mut self, doc: &Document) -> Result<(), Error> {
        self.managed.extend(pins(doc)?.iter().cloned());
        for entry in &doc.attachments {
            let item = entry.as_ref().map_err(|detail| {
                Error::invalid(None, format!("invalid attachment in {}: {detail}", doc.id))
            })?;
            if let AttachmentTarget::External { path } = &item.target {
                self.external.insert(path.clone());
            }
        }
        Ok(())
    }
}

fn inspect(
    root: &Directory,
    private: &Directory,
    files: Vec<BackupFile>,
) -> Result<Verified, Error> {
    let companion = read_companion(root)?;
    let inventory = Inventory::load(root, &companion, true)?;
    inventory.validate_navigation(&companion, &[])?;
    let groups = root.all_groups(&companion.id)?;
    let mut counts = BackupCounts {
        folders: companion.folders.len(),
        searches: companion.searches.len(),
        bookmarks: companion.bookmarks.len(),
        revisions: groups.len(),
        trash: inventory.trash.len(),
        ..Default::default()
    };
    let mut dependencies = Dependencies::default();
    for group in groups {
        for version in group.versions {
            for doc in version.before.iter().chain([&version.after]) {
                dependencies.include(doc)?;
            }
        }
    }
    let mut notes = BTreeMap::new();
    for entry in inventory.active.into_iter().chain(inventory.trash) {
        dependencies.include(&entry.doc)?;
        let (data, _) = NoteData::project(
            entry.doc,
            &companion.property_types,
            index::DEFAULT_PREVIEW_LENGTH,
        );
        if !data.metadata_complete {
            return Err(Error::invalid(
                Some(&entry.path),
                "incomplete metadata. Check the source with doctor",
            ));
        }
        if entry.path.starts_with("trash") {
            if entry.path != Path::new(&crate::store::lifecycle::trash_path(&data.id)) {
                return Err(Error::invalid(
                    Some(&entry.path),
                    "Trash path and note ID disagree",
                ));
            }
        } else if companion.template_folders.contains(&data.folder) {
            counts.templates += 1;
        } else {
            counts.active += 1;
            counts.tasks += data.tasks.len();
            counts.links += data.links.len();
        }
        notes.insert(entry.path, data);
    }
    local::backup::validate(private, &companion.id, &files)?;
    let mut objects = BTreeSet::new();
    let mut private_state = Vec::new();
    for file in &files {
        let key = if let Some(key) = file.path.strip_prefix("library/files/") {
            counts.managed += 1;
            key
        } else if let Some(key) = file.path.strip_prefix("library/trash/files/") {
            counts.trashed_files += 1;
            key
        } else {
            if file.path.starts_with("private/") {
                private_state.push(file.path.clone());
            }
            continue;
        };
        if key != file.sha256 || !objects.insert(key.to_owned()) {
            return Err(Error::invalid(
                None,
                format!("damaged or duplicate managed object at {}", file.path),
            ));
        }
    }
    if let Some(key) = dependencies.managed.difference(&objects).next() {
        return Err(Error::invalid(
            None,
            format!("missing managed file {key} in live storage and Trash"),
        ));
    }
    Ok(Verified {
        manifest: BackupManifest {
            backup_format: 1,
            library_format: 1,
            library_id: companion.id,
            files,
            private_state,
            external_dependencies: dependencies.external.into_iter().collect(),
            counts,
        },
        notes,
    })
}

fn check_files(expected: &[BackupFile], actual: &[BackupFile]) -> Result<(), Error> {
    if expected == actual {
        return Ok(());
    }
    let actual: BTreeMap<_, _> = actual.iter().map(|file| (&file.path, file)).collect();
    for file in expected {
        let reason = match actual.get(&file.path) {
            None => "missing file",
            Some(found) if *found != file => "length or SHA-256 mismatch",
            _ => continue,
        };
        return Err(Error::invalid(
            None,
            format!("backup manifest {reason}: {:?}", file.path),
        ));
    }
    Err(Error::invalid(
        None,
        "backup manifest has an incomplete or unordered file inventory",
    ))
}

fn read_manifest(archive: &Directory) -> Result<BackupManifest, Error> {
    let raw = archive.read("manifest.json".as_ref())?;
    let seal = archive.read("manifest.sha256".as_ref())?;
    if seal != format!("{}\n", checksum(&raw)).as_bytes() {
        return Err(Error::invalid(
            Some(&archive.path),
            "backup manifest SHA-256 mismatch",
        ));
    }
    let malformed = |error| {
        Error::invalid(
            Some(&archive.path.join("manifest.json")),
            format!("invalid backup manifest: {error}"),
        )
    };
    let CheckedJson(doc) = serde_json::from_slice(&raw).map_err(malformed)?;
    for key in ["backup_format", "library_format"] {
        if let Some(version) = doc[key].as_u64()
            && version != 1
        {
            return Err(Error::invalid(
                Some(&archive.path),
                format!("unsupported {key} {version}, expected 1"),
            ));
        }
    }
    let manifest: BackupManifest = serde_json::from_value(doc).map_err(malformed)?;
    let mut seen = BTreeSet::new();
    for file in &manifest.files {
        backup::check_file(&file.path)?;
        if !seen.insert(&file.path) {
            return Err(Error::invalid(
                None,
                format!("duplicate backup path {:?}", file.path),
            ));
        }
        if !valid_digest(&file.sha256) {
            return Err(Error::invalid(
                None,
                format!("invalid SHA-256 for {:?}", file.path),
            ));
        }
    }
    Ok(manifest)
}

fn verify(archive: &Directory) -> Result<Verified, Error> {
    let manifest = read_manifest(archive)?;
    let library = archive.child("library")?;
    let private = archive.child("private")?;
    if archive.entries()?.len() != 4 {
        return Err(Error::invalid(
            Some(&archive.path),
            "unexpected backup entries",
        ));
    }
    let files = backup::inventory(&library, Some(&private), true)?;
    check_files(&manifest.files, &files)?;
    let verified = inspect(&library, &private, files)?;
    if verified.manifest != manifest {
        return Err(Error::invalid(
            Some(&archive.path),
            "manifest identity, counts, dependencies or private inventory disagree with data",
        ));
    }
    Ok(verified)
}

impl Library {
    /// Back up a recovered source and its private data to a new directory.
    pub fn backup(&self, destination: &Path) -> Result<BackupManifest, Error> {
        let (root, _guard, companion) = self.locked_companion(false)?;
        let scope = || local::preference_scope(&root.path, &companion.id, false);
        let private = scope()?;
        let files = backup::inventory(&root, private.as_ref(), false)?;
        let stage = Stage::new(local::backup::destination(destination)?, &root, "backup")?;
        let library = stage.root.mkdir("library")?;
        let local = stage.root.mkdir("private")?;
        backup::copy_payloads(&files, &root, private.as_ref(), &library, &local)?;
        check_files(&files, &backup::inventory(&library, Some(&local), true)?)?;
        let checked = inspect(&library, &local, files)?;
        if checked.manifest.library_id != self.id()
            || Directory::open(self.path())?.identity()? != root.identity()?
        {
            return Err(Error::conflict("source library changed while backing up"));
        }
        // Private writers and external editors do not take the library lock.
        // Check the entire inventory again before sealing the archive.
        check_files(
            &checked.manifest.files,
            &backup::inventory(&root, scope()?.as_ref(), false)?,
        )?;
        let bytes = serde_json::to_vec_pretty(&checked.manifest)
            .map_err(|e| Error::invalid(None, format!("cannot encode backup manifest: {e}")))?;
        backup::write_manifest(&stage.root, &bytes)?;
        if read_manifest(&stage.root)? != checked.manifest {
            return Err(Error::conflict(
                "backup manifest changed before publication",
            ));
        }
        stage.publish()?;
        Ok(checked.manifest)
    }
}

/// Check an archive offline, without opening it as a writable library.
pub fn verify_backup(path: &Path) -> Result<BackupManifest, Error> {
    Ok(verify(&Directory::open(path)?)?.manifest)
}

/// Restore only verified files, into an absent root with a fresh private scope.
pub fn restore_backup(path: &Path, destination: &Path) -> Result<BackupManifest, Error> {
    let archive = Directory::open(path)?;
    let Verified { manifest, notes } = verify(&archive)?;
    let stage = Stage::new(
        local::backup::destination(destination)?,
        &archive,
        "restore",
    )?;
    let scope = RestoreScope::new(&stage.destination, &manifest.library_id, &archive.path)?;
    backup::copy_payloads(
        &manifest.files,
        &archive.child("library")?,
        Some(&archive.child("private")?),
        &stage.root,
        &scope.dir,
    )?;
    let copied = backup::inventory(&stage.root, Some(&scope.dir), true)?;
    check_files(&manifest.files, &copied)?;
    // The archive may be on removable storage with independent writers.
    // Validate the actual staged data before granting it a private scope.
    let staged = inspect(&stage.root, &scope.dir, copied)?;
    if staged.manifest != manifest || staged.notes != notes {
        return Err(Error::conflict("backup changed while restoring"));
    }
    drop(staged);
    stage.publish_restore(|| scope.bind())?;

    // Read back through the normal library and SQLite paths, independent of
    // the archive scan. Recheck all bytes, including history, after rebuild.
    let confirm = || -> Result<(), Error> {
        let restored = Library::open(&stage.destination)?;
        index::rebuild(restored.path(), |_| true)?;
        let rebuilt = index::refresh(restored.path())?;
        if restored.id() != manifest.library_id
            || !rebuilt.report.complete
            || rebuilt.report.active != manifest.counts.active
            || rebuilt.report.templates != manifest.counts.templates
            || rebuilt.report.trash != manifest.counts.trash
            || rebuilt.notes.len() != notes.len()
            || rebuilt
                .notes
                .iter()
                .any(|note| notes.get(&note.path) != Some(&note.data))
        {
            return Err(Error::conflict("restored index differs from backup"));
        }
        let (root, _guard, _) = restored.locked_companion(false)?;
        let private = local::preference_scope(restored.path(), restored.id(), false)?;
        check_files(
            &manifest.files,
            &backup::inventory(&root, private.as_ref(), false)?,
        )
    };
    confirm().map_err(|error| Error::conflict(format!(
        "restored files published at {:?}, post-restore checks failed: {error}. Preserve this copy and run doctor", stage.destination
    )))?;
    Ok(manifest)
}
