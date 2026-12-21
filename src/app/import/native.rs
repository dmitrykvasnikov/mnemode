use super::*;
use crate::app::note_path;
use crate::{
    app::export::{
        ExportManifest, ExportNote, MANIFEST,
        markdown::{LocalLink, apply_patches, markdown_destinations, url_from},
    },
    domain::valid_digest,
    format::note::{AttachmentTarget, MetadataEdit, PropertyValue},
    markdown::NativeTarget,
};

pub(super) struct TransferImport<'a> {
    pub library: &'a Library,
    pub root: &'a Directory,
    pub current: &'a Companion,
    pub inventory: &'a Inventory,
    pub tree: &'a Directory,
    pub source: PathBuf,
}

struct NativeNote<'a> {
    row: &'a ExportNote,
    doc: Document,
    origin: String,
    markdown: Markdown,
    targets: BTreeSet<String>,
    properties: BTreeMap<String, Result<PropertyValue, String>>,
}

struct Destination {
    id: String,
    path: String,
    folder: String,
    title: String,
}

impl TransferImport<'_> {
    pub(super) fn plan(
        self,
        options: &ImportOptions,
        expected: Option<&str>,
    ) -> Result<Imported, Error> {
        let (manifest, digest) = ExportManifest::read(self.tree)?;
        if manifest.portable {
            return Err(Error::invalid(
                Some(&self.source),
                "select an original-mode export for native transfer",
            ));
        }
        if manifest.library_id == self.library.id() {
            return Err(Error::invalid(
                Some(&self.source),
                "transfer requires a different library ID",
            ));
        }
        let source = source_companion(self.tree, &manifest)?;
        let Bundle {
            inputs,
            assets,
            physical_paths,
            ids,
        } = Bundle::read(self.tree, &manifest, &source, options)?;

        let mut namespace = Namespace::new(self.current, self.inventory);
        namespace
            .reserved
            .extend(ids.iter().map(|id| (*id).to_owned()));
        namespace.reserved.extend(
            inputs
                .values()
                .flat_map(|input| input.targets.iter().cloned()),
        );
        let mut details = manifest.details.clone();
        let mut homes = BTreeMap::new();
        if options.notes.is_empty() {
            for folder in &manifest.folders {
                map_folder(&folder.id, &source, &mut namespace, &mut homes)?;
            }
        }
        let residents = self
            .inventory
            .active
            .iter()
            .chain(&self.inventory.trash)
            .fold(
                BTreeMap::<String, Vec<&super::super::Entry>>::new(),
                |mut map, entry| {
                    if let Some(origin) = entry.doc.transfer_origin() {
                        map.entry(origin).or_default().push(entry);
                    }
                    map
                },
            );
        let resident_opaque = self
            .inventory
            .active
            .iter()
            .chain(&self.inventory.trash)
            .flat_map(|entry| {
                entry
                    .doc
                    .typed_properties(&self.current.property_types)
                    .into_keys()
            })
            .filter(|name| !self.current.property_types.contains_key(name))
            .collect::<BTreeSet<_>>();

        let mut rows = Vec::new();
        let mut mapping = BTreeMap::new();
        let mut selected = BTreeMap::new();
        let mut added_types = BTreeMap::new();
        for (&path, input) in &inputs {
            let row = |detail, destination| ImportNote {
                source: path.into(),
                destination,
                detail,
            };
            if !options.notes.is_empty() && !options.notes.contains(path) {
                rows.push(row("Excluded by selection".into(), None));
                continue;
            }
            if let Some(matches) = residents.get(&input.origin) {
                if let [entry] = matches.as_slice()
                    && entry.path.starts_with("notes")
                {
                    mapping.insert(
                        input.doc.id.clone(),
                        (entry.doc.id.clone(), note_path(&entry.path)?),
                    );
                }
                rows.push(row(
                    format!(
                        "Duplicate transfer already present ({})",
                        matches
                            .iter()
                            .map(|entry| entry.doc.id.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    None,
                ));
                continue;
            }
            if input.doc.metadata.is_err()
                || input.doc.managed.is_err()
                || input.doc.attachments.iter().any(Result::is_err)
            {
                rows.push(row(
                    "Skipped invalid relationship or attachment metadata".into(),
                    None,
                ));
                continue;
            }
            if let Some(name) = input.properties.keys().find(|&name| {
                let incoming = source.property_types.get(name);
                let current = self.current.property_types.get(name);
                (current.is_some() && current != incoming)
                    || (incoming.is_some() && resident_opaque.contains(name))
            }) {
                rows.push(row(
                    format!("Skipped property definition conflict for {name:?}"),
                    None,
                ));
                continue;
            }
            let folder = map_folder(&input.doc.folder, &source, &mut namespace, &mut homes)?;
            let (title, renamed) =
                namespace.title(&folder, &input.doc.title, options.rename_collisions)?;
            let Some(title) = title else {
                rows.push(row(
                    format!("Title collision in {}", namespace.folder_path(&folder)),
                    None,
                ));
                continue;
            };
            let old = &input.doc.id;
            let id = if namespace.taken(old) {
                namespace.new_id(&format!("transfer/{}/{old}", source.id))?
            } else {
                old.clone()
            };
            if id != *old {
                details.push(format!("{path:?}: reserved ID {old} maps to {id}"));
            }
            for name in input.properties.keys() {
                if let Some(kind) = source.property_types.get(name)
                    && !self.current.property_types.contains_key(name)
                    && added_types.insert(name.clone(), *kind).is_none()
                {
                    details.push(format!("Define property {name:?} as {kind}"));
                }
            }
            let dest_path = self.root.new_note_path(&title, &id)?;
            mapping.insert(old.clone(), (id.clone(), dest_path.clone()));
            rows.push(row(
                if renamed {
                    "Transfer with renamed title (collision)"
                } else {
                    "Transfer"
                }
                .into(),
                Some(ImportDestination {
                    id: id.clone(),
                    title: title.clone(),
                    folder: namespace.folder_path(&folder),
                    path: dest_path.clone(),
                }),
            ));
            selected.insert(
                old.as_str(),
                Destination {
                    id,
                    path: dest_path,
                    folder,
                    title,
                },
            );
        }

        let mut dangling = BTreeMap::new();
        for input in inputs
            .values()
            .filter(|input| selected.contains_key(input.doc.id.as_str()))
        {
            for id in input.targets.iter().filter(|id| !mapping.contains_key(*id)) {
                if !dangling.contains_key(id) {
                    let replacement = if namespace.taken(id) {
                        namespace.new_id(&format!("dangling/{}/{id}", source.id))?
                    } else {
                        id.clone()
                    };
                    dangling.insert(id.clone(), replacement);
                }
                details.push(format!(
                    "{:?}: unresolved or excluded target {id} remains dangling as {}",
                    input.row.path, dangling[id]
                ));
            }
        }
        for (name, kind) in &added_types {
            namespace.draft.define_property(name, &kind.to_string())?;
        }
        let types = self
            .current
            .property_types
            .iter()
            .chain(added_types.iter())
            .map(|(name, kind)| (name.clone(), *kind))
            .collect();

        let mut installs = BTreeMap::new();
        let mut chosen_assets = BTreeSet::new();
        for input in inputs
            .values()
            .filter(|input| selected.contains_key(input.doc.id.as_str()))
        {
            for key in input
                .doc
                .managed
                .as_ref()
                .expect("checked attachment metadata")
            {
                if let Some((path, _)) = assets.get(key.as_str())
                    && (options.assets.is_empty() || options.assets.contains(*path))
                {
                    chosen_assets.insert(key.as_str());
                }
            }
        }
        for key in &chosen_assets {
            let (path, bytes) = &assets[key];
            let disposition = match self.root.managed_locations(key)? {
                (true, false) => {
                    links::compare_asset(&self.root.child("files")?, key, bytes)?;
                    "reuse"
                }
                (false, true) => {
                    links::compare_asset(&self.root.child("trash")?.child("files")?, key, bytes)?;
                    "restore from Trash"
                }
                (false, false) => {
                    installs.insert((*key).to_owned(), bytes.clone());
                    "copy"
                }
                (true, true) => {
                    return Err(Error::conflict(format!(
                        "duplicate destination asset {key}"
                    )));
                }
            };
            details.push(format!("Asset {path:?} → files/{key} ({disposition})"));
        }
        let mut versions = Vec::new();
        let anchors = inputs
            .values()
            .map(|input| (input.doc.id.as_str(), &input.markdown))
            .collect::<BTreeMap<_, _>>();
        // A proven duplicate may have been edited after its earlier import.
        let duplicate_anchors = residents
            .values()
            .filter_map(|entries| match entries.as_slice() {
                [entry] if entry.path.starts_with("notes") => {
                    Some((entry.doc.id.as_str(), Markdown::parse(entry.doc.body())))
                }
                _ => None,
            })
            .collect::<BTreeMap<_, _>>();
        let mapped_note = |id: &str| {
            mapping
                .get(id)
                .map(|(id, _)| id.as_str())
                .unwrap_or_else(|| dangling[id].as_str())
        };
        for input in inputs.values() {
            let Some(dest) = selected.get(input.doc.id.as_str()) else {
                continue;
            };
            let mut report = |detail| details.push(format!("{:?}: {detail}", input.row.path));
            let body = input.doc.body();
            let mut patches = Vec::new();
            for link in &input.markdown.native_links {
                if let NativeTarget::Note { id, anchor } = &link.target {
                    let new = mapped_note(id);
                    if let Some(anchor) = anchor {
                        let target = if selected.contains_key(id.as_str()) {
                            anchors.get(id.as_str()).copied()
                        } else {
                            duplicate_anchors.get(new)
                        };
                        if target.is_none_or(|target| {
                            target
                                .headings
                                .iter()
                                .filter(|heading| {
                                    heading
                                        .anchor
                                        .as_ref()
                                        .is_some_and(|item| item.id == *anchor)
                                })
                                .count()
                                != 1
                        }) {
                            report(format!("Unresolved section {id}#{anchor}"));
                        }
                    }
                    if id != new {
                        let start = link.target_span.start;
                        patches.push((start..start + id.len(), new.to_owned()));
                    }
                }
            }
            for (url, span, start) in markdown_destinations(body, &input.markdown) {
                let Some(local) = LocalLink::resolve(&input.row.source_path, url) else {
                    continue;
                };
                let target = if let Some(key) = local.asset() {
                    chosen_assets.contains(key).then(|| format!("files/{key}"))
                } else {
                    physical_paths
                        .get(local.path.as_str())
                        .and_then(|id| mapping.get(*id))
                        .map(|(_, path)| path.clone())
                };
                if let Some(target) = target
                    && let Some(range) = links::destination_span(body, url, &span, start)
                {
                    patches.push((
                        range,
                        format!("{}{}", url_from(&dest.path, &target, None), local.suffix),
                    ));
                } else {
                    report(format!(
                        "Unresolved local Markdown reference {url:?} kept verbatim"
                    ));
                }
            }
            let body = apply_patches(body, &patches)?;
            let path = self.root.path.join(&dest.path);
            let mut doc = input.doc.transfer_copy(
                &path,
                &dest.id,
                &dest.title,
                &body,
                &dest.folder,
                &input.origin,
            )?;
            let metadata = doc.metadata.as_ref().expect("checked metadata");
            let related = metadata
                .related
                .iter()
                .map(|id| mapped_note(id).to_owned())
                .collect::<Vec<_>>();
            let modified = doc.modified.clone();
            if let Some(after) = doc.edit_metadata(
                &path,
                MetadataEdit::RelatedList(&related),
                &types,
                &modified,
            )? {
                doc = after;
            }
            for (name, value) in &input.properties {
                let Ok(mut value) = value.clone() else {
                    continue;
                };
                let items = match &mut value {
                    PropertyValue::List(items) => items.as_mut_slice(),
                    item => std::slice::from_mut(item),
                };
                let mut changed = false;
                for item in items {
                    if let PropertyValue::Note(id) = item
                        && mapped_note(id) != id
                    {
                        *id = mapped_note(id).to_owned();
                        changed = true;
                    }
                }
                if changed
                    && let Some(after) = doc.edit_metadata(
                        &path,
                        MetadataEdit::Property {
                            name,
                            value: Some(&value.edit_value()),
                        },
                        &types,
                        &modified,
                    )?
                {
                    doc = after;
                }
            }
            let detach = doc
                .attachments
                .iter()
                .enumerate()
                .filter_map(|(index, attachment)| {
                    let attachment = attachment.as_ref().expect("checked attachments");
                    if let AttachmentTarget::Managed { sha256, name } = &attachment.target
                        && !chosen_assets.contains(sha256.as_str())
                    {
                        report(format!(
                            "Managed attachment {name:?} ({sha256}) omitted from transfer"
                        ));
                        return Some(index);
                    }
                    None
                })
                .collect::<Vec<_>>();
            for index in detach.into_iter().rev() {
                if let Some(after) =
                    doc.edit_metadata(&path, MetadataEdit::Detach(index), &types, &modified)?
                {
                    doc = after;
                }
            }
            versions.push(Version {
                path: dest.path.clone(),
                before: None,
                after: doc,
            });
        }

        transfer_roles(&manifest, &mut namespace, &homes, &selected, &mut details)?;
        let (folders, proposal) = namespace.finish();
        let proposed = parse_proposal(self.root, &proposal)?;
        self.inventory.validate_navigation(&proposed, &versions)?;
        let mut preview = ImportPreview {
            source: self.source,
            expected: String::new(),
            notes: rows,
            folders,
            details,
        };
        let token = serde_json::to_vec(&(
            self.library.id(),
            self.root.identity()?,
            self.tree.identity()?,
            checksum(&self.current.source),
            checksum(&proposal),
            digest,
            options,
            &preview,
            versions
                .iter()
                .map(|version| checksum(version.after.source.as_bytes()))
                .collect::<Vec<_>>(),
        ))
        .map_err(|error| Error::invalid(None, format!("encode transfer preview: {error}")))?;
        preview.expected = checksum(&token);
        let notes = versions.len();
        let installed_assets = installs.len();
        let operation = if let Some(expected) = expected {
            if expected != preview.expected {
                return Err(Error::conflict(
                    "transfer preview changed. Run a fresh dry run.",
                ));
            }
            let change = (proposal != self.current.source).then_some(CompanionVersion {
                before: self.current.source.clone(),
                after: proposal,
            });
            if versions.is_empty() {
                if change.is_some() {
                    Some(self.root.publish_changes(
                        self.library.id(),
                        versions,
                        change,
                        false,
                        self.library.revision_limit,
                    )?)
                } else {
                    None
                }
            } else {
                Some(self.root.publish_import(
                    self.library.id(),
                    versions,
                    change,
                    self.library.revision_limit,
                    &installs,
                )?)
            }
        } else {
            None
        };
        Ok(Imported {
            operation,
            notes,
            installed_assets,
            preview,
        })
    }
}

struct Bundle<'a> {
    inputs: BTreeMap<&'a str, NativeNote<'a>>,
    assets: BTreeMap<&'a str, (&'a str, Vec<u8>)>,
    physical_paths: BTreeMap<&'a str, &'a str>,
    ids: BTreeSet<&'a str>,
}

