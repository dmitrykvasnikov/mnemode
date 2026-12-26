pub(crate) mod attachments;
pub(crate) mod backup;
mod export;
pub(crate) mod history;
pub(crate) mod lifecycle;
pub(crate) mod managed;
mod transaction;

use crate::{Error, domain::digest};
use rustix::fs::{self, AtFlags, CWD, Dir, FileType, Mode, OFlags, RenameFlags};
use std::{
    ffi::{OsStr, OsString},
    fs::{File, Metadata, Permissions},
    io::{self, Read, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{MetadataExt, PermissionsExt},
    },
    path::{Component, Path, PathBuf},
};

/// Resolve directories one component at a time and use relative syscalls on
/// the opened directory. No note filename or directory symlink is followed.
pub(crate) struct Directory {
    pub path: PathBuf,
    file: File,
}

impl Directory {
    pub fn open(path: &Path) -> Result<Self, Error> {
        let path = std::path::absolute(path).map_err(|source| io_error("resolve", path, source))?;
        let mut current = Self {
            path: "/".into(),
            file: fs::openat(CWD, "/", directory_flags(), Mode::empty())
                .map(File::from)
                .map_err(|source| io_error("open directory", Path::new("/"), source))?,
        };
        for component in path.components() {
            match component {
                Component::RootDir | Component::CurDir => (),
                Component::Normal(name) => current = current.child(name)?,
                _ => {
                    return Err(Error::invalid(
                        Some(&path),
                        "parent components are not supported in library paths",
                    ));
                }
            }
        }
        Ok(current)
    }

    pub fn child(&self, name: impl AsRef<OsStr>) -> Result<Self, Error> {
        let name = name.as_ref();
        let path = self.path.join(name);
        let file = fs::openat(&self.file, name, directory_flags(), Mode::empty())
            .map(File::from)
            .map_err(|source| io_error("open directory", &path, source))?;
        Ok(Self { path, file })
    }

