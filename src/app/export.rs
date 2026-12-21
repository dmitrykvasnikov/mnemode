pub(super) mod markdown;

use super::{Inventory, Library};
use crate::{
    Error,
    domain::{checksum, name_key, valid_digest},
    format::{
        companion::{CheckedJson, Companion},
        note::AttachmentTarget,
    },
    store::{Directory, io_error},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

pub(super) const MANIFEST: &str = "mnemode-export.json";

#[derive(Clone, Default, Serialize)]
pub struct ExportOptions {
    /// An empty selection exports the whole library, or the selected subtree.
    pub notes: BTreeSet<String>,
    pub folder: Option<String>,
    pub portable: bool,
    /// An empty selection includes all referenced managed files.
    pub assets: BTreeSet<String>,
    pub no_assets: bool,
}

#[derive(Serialize)]
pub struct ExportPreview {
    pub destination: PathBuf,
    pub expected: String,
    pub manifest: ExportManifest,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportManifest {
    pub export_format: u32,
    pub library_id: String,
    pub portable: bool,
    pub inbox_folder: String,
    pub inbox_note: String,
    pub templates_folder: String,
    pub folders: Vec<ExportFolder>,
    pub property_types: BTreeMap<String, String>,
    pub bookmarks: Vec<String>,
    pub template_destinations: BTreeMap<String, String>,
    pub notes: Vec<ExportNote>,
    pub assets: Vec<ExportAsset>,
    pub details: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportFolder {
    pub id: String,
    pub parent: Option<String>,
    pub name: String,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overview: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_template: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportNote {
    pub id: String,
    pub title: String,
    pub folder: String,
    pub source_path: String,
    pub path: String,
    pub sha256: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportAsset {
    pub path: String,
    pub sha256: String,
}

impl Library {
    pub fn preview_export(
        &self,
        destination: &Path,
        options: &ExportOptions,
    ) -> Result<ExportPreview, Error> {
        self.export_plan(destination, options, None)
    }

    pub fn apply_export(
        &self,
        destination: &Path,
        options: &ExportOptions,
        expected: &str,
    ) -> Result<ExportPreview, Error> {
        self.export_plan(destination, options, Some(expected))
    }

    fn export_plan(
        &self,
        destination: &Path,
        options: &ExportOptions,
        expected: Option<&str>,
    ) -> Result<ExportPreview, Error> {
        let (root, _guard, companion, inventory) = self.scan(false)?;
        inventory.validate_ids(&companion)?;
        let destination = std::path::absolute(destination)
            .map_err(|error| io_error("resolve export destination", destination, error))?;
        let name = destination
            .file_name()
            .ok_or_else(|| Error::invalid(Some(&destination), "choose a new export directory"))?;
        let parent = Directory::open(destination.parent().unwrap())?;
        if parent.path.starts_with(&root.path) || parent.identity()? == root.identity()? {
            return Err(Error::invalid(
                Some(&destination),
                "choose an export directory outside the source library",
            ));
        }
        if parent.exists(name)? {
            return Err(Error::conflict(format!(
                "export destination already exists: {:?}",
                destination
            )));
        }
        let (manifest, files) = build(&root, &companion, &inventory, options)?;
        let manifest_bytes = serde_json::to_vec_pretty(&manifest)
            .map_err(|error| Error::invalid(None, format!("encode export manifest: {error}")))?;
        let token = serde_json::to_vec(&(
            root.identity()?,
            parent.identity()?,
            &destination,
            options,
            checksum(&manifest_bytes),
        ))
        .map_err(|error| Error::invalid(None, format!("encode export preview: {error}")))?;
        let token = checksum(&token);
        if let Some(expected) = expected {
            if token != expected {
                return Err(Error::conflict(
                    "export preview changed. Run a fresh dry run.",
                ));
            }
            parent.publish_export(
                name,
                manifest.folders.iter().map(|folder| folder.path.as_str()),
                files
                    .into_iter()
                    .chain([(MANIFEST.to_owned(), manifest_bytes)]),
            )?;
        }
        Ok(ExportPreview {
            destination,
            expected: token,
            manifest,
        })
    }
}

fn ancestors<'a>(companion: &'a Companion, folder: &'a str) -> impl Iterator<Item = &'a str> {
    std::iter::successors(Some(folder), |id| companion.folders[*id].parent.as_deref())
}

type Payloads = BTreeMap<String, Vec<u8>>;

fn build(
    root: &Directory,
    companion: &Companion,
    inventory: &Inventory,
    options: &ExportOptions,
) -> Result<(ExportManifest, Payloads), Error> {
    if options.folder.is_some() && !options.notes.is_empty() {
        return Err(Error::invalid(None, "choose note IDs or a subtree"));
    }
    if (options.no_assets && !options.assets.is_empty())
        || options.assets.iter().any(|key| !valid_digest(key))
    {
        return Err(Error::invalid(
            None,
            "choose managed SHA-256 digests or exclude all assets",
        ));
    }
    let subtree = options
        .folder
        .as_deref()
        .map(|folder| companion.resolve_folder(folder))
        .transpose()?;
    let selected = options
        .notes
        .iter()
        .map(|id| inventory.lookup_index(id, companion))
        .collect::<Result<BTreeSet<_>, _>>()?;
    let mut docs = inventory
        .active
        .iter()
        .enumerate()
        .filter(|(index, entry)| {
            (selected.is_empty() || selected.contains(index))
                && subtree.is_none_or(|folder| {
                    ancestors(companion, &entry.doc.folder).any(|id| id == folder)
                })
        })
        .map(|(_, entry)| &entry.doc)
        .collect::<Vec<_>>();
    docs.sort_unstable_by_key(|doc| &doc.id);
    let mut folders = BTreeSet::new();
    if selected.is_empty() {
        for id in companion.folders.keys() {
            if subtree.is_none_or(|folder| ancestors(companion, id).any(|id| id == folder)) {
                folders.extend(ancestors(companion, id));
            }
        }
    }
    for doc in &docs {
        folders.extend(ancestors(companion, &doc.folder));
    }

    let mut details = Vec::new();
    let mut paths = Paths::default();
    let mut folder_paths = BTreeMap::<&str, String>::new();
    let notes = docs
        .iter()
        .map(|doc| doc.id.as_str())
        .collect::<BTreeSet<_>>();
    let mut ordered = folders.iter().copied().collect::<Vec<_>>();
    ordered.sort_by_key(|id| (ancestors(companion, id).count(), *id));
    let export_folders = ordered
        .into_iter()
        .map(|id| {
            let folder = &companion.folders[id];
            let parent = folder
                .parent
                .as_ref()
                .map_or("notes", |parent| folder_paths[parent.as_str()].as_str());
            let path = paths.assign(parent, &folder.name, "", id, &mut details);
            folder_paths.insert(id, path.clone());
            let mut role = |name, target: &Option<String>| {
                target.as_ref().and_then(|target| {
                    if notes.contains(target.as_str()) {
                        Some(target.clone())
                    } else {
                        details.push(format!(
                            "Folder {id} {name} target {target} is outside the export"
                        ));
                        None
                    }
                })
            };
            ExportFolder {
                id: id.into(),
                parent: folder.parent.clone(),
                name: folder.name.clone(),
                path,
                overview: role("overview", &folder.overview),
                default_template: role("default template", &folder.default_template),
            }
        })
        .collect::<Vec<_>>();
    let note_paths = docs
        .iter()
        .map(|doc| {
            let path = paths.assign(
                &folder_paths[doc.folder.as_str()],
                &doc.title,
                ".md",
                &doc.id,
                &mut details,
            );
            (doc.id.as_str(), path)
        })
        .collect::<BTreeMap<_, _>>();
    let template_destinations = companion
        .template_destinations
        .iter()
        .filter(|(id, _)| notes.contains(id.as_str()))
        .filter_map(|(id, folder)| {
            if folders.contains(folder.as_str()) {
                Some((id.clone(), folder.clone()))
            } else {
                details.push(format!(
                    "Template {id} destination {folder} is outside the export"
                ));
                None
            }
        })
        .collect();
    if let Some(id) = &companion.capture_note
        && notes.contains(id.as_str())
    {
        details.push(format!(
            "Capture destination {id} is library-specific and will not be transferred"
        ));
    }
    let mut files = BTreeMap::new();
    let mut asset_paths = BTreeMap::new();
    let mut asset_names = BTreeMap::new();
    for doc in &docs {
        for attachment in doc
            .attachments
            .iter()
            .filter_map(|attachment| attachment.as_ref().ok())
        {
            if let AttachmentTarget::Managed { sha256, name } = &attachment.target {
                asset_names.entry(sha256.as_str()).or_insert(name.as_str());
            }
        }
    }
    if let Some(key) = options
        .assets
        .iter()
        .find(|key| !asset_names.contains_key(key.as_str()))
    {
        return Err(Error::missing(format!(
            "managed file {key} is not referenced by the selection"
        )));
    }
    for (key, name) in asset_names {
        if options.no_assets || (!options.assets.is_empty() && !options.assets.contains(key)) {
            continue;
        }
        match root.child("files").and_then(|dir| dir.read(key.as_ref())) {
            Ok(bytes) if checksum(&bytes) == key => {
                let path = format!("assets/{key}/{}", safe_component(name));
                if name != safe_component(name) {
                    details.push(format!("Managed filename {name:?} maps to {path:?}"));
                }
                files.insert(path.clone(), bytes);
                asset_paths.insert(key, path);
            }
            Ok(_) => details.push(format!(
                "Damaged managed file {key} omitted (digest mismatch)"
            )),
            Err(error) => details.push(format!("Unavailable managed file {key} omitted ({error})")),
        }
    }
    let projection = markdown::Projection::new(inventory, note_paths, &asset_paths);
    let mut property_types = BTreeMap::new();
    let mut export_notes = Vec::new();
    for doc in docs {
        let properties = doc.typed_properties(&companion.property_types);
        property_types.extend(properties.keys().filter_map(|name| {
            companion
                .property_types
                .get(name)
                .map(|kind| (name.clone(), kind.to_string()))
        }));
        let path = projection.paths[doc.id.as_str()].clone();
        let body = projection.note(doc, options.portable, &properties, &mut details)?;
        export_notes.push(ExportNote {
            id: doc.id.clone(),
            title: doc.title.clone(),
            folder: doc.folder.clone(),
            source_path: projection.source_paths[doc.id.as_str()].to_owned(),
            sha256: checksum(&body),
            path: path.clone(),
        });
        files.insert(path, body);
    }
    let manifest = ExportManifest {
        export_format: 1,
        library_id: companion.id.clone(),
        portable: options.portable,
        inbox_folder: companion.inbox_folder.clone(),
        inbox_note: companion.inbox_note.clone(),
        templates_folder: companion.templates_folder.clone(),
        folders: export_folders,
        property_types,
        bookmarks: companion
            .bookmarks
            .iter()
            .filter(|id| notes.contains(id.as_str()))
            .cloned()
            .collect(),
        template_destinations,
        notes: export_notes,
        assets: asset_paths
            .into_iter()
            .map(|(key, path)| ExportAsset {
                path,
                sha256: key.into(),
            })
            .collect(),
        details,
    };
    Ok((manifest, files))
}

impl ExportManifest {
    pub(super) fn read(tree: &Directory) -> Result<(Self, String), Error> {
        let path = tree.path.join(MANIFEST);
        let bytes = tree.read(MANIFEST.as_ref())?;
        let invalid = |e| Error::invalid(Some(&path), format!("invalid export manifest: {e}"));
        let CheckedJson(value) = serde_json::from_slice(&bytes).map_err(invalid)?;
        match value["export_format"].as_u64() {
            Some(1) => (),
            Some(version) => return Err(Error::UnsupportedFormat { path, version }),
            None => return Err(Error::invalid(Some(&path), "missing export format")),
        }
        let manifest = serde_json::from_value(value).map_err(invalid)?;
        Ok((manifest, checksum(&bytes)))
    }
}

#[derive(Default)]
struct Paths(BTreeSet<(String, String)>);

impl Paths {
    fn assign(
        &mut self,
        parent: &str,
        title: &str,
        extension: &str,
        id: &str,
        details: &mut Vec<String>,
    ) -> String {
        let base = safe_component(title);
        for sequence in 0.. {
            let name = match sequence {
                0 => format!("{base}{extension}"),
                1 => format!("{base}--{id}{extension}"),
                _ => format!("{base}--{id}-{sequence}{extension}"),
            };
            if self.0.insert((parent.into(), name_key(&name).unwrap())) {
                let path = format!("{parent}/{name}");
                if name != format!("{title}{extension}") {
                    details.push(format!("{title:?} ({id}) maps to {path:?}"));
                }
                return path;
            }
        }
        unreachable!()
    }
}

fn safe_component(input: &str) -> String {
    let end = input.floor_char_boundary(180);
    let name = input[..end].replace(
        |c: char| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        },
        "_",
    );
    let name = name.trim_matches(|c: char| c == '.' || c.is_whitespace());
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix).is_some_and(|number| {
                matches!(
                    number,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        });
    if name.is_empty() || reserved {
        format!("_{name}")
    } else {
        name.into()
    }
}
