use super::{Entry, Library, Note, now};
use crate::{
    Error,
    domain::digest,
    format::note::{ExternalReference, MetadataEdit},
    store::history::{Version, note_path},
};
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RelatedAction {
    Add,
    Remove,
}

impl RelatedAction {
    fn preference_file(self) -> &'static str {
        match self {
            Self::Add => "related-add",
            Self::Remove => "related-remove",
        }
    }
}

/// The exact note versions used to decide whether to offer a reciprocal edit.
pub struct RelatedEdit {
    source: Note,
    target: Note,
    action: RelatedAction,
    needs_choice: bool,
}

impl RelatedEdit {
    pub fn needs_choice(&self) -> bool {
        self.needs_choice
    }

    pub fn titles(&self) -> (&str, &str) {
        (self.source.title(), self.target.title())
    }
}

impl Note {
    pub fn external_references(&self) -> Result<&[ExternalReference], Error> {
        self.doc
            .references
            .as_deref()
            .map_err(|detail| Error::invalid(Some(&self.path), detail.as_str()))
    }
}

impl Library {
    pub fn related_preference(&self, action: RelatedAction) -> Result<Option<bool>, Error> {
        crate::local::read_choice(self.path(), self.id(), action.preference_file())
    }

    pub fn remember_related_preference(
        &self,
        action: RelatedAction,
        choice: bool,
    ) -> Result<(), Error> {
        crate::local::write_choice(self.path(), self.id(), action.preference_file(), choice)
    }

    pub fn related_notes(&self, id: &str) -> Result<Vec<String>, Error> {
        let (_, _guard, companion, mut inventory) = self.scan(false)?;
        let entry = inventory.lookup(id, &companion)?;
        Ok(related(&entry)?.to_vec())
    }

    pub fn prepare_related(
        &self,
        source: &str,
        target: &str,
        action: RelatedAction,
    ) -> Result<RelatedEdit, Error> {
        let (_, _guard, companion, mut inventory) = self.scan(false)?;
        let source = inventory.lookup_index(source, &companion)?;
        if action == RelatedAction::Remove && companion.retired.contains(target) {
            return Err(Error::missing(format!(
                "{target} was purged. Review link broken and use link repair to remove the recorded entry"
            )));
        }
        let target = inventory.lookup_index(target, &companion)?;
        if source == target {
            return Err(Error::invalid(
                Some(&inventory.active[target].path),
                "choose two distinct notes",
            ));
        }
        let source_id = inventory.active[source].doc.id.clone();
        let target = inventory.active.swap_remove(target);
        let source = inventory.lookup(&source_id, &companion)?;
        for entry in [&source, &target] {
            if companion.template_folders.contains(&entry.doc.folder) {
                return Err(Error::invalid(
                    Some(&entry.path),
                    "related notes require ordinary notes",
                ));
            }
        }
        let forward = related(&source)?.contains(&target.doc.id);
        let reverse = related(&target)?.contains(&source.doc.id);
        let needs_choice = match action {
            RelatedAction::Add => !reverse,
            RelatedAction::Remove => forward && reverse,
        };
        Ok(RelatedEdit {
            source: self.snapshot(source),
            target: self.snapshot(target),
            action,
            needs_choice,
        })
    }

    /// Check both versions after the choice and publish all changes in one revision.
    pub fn apply_related(
        &self,
        edit: &RelatedEdit,
        reciprocal: bool,
    ) -> Result<Option<String>, Error> {
        let (root, _guard, companion, mut inventory) = self.scan(true)?;
        let mut check = |base: &Note| {
            if base.scope != self.scope {
                return Err(Error::conflict(
                    "related note selection belongs to another library",
                ));
            }
            let entry = match inventory.lookup(base.id(), &companion) {
                Err(Error::Missing { .. }) => {
                    return Err(Error::conflict(format!(
                        "related note {} is no longer active",
                        base.id()
                    )));
                }
                result => result?,
            };
            if digest(entry.doc.source.as_bytes()) != base.digest
                || companion.template_folders.contains(&entry.doc.folder)
            {
                return Err(Error::conflict(format!(
                    "related note {} changed since selection",
                    base.id()
                )));
            }
            Ok(entry)
        };
        let source = check(&edit.source)?;
        let target = check(&edit.target)?;
        let add = edit.action == RelatedAction::Add;
        let mut versions = Vec::new();
        let timestamp = now()?;
        let reverse = (edit.needs_choice && reciprocal).then_some((&target, &source.doc.id));
        for (entry, id) in std::iter::once((&source, &target.doc.id)).chain(reverse) {
            let change = MetadataEdit::Related { id, add };
            if let Some(after) = entry.doc.edit_metadata(
                &root.path.join(&entry.path),
                change,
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

    pub fn external_references(&self, id: &str) -> Result<Vec<ExternalReference>, Error> {
        Ok(self.read_note(id)?.external_references()?.to_vec())
    }

    pub fn set_external_references(
        &self,
        base: &Note,
        values: &[ExternalReference],
    ) -> Result<Note, Error> {
        let mut entries = HashSet::new();
        for (index, value) in values.iter().enumerate() {
            value.validate().map_err(|detail| {
                Error::invalid(Some(&base.path), format!("references[{index}]: {detail}"))
            })?;
            if !entries.insert(value) {
                return Err(Error::invalid(
                    Some(&base.path),
                    format!("references[{index}]: duplicate entry"),
                ));
            }
        }
        self.edit_metadata(base, MetadataEdit::References(values))
    }
}

fn related(entry: &Entry) -> Result<&[String], Error> {
    entry
        .doc
        .metadata
        .as_ref()
        .map(|metadata| metadata.related.as_slice())
        .map_err(|detail| Error::invalid(Some(&entry.path), *detail))
}
