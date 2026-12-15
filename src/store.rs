use crate::{
    Error,
    domain::{digest, random_hex_id},
};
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
        let mut entries = Vec::new();
        let dir = Dir::read_from(&self.file)
            .map_err(|source| io_error("list directory", &self.path, source))?;
        for entry in dir {
            let entry = entry.map_err(|source| io_error("list directory", &self.path, source))?;
            let name = OsStr::from_bytes(entry.file_name().to_bytes());
            if !matches!(name.as_bytes(), b"." | b"..") {
                let stat = fs::statat(&self.file, name, AtFlags::SYMLINK_NOFOLLOW)
                    .map_err(|source| io_error("inspect", &self.path.join(name), source))?;
                entries.push((name.to_owned(), FileType::from_raw_mode(stat.st_mode)));
            }
        }
        entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        Ok(entries)
    }

    pub fn lock(&self, write: bool) -> Result<File, Error> {
        let state = match self.optional_child(".mnemode")? {
            Some(dir) => dir,
            None => match self.mkdir(".mnemode") {
                Ok(dir) => {
                    self.sync()?;
                    dir
                }
                Err(error) if error.is_io(io::ErrorKind::AlreadyExists) => {
                    self.child(".mnemode")?
                }
                Err(error) => return Err(error),
            },
        };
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
        if let Some(transactions) = state.optional_child("transactions")?
            && !transactions.entries()?.is_empty()
        {
            return Err(Error::conflict(format!(
                "pending transaction in {}; recovery is required",
                transactions.path.display()
            )));
        }
        Ok(file)
    }

    pub fn read(&self, name: &OsStr) -> Result<Vec<u8>, Error> {
        self.read_with_meta(name).map(|(bytes, _)| bytes)
    }

    fn read_with_meta(&self, name: &OsStr) -> Result<(Vec<u8>, Metadata), Error> {
        let (mut file, meta) = self.open_regular(name, OFlags::RDONLY)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|source| io_error("read", &self.path.join(name), source))?;
        Ok((bytes, meta))
    }

    fn open_regular(&self, name: &OsStr, flags: OFlags) -> Result<(File, Metadata), Error> {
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

    pub fn publish_new(&self, name: &OsStr, note_id: &str, bytes: &[u8]) -> Result<(), Error> {
        let staged = format!(".mn-{}-{note_id}.new", random_hex_id()?);
        self.write_new(staged.as_ref(), bytes, None)?;
        self.sync()?;
        if let Err(error) = self.rename_absent(staged.as_ref(), name) {
            self.remove_stage(staged.as_ref())?;
            return Err(error);
        }
        self.sync()
    }

    pub fn replace(
        &self,
        name: &OsStr,
        note_id: &str,
        base: &[u8; 32],
        bytes: &[u8],
    ) -> Result<(), Error> {
        let (current, meta) = self.read_with_meta(name)?;
        if &digest(&current) != base {
            return Err(Error::conflict(format!(
                "{} changed before save",
                self.path.join(name).display()
            )));
        }
        let stem = format!(".mn-{}-{note_id}", random_hex_id()?);
        let staged = format!("{stem}.new");
        let retained = format!("{stem}.old");
        self.write_new(staged.as_ref(), bytes, Some(meta.permissions()))?;
        self.sync()?;
        self.exchange(
            name,
            staged.as_ref(),
            retained.as_ref(),
            base,
            &digest(bytes),
        )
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
        self.sync()?;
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
        self.sync()
    }

    fn remove_stage(&self, name: &OsStr) -> Result<(), Error> {
        fs::unlinkat(&self.file, name, AtFlags::empty()).map_err(|source| {
            io_error("remove unpublished stage", &self.path.join(name), source)
        })?;
        self.sync()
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

fn io_error(action: &'static str, path: &Path, source: impl Into<io::Error>) -> Error {
    Error::Io {
        action,
        path: path.into(),
        source: source.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
