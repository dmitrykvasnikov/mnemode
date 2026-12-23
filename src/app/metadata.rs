use super::{Entry, Inventory, Library, Note, now};
use crate::{
    Error,
    domain::{checksum, digest, name_key},
    format::{
        companion::{Companion, CompanionDraft},
        note::{MetadataEdit, PropertyType},
    },
    index::NoteData,
    store::{
        Directory,
        history::{Version, note_path},
    },
};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct NoteCandidate {
    pub id: String,
    pub title: String,
    pub folder_path: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TagAction {
    Rename,
    Merge,
}

#[derive(Debug, serde::Serialize)]
pub struct TagPreview {
    pub expected: String,
    pub destination: String,
    pub affected: Vec<NoteCandidate>,
}

struct TagChange<'a> {
    entry: &'a Entry,
    index: usize,
    remove: bool,
}

fn key(name: &str) -> Result<String, Error> {
    name_key(name).map_err(|detail| Error::invalid(None, detail))
}

fn candidate(companion: &Companion, entry: &Entry) -> NoteCandidate {
    NoteCandidate {
        id: entry.doc.id.clone(),
        title: entry.doc.title.clone(),
        folder_path: companion.folder_path(&entry.doc.folder),
    }
}

impl Library {
    pub fn inspect_metadata(&self, id: &str, preview_length: usize) -> Result<NoteData, Error> {
        let (_, _guard, companion, mut inventory) = self.scan(false)?;
        let note = inventory.lookup(id, &companion)?;
        Ok(NoteData::project(note.doc, &companion.property_types, preview_length).0)
    }

    pub fn property_types(&self) -> Result<BTreeMap<String, PropertyType>, Error> {
        let (_, _guard, companion, _) = self.scan(false)?;
        Ok(companion.property_types)
    }

    /// Define or change a field only if its existing live and restorable values fit.
    pub fn define_property(&self, name: &str, kind: PropertyType) -> Result<Option<String>, Error> {
        key(name)?;
        let (root, _guard, companion, inventory) = self.scan(true)?;
        if companion.property_types.get(name) == Some(&kind) {
            return Ok(None);
        }
        let mut draft = CompanionDraft::new(&companion);
        draft.define_property(name, &kind.to_string())?;
        let proposed = draft.bytes();
        let next = super::navigation::parse_proposal(&root, &proposed)?;
        inventory.validate_property_definitions(&root, &companion, &next, &[])?;
        self.publish_navigation(&root, companion, proposed, Vec::new())
    }

    pub fn set_property(
        &self,
        base: &Note,
        name: &str,
        value: Option<&Value>,
    ) -> Result<Note, Error> {
        key(name)?;
        self.edit_metadata(base, MetadataEdit::Property { name, value })
    }

    pub fn set_aliases(&self, base: &Note, aliases: &[String]) -> Result<Note, Error> {
        for alias in aliases {
            key(alias)?;
        }
        self.edit_metadata(base, MetadataEdit::Aliases(aliases))
    }

    pub fn set_description(&self, base: &Note, value: Option<&str>) -> Result<Note, Error> {
        self.edit_metadata(base, MetadataEdit::Description(value))
    }

    pub fn add_tag(&self, base: &Note, tag: &str) -> Result<Note, Error> {
        key(tag)?;
        self.edit_metadata(base, MetadataEdit::AddTag(tag))
    }

    pub fn remove_tag(&self, base: &Note, tag: &str) -> Result<Note, Error> {
        let expected = key(tag)?;
        let metadata = base
            .doc
            .metadata
            .as_ref()
            .map_err(|detail| Error::invalid(Some(&base.path), *detail))?;
        let index = metadata
            .tags
            .iter()
            .position(|tag| name_key(tag).as_ref() == Ok(&expected))
            .ok_or_else(|| Error::missing(format!("note has no tag {tag:?}")))?;
        self.edit_metadata(
            base,
            MetadataEdit::ChangeTag {
                index,
                replacement: None,
            },
        )
    }

