use super::{Phase, Progress, checkpoint};
use crate::{
    Error,
    app::{is_stage, read_companion},
    domain::checksum,
    format::companion::Companion,
    store::{Directory, io_error},
};
use rustix::fs::{FileType, OFlags};
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
};

pub(super) struct Sources {
    pub root: Directory,
    pub companion: Companion,
    pub pending: bool,
    _lease: Option<File>,
}

pub(super) enum Input {
    Note(Vec<u8>),
    Unreadable(&'static str),
    Unexpected,
}

impl Sources {
    pub fn open(
        path: &Path,
        read_only: bool,
        mut check: impl FnMut() -> Result<(), Error>,
    ) -> Result<Self, Error> {
        let root = Directory::open(path)?;
        let initial_id = read_companion(&root)?.id;
        let mut lease = if read_only {
            root.optional_child(".mnemode")?
                .map(
                    |dir| match dir.open_regular("lock".as_ref(), OFlags::RDONLY) {
                        Ok((lock, _)) => Ok(Some(lock)),
                        Err(error) if error.is_io(io::ErrorKind::NotFound) => Ok(None),
                        Err(error) => Err(error),
                    },
                )
                .transpose()?
                .flatten()
        } else {
            let dir = root.ensure_child(".mnemode")?;
            Some(
                dir.open_regular("lock".as_ref(), OFlags::RDWR | OFlags::CREATE)?
                    .0,
            )
        };
        let lock_path = root.path.join(".mnemode/lock");
        if let Some(lock) = &lease {
            super::wait_lock(lock, &lock_path, false, &mut check)?;
        }
        let mut pending = root.has_pending()?;
        if !read_only
            && pending
            && let Some(lock) = &mut lease
        {
            lock.unlock()
                .map_err(|error| io_error("unlock library", &lock_path, error))?;
            super::wait_lock(lock, &lock_path, true, &mut check)?;
        }
        let mut companion = read_companion(&root)?;
        if companion.id != initial_id {
            return Err(Error::conflict("library identity changed during open"));
        }
        if !read_only && pending {
            root.recover(&companion.id)?;
            companion = read_companion(&root)?;
            if companion.id != initial_id {
                return Err(Error::conflict("library identity changed during recovery"));
            }
            pending = false;
        }

        Ok(Self {
            root,
            companion,
            pending,
            _lease: lease,
        })
    }

    pub fn scan(
        &self,
        phase: Phase,
        progress: &mut impl FnMut(Progress) -> bool,
        mut visit: impl FnMut(PathBuf, String, Input) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        let mut files = 0;
        checkpoint(progress, phase, 0)?;
        let mut walk = Walk {
            files: &mut files,
            pending: self.pending,
            phase,
            progress,
            visit: &mut visit,
        };
        walk.directory(self.root.child("notes"), Path::new("notes"))?;
        match self.root.optional_child("trash") {
            Ok(Some(trash)) => match trash.optional_child("notes") {
                Ok(Some(notes)) => walk.directory(Ok(notes), Path::new("trash/notes"))?,
                Ok(None) => (),
                Err(_) => walk.entry(
                    Path::new("trash/notes").into(),
                    Input::Unreadable("cannot open Trash notes"),
                )?,
            },
            Ok(None) => (),
            Err(_) => walk.entry(
                Path::new("trash").into(),
                Input::Unreadable("cannot open Trash"),
            )?,
        }
        Ok(walk.pending)
    }
}

struct Walk<'a, P, V> {
    files: &'a mut usize,
    pending: bool,
    phase: Phase,
    progress: &'a mut P,
    visit: &'a mut V,
}

impl<P, V> Walk<'_, P, V>
where
    P: FnMut(Progress) -> bool,
    V: FnMut(PathBuf, String, Input) -> Result<(), Error>,
{
    fn directory(&mut self, dir: Result<Directory, Error>, path: &Path) -> Result<(), Error> {
        let Ok(dir) = dir else {
            return self.entry(path.into(), Input::Unreadable("cannot open note directory"));
        };
        let Ok(entries) = dir.entries() else {
            return self.entry(path.into(), Input::Unreadable("cannot list note directory"));
        };
        for (name, kind) in entries {
            let path = path.join(&name);
            if path.starts_with("notes") && is_stage(&name, ".new") {
                self.pending = true;
                self.entry(path, Input::Unreadable("pending save staging file"))?;
            } else if kind == FileType::Directory {
                self.directory(dir.child(name), &path)?;
            } else if path.extension().is_some_and(|ext| ext == "md") {
                let bytes = if kind == FileType::RegularFile {
                    dir.read(&name)
                        .map_err(|_| "cannot read a regular note file with one name")
                } else {
                    Err("expected a regular note file")
                };
                let input = match bytes {
                    Ok(bytes) => Input::Note(bytes),
                    Err(detail) => Input::Unreadable(detail),
                };
                self.entry(path, input)?;
            } else if !is_stage(&name, ".old") && !is_stage(&name, ".part") {
                self.entry(path, Input::Unexpected)?;
            }
        }
        Ok(())
    }

    fn entry(&mut self, path: PathBuf, input: Input) -> Result<(), Error> {
        *self.files += 1;
        checkpoint(self.progress, self.phase, *self.files)?;
        let fingerprint = match &input {
            Input::Note(bytes) => checksum(bytes),
            Input::Unreadable(detail) => format!("!{detail}"),
            Input::Unexpected => "!unexpected".into(),
        };
        (self.visit)(path, fingerprint, input)
    }
}
