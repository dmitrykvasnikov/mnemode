//! Private state scoped to a canonical library root and library ID.
//! A live editor holds only its private draft session lease.
use crate::{
    Error, Note,
    domain::{checksum, random_hex_id, valid_library_id},
    format::{companion::CheckedJson, note::Document},
    store::{Directory, io_error},
};
pub(crate) mod backup;
mod discovery;
pub mod external;
pub(crate) mod scratch;
pub mod settings;
pub(crate) use discovery::{read_history, update_history};

use rustix::fs::OFlags;
use serde_json::json;
use std::{
    env,
    fs::{File, TryLockError},
    io,
    os::unix::ffi::OsStrExt,
    path::{Component, Path, PathBuf},
};

fn state_home() -> Result<PathBuf, Error> {
    env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|home| home.join(".local/state"))
        })
        .ok_or_else(|| {
            Error::invalid(
                None,
                "set an absolute XDG_STATE_HOME or HOME for private state",
            )
        })
}

fn drafts_dir(note: &Note) -> Result<Directory, Error> {
    let path = state_home()?;
    let (state, scope) = local_scope(&path, note.library_path(), note.library_id(), true)?
        .expect("creating a scope returns its key");
    state.private_child(&scope)?.private_child("drafts")
}

fn private_root(
    base: &Path,
    library: Option<&Path>,
    create: bool,
) -> Result<Option<Directory>, Error> {
    let path = base.join("mnemode");
    if library.is_some_and(|library| path.starts_with(library) || library.starts_with(&path)) {
        return Err(Error::invalid(
            Some(&path),
            "choose a private directory outside the library",
        ));
    }
    if !create {
        return match Directory::open(&path) {
            Ok(dir) => Ok(Some(dir.check_private()?)),
            Err(error) if error.is_io(io::ErrorKind::NotFound) => Ok(None),
            Err(error) => Err(error),
        };
    }
    let mut parent = Directory::open(Path::new("/"))?;
    for component in path.parent().unwrap().components() {
        match component {
            Component::RootDir | Component::CurDir => (),
            Component::Normal(name) => {
                let name = name
                    .to_str()
                    .ok_or_else(|| Error::invalid(Some(&path), "expected UTF-8 state path"))?;
                parent = parent.ensure_child(name)?;
            }
            _ => return Err(Error::invalid(Some(&path), "unsafe state path")),
        }
    }
    Ok(Some(parent.private_child("mnemode")?))
}

fn scoped_child(dir: &Directory, name: &str, create: bool) -> Result<Option<Directory>, Error> {
    if create {
        Ok(Some(dir.private_child(name)?))
    } else {
        dir.optional_child(name)?
            .map(Directory::check_private)
            .transpose()
    }
}

fn registry_key(library: &Path, id: &str) -> String {
    checksum(&[id.as_bytes(), library.as_os_str().as_bytes()].concat())
}

fn local_scope(
    base: &Path,
    library: &Path,
    id: &str,
    create: bool,
) -> Result<Option<(Directory, String)>, Error> {
    let Some(state) = private_root(base, Some(library), create)? else {
        return Ok(None);
    };
    let Some(registry) = scoped_child(&state, "registry", create)? else {
        return Ok(None);
    };
    // One immutable mapping per canonical root and fixed-width library ID.
    // Racing first opens converge on the first no-replace publication.
    let key = registry_key(library, id);
    if !registry.exists(key.as_ref())? {
        if !create {
            return Ok(None);
        }
        let random = random_hex_id()?;
        let temp = format!(".{random}");
        registry.write_new(temp.as_ref(), random.as_bytes(), None)?;
        match registry.rename_absent(temp.as_ref(), key.as_ref()) {
            Ok(()) => (),
            Err(e) if e.is_io(io::ErrorKind::AlreadyExists) => registry.remove(&temp, false)?,
            Err(e) => return Err(e),
        }
        registry.sync()?;
    }
    let bytes = registry.read(key.as_ref())?;
    let scope = std::str::from_utf8(&bytes)
        .ok()
        .filter(|id| valid_library_id(id))
        .ok_or_else(|| Error::invalid(Some(&registry.path.join(key)), "invalid private scope"))?;
    Ok(Some((state, scope.to_owned())))
}

fn cache_home() -> Option<PathBuf> {
    env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|home| home.join(".cache"))
        })
}

pub(crate) fn index_cache(
    library: &Path,
    id: &str,
    create: bool,
) -> Result<Option<Directory>, Error> {
    let base = cache_home();
    let base = match base {
        Some(base) => base,
        None if !create => return Ok(None),
        None => {
            return Err(Error::invalid(
                None,
                "set an absolute XDG_CACHE_HOME or HOME for the index",
            ));
        }
    };
    let state = match state_home() {
        Ok(state) => state,
        Err(_) if !create => return Ok(None),
        Err(error) => return Err(error),
    };
    let Some((_, scope)) = local_scope(&state, library, id, create)? else {
        return Ok(None);
    };
    match private_root(&base, Some(library), create)? {
        Some(cache) => match scoped_child(&cache, "indexes", create)? {
            Some(indexes) => scoped_child(&indexes, &scope, create),
            None => Ok(None),
        },
        None => Ok(None),
    }
}

