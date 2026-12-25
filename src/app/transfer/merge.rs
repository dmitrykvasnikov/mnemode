use super::{
    AppliedTransfer, Choices, Entry, Inventory, Library, entry_path, parse_proposal, passage,
};
use crate::app::capture::{CaptureDestination, CaptureRequest, capture_time, ordinary_note};
use crate::{
    Error, PropertyValue,
    domain::{checksum, name_key},
    format::{
        companion::{Companion, CompanionDraft},
        note::{Document, MetadataEdit},
    },
    store::{
        Directory,
        history::{CompanionVersion, TransferGuard, Version},
    },
};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MergeOverview {
    #[default]
    Keep,
    Set,
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MergeSide {
    Source,
    Destination,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct MergeChoices {
    pub fields: BTreeMap<String, MergeSide>,
    pub overview: MergeOverview,
}

#[derive(Debug, Serialize)]
pub struct MergeNote {
    pub id: String,
    pub title: String,
    pub folder_path: String,
    pub digest: String,
}

#[derive(Debug, Serialize)]
pub struct MergeConflict {
    pub field: String,
    pub source: Value,
    pub destination: Value,
    pub choice: Option<MergeSide>,
}

#[derive(Debug, Serialize)]
pub struct MergePreview {
    pub expected: String,
    pub source: MergeNote,
    pub destination: MergeNote,
    pub conflicts: Vec<MergeConflict>,
    pub anchors: BTreeMap<String, String>,
    pub inline_referrers: BTreeMap<String, usize>,
    pub metadata_referrers: BTreeMap<String, Vec<String>>,
    pub companion_changes: Vec<String>,
    pub affected: Vec<String>,
    pub markdown: String,
}

enum MergeInput<'a> {
    Saved(&'a str),
    Draft(CaptureRequest<'a>, &'a str),
}

struct Plan {
    preview: MergePreview,
    versions: Vec<Version>,
    companion: Option<CompanionVersion>,
    guard: TransferGuard,
    offset: usize,
}

impl Library {
    pub fn preview_merge(
        &self,
        source: &str,
        destination: &str,
        choices: &MergeChoices,
    ) -> Result<MergePreview, Error> {
        let (root, _guard, companion, inventory) = self.scan(false)?;
        inventory.validate_ids(&companion)?;
        Ok(self
            .plan_merge(
                &root,
                &companion,
                inventory,
                (MergeInput::Saved(source), destination),
                choices,
                None,
            )?
            .preview)
    }

    pub fn apply_merge(
        &self,
        source: &str,
        destination: &str,
        choices: &MergeChoices,
        expected: &str,
    ) -> Result<AppliedTransfer, Error> {
        let (root, _guard, companion, inventory) = self.scan(true)?;
        let plan = self.plan_merge(
            &root,
            &companion,
            inventory,
            (MergeInput::Saved(source), destination),
            choices,
            Some(expected),
        )?;
        self.publish_merge(&root, plan)
    }

    /// Review merging a proposed capture into the note that owns its title.
    pub fn preview_capture_merge(
        &self,
        request: CaptureRequest<'_>,
        destination: &str,
        choices: &MergeChoices,
    ) -> Result<MergePreview, Error> {
        let (root, _guard, companion, inventory) = self.scan(false)?;
        let timestamp = capture_time(None)?;
        let mut plan = self.plan_merge(
            &root,
            &companion,
            inventory,
            (MergeInput::Draft(request, &timestamp), destination),
            choices,
            None,
        )?;
        plan.preview.expected = format!("{timestamp}/{}", plan.preview.expected);
        Ok(plan.preview)
    }

    pub fn apply_capture_merge(
        &self,
        request: CaptureRequest<'_>,
        destination: &str,
        choices: &MergeChoices,
        expected: &str,
    ) -> Result<AppliedTransfer, Error> {
        let timestamp = capture_time(Some(expected))?;
        let (_, expected) = expected.split_once('/').expect("checked capture token");
        let (root, _guard, companion, inventory) = self.scan(true)?;
        let plan = self.plan_merge(
            &root,
            &companion,
            inventory,
            (MergeInput::Draft(request, &timestamp), destination),
            choices,
            Some(expected),
        )?;
        self.publish_merge(&root, plan)
    }

    fn publish_merge(&self, root: &Directory, plan: Plan) -> Result<AppliedTransfer, Error> {
        if plan
            .preview
            .conflicts
            .iter()
            .any(|field| field.choice.is_none())
        {
            return Err(Error::conflict(
                "Choose a side for every merge conflict and preview again",
            ));
        }
        if plan.guard.trash.is_some() {
            root.ensure_child("trash")?.ensure_child("notes")?;
        }
        let operation = root.publish_transfer(
            self.id(),
            plan.versions,
            plan.companion,
            plan.guard,
            self.revision_limit,
        )?;
        Ok(AppliedTransfer {
            operation,
            destination: plan.preview.destination.id,
            offset: plan.offset,
        })
    }

    fn plan_merge(
        &self,
        root: &Directory,
        companion: &Companion,
        mut inventory: Inventory,
        targets: (MergeInput<'_>, &str),
        selected: &MergeChoices,
        expected: Option<&str>,
    ) -> Result<Plan, Error> {
        inventory.validate_ids(companion)?;
        inventory.validate_navigation(companion, &[])?;
        let (input, target) = targets;
        let draft = match input {
            MergeInput::Saved(_) => None,
            MergeInput::Draft(request, timestamp) => {
                if !matches!(request.destination, CaptureDestination::NewNote { .. }) {
                    return Err(Error::invalid(
                        None,
                        "Only a new note can merge a proposed capture",
                    ));
                }
                Some((
                    self.plan_capture(request, companion, &inventory, timestamp)?,
                    timestamp,
                ))
            }
        };
        let saved = match input {
            MergeInput::Saved(source) => Some(source),
            MergeInput::Draft(..) => None,
        };
        let intent = checksum(
            &serde_json::to_vec(&(
                "merge",
                self.scope.directory,
                self.path().as_os_str().as_encoded_bytes(),
                inventory.fingerprint(Some(companion), |_| true),
                saved,
                draft.as_ref().map(|(plan, _)| &plan.preview.expected),
                target,
                selected,
            ))
            .unwrap(),
        );
        let mut choices = Choices::for_intent(&intent, expected)?;
        inventory.reserve_retained(root)?;
        let resolve = |target| {
            ordinary_note(&inventory, companion, target).map(|index| &inventory.active[index])
        };
        let destination = resolve(target)?;
        let proposed;
        let source = if let Some((plan, timestamp)) = draft {
            let key =
                name_key(&plan.preview.title).map_err(|detail| Error::invalid(None, detail))?;
            if !crate::domain::valid_short_id(target)
                || destination.doc.folder != plan.folder
                || destination.doc.title_key != key
            {
                return Err(Error::conflict(
                    "Choose the full ID of the note that owns the proposed title in this folder",
                ));
            }
            // Give the merge planner a document to inspect without ever publishing
            // that document, reserving its ID, or adding it to Trash.
            let template = plan.template.map(|index| &inventory.active[index].doc);
            let id = choices.choose(true, |id| {
                inventory.reserves(id, companion)
                    || plan.body.contains(id)
                    || plan.preview.title.contains(id)
            })?;
            let path = root.path.join("notes");
            let title = &plan.preview.title;
            let doc = match template {
                Some(template) => {
                    template.copy_source(&path, &id, title, &plan.body, &plan.folder, timestamp)?
                }
                None => Document::parse(
                    &path,
                    Document::new_source(&id, title, &plan.folder, timestamp, &plan.body),
                )?,
            };
            proposed = Entry { path, doc };
            &proposed
        } else {
            resolve(saved.expect("saved merge source"))?
        };
        if source.doc.id == destination.doc.id || source.doc.id == companion.inbox_note {
            return Err(Error::conflict(
                "Choose a different source note outside the required Inbox note",
            ));
        }
        let source_id = source.doc.id.as_str();
        let destination_id = destination.doc.id.as_str();
        let bodies = passage::merge(&inventory, source, destination, &mut choices)?;
        let (draft, companion_changes) =
            merge_companion(companion, &source.doc, &destination.doc, selected.overview)?;
        let proposed = draft.bytes();
        let next = parse_proposal(root, &proposed)?;
        let describe = |doc: &Document| MergeNote {
            id: doc.id.clone(),
            title: doc.title.clone(),
            folder_path: companion.folder_path(&doc.folder),
            digest: checksum(doc.source.as_bytes()),
        };
        let mut preview = MergePreview {
            expected: String::new(),
            source: if saved.is_some() {
                describe(&source.doc)
            } else {
                MergeNote {
                    id: String::new(),
                    ..describe(&source.doc)
                }
            },
            destination: describe(&destination.doc),
            conflicts: vec![],
            anchors: bodies.anchors,
            inline_referrers: bodies.referrers,
            metadata_referrers: BTreeMap::new(),
            companion_changes,
            affected: vec![],
            markdown: bodies.body,
        };
        let timestamp = super::now()?;
        let fields = MergeFields {
            companion,
            timestamp: &timestamp,
            source_id,
            destination_id,
        };
        let mut versions = vec![];
        let merged = fields.combine(
            &root.path.join(&destination.path),
            &source.doc,
            &destination.doc,
            selected,
            &mut preview.conflicts,
        )?;
        let mut entries = inventory.sources().collect::<Vec<_>>();
        entries.sort_by_key(|e| &e.doc.id);
        for entry in entries {
            if entry.doc.id == source_id {
                continue;
            }
            let merging = entry.doc.id == destination_id;
            let doc = if merging { &merged } else { &entry.doc };
            let path = root.path.join(&entry.path);
            let (mut after, redirects) = fields.redirect(&path, doc, merging)?;
            if !redirects.is_empty() {
                preview
                    .metadata_referrers
                    .insert(entry.doc.id.clone(), redirects);
            }
            let body = if merging {
                Some(&preview.markdown)
            } else {
                bodies.others.get(&entry.doc.id)
            };
            if let Some(body) = body {
                after = after.edit(&path, &doc.title, body, &timestamp)?;
            } else if after.source == entry.doc.source {
                continue;
            }
            if after.source != entry.doc.source {
                versions.push(Version {
                    path: entry_path(entry)?,
                    before: Some(entry.doc.clone()),
                    after,
                });
            }
        }
        // Keep a checked destination version even when the source has nothing
        // new to append. Its reviewed metadata and identity bound the merge.
        if !versions.iter().any(|v| v.after.id == destination_id) {
            versions.push(super::replace(
                root,
                destination,
                destination.doc.body(),
                &timestamp,
            )?);
        }
        if saved.is_some() {
            versions.push(Version {
                path: entry_path(source)?,
                before: None,
                after: source.doc.clone(),
            });
        }
        let removed = saved.map(|_| source_id);
        inventory.validate_navigation_without(&next, &versions, removed)?;
        let companion_change = (companion.source != proposed).then(|| CompanionVersion {
            before: companion.source.clone(),
            after: proposed,
        });
        preview.affected = versions
            .iter()
            .map(|version| version.after.id.clone())
            .collect();
        let guard = TransferGuard {
            unaffected: inventory.transfer_dependencies(
                companion,
                companion_change.is_some(),
                &preview.affected,
            )?,
            withdraw: removed.is_some(),
            trash: removed.map(str::to_owned),
        };
        let effect = checksum(&serde_json::to_vec(&preview).unwrap());
        preview.expected = choices.token(intent, effect, expected)?;
        Ok(Plan {
            preview,
            versions,
            companion: companion_change,
            guard,
            offset: bodies.offset,
        })
    }
}

fn merge_companion(
    companion: &Companion,
    source: &Document,
    destination: &Document,
    overview: MergeOverview,
) -> Result<(CompanionDraft, Vec<String>), Error> {
    let mut draft = CompanionDraft::new(companion);
    let mut changes = vec![];
    let destination_before = companion.folders[&destination.folder].overview.as_deref();
    if source.folder != destination.folder
        && companion.folders[&source.folder].overview.as_deref() == Some(&source.id)
    {
        draft.folder(&source.folder, &[("overview", None)])?;
        changes.push(format!(
            "Clear {} overview ({})",
            companion.folder_path(&source.folder),
            source.id
        ));
    }
    let destination_after = match overview {
        MergeOverview::Set => Some(destination.id.as_str()),
        MergeOverview::Clear if destination_before == Some(&destination.id) => None,
        _ => destination_before.filter(|id| *id != source.id),
    };
    if destination_after != destination_before {
        draft.folder(
            &destination.folder,
            &[("overview", destination_after.map(Value::from))],
        )?;
        changes.push(format!(
            "{} overview: {} → {}",
            companion.folder_path(&destination.folder),
            destination_before.unwrap_or("none"),
            destination_after.unwrap_or("none")
        ));
    }
    if companion.bookmarks.contains(&source.id) {
        draft.remove_item("bookmarks", |item| item == &source.id)?;
        if !companion.bookmarks.contains(&destination.id) {
            draft.append_item("bookmarks", &json!(destination.id))?;
        }
        changes.push(format!(
            "Redirect bookmark {} → {}",
            source.id, destination.id
        ));
    }
    if companion.capture_note.as_deref() == Some(&source.id) {
        draft.capture_note(Some(&destination.id))?;
        changes.push(format!(
            "Redirect quick capture {} → {}",
            source.id, destination.id
        ));
    }
    Ok((draft, changes))
}

struct MergeFields<'a> {
    companion: &'a Companion,
    timestamp: &'a str,
    source_id: &'a str,
    destination_id: &'a str,
}

impl MergeFields<'_> {
    fn edit(
        &self,
        path: &std::path::Path,
        doc: &mut Document,
        edit: MetadataEdit<'_>,
    ) -> Result<(), Error> {
        if let Some(after) =
            doc.edit_metadata(path, edit, &self.companion.property_types, self.timestamp)?
        {
            *doc = after;
        }
        Ok(())
    }

    fn combine(
        &self,
        path: &std::path::Path,
        source: &Document,
        destination: &Document,
        choices: &MergeChoices,
        conflicts: &mut Vec<MergeConflict>,
    ) -> Result<Document, Error> {
        let metadata = |doc: &Document| doc.metadata.clone().map_err(Error::conflict);
        let source_meta = metadata(source)?;
        let dest_meta = metadata(destination)?;
        let mut after = destination.clone();
        let mut select_source = |field: String, from: Value, to: Option<Value>| {
            if let Some(to) = to {
                if from == to {
                    return false;
                }
                let choice = choices.fields.get(&field).copied();
                conflicts.push(MergeConflict {
                    field,
                    source: from,
                    destination: to,
                    choice,
                });
                choice == Some(MergeSide::Source)
            } else {
                true
            }
        };
        if let Some(description) = source_meta.description
            && select_source(
                "description".into(),
                json!(description),
                dest_meta.description.map(Value::from),
            )
        {
            self.edit(
                path,
                &mut after,
                MetadataEdit::Description(Some(&description)),
            )?;
        }
        for tag in &source_meta.tags {
            self.edit(path, &mut after, MetadataEdit::AddTag(tag))?;
        }
        let mut aliases = dest_meta.aliases;
        let mut alias_keys = aliases
            .iter()
            .map(|value| name_key(value).unwrap())
            .collect::<BTreeSet<_>>();
        if source.title_key != destination.title_key && alias_keys.insert(source.title_key.clone())
        {
            aliases.push(source.title.clone());
        }
        aliases.extend(
            source_meta
                .aliases
                .into_iter()
                .filter(|value| alias_keys.insert(name_key(value).unwrap())),
        );
        self.edit(path, &mut after, MetadataEdit::Aliases(&aliases))?;
        let mut related = dest_meta.related;
        for id in source_meta.related {
            if !related.contains(&id) {
                related.push(id);
            }
        }
        self.edit(path, &mut after, MetadataEdit::RelatedList(&related))?;
        let mut references = destination.references.clone().map_err(Error::conflict)?;
        for reference in source.references.clone().map_err(Error::conflict)? {
            if !references.contains(&reference) {
                references.push(reference);
            }
        }
        self.edit(path, &mut after, MetadataEdit::References(&references))?;
        let mut dest_properties = destination.typed_properties(&self.companion.property_types);
        for (name, value) in source.typed_properties(&self.companion.property_types) {
            if !self.companion.property_types.contains_key(&name) {
                continue;
            }
            let from = value.map_err(Error::conflict)?.edit_value();
            let to = dest_properties
                .remove(&name)
                .transpose()
                .map_err(Error::conflict)?
                .map(|value| value.edit_value());
            if select_source(format!("property:{name}"), from.clone(), to) {
                self.edit(
                    path,
                    &mut after,
                    MetadataEdit::Property {
                        name: &name,
                        value: Some(&from),
                    },
                )?;
            }
        }
        let extensions = destination.extension_fields();
        let copy = source
            .extension_fields()
            .into_iter()
            .filter_map(|(name, value)| {
                select_source(
                    format!("metadata:{name}"),
                    json!(value),
                    extensions.get(&name).map(|v| json!(v)),
                )
                .then_some(name)
            })
            .collect::<Vec<_>>();
        let opaque = destination.opaque_properties(&self.companion.property_types);
        let copy_properties = source
            .opaque_properties(&self.companion.property_types)
            .into_iter()
            .filter_map(|(name, value)| {
                select_source(
                    format!("property:{name}"),
                    json!(value),
                    opaque.get(&name).map(|v| json!(v)),
                )
                .then_some(name)
            })
            .collect::<Vec<_>>();
        if let Some(field) = choices
            .fields
            .keys()
            .find(|field| !conflicts.iter().any(|c| &c.field == *field))
        {
            return Err(Error::invalid(
                None,
                format!("no merge conflict for {field:?}"),
            ));
        }
        after.merge_extensions(path, source, &copy, &copy_properties)
    }

    fn redirect(
        &self,
        path: &std::path::Path,
        doc: &Document,
        merging: bool,
    ) -> Result<(Document, Vec<String>), Error> {
        let mut after = doc.clone();
        let mut redirects = vec![];
        let related = &doc
            .metadata
            .as_ref()
            .map_err(|detail| Error::conflict(*detail))?
            .related;
        if related.iter().any(|id| id == self.source_id)
            || (merging && related.iter().any(|id| id == self.destination_id))
        {
            // A curated relationship is a set. Links in the body and
            // property lists retain their individual occurrences.
            let mut seen_destination = false;
            let ids = related
                .iter()
                .filter_map(|old| {
                    let id = if old == self.source_id {
                        self.destination_id
                    } else {
                        old.as_str()
                    };
                    if id == self.destination_id
                        && (merging || std::mem::replace(&mut seen_destination, true))
                    {
                        None
                    } else {
                        Some(id.into())
                    }
                })
                .collect::<Vec<_>>();
            self.edit(path, &mut after, MetadataEdit::RelatedList(&ids))?;
            redirects.push("related".into());
        }
        for (name, value) in doc.typed_properties(&self.companion.property_types) {
            if !self.companion.property_types.contains_key(&name) {
                continue;
            }
            let mut value = value.map_err(Error::conflict)?;
            if value.note_ids().any(|id| id == self.source_id) {
                let items = match &mut value {
                    PropertyValue::List(items) => items.as_mut_slice(),
                    item => std::slice::from_mut(item),
                };
                for item in items {
                    if let PropertyValue::Note(id) = item
                        && id == self.source_id
                    {
                        self.destination_id.clone_into(id);
                    }
                }
                self.edit(
                    path,
                    &mut after,
                    MetadataEdit::Property {
                        name: &name,
                        value: Some(&value.edit_value()),
                    },
                )?;
                redirects.push(format!("property:{name}"));
            }
        }
        Ok((after, redirects))
    }
}
