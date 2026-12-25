//! A reviewed, collection-wide edit. Never infer the write set from the index.
pub(super) mod merge;
mod passage;

use super::{Entry, Inventory, Library, RevisionPreview, navigation::parse_proposal, now};
use crate::{
    Error,
    domain::{allocate_anchor, allocate_short_id, checksum, valid_short_id},
    format::{
        companion::{Companion, CompanionDraft},
        markdown::{Span, valid_anchor},
        note::Document,
    },
    store::{
        Directory,
        history::{CompanionVersion, TransferGuard, Version, note_path},
    },
};
use serde::Serialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

/// Coordinates refer to the full Markdown file, as in link source.
#[derive(Debug, Clone, Serialize)]
pub enum TransferRange {
    Section(usize),
    Selection(Span),
}

#[derive(Debug, Clone, Serialize)]
pub enum Transfer {
    Promote {
        name: Option<String>,
    },
    Extract {
        range: TransferRange,
        title: String,
        folder: Option<String>,
        overview: bool,
        link: bool,
    },
    Refile {
        section: usize,
        destination: String,
        under: Option<usize>,
        link: bool,
    },
}

#[derive(Debug, Serialize)]
pub struct TransferPreview {
    pub expected: String,
    pub source: String,
    pub source_digest: String,
    pub span: Span,
    pub destination: String,
    pub destination_digest: Option<String>,
    pub offset: usize,
    pub title: String,
    pub folder_path: String,
    pub overview: bool,
    pub clear_overview: bool,
    pub parent: Option<String>,
    pub parent_byte: Option<usize>,
    pub markdown: String,
    pub source_link: Option<String>,
    pub anchors: BTreeMap<String, String>,
    pub referrers: BTreeMap<String, usize>,
    pub affected: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct AppliedTransfer {
    pub operation: String,
    pub destination: String,
    /// Byte offset in the destination body.
    pub offset: usize,
}

struct Plan {
    preview: TransferPreview,
    versions: Vec<Version>,
    companion: Option<CompanionVersion>,
    guard: TransferGuard,
}

fn stale() -> Error {
    Error::conflict("Transfer preview changed. Review the sources and preview again")
}

impl Choices<'_> {
    fn for_intent<'a>(intent: &str, expected: Option<&'a str>) -> Result<Choices<'a>, Error> {
        let mut replay = expected.map(|s| s.split('.'));
        if let Some(parts) = &mut replay
            && parts.next() != Some(intent)
        {
            return Err(stale());
        }
        Ok(Choices {
            replay,
            chosen: vec![],
        })
    }

    fn token(
        self,
        intent: String,
        effect: String,
        expected: Option<&str>,
    ) -> Result<String, Error> {
        let token = std::iter::once(intent)
            .chain(self.chosen)
            .chain([effect])
            .collect::<Vec<_>>()
            .join(".");
        if expected.is_some_and(|s| s != token) {
            return Err(stale());
        }
        Ok(token)
    }
}

// Carry fresh random IDs in the token so a separate CLI process can re-plan
// the same edit without reserving or writing anything on preview.
struct Choices<'a> {
    replay: Option<std::str::Split<'a, char>>,
    chosen: Vec<String>,
}

impl Choices<'_> {
    fn choose(&mut self, short: bool, taken: impl Fn(&str) -> bool) -> Result<String, Error> {
        let id = if let Some(replay) = &mut self.replay {
            let id = replay.next().ok_or_else(stale)?;
            let valid = if short {
                valid_short_id(id)
            } else {
                valid_anchor(id)
            };
            if !valid || taken(id) {
                return Err(stale());
            }
            id.to_owned()
        } else if short {
            allocate_short_id(taken)?
        } else {
            allocate_anchor(taken)?
        };
        self.chosen.push(id.clone());
        Ok(id)
    }
}

impl Inventory {
    fn sources(&self) -> impl Iterator<Item = &Entry> {
        self.active.iter().chain(&self.trash)
    }