    pub(super) fn edit_metadata(&self, base: &Note, edit: MetadataEdit<'_>) -> Result<Note, Error> {
        if base.scope != self.scope {
            return Err(Error::conflict(
                "note snapshot belongs to another local library",
            ));
        }
        let (root, _guard, companion, mut inventory) = self.scan(true)?;
        let current = inventory.lookup(base.id(), &companion)?;
        if digest(current.doc.source.as_bytes()) != base.digest {
            return Err(Error::conflict(format!(
                "{} has changed since it was read",
                current.path.display()
            )));
        }
        let Some(after) = current.doc.edit_metadata(
            &root.path.join(&current.path),
            edit,
            &companion.property_types,
            &now()?,
        )?
        else {
            return Ok(self.snapshot(current));
        };
        let version = Version {
            path: note_path(&current.path)?,
            before: Some(current.doc),
            after: after.clone(),
        };
        root.publish(self.id(), vec![version], false, self.revision_limit)?;
        Ok(self.snapshot(Entry {
            path: current.path,
            doc: after,
        }))
    }

    /// Exact normalized title and alias matches. Each ordinary note appears once.
    pub fn note_candidates(&self, name: &str) -> Result<Vec<NoteCandidate>, Error> {
        let key = key(name)?;
        let (root, _guard, companion, inventory) = self.scan(false)?;
        inventory.validate_ids(&companion)?;
        let mut candidates = Vec::new();
        for entry in &inventory.active {
            if companion.template_folders.contains(&entry.doc.folder) {
                continue;
            }
            let meta =
                entry.doc.metadata.as_ref().map_err(|detail| {
                    Error::invalid(Some(&root.path.join(&entry.path)), *detail)
                })?;
            if entry.doc.title_key == key
                || meta
                    .aliases
                    .iter()
                    .any(|alias| name_key(alias).as_ref() == Ok(&key))
            {
                candidates.push(candidate(&companion, entry));
            }
        }
        candidates.sort_by(|left, right| {
            (&left.folder_path, &left.title, &left.id).cmp(&(
                &right.folder_path,
                &right.title,
                &right.id,
            ))
        });
        Ok(candidates)
    }

    pub fn resolve_note_name(&self, name: &str) -> Result<NoteCandidate, Error> {
        let mut matches = self.note_candidates(name)?;
        match matches.len() {
            0 => Err(Error::missing(format!("no ordinary note matches {name:?}"))),
            1 => Ok(matches.remove(0)),
            _ => {
                let paths = matches
                    .iter()
                    .map(|note| format!("{} ({:?} in {:?})", note.id, note.title, note.folder_path))
                    .collect::<Vec<_>>()
                    .join(", ");
                Err(Error::conflict(format!(
                    "ambiguous note name {name:?}: {paths}. Select a note ID"
                )))
            }
        }
    }

    pub fn preview_tag(
        &self,
        action: TagAction,
        from: &str,
        to: &str,
    ) -> Result<TagPreview, Error> {
        let (root, _guard, companion, inventory) = self.scan(false)?;
        inventory.validate_ids(&companion)?;
        Ok(self
            .tag_plan(&root, &companion, &inventory, action, from, to)?
            .0)
    }

    pub fn apply_tag(
        &self,
        action: TagAction,
        from: &str,
        to: &str,
        expected: &str,
    ) -> Result<Option<String>, Error> {
        let (root, _guard, companion, inventory) = self.scan(true)?;
        let (preview, changes) = self.tag_plan(&root, &companion, &inventory, action, from, to)?;
        if preview.expected != expected {
            return Err(Error::conflict(
                "tag preview changed; preview the affected notes again",
            ));
        }
        let timestamp = now()?;
        let mut versions = Vec::new();
        for change in changes {
            let entry = change.entry;
            let edit = MetadataEdit::ChangeTag {
                index: change.index,
                replacement: (!change.remove).then_some(preview.destination.as_str()),
            };
            if let Some(after) = entry.doc.edit_metadata(
                &root.path.join(&entry.path),
                edit,
                &companion.property_types,
                &timestamp,
            )? {
                versions.push(Version {
                    path: note_path(&entry.path)?,
                    before: Some(entry.doc.clone()),
                    after,
                });
            }
        }
        if versions.is_empty() {
            return Ok(None);
        }
        root.publish(self.id(), versions, false, self.revision_limit)
            .map(Some)
    }