#[derive(PartialEq)]
struct Checkpoint {
    base: String,
    proposed: String,
}

impl Checkpoint {
    fn metadata(&self, library: &str, session: &str, id: &str) -> serde_json::Value {
        json!({"format":1, "library_id":library, "session":session, "note_id":id,
            "base":self.base, "proposed":self.proposed})
    }

    fn read(
        dir: &Directory,
        library: &str,
        session: &str,
        id: &str,
    ) -> Result<(Self, Vec<u8>, Vec<u8>), Error> {
        let invalid = || {
            Error::conflict(format!(
                "damaged or foreign draft at {}",
                dir.path.display()
            ))
        };
        let raw = dir.read("draft.json".as_ref())?;
        let CheckedJson(meta) = serde_json::from_slice(&raw).map_err(|_| invalid())?;
        let base = dir.read("base.md".as_ref())?;
        let proposed = dir.read("proposed.md".as_ref())?;
        let saved = Self {
            base: checksum(&base),
            proposed: checksum(&proposed),
        };
        if meta != saved.metadata(library, session, id) {
            return Err(invalid());
        }
        Ok((saved, base, proposed))
    }
}

fn validated_checkpoint(
    data: &Directory,
    library: &str,
    session: &str,
    id: &str,
) -> Result<(Checkpoint, Document), Error> {
    let (saved, base, proposed) = Checkpoint::read(data, library, session, id)?;
    let base = Document::parse(&data.path.join("base.md"), base)?;
    let proposed = Document::parse(&data.path.join("proposed.md"), proposed)?;
    if base.id != id || base.draft_source(proposed.body()) != proposed.source {
        return Err(Error::invalid(
            Some(&data.path),
            "inconsistent draft identity or header",
        ));
    }
    Ok((saved, proposed))
}

/// A session holds at most one protected edit of the selected note.
pub struct DraftSession {
    drafts: Directory,
    dir: Directory,
    _lease: File,
    session: String,
    library: String,
    root: PathBuf,
    id: String,
    saved: Option<Checkpoint>,
}

impl DraftSession {
    /// Claim one abandoned draft, if present. Its body is for review only.
    pub fn open(note: &Note) -> Result<(Self, Option<String>), Error> {
        let drafts = drafts_dir(note)?;
        let library = note.library_id().to_owned();
        let id = note.id().to_owned();
        for (name, _) in drafts.entries()? {
            let Some(session) = name.to_str().filter(|s| valid_library_id(s)) else {
                continue;
            };
            let Some(dir) = drafts.optional_child(session)? else {
                continue;
            };
            if !dir.exists(id.as_ref())? {
                continue;
            }
            let Some(lease) = lease(&dir)? else { continue };
            let Some(data) = dir.optional_child(&id)? else {
                continue;
            };
            let (saved, proposed) = validated_checkpoint(&data, &library, session, &id)?;
            return Ok((
                Self {
                    drafts,
                    dir,
                    _lease: lease,
                    session: session.to_owned(),
                    library,
                    root: note.library_path().into(),
                    id,
                    saved: Some(saved),
                },
                Some(proposed.body().to_owned()),
            ));
        }
        let session = random_hex_id()?;
        let dir = drafts.mkdir(&session)?;
        drafts.sync()?;
        let lease = lease(&dir)?.ok_or_else(|| Error::conflict("draft session already active"))?;
        Ok((
            Self {
                drafts,
                dir,
                _lease: lease,
                session,
                library,
                root: note.library_path().into(),
                id,
                saved: None,
            },
            None,
        ))
    }

    pub fn matches_base(&self, note: &Note) -> bool {
        self.id == note.id()
            && self.library == note.library_id()
            && self.root == note.library_path()
            && self
                .saved
                .as_ref()
                .is_none_or(|saved| saved.base == checksum(note.source().as_bytes()))
    }

    /// Sync the complete checkpoint before exposing it under the note ID.
    pub fn checkpoint(&mut self, note: &Note, body: &str) -> Result<(), Error> {
        if !self.matches_base(note) {
            return Err(Error::conflict(
                "the draft belongs to a different note version",
            ));
        }
        self.verify(&self.id)?;
        let base = note.source().as_bytes();
        let proposed = note.draft_source(body);
        let saved = Checkpoint {
            base: checksum(base),
            proposed: checksum(proposed.as_bytes()),
        };
        let temp = format!(".{}.tmp", random_hex_id()?);
        let staged = self.dir.mkdir(&temp)?;
        staged.write_new("base.md".as_ref(), base, None)?;
        staged.write_new("proposed.md".as_ref(), proposed.as_bytes(), None)?;
        let meta = saved.metadata(&self.library, &self.session, &self.id);
        staged.write_new("draft.json".as_ref(), meta.to_string().as_bytes(), None)?;
        staged.sync()?;
        if self.saved.is_some() {
            self.dir.swap(temp.as_ref(), self.id.as_ref())?;
            self.dir.sync()?;
            self.verify(&temp)?;
            let _ = self.remove_retired(&temp);
        } else {
            self.dir.rename_absent(temp.as_ref(), self.id.as_ref())?;
            self.dir.sync()?;
        }
        self.saved = Some(saved);
        Ok(())
    }