    // Confirmation binds the complete inventory. Later undo checks every
    // participant directly and binds only the remaining referrers here.
    pub(super) fn transfer_dependencies(
        &self,
        companion: &Companion,
        changes_companion: bool,
        notes: &[String],
    ) -> Result<String, Error> {
        let ids = notes.iter().map(String::as_str).collect::<BTreeSet<_>>();
        let incoming = super::trash::incoming_sources(self, companion, &ids)?;
        let others = incoming
            .values()
            .flatten()
            .map(|source| source.id.as_str())
            .filter(|id| !ids.contains(id))
            .collect::<BTreeSet<_>>();
        Ok(
            self.fingerprint((!changes_companion).then_some(companion), |id| {
                others.contains(id)
            }),
        )
    }

    fn fingerprint(&self, companion: Option<&Companion>, include: impl Fn(&str) -> bool) -> String {
        let mut sources = self
            .sources()
            .filter(|e| include(&e.doc.id))
            .map(|e| {
                (
                    &e.doc.id,
                    e.path.as_os_str().as_encoded_bytes(),
                    checksum(e.doc.source.as_bytes()),
                )
            })
            .collect::<Vec<_>>();
        sources.sort_unstable();
        checksum(&serde_json::to_vec(&(companion.map(|c| checksum(&c.source)), sources)).unwrap())
    }

    pub(super) fn ordinary(&self, companion: &Companion, target: &str) -> Result<&Entry, Error> {
        let entry = &self.active[self.lookup_index(target, companion)?];
        if companion.template_folders.contains(&entry.doc.folder) {
            return Err(Error::conflict("Choose an ordinary note outside Templates"));
        }
        Ok(entry)
    }
}

impl Library {
    pub fn preview_transfer(
        &self,
        source: &str,
        action: &Transfer,
    ) -> Result<TransferPreview, Error> {
        let (root, _guard, companion, inventory) = self.scan(false)?;
        inventory.validate_ids(&companion)?;
        Ok(self
            .plan_transfer(&root, &companion, inventory, source, action, None)?
            .preview)
    }

    /// The returned ID identifies the entire undo group.
    pub fn apply_transfer(
        &self,
        source: &str,
        action: &Transfer,
        expected: &str,
    ) -> Result<AppliedTransfer, Error> {
        let (root, _guard, companion, inventory) = self.scan(true)?;
        let plan =
            self.plan_transfer(&root, &companion, inventory, source, action, Some(expected))?;
        let operation = root.publish_transfer(
            self.id(),
            plan.versions,
            plan.companion,
            plan.guard,
            self.revision_limit,
        )?;
        Ok(AppliedTransfer {
            operation,
            destination: plan.preview.destination,
            offset: plan.preview.offset,
        })
    }