    fn tag_plan<'a>(
        &self,
        root: &Directory,
        companion: &Companion,
        inventory: &'a Inventory,
        action: TagAction,
        from: &str,
        to: &str,
    ) -> Result<(TagPreview, Vec<TagChange<'a>>), Error> {
        let from_key = key(from)?;
        let to_key = key(to)?;
        let mut entries: Vec<_> = inventory.active.iter().collect();
        entries.sort_by_key(|entry| &entry.doc.id);
        let mut changes = Vec::new();
        let mut destination = None;
        for entry in entries {
            let tags = tags(entry, root)?;
            let mut source = None;
            let mut has_destination = false;
            for (index, tag) in tags.iter().enumerate() {
                let tag_key = key(tag)?;
                if tag_key == from_key {
                    source = Some(index);
                }
                if tag_key == to_key {
                    has_destination = true;
                    destination.get_or_insert(tag.as_str());
                }
            }
            if let Some(index) = source {
                changes.push(TagChange {
                    entry,
                    index,
                    remove: has_destination && from_key != to_key,
                });
            }
        }
        if changes.is_empty() {
            return Err(Error::missing(format!("tag {from:?} has no active notes")));
        }
        let destination = match action {
            TagAction::Rename if from_key != to_key && destination.is_some() => {
                return Err(Error::conflict(format!(
                    "tag {to:?} exists. Preview a merge instead"
                )));
            }
            TagAction::Rename => {
                changes.retain(|change| {
                    tags(change.entry, root).expect("validated tags")[change.index] != to
                });
                to
            }
            TagAction::Merge if from_key == to_key => {
                return Err(Error::invalid(None, "choose two distinct tags to merge"));
            }
            TagAction::Merge => destination.ok_or_else(|| {
                Error::missing(format!("merge destination tag {to:?} does not exist"))
            })?,
        };
        let affected: Vec<_> = changes
            .iter()
            .map(|change| candidate(companion, change.entry))
            .collect();
        let bases: Vec<_> = changes
            .iter()
            .map(|change| {
                json!([
                    change.entry.path.as_os_str().as_encoded_bytes(),
                    checksum(change.entry.doc.source.as_bytes()),
                    change.remove
                ])
            })
            .collect();
        let binding = json!([
            self.id(),
            self.scope.directory,
            self.path().as_os_str().as_encoded_bytes(),
            action,
            from_key,
            destination,
            affected,
            bases
        ]);
        let preview = TagPreview {
            expected: checksum(binding.to_string().as_bytes()),
            destination: destination.into(),
            affected,
        };
        Ok((preview, changes))
    }
}

impl Inventory {
    pub(super) fn validate_property_definitions(
        &self,
        root: &Directory,
        current: &Companion,
        proposed: &Companion,
        versions: &[Version],
    ) -> Result<(), Error> {
        let changed: BTreeMap<_, _> = proposed
            .property_types
            .iter()
            .filter(|(name, kind)| current.property_types.get(*name) != Some(*kind))
            .map(|(name, kind)| (name.clone(), *kind))
            .collect();
        if changed.is_empty() {
            return Ok(());
        }
        let replacements: BTreeMap<_, _> = versions
            .iter()
            .map(|version| (version.after.id.as_str(), &version.after))
            .collect();
        for entry in self.active.iter().chain(&self.trash) {
            let doc = replacements
                .get(entry.doc.id.as_str())
                .copied()
                .unwrap_or(&entry.doc);
            for name in changed.keys() {
                if let Some(Err(detail)) = doc.property_results(&changed, Some(name)).remove(name) {
                    return Err(Error::invalid(Some(&root.path.join(&entry.path)), detail));
                }
            }
        }
        Ok(())
    }
}

fn tags<'a>(entry: &'a Entry, root: &Directory) -> Result<&'a [String], Error> {
    entry
        .doc
        .metadata
        .as_ref()
        .map(|meta| meta.tags.as_slice())
        .map_err(|detail| Error::invalid(Some(&root.path.join(&entry.path)), *detail))
}
