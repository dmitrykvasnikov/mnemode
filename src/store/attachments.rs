//! Managed bytes are immutable and can be published before the note refers to them.
use super::{Directory, io_error};
use crate::{
    Error,
    domain::{hex_digest, random_hex_id},
};
use rustix::fs::{self, CWD, Mode, OFlags};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

fn import_source(path: &Path) -> Result<File, Error> {
    let fd = fs::openat(
        CWD,
        path,
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|error| io_error("open attachment source", path, error))?;
    let file = File::from(fd);
    let meta = file
        .metadata()
        .map_err(|error| io_error("inspect attachment source", path, error))?;
    if !meta.is_file() {
        return Err(Error::invalid(
            Some(path),
            "attachment source must be a regular file",
        ));
    }
    Ok(file)
}

pub(crate) struct StagedAttachment {
    files: Directory,
    stage: String,
    pub digest: String,
}

impl StagedAttachment {
    pub fn from_path(root: &Directory, path: &Path) -> Result<Self, Error> {
        let file = import_source(path)?;
        let metadata = || {
            file.metadata()
                .map_err(|error| io_error("inspect attachment source", path, error))
        };
        let before = metadata()?;
        let staged = Self::new(root, &file)?;
        let stamp = |meta: &std::fs::Metadata| {
            (
                meta.len(),
                meta.mtime(),
                meta.mtime_nsec(),
                meta.ctime(),
                meta.ctime_nsec(),
            )
        };
        if stamp(&before) != stamp(&metadata()?) {
            return Err(Error::conflict(format!(
                "attachment source {} changed while copying",
                path.display()
            )));
        }
        Ok(staged)
    }

    pub fn new(root: &Directory, mut source: impl Read) -> Result<Self, Error> {
        let files = root.ensure_child("files")?;
        let stage = format!(".mn-{}.part", random_hex_id()?);
        let (mut output, _) = files.open_regular(
            stage.as_ref(),
            OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY,
        )?;
        let mut staged = Self {
            files,
            stage,
            digest: String::new(),
        };
        let path = staged.files.path.join(&staged.stage);
        io::copy(&mut source, &mut output)
            .map_err(|error| io_error("stage attachment", &path, error))?;
        output
            .sync_all()
            .map_err(|error| io_error("sync staged attachment", &path, error))?;
        staged.digest = staged.files.file_checksum(&staged.stage)?;
        Ok(staged)
    }

    /// Install new bytes or return the digest to recover from Trash.
    pub fn publish(self, root: &Directory) -> Result<Option<String>, Error> {
        let exists = self.files.exists(self.digest.as_ref())?;
        if exists {
            self.compare(&self.files)?;
        }
        if let Some(trash) = root.optional_child("trash")?
            && let Some(files) = trash.optional_child("files")?
            && files.exists(self.digest.as_ref())?
        {
            self.compare(&files)?;
            if exists {
                return Err(Error::conflict(
                    "duplicate managed object in files and Trash",
                ));
            }
            // The note transaction returns the verified Trash object to live storage.
            return Ok(Some(self.digest.clone()));
        }
        if !exists {
            self.files
                .rename_absent(self.stage.as_ref(), self.digest.as_ref())?;
        }
        self.files.sync()?;
        #[cfg(test)]
        super::crash_tests::barrier("attachment-ready");
        Ok(None)
    }

