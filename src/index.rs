//! Disposable, library-scoped projections over committed sources.
pub(crate) mod catalog;
mod db;
mod projection;
mod query;
mod references;
mod source;
mod tasks;
#[cfg(test)]
mod tests;

pub use projection::{
    DEFAULT_PREVIEW_LENGTH, Link, LinkTarget, Metadata, NoteData, Section, SourceContext, Task,
};
pub use query::{
    FindOptions, FindResult, SearchHit, SearchPassage, find, has_predicates, with_tag_filter,
};
pub use references::{
    BacklinkSource, Backlinks, LinkOccurrence, LinkStatus, Mention, MissingTopic,
    ReferenceOccurrence, ReferenceQueries, ReferenceSource,
};
pub(crate) use references::{matches_name, word_boundaries};
pub(crate) use tasks::list_tasks;
pub use tasks::{TaskFilter, TaskList, TaskRow, TaskState};

use crate::{
    Error,
    app::read_companion,
    domain::{checksum, name_key, valid_short_id},
    format::{companion::Companion, note::Document},
    local::index_cache,
    store::{Directory, io_error},
};
use db::{Db, Staged};
use projection::SearchText;
use serde::{Deserialize, Serialize};
use source::{Input, Sources};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs::{File, TryLockError},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Missing,
    Current,
    Stale,
    Unavailable,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Current => "current",
            Self::Stale => "stale",
            Self::Unavailable => "unavailable",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NoteKind {
    Active,
    Template,
    Trash,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IndexedNote {
    pub path: PathBuf,
    /// SHA-256 of the entire source. All ranges refer to these exact bytes.
    pub digest: String,
    pub kind: NoteKind,
    /// The note's current virtual path, if its original folder still exists.
    pub folder_path: Option<String>,
    pub data: NoteData,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Issue {
    pub path: PathBuf,
    pub detail: String,
}

#[derive(Debug)]
pub struct Report {
    pub state: State,
    pub complete: bool,
    pub active: usize,
    pub templates: usize,
    pub trash: usize,
    pub files: usize,
    pub pending_recovery: bool,
    pub conflicted_ids: BTreeSet<String>,
    pub issues: Vec<Issue>,
}

#[derive(Debug)]
pub struct Snapshot {
    pub report: Report,
    /// Unique identities in ID order, with ordinary, template and Trash roles.
    pub notes: Vec<IndexedNote>,
    /// Available tags and note counts among the ordinary results of a filter.
    pub facets: Vec<TagFacet>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct TagFacet {
    pub tag: String,
    pub count: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MetadataFilter<'a> {
    pub folder: Option<&'a str>,
    pub tags: &'a [&'a str],
    pub phrase: Option<&'a str>,
}

impl Snapshot {
    /// One row per ordinary source and property referencing the target.
    pub fn property_backlinks<'a>(
        &'a self,
        target: &'a str,
    ) -> impl Iterator<Item = (&'a IndexedNote, &'a str)> {
        self.notes
            .iter()
            .filter(|note| note.kind == NoteKind::Active)
            .flat_map(move |note| {
                let fields: BTreeSet<_> = note
                    .data
                    .property_references()
                    .filter_map(|(name, id)| (id == target).then_some(name))
                    .collect();
                fields.into_iter().map(move |name| (note, name))
            })
    }
}

#[derive(Clone, Copy)]
enum Query<'a> {
    All,
    Phrase(&'a str),
    Filter(MetadataFilter<'a>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Scan,
    Verify,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Progress {
    pub phase: Phase,
    pub files: usize,
}

#[derive(Deserialize, Serialize)]
enum Projection {
    Note(Box<NoteData>),
    Invalid(String),
    Unexpected,
}

struct Record {
    fingerprint: String,
    projection: Projection,
}

type Inventory = BTreeMap<PathBuf, Record>;

impl Record {
    fn project(
        path: &Path,
        fingerprint: String,
        input: Input,
        companion: &Companion,
    ) -> (Self, SearchText) {
        let doc = match input {
            Input::Unexpected => {
                return (
                    Self {
                        fingerprint,
                        projection: Projection::Unexpected,
                    },
                    SearchText::default(),
                );
            }
            Input::Unreadable(detail) => Err(detail.into()),
            Input::Note(bytes) => Document::parse(path, bytes).map_err(|error| {
                // YAML library diagnostics can contain excerpts of the input.
                // Keep path and our own validation details in the default report.
                match error {
                    Error::Invalid { detail, .. } if !detail.starts_with("invalid YAML") => detail,
                    _ => "invalid YAML front matter".into(),
                }
            }),
        };
        let (projection, text) = match doc {
            Ok(doc) => {
                let (data, searchable) =
                    NoteData::project(doc, &companion.property_types, DEFAULT_PREVIEW_LENGTH);
                (Projection::Note(Box::new(data)), searchable)
            }
            Err(detail) => (Projection::Invalid(detail), SearchText::default()),
        };
        (
            Self {
                fingerprint,
                projection,
            },
            text,
        )
    }

    fn note(&self) -> Option<&NoteData> {
        match &self.projection {
            Projection::Note(note) => Some(note),
            Projection::Invalid(_) | Projection::Unexpected => None,
        }
    }
}

/// Compare the cache with disk without creating state or replaying recovery.
pub fn status(path: impl AsRef<Path>) -> Result<Report, Error> {
    inspect(path.as_ref(), false)
}

/// Examine sources and their dependencies without creating state or repairing data.
pub fn doctor(path: impl AsRef<Path>) -> Result<Report, Error> {
    inspect(path.as_ref(), true)
}

pub(crate) use query::validate_query;

pub(crate) fn find_recorded(
    path: &Path,
    text: &str,
    options: FindOptions<'_>,
) -> Result<FindResult, Error> {
    let (result, (root, id)) = query::find_checked(path, text, options, |sources| {
        Ok((sources.root.path.clone(), sources.companion.id.clone()))
    })?;
    crate::local::update_history(&root, &id, |history| history.searched(text))?;
    Ok(result)
}

pub(crate) fn find_in_library(
    path: &Path,
    id: &str,
    directory: (u64, u64),
    text: &str,
    options: FindOptions<'_>,
) -> Result<FindResult, Error> {
    query::find_checked(path, text, options, |sources| {
        if sources.companion.id != id || sources.root.identity()? != directory {
            return Err(Error::conflict("library changed since it was opened"));
        }
        Ok(())
    })
    .map(|(result, ())| result)
}

/// Reconcile sources on open and after changes. A missing cache is created here.
pub fn refresh(path: impl AsRef<Path>) -> Result<Snapshot, Error> {
    update(path.as_ref(), false, Query::All, &mut |_| true)
}

/// Return ordinary notes matching a literal token phrase for index filters.
pub fn search(path: impl AsRef<Path>, phrase: &str) -> Result<Snapshot, Error> {
    update(path.as_ref(), false, Query::Phrase(phrase), &mut |_| true)
}

/// Reconcile and filter ordinary notes by virtual branch, tags and an optional phrase.
pub fn filter(path: impl AsRef<Path>, filter: MetadataFilter<'_>) -> Result<Snapshot, Error> {
    update(path.as_ref(), false, Query::Filter(filter), &mut |_| true)
}

/// Complete tags by normalized prefix within the selected result set.
pub fn complete_tags(
    path: impl AsRef<Path>,
    filter_by: MetadataFilter<'_>,
    prefix: &str,
) -> Result<Snapshot, Error> {
    let prefix = if prefix.trim().is_empty() {
        String::new()
    } else {
        name_key(prefix).map_err(|detail| Error::invalid(None, detail))?
    };
    let mut snapshot = filter(path, filter_by)?;
    snapshot
        .facets
        .retain(|facet| tag_key(&facet.tag).starts_with(&prefix));
    Ok(snapshot)
}

/// Replace the disposable database. Returning false from progress cancels it
/// before publication and preserves the previous cache.
pub fn rebuild(
    path: impl AsRef<Path>,
    mut progress: impl FnMut(Progress) -> bool,
) -> Result<Report, Error> {
    Ok(update(path.as_ref(), true, Query::All, &mut progress)?.report)
}

/// Reconcile an already initialized cache when entering the terminal editor.
pub fn refresh_if_present(path: impl AsRef<Path>) -> Result<(), Error> {
    let path = path.as_ref();
    let root = Directory::open(path)?;
    let companion = read_companion(&root)?;
    if let Some(dir) = index_cache(&root.path, &companion.id, false)?
        && db::present(&dir)?
    {
        refresh(path)?;
    }
    Ok(())
}

fn inspect(path: &Path, health: bool) -> Result<Report, Error> {
    let sources = Sources::open(path, true, || Ok(()))?;
    let cached = (|| -> Result<Option<(String, Inventory)>, Error> {
        let Some(dir) = index_cache(&sources.root.path, &sources.companion.id, false)? else {
            return Ok(None);
        };
        let _lease = db::lease(&dir, false, || Ok(()))?;
        let Some(db) = Db::existing(&dir, &sources.companion.id, false)? else {
            return Ok(None);
        };
        if health {
            db.check()?;
        }
        Ok(Some(db.inventory()?))
    })();
    let (mut state, cached_companion, mut prior, cache_issue) = match cached {
        Ok(Some((digest, records))) => (State::Current, digest, records, None),
        Ok(None) => (State::Missing, String::new(), Inventory::new(), None),
        Err(error) => (
            State::Unavailable,
            String::new(),
            Inventory::new(),
            Some(error),
        ),
    };
    let mut records = Inventory::new();
    let schema_changed = cached_companion != checksum(&sources.companion.source);
    let mut changed = schema_changed;
    let pending = sources.scan(Phase::Scan, &mut |_| true, |path, fingerprint, input| {
        let old = prior
            .remove(&path)
            .filter(|old| old.fingerprint == fingerprint);
        changed |= old.is_none();
        let record = if health || schema_changed {
            Record::project(&path, fingerprint, input, &sources.companion).0
        } else {
            old.unwrap_or_else(|| Record::project(&path, fingerprint, input, &sources.companion).0)
        };
        records.insert(path, record);
        Ok(())
    })?;
    if state == State::Current && (changed || !prior.is_empty() || pending) {
        state = State::Stale;
    }
    let mut snapshot = summarize(&sources.companion, records, state, pending);
    if let Some(error) = cache_issue {
        snapshot.report.issue("index.sqlite", error.to_string());
    }
    if sources.pending {
        snapshot
            .report
            .issue(".mnemode/transactions", "library write recovery is pending");
    }
    if health {
        diagnostics(&sources, &mut snapshot);
    }
    Ok(snapshot.report)
}

fn update(
    path: &Path,
    rebuild: bool,
    query: Query<'_>,
    progress: &mut impl FnMut(Progress) -> bool,
) -> Result<Snapshot, Error> {
    update_with(path, rebuild, progress, read_snapshot(query))
}

fn read_snapshot(
    query: Query<'_>,
) -> impl FnMut(&Sources, &Db, Snapshot) -> Result<Snapshot, Error> + '_ {
    move |sources, db, mut snapshot| {
        let phrase = match query {
            Query::All => None,
            Query::Phrase(phrase) => Some(phrase),
            Query::Filter(filter) => filter.phrase,
        };
        if let Some(phrase) = phrase {
            let matches = db.matches(phrase)?;
            snapshot
                .notes
                .retain(|note| note.kind == NoteKind::Active && matches.contains(&note.path));
        }
        if let Query::Filter(filter) = query {
            apply_filter(&sources.companion, &mut snapshot, filter)?;
        }
        Ok(snapshot)
    }
}

fn update_with<T>(
    path: &Path,
    rebuild: bool,
    progress: &mut impl FnMut(Progress) -> bool,
    mut read: impl FnMut(&Sources, &Db, Snapshot) -> Result<T, Error>,
) -> Result<T, Error> {
    checkpoint(progress, Phase::Scan, 0)?;
    for _ in 0..2 {
        let sources = Sources::open(path, false, || checkpoint(progress, Phase::Scan, 0))?;
        let cache = index_cache(&sources.root.path, &sources.companion.id, true)?
            .expect("creating a cache returns its directory");
        let _lease = db::lease(&cache, true, || checkpoint(progress, Phase::Scan, 0))?;
        let existing = if rebuild {
            None
        } else {
            Db::existing(&cache, &sources.companion.id, true)?
        };
        let staged = existing
            .is_none()
            .then(|| Staged::new(&cache))
            .transpose()?;
        let db = match (existing, &staged) {
            (Some(db), _) => db,
            (None, Some(staged)) => staged.open(&sources.companion.id)?,
            _ => unreachable!("a missing index has a staging database"),
        };
        let outcome = populate(&sources, &db, progress, &mut read)?;
        drop(db);
        if let Some((result, files)) = outcome {
            if let Some(staged) = staged {
                checkpoint(progress, Phase::Verify, files)?;
                staged.publish()?;
            }
            return Ok(result);
        }
    }
    Err(Error::conflict(
        "source files changed during indexing; retry when the library is stable",
    ))
}

fn populate<T>(
    sources: &Sources,
    db: &Db,
    progress: &mut impl FnMut(Progress) -> bool,
    read: &mut impl FnMut(&Sources, &Db, Snapshot) -> Result<T, Error>,
) -> Result<Option<(T, usize)>, Error> {
    let tx = db.result(db.conn.unchecked_transaction())?;
    let (old_companion, mut prior) = db.inventory()?;
    let companion = checksum(&sources.companion.source);
    let companion_changed = companion != old_companion;
    let mut changed = companion_changed;
    let mut records = Inventory::new();
    let pending = sources.scan(Phase::Scan, progress, |path, fingerprint, input| {
        let record = match prior.remove(&path) {
            Some(record) if !companion_changed && record.fingerprint == fingerprint => record,
            _ => {
                changed = true;
                let (record, text) = Record::project(&path, fingerprint, input, &sources.companion);
                db.result(db::upsert(
                    &tx,
                    &path,
                    &record,
                    record.note().map(|note| (note, &text)),
                ))?;
                record
            }
        };
        records.insert(path, record);
        Ok(())
    })?;
    if pending {
        return Err(Error::conflict(
            "pending library recovery; inspect the retained source versions with doctor",
        ));
    }
    changed |= !prior.is_empty();
    for path in prior.keys() {
        db.result(db::remove(&tx, path))?;
    }
    if companion_changed {
        db.result(tx.execute(
            "UPDATE scope SET companion = ?1 WHERE singleton = 1",
            [&companion],
        ))?;
    }
    if changed {
        let mut count = 0;
        let mut same = true;
        let pending = sources.scan(Phase::Verify, progress, |path, fingerprint, _| {
            count += 1;
            same &= records
                .get(&path)
                .is_some_and(|record| record.fingerprint == fingerprint);
            Ok(())
        })?;
        if pending
            || count != records.len()
            || !same
            || sources.root.has_pending()?
            || checksum(&read_companion(&sources.root)?.source) != companion
            || Directory::open(&sources.root.path)?.identity()? != sources.root.identity()?
        {
            return Ok(None);
        }
    }
    let snapshot = summarize(&sources.companion, records, State::Current, false);
    if changed {
        catalog::publish(db, &snapshot)?;
    }
    let files = snapshot.report.files;
    let result = read(sources, db, snapshot)?;
    checkpoint(progress, Phase::Verify, files)?;
    db.result(tx.commit())?;
    Ok(Some((result, files)))
}

fn checkpoint(
    progress: &mut impl FnMut(Progress) -> bool,
    phase: Phase,
    files: usize,
) -> Result<(), Error> {
    if progress(Progress { phase, files }) {
        Ok(())
    } else {
        Err(Error::Cancelled)
    }
}

fn wait_lock(
    file: &File,
    path: &Path,
    exclusive: bool,
    check: &mut impl FnMut() -> Result<(), Error>,
) -> Result<(), Error> {
    loop {
        check()?;
        let locked = if exclusive {
            file.try_lock()
        } else {
            file.try_lock_shared()
        };
        match locked {
            Ok(()) => return Ok(()),
            Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(25)),
            Err(TryLockError::Error(error)) => return Err(io_error("lock", path, error)),
        }
    }
}

fn summarize(companion: &Companion, records: Inventory, state: State, pending: bool) -> Snapshot {
    let mut report = Report {
        state,
        complete: !pending,
        active: 0,
        templates: 0,
        trash: 0,
        files: records.len(),
        pending_recovery: pending,
        conflicted_ids: BTreeSet::new(),
        issues: Vec::new(),
    };
    let mut claims = BTreeMap::<String, Vec<IndexedNote>>::new();
    for (path, record) in records {
        let data = match record.projection {
            Projection::Note(data) => data,
            Projection::Invalid(detail) => {
                if let Some(id) = filename_id(&path)
                    && !companion.retired.contains(id)
                {
                    report.conflicted_ids.insert(id.to_owned());
                }
                report.incomplete(path, detail);
                continue;
            }
            Projection::Unexpected => {
                report.issue(path, "unexpected file in a note directory");
                continue;
            }
        };
        let kind = if path.starts_with("trash/notes") {
            NoteKind::Trash
        } else if companion.template_folders.contains(&data.folder) {
            NoteKind::Template
        } else {
            NoteKind::Active
        };
        claims
            .entry(data.id.clone())
            .or_default()
            .push(IndexedNote {
                path,
                digest: record.fingerprint,
                kind,
                folder_path: companion
                    .folders
                    .contains_key(&data.folder)
                    .then(|| companion.folder_path(&data.folder)),
                data: *data,
            });
    }

    let mut notes = Vec::new();
    for (id, mut group) in claims {
        if group.len() != 1 {
            for note in group {
                report.incomplete(note.path, format!("duplicate note ID {id}"));
            }
            report.conflicted_ids.insert(id);
            continue;
        }
        let note = group.pop().expect("group of one claim");
        if companion.retired.contains(&id) {
            report.incomplete(note.path, format!("claims retired note ID {id}"));
            continue;
        }
        if note.kind != NoteKind::Trash && !companion.folders.contains_key(&note.data.folder) {
            report.incomplete(note.path, "note belongs to a missing folder");
            report.conflicted_ids.insert(id);
            continue;
        }
        if let Some((_, hint)) = note
            .path
            .file_stem()
            .and_then(|name| name.to_str())
            .and_then(|name| name.rsplit_once("--"))
            && valid_short_id(hint)
            && hint != id
        {
            report.issue(
                &note.path,
                format!("filename suggests ID {hint}; header declares {id}"),
            );
        }
        if !note.data.metadata_complete {
            report.complete = false;
        }
        for detail in &note.data.problems {
            report.issue(&note.path, detail);
        }
        match note.kind {
            NoteKind::Active => report.active += 1,
            NoteKind::Template => report.templates += 1,
            NoteKind::Trash => report.trash += 1,
        }
        notes.push(note);
    }
    if !notes.iter().any(|note| {
        note.data.id == companion.inbox_note
            && note.kind == NoteKind::Active
            && note.data.folder == companion.inbox_folder
    }) {
        report.incomplete(
            "library.json",
            "Inbox note is absent, conflicted or outside the Inbox folder",
        );
    }
    let active = notes
        .iter()
        .filter(|note| note.kind != NoteKind::Trash)
        .map(|note| (note.data.id.as_str(), note))
        .collect::<BTreeMap<_, _>>();
    for (id, folder) in &companion.folders {
        if let Some(overview) = &folder.overview
            && !active
                .get(overview.as_str())
                .is_some_and(|note| note.kind == NoteKind::Active && note.data.folder == *id)
        {
            report.incomplete(
                "library.json",
                format!("folder {id} has an invalid overview {overview}"),
            );
        }
        if let Some(default) = &folder.default_template
            && !active
                .get(default.as_str())
                .is_some_and(|note| note.kind == NoteKind::Template)
        {
            report.incomplete(
                "library.json",
                format!("folder {id} has an invalid default template {default}"),
            );
        }
    }
    let mut titles = BTreeMap::new();
    for note in active.values() {
        let key = name_key(&note.data.title).expect("projection contains a validated title");
        if let Some(other) = titles.insert((&note.data.folder, key), &note.path) {
            report.incomplete(
                &note.path,
                format!("folder-local title conflicts with {}", other.display()),
            );
        }
    }
    Snapshot {
        report,
        notes,
        facets: Vec::new(),
    }
}

fn filename_id(path: &Path) -> Option<&str> {
    let stem = path.file_stem()?.to_str()?;
    let id = stem.rsplit_once("--").map_or(stem, |(_, id)| id);
    valid_short_id(id).then_some(id)
}

fn tag_key(tag: &str) -> String {
    name_key(tag).expect("index contains validated tags")
}

fn count_tags<'a>(
    counts: &mut BTreeMap<String, TagFacet>,
    tags: impl IntoIterator<Item = (String, &'a String)>,
) {
    for (key, tag) in tags {
        counts
            .entry(key)
            .or_insert_with(|| TagFacet {
                tag: tag.clone(),
                count: 0,
            })
            .count += 1;
    }
}

fn apply_filter(
    companion: &Companion,
    snapshot: &mut Snapshot,
    filter: MetadataFilter<'_>,
) -> Result<(), Error> {
    let folder = filter
        .folder
        .filter(|folder| *folder != "/")
        .map(|folder| companion.resolve_folder(folder))
        .transpose()?;
    let selected = filter
        .tags
        .iter()
        .map(|tag| name_key(tag).map_err(|detail| Error::invalid(None, detail)))
        .collect::<Result<BTreeSet<_>, _>>()?;
    let mut counts = BTreeMap::<String, TagFacet>::new();
    snapshot.notes.retain(|note| {
        if note.kind != NoteKind::Active
            || folder.is_some_and(|id| {
                !companion
                    .ancestors(&note.data.folder)
                    .any(|ancestor| ancestor == id)
            })
        {
            return false;
        }
        let tags: BTreeMap<_, _> = note
            .data
            .metadata
            .tags
            .iter()
            .map(|tag| (tag_key(tag), tag))
            .collect();
        if !selected.iter().all(|tag| tags.contains_key(tag)) {
            return false;
        }
        count_tags(&mut counts, tags);
        true
    });
    snapshot.facets = counts.into_values().collect();
    Ok(())
}

impl Report {
    fn issue(&mut self, path: impl Into<PathBuf>, detail: impl Into<String>) {
        self.issues.push(Issue {
            path: path.into(),
            detail: detail.into(),
        });
    }

    fn incomplete(&mut self, path: impl Into<PathBuf>, detail: impl Into<String>) {
        self.complete = false;
        self.issue(path, detail);
    }
}

fn diagnostics(sources: &Sources, snapshot: &mut Snapshot) {
    let staging = (|| -> Result<(), Error> {
        let Some(state) = sources.root.optional_child(".mnemode")? else {
            return Ok(());
        };
        for (name, _) in state.entries()? {
            let Some(name) = name.to_str() else { continue };
            if let Some((id, suffix)) = name.split_once('.')
                && crate::domain::valid_library_id(id)
                && matches!(suffix, "building" | "retired")
            {
                snapshot.report.issue(
                    format!(".mnemode/{name}"),
                    "preserved transaction staging. See the interrupted-write recovery guide.",
                );
            }
        }
        Ok(())
    })();
    if let Err(error) = staging {
        snapshot.report.issue(
            ".mnemode",
            format!("cannot inspect transaction staging: {error}"),
        );
    }

    let targets = references::Targets::new(&snapshot.notes, &snapshot.report.conflicted_ids);
    for note in &snapshot.notes {
        let inline = note
            .data
            .links
            .iter()
            .filter_map(|link| match &link.target {
                LinkTarget::Note { id, anchor } => Some((id.as_str(), anchor.as_deref())),
                LinkTarget::Topic(_) => None,
            });
        let related = note
            .data
            .metadata
            .related
            .iter()
            .map(|id| (id.as_str(), None));
        if note.kind != NoteKind::Trash {
            let unresolved: BTreeSet<_> = inline
                .chain(related)
                .chain(note.data.property_references().map(|(_, id)| (id, None)))
                .filter_map(|(id, anchor)| {
                    let (status, _, _) = targets.resolve(id, anchor);
                    matches!(status, LinkStatus::Broken | LinkStatus::Conflicted)
                        .then_some((id, anchor, status))
                })
                .collect();
            for (id, anchor, status) in unresolved {
                let target = match anchor {
                    Some(anchor) => format!("{id}#{anchor}"),
                    None => id.into(),
                };
                let kind = if status == LinkStatus::Conflicted {
                    "conflicted"
                } else {
                    "unresolved"
                };
                snapshot.report.issues.push(Issue {
                    path: note.path.clone(),
                    detail: format!("{kind} note reference {target}"),
                });
            }
        }
    }
    diagnose_attachments(sources, snapshot);
}

fn diagnose_attachments(sources: &Sources, snapshot: &mut Snapshot) {
    use crate::AttachmentStatus;
    let mut assets = BTreeMap::new();
    let mut reported = HashSet::new();
    let mut status = |key: &str| {
        *assets
            .entry(key.to_owned())
            .or_insert_with(|| AttachmentStatus::managed(&sources.root, key))
    };
    for note in &snapshot.notes {
        for digest in &note.data.managed {
            match status(digest) {
                AttachmentStatus::Available => (),
                AttachmentStatus::Trashed if note.kind == NoteKind::Trash => (),
                AttachmentStatus::Trashed => snapshot.report.issue(
                    &note.path,
                    format!(
                        "managed file in Trash. Run attachment restore {} {digest}",
                        note.data.id
                    ),
                ),
                _ if reported.insert(digest.clone()) => snapshot.report.issue(
                    &note.path,
                    format!("missing or damaged managed attachment {digest}"),
                ),
                _ => (),
            }
        }
    }
    // A detached object may be reachable only from one side of a revision.
    // Doctor never replays or judges a partially published history group.
    if !sources.pending {
        let result = sources
            .root
            .all_groups(&sources.companion.id)
            .and_then(|groups| {
                for group in &groups {
                    for key in crate::app::group_pins(group)? {
                        if matches!(
                            status(key),
                            AttachmentStatus::Unavailable | AttachmentStatus::Missing
                        ) && reported.insert(key.to_owned())
                        {
                            snapshot.report.issue(
                                format!("history/{}", group.operation),
                                format!("missing or damaged managed attachment {key}"),
                            );
                        }
                    }
                }
                Ok(())
            });
        if let Err(error) = result {
            snapshot
                .report
                .issue("history", format!("cannot verify attachment pins. {error}"));
        }
    }
}