impl<'a> Bundle<'a> {
    fn read(
        tree: &Directory,
        manifest: &'a ExportManifest,
        source: &Companion,
        options: &ImportOptions,
    ) -> Result<Self, Error> {
        let manifest_path = tree.path.join(MANIFEST);
        let invalid = |detail| Error::invalid(Some(&manifest_path), detail);
        let mut paths = BTreeSet::new();
        let homes = manifest
            .folders
            .iter()
            .map(|folder| folder.id.as_str())
            .collect::<BTreeSet<_>>();
        let mut ids = BTreeSet::new();
        let mut physical_paths = BTreeMap::new();
        let mut inputs = BTreeMap::new();
        for row in &manifest.notes {
            if !valid_short_id(&row.id)
                || !ids.insert(row.id.as_str())
                || !homes.contains(row.folder.as_str())
                || note_path(Path::new(&row.source_path)).is_err()
                || physical_paths
                    .insert(row.source_path.as_str(), row.id.as_str())
                    .is_some()
            {
                return Err(invalid("duplicate or invalid note mapping"));
            }
            let bytes = payload(tree, &row.path, &row.sha256, "notes/", &mut paths)?;
            let doc = Document::parse(&tree.path.join(&row.path), bytes)?;
            if doc.id != row.id || doc.title != row.title || doc.folder != row.folder {
                return Err(invalid(
                    "note identity, title or folder differs from the manifest",
                ));
            }
            let markdown = Markdown::parse(doc.body());
            let properties = doc.typed_properties(&source.property_types);
            let targets = markdown
                .native_links
                .iter()
                .filter_map(|link| match &link.target {
                    NativeTarget::Note { id, .. } => Some(id.as_str()),
                    _ => None,
                })
                .chain(
                    doc.metadata
                        .iter()
                        .flat_map(|metadata| metadata.related.iter().map(String::as_str)),
                )
                .chain(
                    properties
                        .values()
                        .filter_map(|value| value.as_ref().ok())
                        .flat_map(PropertyValue::note_ids),
                )
                .map(str::to_owned)
                .collect();
            let origin = checksum(format!("{}\0{}", source.id, doc.id).as_bytes());
            inputs.insert(
                row.path.as_str(),
                NativeNote {
                    row,
                    doc,
                    origin,
                    markdown,
                    targets,
                    properties,
                },
            );
        }
        let mut assets = BTreeMap::new();
        let mut asset_paths = BTreeSet::new();
        for item in &manifest.assets {
            let bytes = payload(tree, &item.path, &item.sha256, "assets/", &mut paths)?;
            if assets
                .insert(item.sha256.as_str(), (item.path.as_str(), bytes))
                .is_some()
            {
                return Err(invalid("duplicate managed asset digest"));
            }
            asset_paths.insert(item.path.as_str());
        }
        for path in &options.notes {
            if !inputs.contains_key(path.as_str()) {
                return Err(Error::missing(format!(
                    "note {path:?} is unavailable in the export"
                )));
            }
        }
        for path in &options.assets {
            if !asset_paths.contains(path.as_str()) {
                return Err(Error::missing(format!(
                    "asset {path:?} is unavailable in the export"
                )));
            }
        }

        Ok(Self {
            inputs,
            assets,
            physical_paths,
            ids,
        })
    }
}

