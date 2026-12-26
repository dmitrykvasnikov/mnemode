mod attachments;
mod backup;
pub use backup::{BackupCounts, BackupManifest, restore_backup, verify_backup};
mod managed;
pub use attachments::{AttachmentInput, AttachmentRow, AttachmentStatus};
pub use managed::{AttachmentAction, AttachmentPreview};
pub(crate) use managed::{
    check_removals, group_pins, revision_moves, validate_revision_moves, validate_trash_moves,
};
mod capture;
mod discovery;
pub use capture::{
    CaptureDestination, CapturePreview, CaptureRequest, Captured, TemplateChoice, TemplateInfo,
};
mod export;
pub use export::{
    ExportAsset, ExportFolder, ExportManifest, ExportNote, ExportOptions, ExportPreview,
};
mod import;
pub use import::{ImportDestination, ImportNote, ImportOptions, ImportPreview, Imported};
mod metadata;
mod navigation;
mod references;
mod relationships;
mod revisions;
mod scratch;
mod tasks;
pub use discovery::{Bookmark, SwitchMatch, Switcher};
mod transfer;
pub use transfer::merge::{
    MergeChoices, MergeConflict, MergeNote, MergeOverview, MergePreview, MergeSide,
};
pub use transfer::{AppliedTransfer, Transfer, TransferPreview, TransferRange};
mod trash;
pub use metadata::{NoteCandidate, TagAction, TagPreview};
pub use navigation::{BranchEdit, BranchPreview, FolderView, NavigationImpact};
pub use references::{
    FallbackChange, FallbackPreview, HeadingSelection, LinkChoice, LinkEdit, LinkSelection,
};
pub use relationships::{RelatedAction, RelatedEdit};
pub use revisions::{Revision, RevisionCompanion, RevisionEntry, RevisionPreview};
pub use tasks::{TaskChange, TaskEdit, TaskSelection, early_message};
pub use trash::{
    ManagedUsage, TrashAction, TrashImpact, TrashNote, TrashPreview, TrashRestore, TrashSource,
};

