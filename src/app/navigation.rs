use super::{Entry, Inventory, Library, Note, now};
use crate::{
    Error,
    domain::{allocate_short_id, checksum, digest, name_key, valid_short_id},
    format::companion::{Companion, CompanionDraft},
    store::{
        Directory,
        history::{CompanionVersion, TransferGuard, Version, note_path},
    },
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

/// A folder in depth-first order with its direct contents. The overview, when
/// assigned, is the first note in the list.
#[derive(Debug)]
pub struct FolderView {
    pub id: String,
    pub path: String,
    pub depth: usize,
    pub overview: Option<String>,
    pub notes: Vec<Note>,
}

#[derive(Clone, Copy, Debug)]
pub enum BranchEdit<'a> {
    Rename(&'a str),
    Move {
        parent: &'a str,
        name: Option<&'a str>,
    },
    Delete {
        refile_to: Option<&'a str>,
    },
    Demote {
        destination: &'a str,
    },
}

#[derive(Debug, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NavigationImpact {
    Folder {
        id: String,
        from: String,
        to: Option<String>,
    },
    Overview {
        folder: String,
        note: String,
        retained: bool,
    },
    DefaultTemplate {
        folder: String,
        note: String,
        retained: bool,
    },
    TemplateDestination {
        note: String,
        from: String,
        to: String,
    },
    Note {
        id: String,
        title: String,
        from: String,
        to: String,
        was_template: bool,
        is_template: bool,
    },
    SavedSearch {
        id: String,
        name: String,
        query: String,
        replacement: Option<String>,
    },
}

#[derive(Debug, serde::Serialize)]
pub struct BranchPreview {
    pub expected: String,
    pub impacts: Vec<NavigationImpact>,
    pub blocked: Option<String>,
}

struct Plan {
    preview: BranchPreview,
    proposed: Vec<u8>,
    notes: Vec<Version>,
}