    /// Revalidate the checkpoint before relying on it across an exit.
    pub fn verify_checkpoint(&self) -> Result<(), Error> {
        if self.saved.is_none() {
            return Err(Error::conflict("no checkpoint for this edit"));
        }
        self.verify(&self.id)
    }

    /// Retire only the exact checkpoint this session wrote or claimed.
    pub fn clear(&mut self) -> Result<(), Error> {
        if self.saved.is_none() {
            return Ok(());
        }
        self.verify(&self.id)?;
        let retired = format!(".{}.retired", random_hex_id()?);
        self.dir.rename_absent(self.id.as_ref(), retired.as_ref())?;
        self.dir.sync()?;
        self.verify(&retired)?;
        self.saved = None;
        self.remove_retired(&retired)
    }

    fn verify(&self, name: &str) -> Result<(), Error> {
        if let Some(expected) = &self.saved {
            let dir = self.dir.child(name)?;
            let (actual, _, _) = Checkpoint::read(&dir, &self.library, &self.session, &self.id)?;
            if actual != *expected {
                return Err(Error::conflict(format!(
                    "draft changed at {}",
                    dir.path.display()
                )));
            }
        }
        Ok(())
    }

    fn remove_retired(&self, name: &str) -> Result<(), Error> {
        let previous = self.dir.child(name)?;
        for file in ["base.md", "proposed.md", "draft.json"] {
            previous.remove(file, false)?;
        }
        self.dir.remove(name, true)
    }
}

fn lease(dir: &Directory) -> Result<Option<File>, Error> {
    let (file, _) = dir.open_regular("lock".as_ref(), OFlags::CREATE | OFlags::RDWR)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(io_error("lock draft", &dir.path, e)),
    }
}

impl Drop for DraftSession {
    fn drop(&mut self) {
        if self.saved.is_none() && matches!(self.dir.exists(self.id.as_ref()), Ok(false)) {
            let _ = self.dir.remove("lock", false);
            let _ = self.drafts.remove(&self.session, true);
        }
    }
}

pub(crate) fn preference_scope(
    library: &Path,
    id: &str,
    create: bool,
) -> Result<Option<Directory>, Error> {
    let base = match state_home() {
        Ok(base) => base,
        Err(_) if !create => return Ok(None),
        Err(error) => return Err(error),
    };
    let Some((state, key)) = local_scope(&base, library, id, create)? else {
        return Ok(None);
    };
    scoped_child(&state, &key, create)
}

pub(crate) fn read_choice(library: &Path, id: &str, name: &str) -> Result<Option<bool>, Error> {
    let Some(dir) = preference_scope(library, id, false)? else {
        return Ok(None);
    };
    match dir.read(name.as_ref()) {
        Ok(bytes) => match bytes.as_slice() {
            b"yes\n" => Ok(Some(true)),
            b"no\n" => Ok(Some(false)),
            _ => Err(Error::invalid(
                Some(&dir.path.join(name)),
                "expected yes or no",
            )),
        },
        Err(error) if error.is_io(io::ErrorKind::NotFound) => Ok(None),
        Err(error) => Err(error),
    }
}

pub(crate) fn write_choice(
    library: &Path,
    id: &str,
    name: &str,
    choice: bool,
) -> Result<(), Error> {
    let dir = preference_scope(library, id, true)?.expect("creating a scope returns a directory");
    let (lock, _) = dir.open_regular("choices.lock".as_ref(), OFlags::CREATE | OFlags::RDWR)?;
    lock.lock()
        .map_err(|error| io_error("lock choices", &dir.path, error))?;
    let previous = match dir.read(name.as_ref()) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.is_io(io::ErrorKind::NotFound) => None,
        Err(error) => return Err(error),
    };
    let bytes = if choice { b"yes\n".as_slice() } else { b"no\n" };
    if previous.as_deref() == Some(bytes) {
        return Ok(());
    }
    publish_private(&dir, name, bytes, previous.is_some())
}

fn publish_private(
    dir: &Directory,
    name: &str,
    bytes: &[u8],
    replacing: bool,
) -> Result<(), Error> {
    let stage = format!(".{}.stage", random_hex_id()?);
    dir.write_new(stage.as_ref(), bytes, None)?;
    if replacing {
        dir.swap(stage.as_ref(), name.as_ref())?;
        dir.sync()?;
        dir.remove(&stage, false)?;
    } else {
        dir.rename_absent(stage.as_ref(), name.as_ref())?;
    }
    dir.sync()
}