    pub fn optional_child(&self, name: &str) -> Result<Option<Self>, Error> {
        match self.child(name) {
            Ok(dir) => Ok(Some(dir)),
            Err(error) if error.is_io(io::ErrorKind::NotFound) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn mkdir(&self, name: &str) -> Result<Self, Error> {
        fs::mkdirat(&self.file, name, Mode::from_bits_truncate(0o700))
            .map_err(|source| io_error("create directory", &self.path.join(name), source))?;
        self.child(name)
    }

    pub fn private_child(&self, name: &str) -> Result<Self, Error> {
        self.ensure_child(name)?.check_private()
    }

    pub fn check_private(self) -> Result<Self, Error> {
        let meta = self
            .file
            .metadata()
            .map_err(|source| io_error("check permissions", &self.path, source))?;
        if meta.mode() & 0o077 != 0 {
            return Err(Error::invalid(
                Some(&self.path),
                "private directory requires mode 0700",
            ));
        }
        Ok(self)
    }

    pub fn swap(&self, left: &OsStr, right: &OsStr) -> Result<(), Error> {
        fs::renameat_with(&self.file, left, &self.file, right, RenameFlags::EXCHANGE)
            .map_err(|source| io_error("exchange", &self.path.join(right), source))
    }

    pub fn identity(&self) -> Result<(u64, u64), Error> {
        let meta = self
            .file
            .metadata()
            .map_err(|source| io_error("inspect directory", &self.path, source))?;
        Ok((meta.dev(), meta.ino()))
    }

    pub fn exists(&self, name: &OsStr) -> Result<bool, Error> {
        match fs::statat(&self.file, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(_) => Ok(true),
            Err(rustix::io::Errno::NOENT) => Ok(false),
            Err(source) => Err(io_error("inspect", &self.path.join(name), source)),
        }
    }

    pub fn entries(&self) -> Result<Vec<(OsString, FileType)>, Error> {
        let mut entries = self.list_entries(false)?;
        entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        Ok(entries)
    }

    /// Unordered hints for cache validation only. Callers must still open
    /// each source without following links and verify the opened file.
    pub fn entry_hints(&self) -> Result<Vec<(OsString, FileType)>, Error> {
        self.list_entries(true)
    }

    fn list_entries(&self, hints: bool) -> Result<Vec<(OsString, FileType)>, Error> {
        let mut entries = Vec::new();
        let dir = Dir::read_from(&self.file)
            .map_err(|source| io_error("list directory", &self.path, source))?;
        for entry in dir {
            let entry = entry.map_err(|source| io_error("list directory", &self.path, source))?;
            let name = OsStr::from_bytes(entry.file_name().to_bytes());
            if !matches!(name.as_bytes(), b"." | b"..") {
                let kind = if hints && entry.file_type() != FileType::Unknown {
                    entry.file_type()
                } else {
                    let stat = fs::statat(&self.file, name, AtFlags::SYMLINK_NOFOLLOW)
                        .map_err(|source| io_error("inspect", &self.path.join(name), source))?;
                    FileType::from_raw_mode(stat.st_mode)
                };
                entries.push((name.to_owned(), kind));
            }
        }
        Ok(entries)
    }

    pub fn lock(&self, write: bool) -> Result<File, Error> {
        let state = self.ensure_child(".mnemode")?;
        let (file, _) = state.open_regular("lock".as_ref(), OFlags::CREATE | OFlags::RDWR)?;
        let result = if write {
            file.lock()
        } else {
            file.lock_shared()
        };
        result.map_err(|source| io_error("lock library", &state.path.join("lock"), source))?;
        if write {
            file.sync_all()
                .map_err(|source| io_error("sync lock file", &state.path.join("lock"), source))?;
            state.sync()?;
        }
        Ok(file)
    }

    pub fn read(&self, name: &OsStr) -> Result<Vec<u8>, Error> {
        self.read_with_meta(name).map(|(bytes, _)| bytes)
    }

    /// Walk a library-relative active note path without following directory links.
    pub fn read_active(&self, path: &Path) -> Result<Vec<u8>, Error> {
        let invalid = || Error::invalid(Some(path), "expected a path under notes");
        let mut parts = path
            .strip_prefix("notes")
            .map_err(|_| invalid())?
            .components();
        let Some(Component::Normal(name)) = parts.next_back() else {
            return Err(invalid());
        };
        let mut dir = self.child("notes")?;
        for component in parts {
            let Component::Normal(folder) = component else {
                return Err(invalid());
            };
            dir = dir.child(folder)?;
        }
        dir.read(name)
    }

    fn read_with_meta(&self, name: &OsStr) -> Result<(Vec<u8>, Metadata), Error> {
        let (mut file, meta) = self.open_regular(name, OFlags::RDONLY)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|source| io_error("read", &self.path.join(name), source))?;
        Ok((bytes, meta))
    }

    pub(crate) fn open_regular(
        &self,
        name: &OsStr,
        flags: OFlags,
    ) -> Result<(File, Metadata), Error> {
        let path = self.path.join(name);
        let file = fs::openat(
            &self.file,
            name,
            flags | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::RUSR | Mode::WUSR,
        )
        .map(File::from)
        .map_err(|source| io_error("open file", &path, source))?;
        let meta = file
            .metadata()
            .map_err(|source| io_error("inspect", &path, source))?;
        if !meta.is_file() || meta.nlink() != 1 {
            return Err(Error::invalid(
                Some(&path),
                "expected a regular file with one name",
            ));
        }
        Ok((file, meta))
    }

    pub fn write_new(
        &self,
        name: &OsStr,
        bytes: &[u8],
        permissions: Option<Permissions>,
    ) -> Result<(), Error> {
        let (mut file, _) =
            self.open_regular(name, OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY)?;
        let path = self.path.join(name);
        #[cfg(test)]
        if crash_tests::DISK_FULL_AT
            .get()
            .is_some_and(|target| name == target)
        {
            file.write_all(&bytes[..bytes.len() / 2]).unwrap();
            return Err(io_error("write", &path, io::ErrorKind::StorageFull));
        }
        file.write_all(bytes)
            .map_err(|source| io_error("write", &path, source))?;
        if let Some(mode) = permissions {
            file.set_permissions(Permissions::from_mode(mode.mode() & 0o777))
                .map_err(|source| io_error("set permissions on", &path, source))?;
        }
        file.sync_all()
            .map_err(|source| io_error("sync file", &path, source))
    }

    pub fn rename_absent(&self, from: &OsStr, to: &OsStr) -> Result<(), Error> {
        fs::renameat_with(&self.file, from, &self.file, to, RenameFlags::NOREPLACE)
            .map_err(|source| io_error("publish to absent path", &self.path.join(to), source))
    }

    fn exchange(
        &self,
        name: &OsStr,
        staged: &OsStr,
        retained: &OsStr,
        base: &[u8; 32],
        proposed: &[u8; 32],
    ) -> Result<(), Error> {
        let destination = self.path.join(name);
        let new_path = self.path.join(staged);
        // Keep the actual displaced inode, including edits through a handle
        // opened before the exchange. A blind rename would lose those edits.
        if let Err(source) =
            fs::renameat_with(&self.file, staged, &self.file, name, RenameFlags::EXCHANGE)
        {
            return Err(io_error(
                "exchange failed, proposal retained at",
                &new_path,
                source,
            ));
        }
        #[cfg(test)]
        crash_tests::barrier("swapped");
        self.sync()?;
        #[cfg(test)]
        crash_tests::barrier("exchanged");
        for (file, expected) in [(staged, base), (name, proposed)] {
            if !matches!(self.read(file), Ok(bytes) if digest(&bytes) == *expected) {
                return Err(Error::conflict(format!(
                    "save conflict between {} and {}; both paths retained for comparison",
                    destination.display(),
                    new_path.display()
                )));
            }
        }
        self.rename_absent(staged, retained)?;
        #[cfg(test)]
        crash_tests::barrier("retaining");
        self.sync()
    }

    pub fn ensure_child(&self, name: &str) -> Result<Self, Error> {
        if let Some(child) = self.optional_child(name)? {
            return Ok(child);
        }
        match self.mkdir(name) {
            Ok(dir) => {
                self.sync()?;
                Ok(dir)
            }
            Err(error) if error.is_io(io::ErrorKind::AlreadyExists) => self.child(name),
            Err(error) => Err(error),
        }
    }

    pub fn remove(&self, name: &str, directory: bool) -> Result<(), Error> {
        let flags = if directory {
            AtFlags::REMOVEDIR
        } else {
            AtFlags::empty()
        };
        fs::unlinkat(&self.file, name, flags)
            .map_err(|source| io_error("remove retired entry", &self.path.join(name), source))
    }

    pub fn sync(&self) -> Result<(), Error> {
        self.file
            .sync_all()
            .map_err(|source| io_error("sync directory", &self.path, source))
    }
}

fn directory_flags() -> OFlags {
    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC
}

pub(crate) fn io_error(action: &'static str, path: &Path, source: impl Into<io::Error>) -> Error {
    Error::Io {
        action,
        path: path.into(),
        source: source.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::random_hex_id;

    #[test]
    fn exchange_retains_a_write_that_arrived_after_the_base_check() {
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        let temp = Directory::open(&std::env::temp_dir()).unwrap();
        let sandbox = temp
            .mkdir(&format!("mnemode-exchange-{}", random_hex_id().unwrap()))
            .unwrap();
        let _cleanup = Cleanup(sandbox.path.clone());
        let target = OsStr::new("note--a1b2c3d4.md");
        let stage = OsStr::new(".mn-test-a1b2c3d4.new");
        let retained = OsStr::new(".mn-test-a1b2c3d4.old");
        let original = "Исходный текст".as_bytes();
        let proposal = "Новый текст".as_bytes();
        let external = "Внешнее изменение".as_bytes();
        sandbox.write_new(target, original, None).unwrap();
        sandbox.write_new(stage, proposal, None).unwrap();
        std::fs::write(sandbox.path.join(target), external).unwrap();

        let error = sandbox.exchange(
            target,
            stage,
            retained,
            &digest(original),
            &digest(proposal),
        );
        assert!(matches!(error, Err(Error::Conflict { .. })));
        assert_eq!(sandbox.read(stage).unwrap(), external);
        assert_eq!(sandbox.read(target).unwrap(), proposal);
        assert!(!sandbox.exists(retained).unwrap());
    }
}

#[cfg(test)]
mod crash_tests;
