//! Only per-library data is eligible. A restored scope never replaces a
//! registry mapping, including one left by a previous copy at the same path.
use super::{
    cache_home, discovery, private_root, registry_key, scratch, settings, state_home,
    validated_checkpoint,
};
use crate::{
    Error,
    domain::random_hex_id,
    format::note::Document,
    store::{Directory, backup::BackupFile, io_error},
};
use std::path::{Path, PathBuf};

pub(crate) fn validate(dir: &Directory, id: &str, files: &[BackupFile]) -> Result<(), Error> {
    settings::check_local(dir, id)?;
    discovery::read(dir, id)?;
    scratch::read_text(dir)?;
    scratch::read_conversion(dir)?;
    for name in ["related-add", "related-remove", "terminal-tabs"] {
        if dir.exists(name.as_ref())?
            && !matches!(dir.read(name.as_ref())?.as_slice(), b"yes\n" | b"no\n")
        {
            return Err(Error::invalid(
                Some(&dir.path.join(name)),
                "expected yes or no",
            ));
        }
    }
    for file in files {
        let Some(path) = file.path.strip_prefix("private/") else {
            continue;
        };
        match path.split('/').collect::<Vec<_>>().as_slice() {
            ["drafts", session, note, name] => {
                let data = dir.child("drafts")?.child(session)?.child(note)?;
                if *name == "draft.json" {
                    validated_checkpoint(&data, id, session, note)?;
                } else if !data.exists("draft.json".as_ref())? {
                    return Err(Error::invalid(Some(&data.path), "missing draft.json"));
                }
            }
            ["external-edits", session, name] => {
                let edit = dir.child("external-edits")?.child(session)?;
                if *name == "base.md" {
                    Document::parse(&edit.path.join(name), edit.read("base.md".as_ref())?)?;
                    std::str::from_utf8(&edit.read("Note body.md".as_ref())?).map_err(|_| {
                        Error::invalid(Some(&edit.path), "expected UTF-8 editor body")
                    })?;
                } else if !edit.exists("base.md".as_ref())? {
                    return Err(Error::invalid(Some(&edit.path), "missing editor base.md"));
                }
            }
            _ => (),
        }
    }
    Ok(())
}

/// Keep staged directories out of private storage, especially the index
/// directory, which can be replaced wholesale on a later rebuild.
pub(crate) fn destination(path: &Path) -> Result<PathBuf, Error> {
    let path = std::path::absolute(path).map_err(|e| io_error("resolve destination", path, e))?;
    for home in [
        state_home().ok(),
        cache_home(),
        settings::config_base().ok(),
    ]
    .into_iter()
    .flatten()
    {
        let local = home.join("mnemode");
        if local.starts_with(&path) || path.starts_with(local) {
            return Err(Error::invalid(
                Some(&path),
                "choose a destination outside private state, settings and cache directories",
            ));
        }
    }
    Ok(path)
}

pub(crate) struct RestoreScope {
    pub dir: Directory,
    registry: Directory,
    key: String,
    temp: String,
}

impl RestoreScope {
    pub fn new(destination: &Path, id: &str, archive: &Path) -> Result<Self, Error> {
        let base = state_home()?;
        let cache = cache_home().ok_or_else(|| {
            Error::invalid(None, "set XDG_CACHE_HOME or HOME to rebuild the index")
        })?;
        for home in [&base, &cache] {
            let path = home.join("mnemode");
            if path.starts_with(archive) {
                return Err(Error::invalid(
                    Some(&path),
                    "keep private directories outside the archive",
                ));
            }
        }
        private_root(&cache, Some(destination), true)?;
        let state = private_root(&base, Some(destination), true)?.expect("creating state");
        let registry = state.private_child("registry")?;
        let key = registry_key(destination, id);
        if registry.exists(key.as_ref())? {
            return Err(Error::conflict(
                "private state already exists for this path and library ID. Restore to a new path",
            ));
        }
        let scope = random_hex_id()?;
        let dir = state.mkdir(&scope)?;
        state.sync()?;
        let temp = format!(".{scope}");
        registry.write_new(temp.as_ref(), scope.as_bytes(), None)?;
        Ok(Self {
            dir,
            registry,
            key,
            temp,
        })
    }

    pub fn bind(&self) -> Result<(), Error> {
        self.registry
            .rename_absent(self.temp.as_ref(), self.key.as_ref())?;
        self.registry.sync()
    }
}