    fn plan_transfer(
        &self,
        root: &Directory,
        companion: &Companion,
        mut inventory: Inventory,
        target: &str,
        action: &Transfer,
        expected: Option<&str>,
    ) -> Result<Plan, Error> {
        inventory.validate_navigation(companion, &[])?;
        let bases = inventory.fingerprint(Some(companion), |_| true);
        let intent = checksum(
            &serde_json::to_vec(&(
                self.scope.directory,
                self.path().as_os_str().as_encoded_bytes(),
                bases,
                target,
                action,
            ))
            .unwrap(),
        );
        let mut choices = Choices::for_intent(&intent, expected)?;
        inventory.reserve_retained(root)?;
        let source = inventory.ordinary(companion, target)?;
        let doc = &source.doc;
        let mut draft = CompanionDraft::new(companion);
        let mut clear_overview = false;
        let (existing, title, home, folder_name) = match action {
            Transfer::Promote { name } => {
                if doc.id == companion.inbox_note {
                    return Err(Error::conflict("Inbox must stay in Inbox"));
                }
                if companion.folders[&doc.folder].overview.as_ref() == Some(&doc.id) {
                    draft.folder(&doc.folder, &[("overview", None)])?;
                    clear_overview = true;
                }
                (
                    Some(source),
                    &doc.title,
                    doc.folder.as_str(),
                    Some(name.as_ref().unwrap_or(&doc.title)),
                )
            }
            Transfer::Extract {
                title,
                folder,
                overview,
                ..
            } => {
                let home = match folder {
                    Some(id) => companion.resolve_folder(id)?,
                    None => &doc.folder,
                };
                if companion.template_folders.contains(home) {
                    return Err(Error::conflict("Extract outside Templates"));
                }
                (None, title, home, overview.then_some(title))
            }
            Transfer::Refile { destination, .. } => {
                let to = inventory.ordinary(companion, destination)?;
                if to.doc.id == doc.id {
                    return Err(Error::conflict("Refile into a different note"));
                }
                (Some(to), &to.doc.title, to.doc.folder.as_str(), None)
            }
        };
        let destination = match existing {
            Some(e) => e.doc.id.clone(),
            None => choices.choose(true, |s| inventory.reserves(s, companion))?,
        };
        let folder = if let Some(name) = folder_name {
            companion.check_sibling("", Some(home), name)?;
            let id = choices.choose(true, |s| {
                inventory.reserves(s, companion) || s == destination
            })?;
            draft
                .append_folder(json!({"id":id,"parent":home,"name":name,"overview":destination}))?;
            id
        } else {
            home.into()
        };
        let proposed = draft.bytes();
        let next = parse_proposal(root, &proposed)?;
        let mut preview = TransferPreview {
            expected: String::new(),
            source: doc.id.clone(),
            source_digest: checksum(doc.source.as_bytes()),
            span: doc.body_range(),
            destination: destination.clone(),
            offset: 0,
            destination_digest: existing.map(|e| checksum(e.doc.source.as_bytes())),
            title: title.clone(),
            folder_path: next.folder_path(&folder),
            overview: folder_name.is_some(),
            clear_overview,
            parent: None,
            parent_byte: None,
            markdown: String::new(),
            source_link: None,
            anchors: BTreeMap::new(),
            referrers: BTreeMap::new(),
            affected: vec![],
        };
        let timestamp = now()?;
        let mut versions = vec![];
        if matches!(action, Transfer::Promote { .. }) {
            versions.push(super::navigation::moved_version(
                root, source, &folder, title, &timestamp,
            )?);
        } else {
            let changes = passage::plan(
                &inventory,
                source,
                existing,
                action,
                &mut choices,
                &mut preview,
            )?;
            // Publish destination first, then source, then other referrers in ID order.
            if let Some(to) = existing {
                versions.push(replace(root, to, &changes.destination, &timestamp)?);
            } else {
                let path = root.new_note_path(title, &destination)?;
                let after = Document::parse(
                    &root.path.join(&path),
                    Document::new_source(
                        &destination,
                        title,
                        &folder,
                        &timestamp,
                        &changes.destination,
                    ),
                )?;
                if after.id != destination
                    || after.body() != changes.destination
                    || after.title != *title
                    || after.folder != folder
                {
                    return Err(Error::conflict(
                        "Extracted note failed round-trip validation",
                    ));
                }
                versions.push(Version {
                    path,
                    before: None,
                    after,
                });
            }
            versions.push(replace(root, source, &changes.source, &timestamp)?);
            for (entry, body) in changes.others {
                versions.push(replace(root, entry, &body, &timestamp)?);
            }
        }
        inventory.validate_navigation(&next, &versions)?;
        let companion_change = (companion.source != proposed).then(|| CompanionVersion {
            before: companion.source.clone(),
            after: proposed,
        });
        preview.affected = versions.iter().map(|v| v.after.id.clone()).collect();
        let guard = TransferGuard {
            withdraw: false,
            trash: None,
            unaffected: inventory.transfer_dependencies(
                companion,
                companion_change.is_some(),
                &preview.affected,
            )?,
        };
        let effect = checksum(
            &serde_json::to_vec(&(
                &preview,
                versions.iter().map(|v| &v.path).collect::<Vec<_>>(),
            ))
            .unwrap(),
        );
        preview.expected = choices.token(intent, effect, expected)?;
        Ok(Plan {
            preview,
            versions,
            companion: companion_change,
            guard,
        })
    }
}

