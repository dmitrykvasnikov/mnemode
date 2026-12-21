pub(super) mod links;
mod native;

use super::{Inventory, Library, navigation::parse_proposal, now};
use crate::{
    Error,
    domain::{checksum, name_key, valid_short_id},
    format::{
        companion::{Companion, CompanionDraft},
        markdown::Markdown,
        note::{Document, ImportSource},
    },
    store::{
        Directory,
        history::{CompanionVersion, Version},
    },
};
use serde::Serialize;
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path, PathBuf},
};

#[derive(Default, Serialize)]
pub struct ImportOptions {
    /// An empty selection includes every discovered Markdown file.
    pub notes: BTreeSet<String>,
    /// Copy only these paths, and only when referenced by an included note.
    pub assets: BTreeSet<String>,
    pub rename_collisions: bool,
}

#[derive(Serialize)]
pub struct ImportPreview {
    pub source: PathBuf,
    pub expected: String,
    pub notes: Vec<ImportNote>,
    pub folders: Vec<String>,
    pub details: Vec<String>,
}

#[derive(Serialize)]
pub struct ImportNote {
    pub source: String,
    pub destination: Option<ImportDestination>,
    pub detail: String,
}

#[derive(Serialize)]
pub struct ImportDestination {
    pub id: String,
    pub title: String,
    pub folder: String,
    pub path: String,
}

#[derive(Serialize)]
pub struct Imported {
    pub operation: Option<String>,
    pub notes: usize,
    pub installed_assets: usize,
    pub preview: ImportPreview,
}

struct Input<'a> {
    path: &'a str,
    fingerprint: String,
    metadata: ImportSource<'a>,
    markdown: Markdown,
}

impl Library {
    pub fn preview_import(
        &self,
        source: &Path,
        options: &ImportOptions,
    ) -> Result<ImportPreview, Error> {
        Ok(self.import_plan(source, options, None)?.preview)
    }

    pub fn apply_import(
        &self,
        source: &Path,
        options: &ImportOptions,
        expected: &str,
    ) -> Result<Imported, Error> {
        self.import_plan(source, options, Some(expected))
    }

