use super::{Entry, Library, Note, navigation::parse_proposal};
use crate::{
    Error, SavedSearch,
    domain::{allocate_short_id, name_key, valid_short_id},
    format::companion::{Companion, CompanionDraft},
    index::{self, FindOptions, FindResult, catalog},
    local::{read_history, update_history},
};
use serde::Serialize;
use serde_json::json;
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    path::Path,
};

#[derive(Clone, Debug, Serialize)]
pub struct SwitchMatch {
    pub id: String,
    pub title: String,
    pub folder_path: String,
    pub bookmarked: bool,
}

impl SwitchMatch {
    fn new(entry: &Entry, companion: &Companion) -> Self {
        Self {
            id: entry.doc.id.clone(),
            title: entry.doc.title.clone(),
            folder_path: companion.folder_path(&entry.doc.folder),
            bookmarked: companion.bookmarks.contains(&entry.doc.id),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Bookmark {
    pub id: String,
    pub note: Option<SwitchMatch>,
}

/// Searchable fields for one open picker. No live lock or note bodies.
pub struct Switcher {
    scope: super::Scope,
    candidates: Vec<Candidate>,
    selections: HashMap<String, String>,
}

struct Candidate {
    row: SwitchMatch,
    title_key: String,
    fields: Vec<String>,
    activity: Option<(usize, u32)>,
}

impl Candidate {
    fn similarity(&self, query: &str, id_query: &str) -> Option<u32> {
        self.fields
            .iter()
            .filter_map(|field| text_score(field, query))
            .chain(text_score(&self.title_key, query))
            .chain(text_score(&self.row.id, id_query))
            .max()
    }
}

impl Switcher {
    /// Rank ordinary notes. The empty query is the recent list.
    pub fn rank(&self, query: &str) -> Result<Vec<SwitchMatch>, Error> {
        let id_query = query.trim();
        let query = switch_key(query)?;
        let selection = self.selections.get(&query);
        let mut ranked = Vec::new();
        for candidate in &self.candidates {
            let row = &candidate.row;
            let id = row.id.as_str();
            let activity = candidate.activity;
            let order = if query.is_empty() {
                let Some((position, _)) = activity else {
                    continue;
                };
                (false, Reverse(0), position)
            } else {
                let exact = id == id_query || candidate.title_key == query;
                let Some(text) = candidate.similarity(&query, id_query) else {
                    continue;
                };
                let (position, count) = activity.unwrap_or((usize::MAX, 0));
                let recency = 16usize.saturating_sub(position) as u32;
                let selected = selection.is_some_and(|selected| selected == id);
                let score = text
                    + count.min(24)
                    + recency
                    + u32::from(row.bookmarked) * 12
                    + u32::from(selected) * 28;
                (!exact, Reverse(score), position)
            };
            ranked.push((order, row.clone()));
        }
        ranked.sort_unstable_by(|(left, a), (right, b)| left.cmp(right).then(a.id.cmp(&b.id)));
        Ok(ranked.into_iter().map(|(_, row)| row).collect())
    }

    /// Revalidate the displayed choice against the live library before navigation.
    pub fn resolve(&self, library: &Library, id: &str) -> Result<Note, Error> {
        if self.scope != library.scope {
            return Err(Error::conflict("Switcher belongs to another library."));
        }
        let (_root, _guard, companion, mut inventory) = library.scan(false)?;
        let entry = inventory.lookup(id, &companion)?;
        if !ordinary(&entry, &companion)
            || !self.candidates.iter().any(|candidate| {
                candidate.row.id == id
                    && candidate.row.title == entry.doc.title
                    && candidate.row.folder_path == companion.folder_path(&entry.doc.folder)
            })
        {
            return Err(Error::conflict("Note changed. Reopen the switcher."));
        }
        Ok(library.snapshot(entry))
    }
}

impl Library {
    /// Validate the Inbox and prepare the picker from the same inventory.
    pub fn open_switcher(path: &Path) -> Result<(Self, Switcher), Error> {
        let library = Self::at_path(path)?;
        let picker = library.switcher()?;
        Ok((library, picker))
    }

    pub fn quick_switch(&self, query: &str) -> Result<Vec<SwitchMatch>, Error> {
        self.switcher()?.rank(query)
    }

    /// Take one read snapshot for the lifetime of a quick switcher.
    pub fn switcher(&self) -> Result<Switcher, Error> {
        let (root, guard, companion) = self.locked_companion(false)?;
        let names = match catalog::switch_names(&root, &companion) {
            Some(names) => names,
            None => {
                let inventory = super::Inventory::load(&root, &companion, false)?;
                inventory.inbox_index(&companion)?;
                inventory.validate_ids(&companion)?;
                inventory
                    .active
                    .iter()
                    .filter(|entry| ordinary(entry, &companion))
                    .map(|entry| {
                        catalog::SwitchFields::new(
                            &entry.doc.id,
                            &entry.doc.title,
                            companion.folder_path(&entry.doc.folder),
                            entry
                                .doc
                                .metadata
                                .as_ref()
                                .map_or(&[], |meta| &meta.aliases),
                        )
                    })
                    .collect()
            }
        };
        drop(guard);
        let bookmarks: HashSet<_> = companion.bookmarks.into_iter().collect();
        let history = read_history(self.path(), self.id())?;
        let recent: HashMap<_, _> = history
            .recents
            .into_iter()
            .enumerate()
            .map(|(position, open)| (open.id, (position, open.count)))
            .collect();
        let candidates = names
            .into_iter()
            .map(|entry| {
                let activity = recent.get(&entry.id).copied();
                Candidate {
                    row: SwitchMatch {
                        bookmarked: bookmarks.contains(&entry.id),
                        id: entry.id,
                        title: entry.title,
                        folder_path: entry.folder_path,
                    },
                    activity,
                    fields: entry.fields,
                    title_key: entry.title_key,
                }
            })
            .collect();
        let selections = history
            .selections
            .into_iter()
            .map(|s| (s.query, s.id))
            .collect();
        Ok(Switcher {
            scope: self.scope.clone(),
            candidates,
            selections,
        })
    }

    /// Open an ordinary note and record its selection after resolving the ID.
    pub fn open_switch_note(&self, id: &str, query: Option<&str>) -> Result<Note, Error> {
        let query = query
            .map(switch_key)
            .transpose()?
            .filter(|text| !text.is_empty());
        let (_root, _guard, companion, mut inventory) = self.scan(false)?;
        let entry = inventory.lookup(id, &companion)?;
        if !ordinary(&entry, &companion) {
            return Err(Error::missing(format!("no ordinary note matches {id:?}")));
        }
        update_history(self.path(), self.id(), |history| {
            history.opened(&entry.doc.id, query)
        })?;
        Ok(self.snapshot(entry))
    }

    pub fn bookmarks(&self) -> Result<Vec<Bookmark>, Error> {
        let (_root, _guard, companion, inventory) = self.scan(false)?;
        inventory.validate_ids(&companion)?;
        let available: HashMap<_, _> = inventory
            .active
            .iter()
            .filter(|entry| ordinary(entry, &companion))
            .map(|entry| (entry.doc.id.as_str(), entry))
            .collect();
        Ok(companion
            .bookmarks
            .iter()
            .map(|id| Bookmark {
                id: id.clone(),
                note: available
                    .get(id.as_str())
                    .map(|entry| SwitchMatch::new(entry, &companion)),
            })
            .collect())
    }

    /// Add an ordinary note or remove a bookmark by full ID, even if its target is gone.
    pub fn set_bookmark(&self, id: &str, bookmarked: bool) -> Result<(), Error> {
        let (root, _guard, companion, mut inventory) = self.scan(true)?;
        let id = if !bookmarked && valid_short_id(id) {
            id.to_owned()
        } else {
            let entry = inventory.lookup(id, &companion)?;
            if bookmarked && !ordinary(&entry, &companion) {
                return Err(Error::missing(format!("no ordinary note matches {id:?}")));
            }
            entry.doc.id
        };
        if companion.bookmarks.contains(&id) == bookmarked {
            return Ok(());
        }
        let mut draft = CompanionDraft::new(&companion);
        if bookmarked {
            draft.append_item("bookmarks", &json!(id))?;
        } else {
            draft.remove_item("bookmarks", |item| item == &id)?;
        }
        let proposed = draft.bytes();
        parse_proposal(&root, &proposed)?;
        self.publish_navigation(&root, companion, proposed, Vec::new())?;
        Ok(())
    }

    pub fn saved_searches(&self) -> Result<Vec<SavedSearch>, Error> {
        let (_root, _guard, companion) = self.locked_companion(false)?;
        Ok(companion.searches)
    }

    pub fn save_search(&self, name: &str, query: &str) -> Result<SavedSearch, Error> {
        index::validate_query(query)?;
        self.change_searches(|companion, draft| {
            check_name(companion, name, None)?;
            let id = allocate_short_id(|id| companion.searches.iter().any(|entry| entry.id == id))?;
            let entry = SavedSearch {
                id,
                name: name.into(),
                query: query.into(),
            };
            draft.append_item("searches", &json!(entry))?;
            Ok(entry)
        })
    }

    pub fn edit_search(&self, target: &str, query: &str) -> Result<(), Error> {
        index::validate_query(query)?;
        self.change_searches(|companion, draft| {
            let entry = resolve_search(companion, target)?;
            if entry.query != query {
                draft.edit_record("searches", &entry.id, &[("query", Some(json!(query)))])?;
            }
            Ok(())
        })
    }

    pub fn rename_search(&self, target: &str, name: &str) -> Result<(), Error> {
        self.change_searches(|companion, draft| {
            let entry = resolve_search(companion, target)?;
            check_name(companion, name, Some(&entry.id))?;
            if entry.name != name {
                draft.edit_record("searches", &entry.id, &[("name", Some(json!(name)))])?;
            }
            Ok(())
        })
    }

    pub fn delete_search(&self, target: &str) -> Result<(), Error> {
        self.change_searches(|companion, draft| {
            let entry = resolve_search(companion, target)?;
            draft.remove_item("searches", |item| item["id"] == entry.id)
        })
    }

    pub fn run_search(&self, target: &str, options: FindOptions<'_>) -> Result<FindResult, Error> {
        let query = {
            let (_root, _guard, companion) = self.locked_companion(false)?;
            resolve_search(&companion, target)?.query.clone()
        };
        self.search(&query, options)
    }

    /// Search an explicit library path while allowing the index to report partial coverage.
    pub fn search_path(
        path: impl AsRef<std::path::Path>,
        query: &str,
        options: FindOptions<'_>,
    ) -> Result<FindResult, Error> {
        index::find_recorded(path.as_ref(), query, options)
    }

    pub fn search(&self, query: &str, options: FindOptions<'_>) -> Result<FindResult, Error> {
        let result =
            index::find_in_library(self.path(), self.id(), self.scope.directory, query, options)?;
        update_history(self.path(), self.id(), |history| history.searched(query))?;
        Ok(result)
    }

    pub fn search_history(&self) -> Result<Vec<String>, Error> {
        let (_root, _guard, _) = self.locked_companion(false)?;
        Ok(read_history(self.path(), self.id())?.queries)
    }

    fn change_searches<T>(
        &self,
        edit: impl FnOnce(&Companion, &mut CompanionDraft) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let (root, _guard, companion) = self.locked_companion(true)?;
        let mut draft = CompanionDraft::new(&companion);
        let result = edit(&companion, &mut draft)?;
        let proposed = draft.bytes();
        parse_proposal(&root, &proposed)?;
        self.publish_navigation(&root, companion, proposed, Vec::new())?;
        Ok(result)
    }
}

fn ordinary(entry: &Entry, companion: &Companion) -> bool {
    !companion.template_folders.contains(&entry.doc.folder)
}

fn switch_key(query: &str) -> Result<String, Error> {
    if query.trim().is_empty() {
        return Ok(String::new());
    }
    name_key(query).map_err(|detail| Error::invalid(None, detail))
}

fn text_score(text: &str, query: &str) -> Option<u32> {
    if text == query {
        return Some(100);
    }
    if text.starts_with(query) {
        return Some(80);
    }
    if text.contains(query) {
        return Some(65);
    }
    let mut chars = text.chars();
    let mut skipped = 0u32;
    for wanted in query.chars() {
        skipped = skipped.saturating_add(chars.position(|actual| actual == wanted)? as u32);
    }
    Some(50 - skipped.min(30))
}

fn resolve_search<'a>(companion: &'a Companion, target: &str) -> Result<&'a SavedSearch, Error> {
    let key = name_key(target).map_err(|detail| Error::invalid(None, detail))?;
    companion
        .searches
        .iter()
        .find(|entry| entry.id == target)
        .or_else(|| {
            companion
                .searches
                .iter()
                .find(|entry| search_key(entry) == key)
        })
        .ok_or_else(|| Error::missing(format!("no saved search matches {target:?}")))
}

fn search_key(entry: &SavedSearch) -> String {
    name_key(&entry.name).expect("validated saved search name")
}

fn check_name(companion: &Companion, name: &str, except: Option<&str>) -> Result<(), Error> {
    let key = name_key(name).map_err(|detail| Error::invalid(None, detail))?;
    if companion
        .searches
        .iter()
        .any(|entry| Some(entry.id.as_str()) != except && search_key(entry) == key)
    {
        return Err(Error::conflict(format!(
            "saved search name {name:?} is already in use"
        )));
    }
    Ok(())
}