fn replace(root: &Directory, entry: &Entry, body: &str, timestamp: &str) -> Result<Version, Error> {
    Ok(Version {
        path: entry_path(entry)?,
        before: Some(entry.doc.clone()),
        after: entry.doc.edit(
            &root.path.join(&entry.path),
            &entry.doc.title,
            body,
            timestamp,
        )?,
    })
}

fn entry_path(entry: &Entry) -> Result<String, Error> {
    if entry.path.starts_with("trash") {
        let path = crate::store::lifecycle::trash_path(&entry.doc.id);
        if entry.path != std::path::Path::new(&path) {
            return Err(Error::conflict(
                "Repair the noncanonical Trash path before transferring",
            ));
        }
        Ok(path)
    } else {
        note_path(&entry.path)
    }
}

impl Library {
    /// Restore the exact opposite side only. A later transfer can therefore
    /// be undone first without changing the saved base of its predecessor.
    pub(super) fn restore_transfer(
        &self,
        root: &Directory,
        companion: &Companion,
        inventory: Inventory,
        preview: RevisionPreview,
        mut guard: TransferGuard,
        use_after: bool,
    ) -> Result<String, Error> {
        if inventory.transfer_dependencies(
            companion,
            preview.companion.is_some(),
            &preview.revision.notes,
        )? != guard.unaffected
        {
            return Err(Error::conflict(
                "Library structure or referring sources changed. Review incoming references before reversing a transfer",
            ));
        }
        let change = if let Some(images) = preview.companion {
            let (before, after) = if use_after {
                (images.before, images.after)
            } else {
                (images.after, images.before)
            };
            if before != companion.source {
                return Err(Error::conflict("Transfer companion changed"));
            }
            Some(CompanionVersion { before, after })
        } else {
            None
        };
        let mut versions = vec![];
        guard.withdraw = false;
        for entry in &preview.entries {
            let (current, target) = if use_after {
                (entry.original(), entry.saved())
            } else {
                (entry.saved(), entry.original())
            };
            let live = inventory.sources().find(|e| e.doc.id == entry.after.id());
            let archived = guard.trash.as_deref() == Some(entry.after.id());
            match (live, current) {
                (Some(e), Some(note)) if e.path == note.path && e.doc.source == note.source() => (),
                (Some(e), None)
                    if archived
                        && e.path
                            == std::path::Path::new(&crate::store::lifecycle::trash_path(
                                entry.after.id(),
                            ))
                        && e.doc.source == entry.after.source() => {}
                (None, None) if !archived => (),
                _ => {
                    return Err(Error::conflict(format!(
                        "Transfer note {} changed or moved",
                        entry.after.id()
                    )));
                }
            }
            let (before, after) = match target {
                Some(note) => (current.map(|n| n.doc.clone()), note.doc.clone()),
                None => {
                    guard.withdraw = true;
                    (None, entry.after.doc.clone())
                }
            };
            versions.push(Version {
                path: entry.after.path.to_string_lossy().into_owned(),
                before,
                after,
            });
        }
        let next = parse_proposal(
            root,
            change.as_ref().map_or(&companion.source, |c| &c.after),
        )?;
        let withdrawn = versions
            .iter()
            .find(|v| guard.withdraw && v.before.is_none());
        inventory.validate_navigation_without(
            &next,
            &versions,
            withdrawn.map(|v| v.after.id.as_str()),
        )?;
        root.publish_transfer(self.id(), versions, change, guard, self.revision_limit)
    }
}