    fn import_plan(
        &self,
        source: &Path,
        options: &ImportOptions,
        expected: Option<&str>,
    ) -> Result<Imported, Error> {
        let (root, _guard, companion, mut inventory) = self.scan(expected.is_some())?;
        inventory.validate_ids(&companion)?;
        inventory.trash_entries()?;
        inventory.reserve_retained(&root)?;
        let (tree, source, single) = open_source(source, &root)?;
        if single.is_none() && tree.exists(super::export::MANIFEST.as_ref())? {
            return native::TransferImport {
                library: self,
                root: &root,
                current: &companion,
                inventory: &inventory,
                tree: &tree,
                source,
            }
            .plan(options, expected);
        }
        let mut details = Vec::new();
        let mut catalog = BTreeMap::new();
        if let Some(name) = single {
            catalog.insert(name.clone(), tree.read(name.as_ref())?);
        } else {
            discover(&tree, "", &mut catalog, &mut details)?;
        }
        for path in options.notes.iter().chain(&options.assets) {
            if local_path("", path).as_deref() != Some(path.as_str()) {
                return Err(Error::invalid(
                    None,
                    format!("use a source-root-relative selection: {path:?}"),
                ));
            }
        }
        for path in &options.notes {
            if !catalog.contains_key(path) {
                return Err(Error::missing(format!(
                    "selected Markdown file is unavailable: {path:?}"
                )));
            }
        }
        let mut rows = Vec::new();
        let mut inputs = Vec::new();
        let fingerprints = catalog
            .iter()
            .map(|(path, bytes)| (path, checksum(bytes)))
            .collect::<BTreeMap<_, _>>();
        let mut namespace = Namespace::new(&companion, &inventory);
        let mut existing = BTreeMap::new();
        for entry in inventory.active.iter().chain(&inventory.trash) {
            if let Some(fingerprint) = entry.doc.import_fingerprint() {
                existing
                    .entry(fingerprint)
                    .or_insert_with(Vec::new)
                    .push(entry);
            }
        }
        for (path, bytes) in &catalog {
            match std::str::from_utf8(bytes) {
                Ok(source) => {
                    let metadata = ImportSource::read(source);
                    let markdown = if metadata.opaque_body {
                        Markdown::default()
                    } else {
                        Markdown::parse(metadata.body)
                    };
                    inputs.push(Input {
                        path,
                        fingerprint: checksum(format!("{path}\0{}", fingerprints[path]).as_bytes()),
                        metadata,
                        markdown,
                    });
                }
                Err(_) => rows.push(ImportNote {
                    source: path.clone(),
                    destination: None,
                    detail: "Skipped invalid UTF-8".into(),
                }),
            }
        }

        // Source IDs are reserved before allocation so no generated ID can
        // change the meaning of an unresolved source link.
        let mut source_ids = BTreeMap::<&str, usize>::new();
        for input in &inputs {
            if let Some(id) = input.metadata.id.as_deref() {
                *source_ids.entry(id).or_default() += 1;
            }
        }
        namespace
            .reserved
            .extend(source_ids.keys().map(|id| (*id).to_owned()));
        namespace.reserved.extend(
            inputs
                .iter()
                .flat_map(|input| input.markdown.native_links.iter())
                .filter_map(|link| match &link.target {
                    crate::markdown::NativeTarget::Note { id, .. } => Some(id.clone()),
                    _ => None,
                }),
        );
        let mut selected = BTreeMap::new();
        let mut duplicate_targets = BTreeMap::new();
        for input in &inputs {
            let path = input.path;
            let (destination, detail) =
                if !options.notes.is_empty() && !options.notes.contains(path) {
                    (None, "Excluded by selection".into())
                } else if let Some(matches) = existing.get(&input.fingerprint) {
                    if let [entry] = matches.as_slice()
                        && entry.path.starts_with("notes")
                    {
                        duplicate_targets.insert(path, *entry);
                    }
                    let ids = matches
                        .iter()
                        .map(|e| e.doc.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    (None, format!("Duplicate source already present ({ids})"))
                } else {
                    details.extend(
                        input
                            .metadata
                            .issues
                            .iter()
                            .map(|issue| format!("{path:?}: {issue}")),
                    );
                    for diagnostic in &input.markdown.diagnostics {
                        if diagnostic.kind != crate::markdown::DiagnosticKind::MalformedNativeLink {
                            details.push(format!(
                                "{path:?}: {:?} at body byte {} preserved",
                                diagnostic.kind, diagnostic.span.start
                            ));
                        }
                    }
                    let stem = stem(path);
                    let title = input.metadata.title.as_deref().unwrap_or(stem);
                    if name_key(title).is_err()
                        || parent(path)
                            .split('/')
                            .any(|name| !name.is_empty() && name_key(name).is_err())
                    {
                        (None, "Skipped invalid title or directory name".into())
                    } else {
                        let folder = namespace.home(input, &mut details)?;
                        let (title, renamed) =
                            namespace.title(&folder, title, options.rename_collisions)?;
                        if let Some(title) = title {
                            let given = input.metadata.id.as_deref();
                            let id = match given {
                                Some(id) if source_ids[id] == 1 && !namespace.taken(id) => {
                                    id.to_owned()
                                }
                                _ => namespace.new_id(&format!("note/{path}"))?,
                            };
                            namespace.reserved.insert(id.clone());
                            if given.is_some_and(|given| given != id) {
                                details.push(format!(
                                    "{path:?}: duplicate or reserved ID {} maps to {id}",
                                    given.unwrap()
                                ));
                            }
                            let destination = ImportDestination {
                                path: root.new_note_path(&title, &id)?,
                                folder: namespace.folder_path(&folder),
                                title,
                                id,
                            };
                            selected.insert(path, (rows.len(), folder));
                            (
                                Some(destination),
                                if renamed {
                                    "Import with renamed title (collision)".into()
                                } else {
                                    "Import".into()
                                },
                            )
                        } else {
                            (
                                None,
                                format!(
                                    "Title collision in {}. Select one source or enable rename.",
                                    namespace.folder_path(&folder)
                                ),
                            )
                        }
                    }
                };
            rows.push(ImportNote {
                source: path.to_owned(),
                destination,
                detail,
            });
        }

        let mut link_plan =
            links::LinkPlan::new(&tree, &root, &inventory, &companion, options, &mut details);
        link_plan.resolve(&inputs, &rows, &selected, &duplicate_targets)?;
        let timestamp = now()?;
        let mut versions = Vec::new();
        for input in &inputs {
            if let Some((index, folder)) = selected.get(input.path) {
                let destination = rows[*index].destination.as_ref().unwrap();
                let (body, assets) = link_plan.note(input)?;
                let envelope = Document::new_source(
                    &destination.id,
                    &destination.title,
                    folder,
                    &timestamp,
                    "",
                );
                let source = input
                    .metadata
                    .write(envelope, &input.fingerprint, &assets, &body);
                let after = Document::parse(&root.path.join(&destination.path), source)?;
                versions.push(Version {
                    path: destination.path.clone(),
                    before: None,
                    after,
                });
            }
        }
        let installs = link_plan.finish();
        let (folders, proposal) = namespace.finish();
        let proposed = parse_proposal(&root, &proposal)?;
        inventory.validate_navigation(&proposed, &versions)?;
        let companion_change = (proposal != companion.source).then_some(CompanionVersion {
            before: companion.source.clone(),
            after: proposal,
        });
        rows.sort_by(|a, b| a.source.cmp(&b.source));
        let mut preview = ImportPreview {
            source,
            expected: String::new(),
            notes: rows,
            folders,
            details,
        };
        let token = serde_json::to_vec(&(
            self.id(),
            self.scope.directory,
            tree.identity()?,
            checksum(&companion.source),
            options,
            fingerprints,
            &preview,
        ))
        .map_err(|e| Error::invalid(None, format!("cannot encode import preview: {e}")))?;
        preview.expected = checksum(&token);
        let notes = versions.len();
        let installed_assets = installs.len();
        let operation = if let Some(expected) = expected {
            if expected != preview.expected {
                return Err(Error::conflict(
                    "import preview changed. Run a fresh dry run with the same selections.",
                ));
            }
            if versions.is_empty() {
                None
            } else {
                Some(root.publish_import(
                    self.id(),
                    versions,
                    companion_change,
                    self.revision_limit,
                    &installs,
                )?)
            }
        } else {
            None
        };
        Ok(Imported {
            preview,
            notes,
            installed_assets,
            operation,
        })
    }
}

fn open_source(
    source: &Path,
    library: &Directory,
) -> Result<(Directory, PathBuf, Option<String>), Error> {
    let source = std::path::absolute(source)
        .map_err(|e| crate::store::io_error("resolve source", source, e))?;
    let (tree, single) = if is_markdown(&source) && !source.is_dir() {
        let name = source
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| Error::invalid(Some(&source), "expected a UTF-8 Markdown filename"))?;
        (
            Directory::open(source.parent().unwrap())?,
            Some(name.to_owned()),
        )
    } else {
        (Directory::open(&source)?, None)
    };
    if tree.path.starts_with(&library.path)
        || library.path.starts_with(&tree.path)
        || tree.identity()? == library.identity()?
    {
        return Err(Error::invalid(
            Some(&source),
            "source and destination library must be separate trees",
        ));
    }
    Ok((tree, source, single))
}