fn payload(
    tree: &Directory,
    path: &str,
    digest: &str,
    prefix: &str,
    paths: &mut BTreeSet<String>,
) -> Result<Vec<u8>, Error> {
    if !path.starts_with(prefix)
        || local_path("", path).as_deref() != Some(path)
        || !valid_digest(digest)
        || !paths.insert(path.to_owned())
    {
        return Err(Error::invalid(
            Some(&tree.path.join(MANIFEST)),
            format!("invalid or duplicate payload path {path:?}"),
        ));
    }
    let bytes = links::read_asset(tree, path, true)?.expect("requested payload");
    if checksum(&bytes) != digest {
        return Err(Error::conflict(format!(
            "Export payload {path:?} does not match the manifest digest"
        )));
    }
    Ok(bytes)
}

fn source_companion(tree: &Directory, manifest: &ExportManifest) -> Result<Companion, Error> {
    let path = tree.path.join(MANIFEST);
    let mut folders = manifest
        .folders
        .iter()
        .map(|folder| json!(folder))
        .collect::<Vec<_>>();
    // Companion validation also checks the folder graph for missing parents and cycles.
    let mut names = manifest
        .folders
        .iter()
        .map(|folder| name_key(&folder.name))
        .collect::<Result<BTreeSet<_>, _>>()
        .map_err(|detail| Error::invalid(Some(&path), detail))?;
    for id in [&manifest.inbox_folder, &manifest.templates_folder] {
        if manifest.folders.iter().all(|folder| &folder.id != id) {
            let name = (0..)
                .map(|n| format!("Omitted {id} {n}"))
                .find(|name| names.insert(name_key(name).unwrap()))
                .unwrap();
            folders.push(json!({"id": id, "name": name, "parent": null}));
        }
    }
    let value = json!({
        "format": 1,
        "library_id": manifest.library_id,
        "inbox_folder": manifest.inbox_folder,
        "inbox_note": manifest.inbox_note,
        "templates_folder": manifest.templates_folder,
        "folders": folders,
        "property_types": manifest.property_types,
        "bookmarks": manifest.bookmarks,
        "template_destinations": manifest.template_destinations,
        "searches": [],
        "retired_notes": []
    });
    Companion::parse(
        &path,
        serde_json::to_vec(&value).expect("serializable companion"),
    )
}