impl Companion {
    pub(crate) fn resolve_folder(&self, target: &str) -> Result<&str, Error> {
        if let Some(path) = target.strip_prefix('/') {
            return self.resolve_components(&path_components(path)?);
        }
        if target.is_empty()
            || target.len() > 8
            || !target.as_bytes()[0].is_ascii_lowercase()
            || !target
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            || (target.len() == 8 && !valid_short_id(target))
        {
            return Err(Error::invalid(
                None,
                "use a folder ID, unique prefix or an absolute virtual path",
            ));
        }
        let candidates = self
            .folders
            .keys()
            .filter(|id| id.starts_with(target))
            .collect::<Vec<_>>();
        match candidates.as_slice() {
            [] => Err(Error::missing(format!("no folder matches {target:?}"))),
            [id] => Ok(id),
            _ => Err(Error::conflict(format!(
                "ambiguous folder {target:?}: {}",
                candidates
                    .iter()
                    .map(|id| format!("{id} ({:?})", self.folder_path(id)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ))),
        }
    }

    pub(super) fn resolve_components(&self, names: &[String]) -> Result<&str, Error> {
        let mut parent = None;
        for name in names {
            let key = name_key(name).map_err(|detail| Error::invalid(None, detail))?;
            parent = Some(
                self.folders
                    .iter()
                    .find(|(_, f)| f.parent.as_deref() == parent && f.key == key)
                    .map(|(id, _)| id.as_str())
                    .ok_or_else(|| Error::missing(format!("no folder at /{}", names.join("/"))))?,
            );
        }
        parent.ok_or_else(|| Error::missing("a note path must include a folder"))
    }

    fn parent_target(&self, target: &str) -> Result<Option<&str>, Error> {
        if target == "/" {
            Ok(None)
        } else {
            self.resolve_folder(target).map(Some)
        }
    }

    pub(crate) fn ancestors<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a str> {
        std::iter::successors(Some(id), |id| self.folders[*id].parent.as_deref())
    }

    pub(crate) fn folder_path(&self, id: &str) -> String {
        let names = self.ancestors(id).collect::<Vec<_>>();
        let mut path = String::new();
        for id in names.into_iter().rev() {
            path.push('/');
            for ch in self.folders[id].name.chars() {
                if matches!(ch, '/' | '\\') {
                    path.push('\\');
                }
                path.push(ch);
            }
        }
        path
    }

    pub(super) fn check_sibling(
        &self,
        id: &str,
        parent: Option<&str>,
        name: &str,
    ) -> Result<(), Error> {
        let key = name_key(name).map_err(|detail| Error::invalid(None, detail))?;
        if let Some((other, _)) = self.folders.iter().find(|(other, folder)| {
            *other != id && folder.parent.as_deref() == parent && folder.key == key
        }) {
            return Err(Error::conflict(format!(
                "sibling name conflicts with {other} ({:?}). Choose a different name or cancel",
                self.folder_path(other)
            )));
        }
        Ok(())
    }
}

pub(super) fn path_components(path: &str) -> Result<Vec<String>, Error> {
    let mut names = vec![String::new()];
    let mut chars = path.chars();
    while let Some(ch) = chars.next() {
        let name = names.last_mut().expect("initial component");
        match ch {
            '/' => names.push(String::new()),
            '\\' => match chars.next() {
                Some(escaped @ ('/' | '\\')) => name.push(escaped),
                _ => {
                    return Err(Error::invalid(
                        None,
                        "a path escape must precede slash or backslash",
                    ));
                }
            },
            _ => name.push(ch),
        }
    }
    Ok(names)
}

impl Inventory {
    pub(super) fn validate_navigation(
        &self,
        companion: &Companion,
        versions: &[Version],
    ) -> Result<(), Error> {
        self.validate_navigation_without(companion, versions, None)
    }

    pub(super) fn validate_navigation_without(
        &self,
        companion: &Companion,
        versions: &[Version],
        removed: Option<&str>,
    ) -> Result<(), Error> {
        let mut names = HashMap::new();
        let mut homes = HashMap::new();
        let proposed = versions
            .iter()
            .map(|v| (v.after.id.as_str(), &v.after))
            .collect::<HashMap<_, _>>();
        let existing = self
            .active
            .iter()
            .filter(|entry| Some(entry.doc.id.as_str()) != removed)
            .map(|entry| {
                proposed
                    .get(entry.doc.id.as_str())
                    .copied()
                    .unwrap_or(&entry.doc)
            });
        let created = versions
            .iter()
            .filter(|v| v.before.is_none() && Some(v.after.id.as_str()) != removed)
            .map(|v| &v.after);
        for doc in existing.chain(created) {
            if !companion.folders.contains_key(&doc.folder) {
                return Err(Error::conflict(format!(
                    "note {} would lose its home",
                    doc.id
                )));
            }
            if let Some(previous) = names.insert((&doc.folder, &doc.title_key), &doc.id) {
                return Err(Error::conflict(format!(
                    "title {:?} conflicts in {:?} ({previous} and {}). Choose a different title, review an explicit merge, or cancel",
                    doc.title,
                    companion.folder_path(&doc.folder),
                    doc.id
                )));
            }
            homes.insert(doc.id.as_str(), doc.folder.as_str());
        }
        if homes.get(companion.inbox_note.as_str()) != Some(&companion.inbox_folder.as_str()) {
            return Err(Error::conflict("the Inbox note must stay in Inbox"));
        }
        for (id, folder) in &companion.folders {
            if let Some(overview) = &folder.overview
                && (homes.get(overview.as_str()) != Some(&id.as_str())
                    || companion.template_folders.contains(id))
            {
                return Err(Error::conflict(format!(
                    "{:?} requires an ordinary overview directly in that folder. Clear its overview first",
                    companion.folder_path(id)
                )));
            }
            if let Some(default) = &folder.default_template
                && !homes
                    .get(default.as_str())
                    .is_some_and(|home| companion.template_folders.contains(*home))
            {
                return Err(Error::conflict(format!(
                    "default template {default} for {:?} must remain in Templates",
                    companion.folder_path(id)
                )));
            }
        }
        Ok(())
    }
}

impl Library {
    pub fn tree(&self, target: Option<&str>) -> Result<Vec<FolderView>, Error> {
        let (_, _guard, companion, inventory) = self.scan(false)?;
        inventory.validate_ids(&companion)?;
        inventory.validate_navigation(&companion, &[])?;
        let mut children = BTreeMap::<Option<&str>, Vec<&str>>::new();
        for (id, folder) in &companion.folders {
            children
                .entry(folder.parent.as_deref())
                .or_default()
                .push(id);
        }
        for siblings in children.values_mut() {
            siblings.sort_by_key(|id| &companion.folders[*id].key);
        }
        let mut homes = BTreeMap::<String, Vec<Entry>>::new();
        for entry in inventory.active {
            homes
                .entry(entry.doc.folder.clone())
                .or_default()
                .push(entry);
        }
        let roots = match target {
            None | Some("/") => children.remove(&None).unwrap_or_default(),
            Some(target) => vec![companion.resolve_folder(target)?],
        };
        let mut pending = roots
            .into_iter()
            .rev()
            .map(|id| (id, 0))
            .collect::<Vec<_>>();
        let mut folders = Vec::new();
        while let Some((id, depth)) = pending.pop() {
            let overview = &companion.folders[id].overview;
            let mut notes = homes.remove(id).unwrap_or_default();
            notes.sort_by(|a, b| {
                let key = |entry: &Entry| overview.as_ref() != Some(&entry.doc.id);
                key(a)
                    .cmp(&key(b))
                    .then_with(|| a.doc.title_key.cmp(&b.doc.title_key))
            });
            folders.push(FolderView {
                id: id.into(),
                path: companion.folder_path(id),
                depth,
                overview: overview.clone(),
                notes: notes.into_iter().map(|e| self.snapshot(e)).collect(),
            });
            if let Some(children) = children.remove(&Some(id)) {
                pending.extend(children.into_iter().rev().map(|id| (id, depth + 1)));
            }
        }
        Ok(folders)
    }

    pub fn create_folder(&self, parent: &str, name: &str) -> Result<String, Error> {
        let (root, _guard, companion, inventory) = self.scan(true)?;
        let parent = companion.parent_target(parent)?;
        companion.check_sibling("", parent, name)?;
        let id = allocate_short_id(|id| companion.folders.contains_key(id))?;
        let mut draft = CompanionDraft::new(&companion);
        draft.append_folder(json!({"id": id, "parent": parent, "name": name}))?;
        let proposed = draft.bytes();
        inventory.validate_navigation(&parse_proposal(&root, &proposed)?, &[])?;
        self.publish_navigation(&root, companion, proposed, Vec::new())?;
        Ok(id)
    }

    /// The note target is a full ID or prefix. None clears the designation.
    pub fn set_overview(&self, folder: &str, note: Option<&str>) -> Result<(), Error> {
        let (root, _guard, companion, mut inventory) = self.scan(true)?;
        let folder = companion.resolve_folder(folder)?;
        let note = if let Some(target) = note {
            let entry = inventory.lookup(target, &companion)?;
            if entry.doc.folder != folder || companion.template_folders.contains(folder) {
                return Err(Error::conflict(
                    "an overview must be an ordinary note directly in the folder",
                ));
            }
            let id = entry.doc.id.clone();
            inventory.active.push(entry);
            Some(id)
        } else {
            None
        };
        let mut draft = CompanionDraft::new(&companion);
        if companion.folders[folder].overview != note {
            draft.folder(folder, &[("overview", note.map(Value::from))])?;
        }
        let proposed = draft.bytes();
        inventory.validate_navigation(&parse_proposal(&root, &proposed)?, &[])?;
        self.publish_navigation(&root, companion, proposed, Vec::new())?;
        Ok(())
    }

    /// Change one checked note's home and optionally its title. A collision
    /// leaves the original and the destination intact.
    pub fn move_note(
        &self,
        base: &Note,
        destination: &str,
        title: Option<&str>,
    ) -> Result<Note, Error> {
        if base.scope != self.scope {
            return Err(Error::conflict(
                "note snapshot belongs to another local library",
            ));
        }
        let (root, _guard, companion, mut inventory) = self.scan(true)?;
        let folder = companion.resolve_folder(destination)?;
        let entry = inventory.lookup(base.id(), &companion)?;
        if digest(entry.doc.source.as_bytes()) != base.digest {
            return Err(Error::conflict("note changed since it was read"));
        }
        let title = title.unwrap_or(&entry.doc.title);
        let key = name_key(title).map_err(|detail| Error::invalid(None, detail))?;
        if entry.doc.folder == folder {
            if entry.doc.title == title {
                return Ok(self.snapshot(entry));
            }
            inventory.check_title(&companion, folder, &key, Some(base.id()))?;
        }
        let mut draft = CompanionDraft::new(&companion);
        if entry.doc.folder != folder
            && companion.folders[&entry.doc.folder].overview.as_deref() == Some(base.id())
        {
            draft.folder(&entry.doc.folder, &[("overview", None)])?;
        }
        let version = moved_version(&root, &entry, folder, title, &now()?)?;
        let note = self.snapshot(Entry {
            path: entry.path.clone(),
            doc: version.after.clone(),
        });
        inventory.active.push(entry);
        let versions = vec![version];
        let proposed = draft.bytes();
        inventory.validate_navigation(&parse_proposal(&root, &proposed)?, &versions)?;
        self.publish_navigation(&root, companion, proposed, versions)?;
        Ok(note)
    }

    pub fn preview_branch(
        &self,
        folder: &str,
        edit: BranchEdit<'_>,
        query_edits: &[(&str, &str)],
    ) -> Result<BranchPreview, Error> {
        let (root, _guard, companion, inventory) = self.scan(false)?;
        inventory.validate_ids(&companion)?;
        Ok(self
            .plan_branch(&root, &companion, &inventory, folder, edit, query_edits)?
            .preview)
    }

    /// Repeat the reviewed intent under the write lock and reject a stale token.
    pub fn apply_branch(
        &self,
        folder: &str,
        edit: BranchEdit<'_>,
        query_edits: &[(&str, &str)],
        expected: &str,
    ) -> Result<Option<String>, Error> {
        let (root, _guard, companion, inventory) = self.scan(true)?;
        let plan = self.plan_branch(&root, &companion, &inventory, folder, edit, query_edits)?;
        if plan.preview.expected != expected {
            return Err(Error::conflict(
                "branch preview has changed. Preview the operation again",
            ));
        }
        if let Some(reason) = plan.preview.blocked {
            return Err(Error::conflict(reason));
        }
        if matches!(edit, BranchEdit::Demote { .. }) {
            let notes = plan
                .notes
                .iter()
                .map(|v| v.after.id.clone())
                .collect::<Vec<_>>();
            let guard = TransferGuard {
                unaffected: inventory.transfer_dependencies(&companion, true, &notes)?,
                withdraw: false,
                trash: None,
            };
            return root
                .publish_transfer(
                    self.id(),
                    plan.notes,
                    Some(CompanionVersion {
                        before: companion.source,
                        after: plan.proposed,
                    }),
                    guard,
                    self.revision_limit,
                )
                .map(Some);
        }
        self.publish_navigation(&root, companion, plan.proposed, plan.notes)
    }

    fn plan_branch(
        &self,
        root: &Directory,
        companion: &Companion,
        inventory: &Inventory,
        target: &str,
        edit: BranchEdit<'_>,
        query_edits: &[(&str, &str)],
    ) -> Result<Plan, Error> {
        let id = companion.resolve_folder(target)?;
        let folder = &companion.folders[id];
        let branch = companion
            .folders
            .keys()
            .map(String::as_str)
            .filter(|child| companion.ancestors(child).any(|ancestor| ancestor == id))
            .collect::<HashSet<_>>();
        let direct = inventory
            .active
            .iter()
            .filter(|e| e.doc.folder == id)
            .collect::<Vec<_>>();
        let children = companion
            .folders
            .iter()
            .filter(|(_, f)| f.parent.as_deref() == Some(id))
            .collect::<Vec<_>>();
        let required = id == companion.inbox_folder || id == companion.templates_folder;
        let mut draft = CompanionDraft::new(companion);
        let mut notes = Vec::new();
        let mut blocked = None;
        let mut impacts = Vec::new();
        match edit {
            BranchEdit::Rename(name) => {
                companion.check_sibling(id, folder.parent.as_deref(), name)?;
                if name != folder.name {
                    draft.folder(id, &[("name", Some(json!(name)))])?;
                }
            }
            BranchEdit::Move { parent, name } => {
                let parent = companion.parent_target(parent)?;
                if parent.is_some_and(|p| branch.contains(p)) {
                    return Err(Error::conflict(
                        "a folder cannot move into itself or a descendant",
                    ));
                }
                if required && parent.is_some() {
                    return Err(Error::conflict(
                        "Inbox and Templates must remain at the root",
                    ));
                }
                let name = name.unwrap_or(&folder.name);
                companion.check_sibling(id, parent, name)?;
                if name != folder.name {
                    draft.folder(id, &[("name", Some(json!(name)))])?;
                }
                if parent != folder.parent.as_deref() {
                    draft.folder(id, &[("parent", Some(json!(parent)))])?;
                }
            }
            BranchEdit::Delete { .. } | BranchEdit::Demote { .. } => {
                let refile_to = match edit {
                    BranchEdit::Delete { refile_to } => refile_to,
                    BranchEdit::Demote { destination } => Some(destination),
                    _ => unreachable!(),
                };
                let demote = matches!(edit, BranchEdit::Demote { .. });
                if required {
                    blocked = Some("Inbox and Templates are required folders".into());
                } else if demote && folder.overview.is_none() {
                    blocked = Some("assign an overview before demoting this folder".into());
                } else if let Some(destination) = refile_to {
                    let destination = companion.resolve_folder(destination)?;
                    if branch.contains(destination) {
                        return Err(Error::conflict("refile outside the branch being removed"));
                    }
                    if demote && companion.template_folders.contains(destination) {
                        return Err(Error::conflict(
                            "choose an ordinary destination outside Templates",
                        ));
                    }
                    for (child, data) in children {
                        companion.check_sibling(child, Some(destination), &data.name)?;
                        draft.folder(child, &[("parent", Some(json!(destination)))])?;
                    }
                    let timestamp = now()?;
                    for entry in direct {
                        notes.push(moved_version(
                            root,
                            entry,
                            destination,
                            &entry.doc.title,
                            &timestamp,
                        )?);
                    }
                    if demote {
                        for (note, home) in &companion.template_destinations {
                            if home == id {
                                draft.template_destination(note, Some(destination))?;
                                impacts.push(NavigationImpact::TemplateDestination {
                                    note: note.clone(),
                                    from: companion.folder_path(id),
                                    to: companion.folder_path(destination),
                                });
                            }
                        }
                    }
                } else if !children.is_empty() || !direct.is_empty() {
                    blocked = Some(
                        "choose a refile destination for the child folders and notes, or cancel"
                            .into(),
                    );
                }
                if blocked.is_none() {
                    draft.remove_folder(id)?;
                }
            }
        }
        review_searches(&mut draft, query_edits, &mut impacts)?;
        let proposed = draft.bytes();
        let next = parse_proposal(root, &proposed)?;
        inventory.validate_navigation(&next, &notes)?;
        let mut folders = branch.into_iter().collect::<Vec<_>>();
        folders.sort_by_cached_key(|id| companion.folder_path(id));
        let new_homes = notes
            .iter()
            .map(|v| (v.after.id.as_str(), v.after.folder.as_str()))
            .collect::<HashMap<_, _>>();
        for folder in folders {
            let from = companion.folder_path(folder);
            let to = next
                .folders
                .contains_key(folder)
                .then(|| next.folder_path(folder));
            impacts.push(NavigationImpact::Folder {
                id: folder.into(),
                from: from.clone(),
                to,
            });
            if let Some(note) = &companion.folders[folder].overview {
                impacts.push(NavigationImpact::Overview {
                    folder: folder.into(),
                    note: note.clone(),
                    retained: next.folders.get(folder).and_then(|f| f.overview.as_ref())
                        == Some(note),
                });
            }
            if let Some(note) = &companion.folders[folder].default_template {
                impacts.push(NavigationImpact::DefaultTemplate {
                    folder: folder.into(),
                    note: note.clone(),
                    retained: next.folders.contains_key(folder),
                });
            }
            let mut contents = inventory
                .active
                .iter()
                .filter(|e| e.doc.folder == folder)
                .collect::<Vec<_>>();
            contents.sort_by_key(|e| &e.doc.id);
            for entry in contents {
                let home = new_homes
                    .get(entry.doc.id.as_str())
                    .copied()
                    .unwrap_or(folder);
                impacts.push(NavigationImpact::Note {
                    id: entry.doc.id.clone(),
                    title: entry.doc.title.clone(),
                    from: from.clone(),
                    to: next.folder_path(home),
                    was_template: companion.template_folders.contains(folder),
                    is_template: next.template_folders.contains(home),
                });
            }
        }
        // Bind the exact authored sources and resulting intent, independent of
        // new modification timestamps generated while recomputing the plan.
        let mut bases = inventory
            .active
            .iter()
            .map(|e| {
                (
                    &e.doc.id,
                    e.path.as_os_str().as_encoded_bytes(),
                    checksum(e.doc.source.as_bytes()),
                )
            })
            .collect::<Vec<_>>();
        bases.sort_by_key(|(id, _, _)| *id);
        let (device, inode) = self.scope.directory;
        let expected = checksum(
            &serde_json::to_vec(&json!([
                self.path().as_os_str().as_encoded_bytes(),
                device,
                inode,
                id,
                format!("{edit:?}"),
                checksum(&companion.source),
                checksum(&proposed),
                bases,
                query_edits,
            ]))
            .expect("preview consists of JSON values"),
        );
        Ok(Plan {
            preview: BranchPreview {
                expected,
                impacts,
                blocked,
            },
            proposed,
            notes,
        })
    }

    pub(super) fn publish_navigation(
        &self,
        root: &Directory,
        companion: Companion,
        proposed: Vec<u8>,
        notes: Vec<Version>,
    ) -> Result<Option<String>, Error> {
        let change = (proposed != companion.source).then_some(CompanionVersion {
            before: companion.source,
            after: proposed,
        });
        if change.is_none() && notes.is_empty() {
            return Ok(None);
        }
        root.publish_changes(self.id(), notes, change, false, self.revision_limit)
            .map(Some)
    }
}

pub(super) fn parse_proposal(root: &Directory, source: &[u8]) -> Result<Companion, Error> {
    Companion::parse(&root.path.join("library.json"), source.to_vec())
}

pub(super) fn moved_version(
    root: &Directory,
    entry: &Entry,
    folder: &str,
    title: &str,
    timestamp: &str,
) -> Result<Version, Error> {
    Ok(Version {
        path: note_path(&entry.path)?,
        before: Some(entry.doc.clone()),
        after: entry.doc.edit_in_folder(
            &root.path.join(&entry.path),
            title,
            entry.doc.body(),
            folder,
            timestamp,
        )?,
    })
}

fn review_searches(
    draft: &mut CompanionDraft,
    updates: &[(&str, &str)],
    impacts: &mut Vec<NavigationImpact>,
) -> Result<(), Error> {
    let mut pending = BTreeMap::new();
    for &(id, query) in updates {
        if query.trim().is_empty() || pending.insert(id, query).is_some() {
            return Err(Error::invalid(
                None,
                "supply one nonempty replacement query per saved search",
            ));
        }
    }
    for (_, record) in draft.records("searches")? {
        let (Some(id), Some(name), Some(query)) = (
            record["id"].as_str(),
            record["name"].as_str(),
            record["query"].as_str(),
        ) else {
            continue;
        };
        let replacement = pending.remove(id);
        if let Some(text) = replacement {
            draft.edit_record("searches", id, &[("query", Some(json!(text)))])?;
        }
        // Conservatively show every query mentioning the folder filter.
        // Evaluation and exact dependency matching use the future parser.
        if query.to_ascii_lowercase().contains("folder:") || replacement.is_some() {
            impacts.push(NavigationImpact::SavedSearch {
                id: id.into(),
                name: name.into(),
                query: query.into(),
                replacement: replacement.map(str::to_owned),
            });
        }
    }
    if let Some((id, _)) = pending.first_key_value() {
        return Err(Error::missing(format!("no saved search {id:?}")));
    }
    Ok(())
}