fn discover(
    dir: &Directory,
    prefix: &str,
    files: &mut BTreeMap<String, Vec<u8>>,
    details: &mut Vec<String>,
) -> Result<(), Error> {
    use rustix::fs::FileType;
    for (name, kind) in dir.entries()? {
        let Some(name) = name.to_str() else {
            details.push(format!(
                "Skipped non-UTF-8 filename {:?}",
                dir.path.join(name)
            ));
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let path = if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}/{name}")
        };
        match kind {
            FileType::Directory => discover(&dir.child(name)?, &path, files, details)?,
            FileType::RegularFile if is_markdown(Path::new(name)) => {
                match dir.read(name.as_ref()) {
                    Ok(bytes) => {
                        files.insert(path, bytes);
                    }
                    Err(error) => details.push(format!("Skipped {path:?}: {error}")),
                }
            }
            FileType::RegularFile => (),
            _ => details.push(format!("Skipped {path:?}: symlink or special file")),
        }
    }
    Ok(())
}

fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"))
}

pub(super) fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn stem(path: &str) -> &str {
    Path::new(path)
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
}

pub(super) fn local_path(parent: &str, path: &str) -> Option<String> {
    if path.is_empty() || path.contains(['\0', '\\']) || path.starts_with('/') {
        return None;
    }
    let mut parts = parent
        .split('/')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    for component in Path::new(path).components() {
        match component {
            Component::Normal(name) if !name.to_str()?.starts_with('.') => {
                parts.push(name.to_str()?)
            }
            Component::CurDir => (),
            Component::ParentDir => {
                parts.pop()?;
            }
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

struct Namespace<'a> {
    inventory: &'a Inventory,
    companion: &'a Companion,
    draft: CompanionDraft,
    reserved: BTreeSet<String>,
    folders: BTreeMap<(Option<String>, String), String>,
    paths: BTreeMap<String, String>,
    titles: BTreeSet<(String, String)>,
    added: Vec<String>,
}

impl<'a> Namespace<'a> {
    fn new(companion: &'a Companion, inventory: &'a Inventory) -> Self {
        Self {
            inventory,
            companion,
            draft: CompanionDraft::new(companion),
            reserved: BTreeSet::new(),
            folders: companion
                .folders
                .iter()
                .map(|(id, f)| ((f.parent.clone(), f.key.clone()), id.clone()))
                .collect(),
            paths: companion
                .folders
                .keys()
                .map(|id| (id.clone(), companion.folder_path(id)))
                .collect(),
            titles: inventory
                .active
                .iter()
                .map(|e| (e.doc.folder.clone(), e.doc.title_key.clone()))
                .collect(),
            added: Vec::new(),
        }
    }

    fn taken(&self, id: &str) -> bool {
        self.paths.contains_key(id) || self.inventory.reserves(id, self.companion)
    }

    fn new_id(&mut self, seed: &str) -> Result<String, Error> {
        for sequence in 0..1024 {
            let hash = checksum(format!("{}\0{seed}\0{sequence}", self.companion.id).as_bytes());
            let id = format!("i{}", &hash[..7]);
            if valid_short_id(&id) && !self.taken(&id) && self.reserved.insert(id.clone()) {
                return Ok(id);
            }
        }
        Err(Error::conflict("could not allocate unused import ID"))
    }

    fn folder_path(&self, id: &str) -> String {
        self.paths[id].clone()
    }

    fn home(&mut self, input: &Input<'_>, details: &mut Vec<String>) -> Result<String, Error> {
        if let Some(declared) = &input.metadata.folder {
            if let Ok(folder) = self.companion.resolve_folder(declared) {
                return Ok(folder.into());
            }
            details.push(format!(
                "{:?}: declared folder {declared:?} unavailable. Using source path.",
                input.path
            ));
        }
        let parent = parent(input.path);
        if parent.is_empty() {
            return Ok(self.companion.inbox_folder.clone());
        }
        let mut current = None;
        for name in parent.split('/') {
            current = Some(self.folder(current, name)?);
        }
        Ok(current.unwrap())
    }

    fn folder(&mut self, parent: Option<String>, name: &str) -> Result<String, Error> {
        let key = (
            parent.clone(),
            name_key(name).map_err(|e| Error::invalid(None, e))?,
        );
        if let Some(id) = self.folders.get(&key) {
            return Ok(id.clone());
        }
        let escaped = name.replace('\\', "\\\\");
        let path = parent.as_deref().map_or_else(
            || format!("/{escaped}"),
            |id| format!("{}/{escaped}", self.paths[id]),
        );
        let id = self.new_id(&format!("folder/{path}"))?;
        self.draft
            .append_folder(json!({"id": id, "parent": parent, "name": name}))?;
        self.folders.insert(key, id.clone());
        self.paths.insert(id.clone(), path.clone());
        self.added.push(path);
        Ok(id)
    }

    fn title(
        &mut self,
        folder: &str,
        title: &str,
        rename: bool,
    ) -> Result<(Option<String>, bool), Error> {
        for sequence in 1..=1024 {
            let name = if sequence == 1 {
                title.to_owned()
            } else {
                format!("{title} ({sequence})")
            };
            let key = name_key(&name).map_err(|e| Error::invalid(None, e))?;
            if self.titles.insert((folder.to_owned(), key)) {
                return Ok((Some(name), sequence > 1));
            }
            if !rename {
                return Ok((None, false));
            }
        }
        Err(Error::conflict("too many destination title collisions"))
    }

    fn finish(self) -> (Vec<String>, Vec<u8>) {
        (self.added, self.draft.bytes())
    }
}
