use super::{preference_scope, publish_private};
use crate::{
    Error,
    domain::valid_short_id,
    format::companion::CheckedJson,
    store::{Directory, io_error},
};
use rustix::fs::OFlags;
use serde::{Deserialize, Serialize};
use std::{fs::File, io, path::Path};

const SCRATCH: &str = "scratch.md";
const CONVERSION: &str = "scratch-conversion.json";

#[derive(Deserialize, Serialize)]
pub(crate) struct Conversion {
    pub format: u8,
    pub id: String,
    pub title: String,
    pub digest: String,
}

pub(crate) fn read(path: &Path, id: &str) -> Result<String, Error> {
    match preference_scope(path, id, false)? {
        Some(dir) => read_text(&dir).map(Option::unwrap_or_default),
        None => Ok(String::new()),
    }
}

pub(crate) struct LockedScratch {
    dir: Directory,
    _lock: File,
    previous: Option<String>,
}

impl LockedScratch {
    pub fn open(path: &Path, id: &str, expected: &str) -> Result<Self, Error> {
        let dir = preference_scope(path, id, true)?.expect("creating a scope returns a directory");
        let (lock, _) = dir.open_regular("scratch.lock".as_ref(), OFlags::CREATE | OFlags::RDWR)?;
        lock.lock()
            .map_err(|error| io_error("lock Scratch", &dir.path, error))?;
        let previous = read_text(&dir)?;
        if previous.as_deref().unwrap_or_default() != expected {
            return Err(Error::conflict("Scratch changed in another session"));
        }
        Ok(Self {
            dir,
            _lock: lock,
            previous,
        })
    }

    pub fn save(&self, body: &str) -> Result<(), Error> {
        if self.previous.as_deref().unwrap_or_default() != body {
            publish_private(&self.dir, SCRATCH, body.as_bytes(), self.previous.is_some())?;
        }
        Ok(())
    }

    pub fn conversion(&self) -> Result<Option<Conversion>, Error> {
        read_conversion(&self.dir)
    }

    pub fn prepare(&self, conversion: &Conversion) -> Result<(), Error> {
        let bytes = serde_json::to_vec(conversion).expect("serializable conversion fields");
        publish_private(&self.dir, CONVERSION, &bytes, false)
    }

    pub fn retire_conversion(&self) -> Result<(), Error> {
        self.dir.remove(CONVERSION, false)?;
        self.dir.sync()
    }
}

pub(super) fn read_conversion(dir: &Directory) -> Result<Option<Conversion>, Error> {
    let bytes = match dir.read(CONVERSION.as_ref()) {
        Err(error) if error.is_io(io::ErrorKind::NotFound) => return Ok(None),
        result => result?,
    };
    let invalid = || {
        Error::invalid(
            Some(&dir.path.join(CONVERSION)),
            "invalid Scratch conversion record",
        )
    };
    let CheckedJson(doc) = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    let conversion: Conversion = serde_json::from_value(doc).map_err(|_| invalid())?;
    if conversion.format != 1
        || !valid_short_id(&conversion.id)
        || conversion.digest.len() != 64
        || !conversion
            .digest
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(invalid());
    }
    Ok(Some(conversion))
}

pub(super) fn read_text(dir: &Directory) -> Result<Option<String>, Error> {
    match dir.read(SCRATCH.as_ref()) {
        Err(error) if error.is_io(io::ErrorKind::NotFound) => Ok(None),
        result => String::from_utf8(result?)
            .map(Some)
            .map_err(|_| Error::invalid(Some(&dir.path.join(SCRATCH)), "expected UTF-8 Scratch")),
    }
}