fn map_folder(
    id: &str,
    source: &Companion,
    namespace: &mut Namespace<'_>,
    homes: &mut BTreeMap<String, String>,
) -> Result<String, Error> {
    if let Some(home) = homes.get(id) {
        return Ok(home.clone());
    }
    let home = if id == source.inbox_folder {
        namespace.companion.inbox_folder.clone()
    } else if id == source.templates_folder {
        namespace.companion.templates_folder.clone()
    } else {
        let record = &source.folders[id];
        let parent = record
            .parent
            .as_deref()
            .map(|parent| map_folder(parent, source, namespace, homes))
            .transpose()?;
        let home = namespace.folder(parent, &record.name)?;
        if home == namespace.companion.inbox_folder || home == namespace.companion.templates_folder
        {
            return Err(Error::conflict(format!(
                "Source folder {:?} conflicts with a destination system folder",
                record.name
            )));
        }
        home
    };
    homes.insert(id.to_owned(), home.clone());
    Ok(home)
}

fn transfer_roles(
    manifest: &ExportManifest,
    namespace: &mut Namespace<'_>,
    homes: &BTreeMap<String, String>,
    selected: &BTreeMap<&str, Destination>,
    details: &mut Vec<String>,
) -> Result<(), Error> {
    for folder in &manifest.folders {
        let Some(home) = homes.get(&folder.id) else {
            continue;
        };
        let resident = namespace.companion.folders.get(home);
        for (key, reference, existing) in [
            (
                "overview",
                &folder.overview,
                resident.and_then(|folder| folder.overview.as_ref()),
            ),
            (
                "default_template",
                &folder.default_template,
                resident.and_then(|folder| folder.default_template.as_ref()),
            ),
        ] {
            if let Some(id) = reference {
                if let Some(dest) = selected.get(id.as_str())
                    && existing.is_none()
                    && (key != "overview" || &dest.folder == home)
                {
                    namespace
                        .draft
                        .folder(home, &[(key, Some(json!(dest.id)))])?;
                    details.push(format!(
                        "Set {key} in {:?} to {}",
                        namespace.folder_path(home),
                        dest.id
                    ));
                } else {
                    details.push(format!("Skipped {key} target {id} for {:?} (existing role or target not newly included)", namespace.folder_path(home)));
                }
            }
        }
    }
    for (id, folder) in &manifest.template_destinations {
        if let Some(template) = selected.get(id.as_str()) {
            if let Some(home) = homes.get(folder) {
                namespace
                    .draft
                    .template_destination(&template.id, Some(home))?;
                details.push(format!(
                    "Set template {} destination to {:?}",
                    template.id,
                    namespace.folder_path(home)
                ));
            } else {
                details.push(format!(
                    "Skipped unavailable destination folder for template {id}"
                ));
            }
        }
    }
    for id in &manifest.bookmarks {
        if let Some(dest) = selected.get(id.as_str()) {
            namespace.draft.append_item("bookmarks", &json!(dest.id))?;
            details.push(format!("Bookmark transferred note {}", dest.id));
        }
    }
    Ok(())
}
