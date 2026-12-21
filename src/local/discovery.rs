use super::{preference_scope, publish_private};
use crate::{
    Error,
    domain::valid_short_id,
    format::companion::CheckedJson,
    store::{Directory, io_error},
};
use rustix::fs::OFlags;
use serde::{Deserialize, Serialize};
use std::{io, path::Path};

const FILE: &str = "discovery.json";
const MAX_RECENTS: usize = 200;
const MAX_QUERIES: usize = 100;

#[derive(Deserialize, Serialize)]
pub(crate) struct DiscoveryHistory {
    format: u8,
    library_id: String,
    pub recents: Vec<Open>,
    pub selections: Vec<Selection>,
    pub queries: Vec<String>,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Open {
    pub id: String,
    pub count: u32,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Selection {
    pub query: String,
    pub id: String,
}

impl DiscoveryHistory {
    fn new(id: &str) -> Self {
        Self {
            format: 1,
            library_id: id.into(),
            recents: Vec::new(),
            selections: Vec::new(),
            queries: Vec::new(),
        }
    }

    pub fn opened(&mut self, id: &str, query: Option<String>) {
        let count = self
            .recents
            .iter()
            .position(|item| item.id == id)
            .map_or(1, |index| {
                self.recents.remove(index).count.saturating_add(1)
            });
        self.recents.insert(
            0,
            Open {
                id: id.into(),
                count,
            },
        );
        self.recents.truncate(MAX_RECENTS);
        if let Some(query) = query {
            self.selections.retain(|entry| entry.query != query);
            self.selections.insert(
                0,
                Selection {
                    query,
                    id: id.into(),
                },
            );
            self.selections.truncate(MAX_QUERIES);
        }
    }

    pub fn searched(&mut self, query: &str) {
        self.queries.retain(|entry| entry != query);
        self.queries.insert(0, query.into());
        self.queries.truncate(MAX_QUERIES);
    }
}

pub(super) fn read(dir: &Directory, id: &str) -> Result<Option<DiscoveryHistory>, Error> {
    let bytes = match dir.read(FILE.as_ref()) {
        Err(error) if error.is_io(io::ErrorKind::NotFound) => return Ok(None),
        result => result?,
    };
    let invalid = || {
        Error::invalid(
            Some(&dir.path.join(FILE)),
            "invalid or unsupported discovery history",
        )
    };
    let CheckedJson(doc) = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    let history: DiscoveryHistory = serde_json::from_value(doc).map_err(|_| invalid())?;
    if history.format != 1
        || history.library_id != id
        || history.recents.len() > MAX_RECENTS
        || history.selections.len() > MAX_QUERIES
        || history.queries.len() > MAX_QUERIES
        || history
            .recents
            .iter()
            .any(|entry| !valid_short_id(&entry.id) || entry.count == 0)
        || history
            .selections
            .iter()
            .any(|entry| !valid_short_id(&entry.id))
    {
        return Err(invalid());
    }
    Ok(Some(history))
}

pub(crate) fn read_history(library: &Path, id: &str) -> Result<DiscoveryHistory, Error> {
    let Some(dir) = preference_scope(library, id, false)? else {
        return Ok(DiscoveryHistory::new(id));
    };
    Ok(read(&dir, id)?.unwrap_or_else(|| DiscoveryHistory::new(id)))
}

pub(crate) fn update_history(
    library: &Path,
    id: &str,
    update: impl FnOnce(&mut DiscoveryHistory),
) -> Result<(), Error> {
    let dir = preference_scope(library, id, true)?.expect("creating a scope returns a directory");
    let (lock, _) = dir.open_regular("discovery.lock".as_ref(), OFlags::CREATE | OFlags::RDWR)?;
    lock.lock()
        .map_err(|error| io_error("lock discovery history", &dir.path, error))?;
    let previous = read(&dir, id)?;
    let replacing = previous.is_some();
    let mut history = previous.unwrap_or_else(|| DiscoveryHistory::new(id));
    update(&mut history);
    let bytes = serde_json::to_vec(&history).expect("history contains serializable fields");
    publish_private(&dir, FILE, &bytes, replacing)
}
