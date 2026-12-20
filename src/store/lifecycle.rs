use super::{
    Directory,
    history::{Change, CompanionVersion, note_path},
    transaction::Publication,
};
use crate::{
    Error,
    app::read_companion,
    domain::{checksum, random_hex_id},
    format::{
        companion::{Companion, CompanionDraft},
        note::Document,
    },
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lifecycle {
    Trash,
    Restore,
    Purge,
}

pub(crate) enum LifecycleFile<'a> {
    Remove(String, &'a [u8]),
    Create(String, &'a [u8]),
}

fn invalid() -> Error {
    Error::conflict("invalid note lifecycle transaction")
}

pub(crate) fn trash_path(id: &str) -> String {
    format!("trash/notes/{id}.md")
}

impl Lifecycle {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Trash => "trash",
            Self::Restore => "restore",
            Self::Purge => "purge",
        }
    }

    pub(super) fn parse(value: &Value) -> Result<Self, Error> {
        match value.as_str() {
            Some("trash") => Ok(Self::Trash),
            Some("restore") => Ok(Self::Restore),
            Some("purge") => Ok(Self::Purge),
            _ => Err(invalid()),
        }
    }

    pub(crate) fn companion_after(
        self,
        companion: &Companion,
        ids: &[&str],
    ) -> Result<Vec<u8>, Error> {
        if ids
            .iter()
            .any(|id| *id == companion.inbox_note || companion.retired.contains(*id))
        {
            return Err(Error::conflict(
                "cannot remove or restore the Inbox or a retired note ID",
            ));
        }
        let mut draft = CompanionDraft::new(companion);
        match self {
            Self::Trash => {
                for (id, folder) in &companion.folders {
                    for (field, target) in [
                        ("overview", folder.overview.as_deref()),
                        ("default_template", folder.default_template.as_deref()),
                    ] {
                        if target.is_some_and(|target| ids.contains(&target)) {
                            draft.folder(id, &[(field, None)])?;
                        }
                    }
                }
            }
            Self::Purge => draft.retire_notes(ids)?,
            Self::Restore => (),
        }
        Ok(draft.bytes())
    }

    /// Check every image and its path before a lifecycle journal can select
    /// either side. A valid marker alone does not authorize removal.
    pub(super) fn validate(
        self,
        root: &Directory,
        changes: &[Change],
        objects: &Directory,
        library: &str,
    ) -> Result<BTreeSet<String>, Error> {
        let (notes, companion_change) = match changes.split_last() {
            Some((last, notes)) if last.path == "library.json" => (notes, Some(last)),
            _ => (changes, None),
        };
        let companion_version = companion_change
            .map(|change| CompanionVersion::read(change, objects, library))
            .transpose()?;
        let companion = if let Some(version) = &companion_version {
            Companion::parse(Path::new("library.json"), version.before.clone())?
        } else {
            read_companion(root)?
        };
        let read = |key: &str| {
            let path = objects.path.join(key);
            let bytes = objects.read(key.as_ref())?;
            if checksum(&bytes) != key {
                return Err(invalid());
            }
            Document::parse(&path, bytes)
        };
        let mut ids = Vec::new();
        if self == Self::Purge {
            for change in notes {
                let doc = read(change.before.as_deref().ok_or_else(invalid)?)?;
                if change.after.is_some() || change.path != trash_path(&doc.id) {
                    return Err(invalid());
                }
                ids.push(doc.id);
            }
            if ids.is_empty() || companion_version.is_none() {
                return Err(invalid());
            }
        } else {
            let [source, destination] = notes else {
                return Err(invalid());
            };
            if source.after.is_some() || destination.before.is_some() {
                return Err(invalid());
            }
            let prior = read(source.before.as_deref().ok_or_else(invalid)?)?;
            let next = read(destination.after.as_deref().ok_or_else(invalid)?)?;
            if self == Self::Trash {
                note_path(Path::new(&source.path))?;
                if destination.path != trash_path(&prior.id) || next.source != prior.source {
                    return Err(invalid());
                }
            } else {
                note_path(Path::new(&destination.path))?;
                if source.path != trash_path(&prior.id)
                    || !companion.folders.contains_key(&next.folder)
                    || (next.source != prior.source
                        && next.source
                            != prior
                                .edit_in_folder(
                                    Path::new(&destination.path),
                                    &next.title,
                                    prior.body(),
                                    &next.folder,
                                    &next.modified,
                                )?
                                .source)
                {
                    return Err(invalid());
                }
            }
            ids.push(prior.id);
        }
        let ids = ids.iter().map(String::as_str).collect::<Vec<_>>();
        let after = self.companion_after(&companion, &ids)?;
        if companion.id != library
            || after
                != companion_version
                    .as_ref()
                    .map_or(&companion.source, |v| &v.after)
                    .as_slice()
        {
            return Err(invalid());
        }
        let keys = changes
            .iter()
            .flat_map(|change| change.before.iter().chain(&change.after))
            .cloned()
            .collect::<BTreeSet<_>>();
        if objects.entries()?.len() != keys.len() {
            return Err(invalid());
        }
        Ok(keys)
    }
}

impl Directory {
    pub(crate) fn publish_lifecycle(
        &self,
        library: &str,
        kind: Lifecycle,
        moves: Vec<super::managed::ManagedMove>,
        files: Vec<LifecycleFile<'_>>,
        companion: Option<CompanionVersion>,
    ) -> Result<String, Error> {
        let operation = random_hex_id()?;
        let mut data = BTreeMap::new();
        let mut image = |bytes: &[u8]| {
            let key = checksum(bytes);
            data.entry(key.clone()).or_insert_with(|| bytes.to_vec());
            key
        };
        let mut changes = files
            .into_iter()
            .map(|file| match file {
                LifecycleFile::Remove(path, bytes) => Change {
                    path,
                    before: Some(image(bytes)),
                    after: None,
                },
                LifecycleFile::Create(path, bytes) => Change {
                    path,
                    before: None,
                    after: Some(image(bytes)),
                },
            })
            .collect::<Vec<_>>();
        if let Some(companion) = companion {
            image(&companion.before);
            image(&companion.after);
            changes.push(companion.change());
        }
        self.publish_prepared(
            library,
            &operation,
            &changes,
            &data,
            Publication::Lifecycle(kind, moves),
        )?;
        Ok(operation)
    }
}