use crate::{
    Error, TitleCollision,
    domain::{allocate_short_id, digest, name_key, random_hex_id, slug, valid_short_id},
    format::{
        companion::Companion,
        markdown::{Markdown, Span},
        note::Document,
    },
    store::{
        Directory,
        history::{Version, note_path},
    },
};
use rustix::fs::FileType;
use std::{
    ffi::OsStr,
    fmt,
    fs::File,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::OnceLock,
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

pub(crate) const DEFAULT_REVISION_LIMIT: NonZeroUsize = NonZeroUsize::new(20).unwrap();

/// A library candidate found by inspecting its companion without opening it.
pub struct LibraryLocation {
    pub id: String,
    pub path: PathBuf,
}

pub struct LibraryDiscovery {
    pub libraries: Vec<LibraryLocation>,
    pub issues: Vec<Error>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Scope {
    path: PathBuf,
    directory: (u64, u64),
    id: String,
}

/// A local library at an explicit filesystem path.
pub struct Library {
    scope: Scope,
    revision_limit: usize,
}

/// An owned, versioned snapshot of a note as read from disk.
pub struct Note {
    scope: Scope,
    path: PathBuf,
    doc: Document,
    digest: [u8; 32],
    markdown: OnceLock<Markdown>,
}

impl fmt::Debug for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Note")
            .field("id", &self.doc.id)
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

/// Result of a checked group of edits. No operation is created for a no-op.
#[derive(Debug)]
pub struct ChangeSet {
    pub operation: Option<String>,
    pub notes: Vec<Note>,
}

/// Edit only the supplied fields. Use an empty body to clear the body.
#[derive(Clone, Copy, Default)]
pub struct NoteEdit<'a> {
    pub title: Option<&'a str>,
    pub body: Option<&'a str>,
}

#[derive(Clone, Copy)]
enum EditMode<'a> {
    Repair(&'a Companion),
    Save,
    Autosave,
    Exact,
    ExactAutosave,
}

impl Note {
    pub(crate) fn library_path(&self) -> &Path {
        &self.scope.path
    }

    pub(crate) fn library_id(&self) -> &str {
        &self.scope.id
    }

    pub(crate) fn draft_source(&self, body: &str) -> String {
        self.doc.draft_source(body)
    }

    pub fn id(&self) -> &str {
        &self.doc.id
    }
    pub fn folder(&self) -> &str {
        &self.doc.folder
    }
    pub fn title(&self) -> &str {
        &self.doc.title
    }
    pub fn created(&self) -> &str {
        &self.doc.created
    }
    pub fn modified(&self) -> &str {
        &self.doc.modified
    }
    pub fn body(&self) -> &str {
        self.doc.body()
    }
    pub fn source(&self) -> &str {
        &self.doc.source
    }
    pub fn body_range(&self) -> Span {
        self.doc.body_range()
    }
    /// Shared, lazily parsed Markdown with ranges into this snapshot's complete source.
    pub fn markdown(&self) -> &Markdown {
        self.markdown
            .get_or_init(|| Markdown::parse_body(self.body(), self.body_range().start))
    }
    pub fn attachments(&self) -> &[Result<crate::Attachment, String>] {
        &self.doc.attachments
    }

    pub fn relative_path(&self) -> &Path {
        &self.path
    }
    pub fn digest(&self) -> [u8; 32] {
        self.digest
    }
}

impl Library {
    /// Initialize a fresh path under an existing directory, including an empty Inbox.
    pub fn create(path: impl AsRef<Path>) -> Result<Self, Error> {
        let path = path.as_ref();
        let name = path
            .file_name()
            .ok_or_else(|| Error::invalid(Some(path), "expected a new library directory name"))?;
        let parent_path = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty());
        let parent = Directory::open(parent_path.unwrap_or_else(|| Path::new(".")))?;
        if parent.exists(name)? {
            return Err(Error::conflict(format!(
                "{} already exists",
                parent.path.join(name).display()
            )));
        }
        let id = random_hex_id()?;
        let inbox_folder = allocate_short_id(|_| false)?;
        let templates_folder = allocate_short_id(|id| id == inbox_folder)?;
        let inbox_note = allocate_short_id(|_| false)?;
        let companion = Companion::new_bytes(&id, &inbox_folder, &templates_folder, &inbox_note);
        let document = Document::new_source(&inbox_note, "Inbox", &inbox_folder, &now()?, "");
        let staged_name = format!(".mn-{id}.init");
        let staged = parent.mkdir(&staged_name)?;
        let notes = staged.mkdir("notes")?;
        let guard = staged.lock(true)?;
        staged.write_new("library.json".as_ref(), &companion, None)?;
        notes.write_new(format!("inbox--{inbox_note}.md").as_ref(), &document, None)?;
        notes.sync()?;
        staged.sync()?;
        parent.sync()?;
        parent.rename_absent(staged_name.as_ref(), name)?;
        parent.sync()?;
        drop(guard);
        Self::open(parent.path.join(name))
    }

    /// Find library companions one level below an explicit directory, without recovery.
    pub fn discover(parent: impl AsRef<Path>) -> Result<LibraryDiscovery, Error> {
        let parent = Directory::open(parent.as_ref())?;
        let mut result = LibraryDiscovery {
            libraries: Vec::new(),
            issues: Vec::new(),
        };
        for (name, kind) in parent.entries()? {
            if kind != FileType::Directory || is_stage(&name, ".init") || is_stage(&name, ".new") {
                continue;
            }
            let candidate = (|| {
                let root = parent.child(name)?;
                if !root.exists(OsStr::new("library.json"))? {
                    return Ok(None);
                }
                let companion = read_companion(&root)?;
                root.child("notes")?;
                Ok(Some(LibraryLocation {
                    id: companion.id,
                    path: root.path,
                }))
            })();
            match candidate {
                Ok(Some(library)) => result.libraries.push(library),
                Ok(None) => (),
                Err(error) => result.issues.push(error),
            }
        }
        Ok(result)
    }

    /// Open a format-v1 library and validate its Inbox before returning a handle.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        let library = Self::at_path(path.as_ref())?;
        library.inbox()?;
        Ok(library)
    }

    fn at_path(path: &Path) -> Result<Self, Error> {
        let root = Directory::open(path)?;
        let companion = read_companion(&root)?;
        Ok(Self {
            revision_limit: DEFAULT_REVISION_LIMIT.get(),
            scope: Scope {
                path: root.path.clone(),
                directory: root.identity()?,
                id: companion.id,
            },
        })
    }

    pub fn id(&self) -> &str {
        &self.scope.id
    }

    pub fn path(&self) -> &Path {
        &self.scope.path
    }

    pub fn same_local_library(&self, other: &Self) -> bool {
        self.scope == other.scope
    }

    /// Open a destination for an in-process switch with the same run options.
    pub fn open_for_switch(&self, path: impl AsRef<Path>) -> Result<Self, Error> {
        let mut destination = Self::open(path)?;
        destination.revision_limit = self.revision_limit;
        Ok(destination)
    }

    /// Apply a per-note revision limit to future commits through this handle.
    pub fn with_revision_limit(mut self, limit: NonZeroUsize) -> Self {
        self.revision_limit = limit.get();
        self
    }

    pub fn inbox(&self) -> Result<Note, Error> {
        let (_root, _guard, companion, mut inventory) = self.scan(false)?;
        Ok(self.snapshot(inventory.inbox(&companion)?))
    }

    /// Quick capture to the configured note or Inbox.
    pub fn capture(&self, text: &str) -> Result<Note, Error> {
        self.capture_to(
            CaptureRequest {
                destination: CaptureDestination::Quick,
                text,
                clipboard: None,
            },
            None,
        )
        .map(|captured| captured.note)
    }

    /// Read by full ID, unique ID prefix or absolute virtual path to an ordinary note.
    pub fn read_note(&self, target: &str) -> Result<Note, Error> {
        let (_root, _guard, companion, mut inventory) = self.scan(false)?;
        let entry = if target.starts_with('/') {
            let index = capture::ordinary_note(&inventory, &companion, target)?;
            let id = &inventory.active[index].doc.id;
            inventory.lookup_index(id, &companion)?;
            inventory.active.swap_remove(index)
        } else {
            inventory.lookup(target, &companion)?
        };
        Ok(self.snapshot(entry))
    }

    /// Poll an open buffer for changed bytes or a moved source. An unchanged
    /// path is only a display hint. Writes still validate the entire inventory.
    pub fn poll_note(&self, base: &Note) -> Result<Option<Note>, Error> {
        if self.scope != base.scope {
            return Err(Error::conflict("note belongs to another library"));
        }
        let (root, _guard, companion) = self.locked_companion(false)?;
        if companion.folders.contains_key(base.folder())
            && !companion.retired.contains(base.id())
            && root
                .read_active(&base.path)
                .is_ok_and(|bytes| bytes == base.source().as_bytes())
        {
            return Ok(None);
        }
        let mut inventory = Inventory::load(&root, &companion, false)?;
        Ok(Some(
            self.snapshot(inventory.lookup(base.id(), &companion)?),
        ))
    }

    /// List active note snapshots in full ID order.
    pub fn list_notes(&self) -> Result<Vec<Note>, Error> {
        let (_root, _guard, companion, mut inventory) = self.scan(false)?;
        inventory.validate_ids(&companion)?;
        inventory
            .active
            .sort_by(|left, right| left.doc.id.cmp(&right.doc.id));
        Ok(inventory
            .active
            .into_iter()
            .map(|entry| self.snapshot(entry))
            .collect())
    }

    /// Create a note in an existing folder. An omitted folder selects Inbox.
    pub fn create_note(
        &self,
        title: &str,
        folder: Option<&str>,
        body: &str,
    ) -> Result<Note, Error> {
        self.create_note_checked(title, folder, body, None, |_| Ok(()))
    }

    fn create_note_checked(
        &self,
        title: &str,
        folder: Option<&str>,
        body: &str,
        reserved: Option<&str>,
        prepare: impl FnOnce(&str) -> Result<(), Error>,
    ) -> Result<Note, Error> {
        let (root, _guard, companion, inventory) = self.scan(true)?;
        let folder = match folder {
            Some(target) => companion.resolve_folder(target)?,
            None => &companion.inbox_folder,
        };
        self.publish_new_note(
            &root,
            &companion,
            inventory,
            NewDocument {
                title,
                folder,
                body,
                timestamp: &now()?,
                source: None,
            },
            reserved,
            prepare,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn publish_new_note(
        &self,
        root: &Directory,
        companion: &Companion,
        mut inventory: Inventory,
        new: NewDocument<'_>,
        reserved: Option<&str>,
        prepare: impl FnOnce(&str) -> Result<(), Error>,
    ) -> Result<Note, Error> {
        let NewDocument {
            title,
            folder,
            body,
            timestamp,
            source,
        } = new;
        let key = name_key(title).map_err(|detail| Error::invalid(None, detail))?;
        inventory.check_title(companion, folder, &key, None)?;
        inventory.reserve_retained(root)?;
        let id = match reserved {
            Some(id) if inventory.reserves(id, companion) => {
                return Err(Error::conflict("pending note ID is already reserved"));
            }
            Some(id) => id.to_owned(),
            None => allocate_short_id(|id| inventory.reserves(id, companion))?,
        };
        let path = PathBuf::from(root.new_note_path(title, &id)?);
        let absolute = root.path.join(&path);
        let doc = match source {
            Some(source) => source.copy_source(&absolute, &id, title, body, folder, timestamp)?,
            None => Document::parse(
                &absolute,
                Document::new_source(&id, title, folder, timestamp, body),
            )?,
        };
        if doc.id != id || doc.folder != folder || doc.title != title || doc.body() != body {
            return Err(Error::invalid(
                Some(&path),
                "new note failed round-trip validation",
            ));
        }
        // Only retry a pre-existing filename. Once preparation starts
        // any failure may have left a journal that must be checked first.
        let version = Version {
            path: note_path(&path)?,
            before: None,
            after: doc.clone(),
        };
        prepare(&id)?;
        root.publish(self.id(), vec![version], false, self.revision_limit)?;
        Ok(self.snapshot(Entry { path, doc }))
    }

    /// Keep a competing body as a separate note, leaving the original untouched.
    pub fn copy_draft(&self, base: &Note, body: &str) -> Result<Note, Error> {
        if base.scope != self.scope {
            return Err(Error::conflict("draft belongs to another local library"));
        }
        let title = format!("Draft of {} ({})", base.title(), now()?);
        self.create_note(&title, Some(base.folder()), body)
    }

    /// Apply a title or body edit only while the snapshot's raw digest matches disk.
    pub fn edit_note(&self, base: &Note, edit: NoteEdit<'_>) -> Result<Note, Error> {
        Ok(self.edit_notes(&[(base, edit)])?.notes.remove(0))
    }

    /// The terminal uses this only for an idle save, never an explicit flush.
    pub fn autosave(&self, base: &Note, body: &str) -> Result<Note, Error> {
        self.save_body(base, body, EditMode::Autosave)
    }

    /// Save a prepared source edit with its exact body and normal revision checks.
    pub fn edit_body_exact(&self, base: &Note, body: &str, idle: bool) -> Result<Note, Error> {
        let mode = if idle {
            EditMode::ExactAutosave
        } else {
            EditMode::Exact
        };
        self.save_body(base, body, mode)
    }

    fn save_body(&self, base: &Note, body: &str, mode: EditMode<'_>) -> Result<Note, Error> {
        let (root, _guard, companion, inventory) = self.scan(true)?;
        let edit = NoteEdit {
            title: None,
            body: Some(body),
        };
        let mut change = self.apply_edits(&root, &companion, inventory, &[(base, edit)], mode)?;
        Ok(change.notes.remove(0))
    }

    /// Apply a checked group of edits. Results follow input order. Unchanged
    /// participants are checked but don't acquire new timestamps or history.
    pub fn edit_notes(&self, edits: &[(&Note, NoteEdit<'_>)]) -> Result<ChangeSet, Error> {
        let (root, _guard, companion, inventory) = self.scan(true)?;
        self.apply_edits(&root, &companion, inventory, edits, EditMode::Save)
    }

    fn apply_edits(
        &self,
        root: &Directory,
        companion: &Companion,
        mut inventory: Inventory,
        edits: &[(&Note, NoteEdit<'_>)],
        mode: EditMode<'_>,
    ) -> Result<ChangeSet, Error> {
        // Remove all participants before validating their final titles. This
        // allows swaps while still rejecting duplicate IDs and collisions.
        let mut current = Vec::new();
        for (base, edit) in edits {
            if base.scope != self.scope {
                return Err(Error::conflict(
                    "note snapshot belongs to another local library",
                ));
            }
            let entry = match inventory.lookup(base.id(), companion) {
                Err(Error::Missing { .. }) => {
                    return Err(Error::conflict(format!(
                        "note {} disappeared or occurs twice in the edit",
                        base.id()
                    )));
                }
                result => result?,
            };
            if digest(entry.doc.source.as_bytes()) != base.digest {
                return Err(Error::conflict(format!(
                    "{} has changed since it was read",
                    entry.path.display()
                )));
            }
            current.push((entry, *edit));
        }
        self.publish_edits(root, companion, &inventory, current, mode)
    }

    fn publish_edits(
        &self,
        root: &Directory,
        companion: &Companion,
        remaining: &Inventory,
        current: Vec<(Entry, NoteEdit<'_>)>,
        mode: EditMode<'_>,
    ) -> Result<ChangeSet, Error> {
        let targets = matches!(mode, EditMode::Save | EditMode::Autosave).then(|| {
            references::SaveTargets::new(
                remaining,
                current.iter().map(|(entry, edit)| {
                    (
                        entry,
                        edit.title.unwrap_or(&entry.doc.title),
                        edit.body.unwrap_or_else(|| entry.doc.body()),
                    )
                }),
            )
        });
        let bodies: Vec<_> = current
            .iter()
            .map(|(entry, edit)| {
                let body = edit.body.filter(|&body| body != entry.doc.body())?;
                targets.as_ref()?.refresh(body)
            })
            .collect();
        let timestamp = now()?;
        let mut names = std::collections::HashSet::new();
        let mut versions = Vec::new();
        let mut result = Vec::new();
        for ((entry, edit), refreshed) in current.into_iter().zip(bodies) {
            let title = edit.title.unwrap_or(&entry.doc.title);
            let body = refreshed
                .as_deref()
                .or(edit.body)
                .unwrap_or_else(|| entry.doc.body());
            let key = name_key(title).map_err(|detail| Error::invalid(None, detail))?;
            remaining.check_title(companion, &entry.doc.folder, &key, Some(&entry.doc.id))?;
            if !names.insert((entry.doc.folder.clone(), key)) {
                return Err(Error::conflict("duplicate folder-local title in edit"));
            }
            if title == entry.doc.title && body == entry.doc.body() {
                result.push(self.snapshot(entry));
                continue;
            }
            let doc = entry
                .doc
                .edit(&root.path.join(&entry.path), title, body, &timestamp)?;
            versions.push(Version {
                path: note_path(&entry.path)?,
                before: Some(entry.doc),
                after: doc.clone(),
            });
            result.push(self.snapshot(Entry {
                path: entry.path,
                doc,
            }));
        }
        let operation = if versions.is_empty() {
            None
        } else if let EditMode::Repair(companion) = mode {
            Some(self.publish_repair(root, remaining, companion, versions)?)
        } else {
            Some(root.publish(
                self.id(),
                versions,
                matches!(mode, EditMode::Autosave | EditMode::ExactAutosave),
                self.revision_limit,
            )?)
        };
        Ok(ChangeSet {
            notes: result,
            operation,
        })
    }

    fn snapshot(&self, entry: Entry) -> Note {
        Note {
            scope: self.scope.clone(),
            path: entry.path,
            digest: digest(entry.doc.source.as_bytes()),
            doc: entry.doc,
            markdown: OnceLock::new(),
        }
    }

    fn scan(&self, write: bool) -> Result<(Directory, File, Companion, Inventory), Error> {
        let (root, guard, companion) = self.locked_companion(write)?;
        let inventory = Inventory::load(&root, &companion, write)?;
        Ok((root, guard, companion, inventory))
    }

    fn locked_companion(&self, write: bool) -> Result<(Directory, File, Companion), Error> {
        let root = Directory::open(&self.scope.path)?;
        if root.identity()? != self.scope.directory {
            return Err(Error::conflict(
                "library directory has changed since it was opened",
            ));
        }
        let mut guard = root.lock(write)?;
        // Do not upgrade a shared lock in place. Another reader may also
        // have seen pending work. Recheck under exclusive access.
        let recover = write || root.has_pending()?;
        if recover && !write {
            drop(guard);
            guard = root.lock(true)?;
        }
        let mut companion = read_companion(&root)?;
        if companion.id != self.scope.id {
            return Err(Error::conflict(
                "library identity has changed since it was opened",
            ));
        }
        if recover {
            root.recover(&companion.id)?;
            companion = read_companion(&root)?;
            if companion.id != self.scope.id {
                return Err(Error::conflict("library identity changed during recovery"));
            }
        }
        Ok((root, guard, companion))
    }
}

pub(crate) fn read_companion(root: &Directory) -> Result<Companion, Error> {
    root.check_restore()?;
    let path = Path::new("library.json");
    Companion::parse(&root.path.join(path), root.read(path.as_os_str())?)
}

fn now() -> Result<String, Error> {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .map_err(|error| Error::invalid(None, format!("cannot encode current time: {error}")))
}

struct NewDocument<'a> {
    title: &'a str,
    folder: &'a str,
    body: &'a str,
    timestamp: &'a str,
    source: Option<&'a Document>,
}

struct Entry {
    path: PathBuf,
    doc: Document,
}

#[derive(Default)]
struct Inventory {
    active: Vec<Entry>,
    trash: Vec<Entry>,
    retained: Vec<Vec<u8>>,
}

impl Inventory {
    fn load(root: &Directory, companion: &Companion, write: bool) -> Result<Self, Error> {
        let mut result = Self::default();
        let notes = root.child("notes")?;
        walk(&notes, Path::new("notes"), &mut |dir, name, path| {
            if path.extension() == Some("md".as_ref()) {
                let doc = Document::parse(&dir.path.join(name), dir.read(name)?)?;
                if !companion.folders.contains_key(&doc.folder) {
                    return Err(Error::invalid(
                        Some(&dir.path.join(name)),
                        "note belongs to a missing folder",
                    ));
                }
                result.active.push(Entry { path, doc });
            }
            Ok(())
        })?;
        if let Some(trash) = root.optional_child("trash")?
            && let Some(notes) = trash.optional_child("notes")?
        {
            walk(&notes, Path::new("trash/notes"), &mut |dir, name, path| {
                if path.extension() == Some("md".as_ref()) {
                    let doc = Document::parse(&dir.path.join(name), dir.read(name)?)?;
                    result.trash.push(Entry { path, doc });
                }
                Ok(())
            })?;
        }
        if write {
            result.validate_ids(companion)?;
        }
        Ok(result)
    }

    // Only allocating a new identity needs a conservative search of old
    // inodes and opaque fields. Normal saves validate history in the store.
    fn reserve_retained(&mut self, root: &Directory) -> Result<(), Error> {
        walk(
            &root.child("notes")?,
            Path::new("notes"),
            &mut |dir, name, _| {
                if is_stage(name, ".old") {
                    self.retained.push(dir.read(name)?);
                }
                Ok(())
            },
        )?;
        if let Some(history) = root.optional_child("history")? {
            walk(&history, Path::new("history"), &mut |dir, name, _| {
                self.retained.push(dir.read(name)?);
                Ok(())
            })?;
        }
        Ok(())
    }

    fn validate_ids(&self, companion: &Companion) -> Result<(), Error> {
        let mut ids = std::collections::HashMap::new();
        for entry in self.active.iter().chain(&self.trash) {
            if let Some(previous) = ids.insert(entry.doc.id.as_str(), &entry.path) {
                return Err(Error::conflict(format!(
                    "duplicate note ID {} in {} and {}",
                    entry.doc.id,
                    previous.display(),
                    entry.path.display()
                )));
            }
            if companion.retired.contains(&entry.doc.id) {
                return Err(Error::conflict(format!(
                    "{} claims retired note ID {}",
                    entry.path.display(),
                    entry.doc.id
                )));
            }
        }
        Ok(())
    }

    fn inbox(&mut self, companion: &Companion) -> Result<Entry, Error> {
        let index = self.inbox_index(companion)?;
        Ok(self.active.swap_remove(index))
    }

    fn inbox_index(&self, companion: &Companion) -> Result<usize, Error> {
        let index = self.lookup_index(&companion.inbox_note, companion)?;
        let entry = &self.active[index];
        if entry.doc.folder != companion.inbox_folder {
            return Err(Error::invalid(
                Some(&entry.path),
                "Inbox note must be in the Inbox folder",
            ));
        }
        Ok(index)
    }

    fn lookup(&mut self, id: &str, companion: &Companion) -> Result<Entry, Error> {
        let index = self.lookup_index(id, companion)?;
        Ok(self.active.swap_remove(index))
    }

    fn lookup_index(&self, id: &str, companion: &Companion) -> Result<usize, Error> {
        if !id.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
            || id.len() > 8
            || !id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            || (id.len() == 8 && !valid_short_id(id))
        {
            return Err(Error::invalid(
                None,
                "expected a full note ID or a nonempty ID prefix",
            ));
        }
        let mut matches = self
            .active
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.doc.id.starts_with(id));
        let (index, selected) = matches
            .next()
            .ok_or_else(|| Error::missing(format!("no active note matches {id:?}")))?;
        if let Some((_, other)) = matches.next() {
            let paths = std::iter::once(selected)
                .chain(std::iter::once(other))
                .chain(matches.map(|(_, entry)| entry))
                .map(|entry| format!("{} ({})", entry.doc.id, entry.path.display()))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(Error::conflict(format!(
                "ambiguous note ID {id:?}: {paths}"
            )));
        }
        if let Some(trashed) = self
            .trash
            .iter()
            .find(|entry| entry.doc.id == selected.doc.id)
        {
            return Err(Error::conflict(format!(
                "duplicate note ID {} in {} and {}",
                selected.doc.id,
                selected.path.display(),
                trashed.path.display()
            )));
        }
        if companion.retired.contains(&selected.doc.id) {
            return Err(Error::conflict(format!(
                "{} claims retired note ID {}",
                selected.path.display(),
                selected.doc.id
            )));
        }
        Ok(index)
    }

    fn check_title(
        &self,
        companion: &Companion,
        folder: &str,
        key: &str,
        source: Option<&str>,
    ) -> Result<(), Error> {
        let mut matches = self.active.iter().filter(|entry| {
            entry.doc.folder == folder
                && entry.doc.title_key == key
                && Some(entry.doc.id.as_str()) != source
        });
        if let Some(entry) = matches.next() {
            if matches.next().is_some() {
                return Err(Error::conflict(format!(
                    "multiple existing notes claim this title in {:?}; resolve those duplicates first",
                    companion.folder_path(folder)
                )));
            }
            self.lookup_index(&entry.doc.id, companion)?;
            return Err(Error::TitleCollision(Box::new(TitleCollision {
                id: entry.doc.id.clone(),
                folder_path: companion.folder_path(folder),
                title: entry.doc.title.clone(),
                digest: crate::domain::checksum(entry.doc.source.as_bytes()),
                can_merge: !companion.template_folders.contains(folder)
                    && source != Some(companion.inbox_note.as_str()),
            })));
        }
        Ok(())
    }

    fn reserves(&self, id: &str, companion: &Companion) -> bool {
        // Reserve conservatively, including ID-shaped substrings in opaque
        // fields, prose and code. Semantic link scans can narrow this later.
        let contains = |bytes: &[u8]| bytes.windows(id.len()).any(|part| part == id.as_bytes());
        companion.retired.contains(id)
            || contains(&companion.source)
            || self.active.iter().chain(&self.trash).any(|entry| {
                entry.doc.id == id
                    || contains(entry.doc.source.as_bytes())
                    || entry
                        .doc
                        .typed_properties(&companion.property_types)
                        .values()
                        .filter_map(|value| value.as_ref().ok())
                        .any(|value| value.note_ids().any(|target| target == id))
            })
            || self.retained.iter().any(|bytes| contains(bytes))
    }
}

pub(crate) fn is_stage(name: &OsStr, extension: &str) -> bool {
    name.to_str()
        .is_some_and(|name| name.starts_with(".mn-") && name.ends_with(extension))
}

fn walk(
    dir: &Directory,
    relative: &Path,
    visit: &mut impl FnMut(&Directory, &OsStr, PathBuf) -> Result<(), Error>,
) -> Result<(), Error> {
    for (name, kind) in dir.entries()? {
        let path = relative.join(&name);
        if relative.starts_with("notes") && is_stage(&name, ".new") {
            return Err(Error::conflict(format!(
                "pending save at {}; compare the retained and live versions before reopening",
                dir.path.join(name).display()
            )));
        }
        match kind {
            FileType::Directory => walk(&dir.child(&name)?, &path, visit)?,
            FileType::RegularFile => visit(dir, &name, path)?,
            _ => {
                return Err(Error::invalid(
                    Some(&dir.path.join(name)),
                    "expected a regular file or directory",
                ));
            }
        }
    }
    Ok(())
}

impl Directory {
    fn new_note_path(&self, title: &str, id: &str) -> Result<String, Error> {
        let notes = self.child("notes")?;
        let slug = slug(title);
        for sequence in 1..=128 {
            let suffix = if sequence == 1 {
                String::new()
            } else {
                format!("-{sequence}")
            };
            let name = format!("{slug}{suffix}--{id}.md");
            if notes.exists(name.as_ref())? {
                continue;
            }
            return note_path(&Path::new("notes").join(&name));
        }
        Err(Error::conflict(
            "could not find an unused filename for the note",
        ))
    }
}