    fn compare(&self, dir: &Directory) -> Result<(), Error> {
        let (staged, _) = self
            .files
            .open_regular(self.stage.as_ref(), OFlags::RDONLY)?;
        let (mut existing, _) = dir.open_regular(self.digest.as_ref(), OFlags::RDONLY)?;
        let path = dir.path.join(&self.digest);
        let mut compared = [0; 8192];
        let mut staged = BufReader::with_capacity(compared.len(), staged);
        let mut hash = Sha256::new();
        let bad = || {
            Error::conflict(format!(
                "managed attachment {} disagrees with the staged bytes",
                path.display()
            ))
        };
        loop {
            let bytes = staged.fill_buf().map_err(|error| {
                io_error(
                    "read staged attachment",
                    &self.files.path.join(&self.stage),
                    error,
                )
            })?;
            if bytes.is_empty() {
                if existing
                    .read(&mut compared[..1])
                    .map_err(|error| io_error("compare attachment", &path, error))?
                    != 0
                    || hex_digest(&hash.finalize().into()) != self.digest
                {
                    return Err(bad());
                }
                return Ok(());
            }
            let part = &mut compared[..bytes.len()];
            if let Err(error) = existing.read_exact(part) {
                return Err(if error.kind() == io::ErrorKind::UnexpectedEof {
                    bad()
                } else {
                    io_error("compare attachment", &path, error)
                });
            }
            if bytes != part {
                return Err(bad());
            }
            hash.update(bytes);
            let count = bytes.len();
            staged.consume(count);
        }
    }
}

impl Drop for StagedAttachment {
    fn drop(&mut self) {
        if self.files.remove(&self.stage, false).is_ok() {
            let _ = self.files.sync();
        }
    }
}

impl Directory {
    pub(crate) fn file_checksum(&self, name: &str) -> Result<String, Error> {
        let (file, _) = self.open_regular(name.as_ref(), OFlags::RDONLY)?;
        file_checksum(file, &self.path.join(name))
    }

    pub(crate) fn attachment_open_copy(
        &self,
        name: &str,
        digest: &str,
        mut source: File,
    ) -> Result<PathBuf, Error> {
        let dir = self.mkdir(&random_hex_id()?)?;
        let path = dir.path.join(name);
        let result = (|| {
            let (mut copy, _) = dir.open_regular(
                name.as_ref(),
                OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY,
            )?;
            io::copy(&mut source, &mut copy)
                .map_err(|error| io_error("prepare attachment copy", &path, error))?;
            if dir.file_checksum(name)? != digest {
                return Err(Error::conflict(format!(
                    "managed attachment {digest} is damaged"
                )));
            }
            Ok(path)
        })();
        if result.is_err() {
            let _ = dir.remove(name, false);
            if let Some(key) = dir.path.file_name().and_then(|name| name.to_str()) {
                let _ = self.remove(key, true);
            }
        }
        result
    }
}

pub(super) fn file_checksum(file: File, path: &Path) -> Result<String, Error> {
    let mut reader = BufReader::new(file);
    let mut hash = Sha256::new();
    loop {
        let bytes = reader
            .fill_buf()
            .map_err(|error| io_error("read attachment", path, error))?;
        if bytes.is_empty() {
            return Ok(hex_digest(&hash.finalize().into()));
        }
        hash.update(bytes);
        let count = bytes.len();
        reader.consume(count);
    }
}

impl Directory {
    pub(crate) fn managed_locations(&self, key: &str) -> Result<(bool, bool), Error> {
        if !crate::domain::valid_digest(key) {
            return Err(Error::invalid(
                None,
                "expected a full lowercase SHA-256 digest",
            ));
        }
        let present = |dir: &Self| {
            dir.optional_child("files")?
                .map_or(Ok(false), |d| d.exists(key.as_ref()))
        };
        Ok((
            present(self)?,
            self.optional_child("trash")?
                .as_ref()
                .map_or(Ok(false), present)?,
        ))
    }

    pub(crate) fn verify_attachment(&self, key: &str) -> Result<(), Error> {
        if self.file_checksum(key)? != key {
            return Err(Error::conflict(format!(
                "damaged managed file {}",
                self.path.join(key).display()
            )));
        }
        Ok(())
    }

    pub(crate) fn backup_attachment(&self, key: &str, backup: &Directory) -> Result<(), Error> {
        let (mut original, _) = self.open_regular(key.as_ref(), OFlags::RDONLY)?;
        let (mut copy, _) =
            backup.open_regular(key.as_ref(), OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY)?;
        let path = backup.path.join(key);
        io::copy(&mut original, &mut copy)
            .map_err(|e| io_error("back up managed file", &path, e))?;
        copy.sync_all()
            .map_err(|e| io_error("sync file backup", &path, e))?;
        backup.verify_attachment(key)
    }
}
