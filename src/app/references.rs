use super::{ChangeSet, EditMode, Entry, Inventory, Library, NoteEdit};
use crate::{
    Error, ReferenceField,
    domain::{allocate_anchor, checksum, name_key, valid_digest, valid_short_id},
    format::companion::Companion,
    markdown::{Markdown, NativeLink, NativeTarget, SourceEdit, SourceMap, Span, escape_link_text},
    store::{
        Directory,
        history::{TransferGuard, Version, note_path},
    },
};
use serde::Serialize;
use std::{cell::OnceCell, collections::BTreeMap};

/// A reviewed selection in the exact bytes of an active note.
pub struct LinkSelection<'a> {
    pub source: &'a str,
    pub digest: &'a str,
    pub span: Span,
}

/// Select a heading by the start of its node in a reviewed target snapshot.
pub struct HeadingSelection<'a> {
    pub byte: usize,
    pub digest: &'a str,
}

pub struct LinkChoice<'a> {
    pub id: &'a str,
    pub heading: Option<HeadingSelection<'a>>,
}

pub enum LinkEdit<'a> {
    Insert(LinkChoice<'a>),
    Bind(LinkChoice<'a>),
    Retarget(LinkChoice<'a>),
    Remove,
    ToTopic(&'a str),
}

#[derive(Debug, Serialize)]
pub struct FallbackPreview {
    pub expected: String,
    pub changes: Vec<FallbackChange>,
}

#[derive(Debug, Serialize)]
pub struct FallbackChange {
    pub id: String,
    pub path: String,
    pub digest: String,
    pub span: Span,
    pub before: String,
    pub after: String,
}

struct BodyChange {
    span: Span,
    text: String,
}

struct SaveTarget<'a> {
    title: &'a str,
    body: &'a str,
    markdown: OnceCell<Markdown>,
}

pub(super) struct SaveTargets<'a>(BTreeMap<&'a str, SaveTarget<'a>>);

impl<'a> SaveTargets<'a> {
    pub(super) fn new(
        inventory: &'a Inventory,
        proposed: impl IntoIterator<Item = (&'a Entry, &'a str, &'a str)>,
    ) -> Self {
        Self(
            inventory
                .active
                .iter()
                .map(|entry| (entry, entry.doc.title.as_str(), entry.doc.body()))
                .chain(proposed)
                .map(|(entry, title, body)| {
                    (
                        entry.doc.id.as_str(),
                        SaveTarget {
                            title,
                            body,
                            markdown: OnceCell::new(),
                        },
                    )
                })
                .collect(),
        )
    }

    fn label(&self, id: &str, anchor: Option<&str>) -> Option<String> {
        let target = self.0.get(id)?;
        let Some(anchor) = anchor else {
            return Some(target.title.to_owned());
        };
        let markdown = target.markdown.get_or_init(|| Markdown::parse(target.body));
        let mut headings = markdown.headings.iter().filter(|heading| {
            heading
                .anchor
                .as_ref()
                .is_some_and(|candidate| candidate.id == anchor)
        });
        let heading = headings.next()?;
        headings
            .next()
            .is_none()
            .then(|| markdown.heading_text(heading, target.body))
    }

    fn changes(&self, body: &str) -> Vec<BodyChange> {
        let parsed = Markdown::parse(body);
        let mut changes = Vec::new();
        let mut expected = Vec::with_capacity(parsed.native_links.len());
        for link in &parsed.native_links {
            let previous = link.label.as_ref().map(|label| label.text.as_str());
            let next = match (&link.target, &link.label) {
                (NativeTarget::Note { id, anchor }, Some(label)) if !label.fixed => self
                    .label(id, anchor.as_deref())
                    .filter(|live| !live.trim().is_empty() && *live != label.text),
                _ => None,
            };
            if let Some(live) = next {
                let label = link.label.as_ref().expect("automatic label");
                changes.push(BodyChange {
                    span: label.span.clone(),
                    text: escape_link_text(&live),
                });
                expected.push((link, Some(live)));
            } else {
                expected.push((link, previous.map(str::to_owned)));
            }
        }
        if changes.is_empty() || verifies_refresh(body, &changes, &expected) {
            return changes;
        }
        // A label can interact with surrounding Markdown (for example a table).
        // Keep a candidate only if the resulting note still has the same links.
        let mut kept = Vec::new();
        let mut safe = parsed
            .native_links
            .iter()
            .map(|link| (link, link.label.as_ref().map(|label| label.text.clone())))
            .collect::<Vec<_>>();
        let mut candidates = changes.into_iter().peekable();
        for (index, (link, label)) in expected.into_iter().enumerate() {
            if link.label.as_ref().is_some_and(|old| {
                candidates
                    .peek()
                    .is_some_and(|change| old.span == change.span)
            }) {
                kept.push(candidates.next().expect("aligned change"));
                let old = std::mem::replace(&mut safe[index].1, label);
                if !verifies_refresh(body, &kept, &safe) {
                    kept.pop();
                    safe[index].1 = old;
                }
            }
        }
        kept
    }

    pub(super) fn refresh(&self, body: &str) -> Option<String> {
        let edits = self.changes(body);
        (!edits.is_empty())
            .then(|| patch(body, &edits).expect("parser supplied valid label ranges"))
    }

    pub(super) fn refresh_append(&self, body: &str, start: usize) -> Option<(String, usize)> {
        let edits = self.changes(body);
        if edits.is_empty() {
            return None;
        }
        let offset = edits
            .iter()
            .take_while(|edit| edit.span.start < start)
            .fold(start, |offset, edit| {
                if edit.span.end <= start {
                    offset - edit.span.len() + edit.text.len()
                } else {
                    offset - (start - edit.span.start)
                }
            });
        let body = patch(body, &edits).expect("parser supplied valid label ranges");
        Some((body, offset))
    }
}

fn verifies_refresh(
    body: &str,
    changes: &[BodyChange],
    expected: &[(&NativeLink, Option<String>)],
) -> bool {
    let Ok(updated) = patch(body, changes) else {
        return false;
    };
    let parsed = Markdown::parse(&updated);
    parsed.native_links.len() == expected.len()
        && parsed
            .native_links
            .iter()
            .zip(expected)
            .all(|(actual, (link, label))| {
                actual.target == link.target
                    && actual
                        .label
                        .as_ref()
                        .map(|label| (&label.text, label.fixed))
                        == label.as_ref().map(|text| {
                            (text, link.label.as_ref().is_some_and(|label| label.fixed))
                        })
            })
}

impl Library {
    /// Repair one dangling header occurrence. The former target must still be
    /// absent, so there is no reciprocal edit to infer or apply.
    pub fn repair_reference(
        &self,
        source: &str,
        digest: &str,
        field: &ReferenceField,
        old: &str,
        replacement: Option<&str>,
    ) -> Result<String, Error> {
        if !valid_short_id(old) || replacement.is_some_and(|id| !valid_short_id(id)) {
            return Err(Error::invalid(
                None,
                "use full recorded and replacement note IDs",
            ));
        }
        let (root, _guard, companion, inventory) = self.scan(true)?;
        let entry = inventory.ordinary(&companion, source)?;
        check_digest(entry, digest)?;
        if inventory
            .active
            .iter()
            .chain(&inventory.trash)
            .any(|e| e.doc.id == old)
        {
            return Err(Error::conflict(
                "target is active or in Trash. Review the reference again",
            ));
        }
        if let Some(id) = replacement {
            inventory.ordinary(&companion, id)?;
        }
        let after = entry.doc.repair_reference(
            &root.path.join(&entry.path),
            &companion.property_types,
            field,
            old,
            replacement,
            &super::now()?,
        )?;
        let version = Version {
            path: note_path(&entry.path)?,
            before: Some(entry.doc.clone()),
            after,
        };
        self.publish_repair(&root, &inventory, &companion, vec![version])
    }

    // Reuse the exact inverse protocol so undo also restores timestamps and
    // earlier reviewed offsets, even for an inline repair with a new anchor.
    pub(super) fn publish_repair(
        &self,
        root: &Directory,
        inventory: &Inventory,
        companion: &Companion,
        versions: Vec<Version>,
    ) -> Result<String, Error> {
        let ids = versions
            .iter()
            .map(|v| v.after.id.clone())
            .collect::<Vec<_>>();
        let guard = TransferGuard {
            unaffected: inventory.transfer_dependencies(companion, false, &ids)?,
            withdraw: false,
            trash: None,
        };
        root.publish_transfer(self.id(), versions, None, guard, self.revision_limit)
    }

    /// Apply a single reviewed occurrence edit. A first section link publishes
    /// its new anchor in the same revision as the referring note.
    pub fn edit_link(
        &self,
        selection: LinkSelection<'_>,
        edit: LinkEdit<'_>,
    ) -> Result<ChangeSet, Error> {
        let (root, _guard, companion, mut inventory) = self.scan(true)?;
        let source = inventory.lookup(selection.source, &companion)?;
        check_digest(&source, selection.digest)?;
        let body_start = source.doc.body_range().start;
        if selection.span.start < body_start
            || source.doc.source.get(selection.span.clone()).is_none()
        {
            return Err(Error::invalid(
                Some(&source.path),
                "expected a UTF-8 selection in the Markdown body",
            ));
        }
        let span = selection.span.start - body_start..selection.span.end - body_start;
        let body = source.doc.body();
        let markdown = Markdown::parse(body);
        let existing = markdown.native_links.iter().find(|link| link.span == span);
        let mode = match existing.map(|link| &link.target) {
            Some(NativeTarget::Note { id, .. }) if companion.retired.contains(id) => {
                EditMode::Repair(&companion)
            }
            _ => EditMode::Exact,
        };
        let existing_link =
            || existing.ok_or_else(|| Error::conflict("the selected range is not a native link"));

        let (choice, require_match, insert) = match edit {
            LinkEdit::Remove | LinkEdit::ToTopic(_) => {
                existing_link()?;
                let replacement = match edit {
                    LinkEdit::ToTopic(topic) => {
                        name_key(topic).map_err(|detail| Error::invalid(None, detail))?;
                        format!("[[?{}]]", escape_link_text(topic))
                    }
                    _ => String::new(),
                };
                let expected = match edit {
                    LinkEdit::ToTopic(topic) => Some(NativeTarget::Topic(topic.to_owned())),
                    _ => None,
                };
                let change = BodyChange {
                    span,
                    text: replacement,
                };
                let updated = patch(body, std::slice::from_ref(&change))?;
                validate_link(&markdown, existing, &updated, &change, expected.as_ref())?;
                return self.publish_link(
                    (&root, &companion, &inventory),
                    source,
                    updated,
                    None,
                    mode,
                );
            }
            LinkEdit::Insert(choice) if span.is_empty() => (choice, false, true),
            LinkEdit::Insert(_) => {
                return Err(Error::invalid(
                    None,
                    "insertion requires an empty selection",
                ));
            }
            LinkEdit::Bind(choice) => (choice, true, false),
            LinkEdit::Retarget(choice) => {
                if !matches!(existing_link()?.target, NativeTarget::Note { .. }) {
                    return Err(Error::conflict("select a stable link to retarget"));
                }
                (choice, false, false)
            }
        };
        if !valid_short_id(choice.id) {
            return Err(Error::invalid(None, "choose a full destination note ID"));
        }
        let target = if choice.id == source.doc.id {
            None
        } else {
            Some(inventory.lookup(choice.id, &companion)?)
        };
        let destination = target.as_ref().unwrap_or(&source);
        if require_match && companion.template_folders.contains(&destination.doc.folder) {
            return Err(Error::invalid(
                Some(&destination.path),
                "choose an ordinary note as the link destination",
            ));
        }
        let mention = if require_match {
            match existing {
                Some(link) if matches!(link.target, NativeTarget::Topic(_)) => None,
                Some(_) => {
                    return Err(Error::conflict(
                        "select an unresolved topic or an unlinked mention",
                    ));
                }
                None => {
                    let text = &body[span.clone()];
                    let matches = std::iter::once(destination.doc.title.as_str())
                        .chain(
                            destination
                                .doc
                                .metadata
                                .as_ref()
                                .map_err(|detail| Error::invalid(Some(&destination.path), *detail))?
                                .aliases
                                .iter()
                                .map(String::as_str),
                        )
                        .any(|name| crate::index::matches_name(text, name));
                    if !matches
                        || source.doc.id == destination.doc.id
                        || !markdown.prose_ranges(body).iter().any(|run| {
                            run.start <= span.start
                                && run.end >= span.end
                                && crate::index::word_boundaries(
                                    &body[run.clone()],
                                    span.start - run.start..span.end - run.start,
                                )
                        })
                    {
                        return Err(Error::conflict(
                            "the selection is not an unlinked mention of that note",
                        ));
                    }
                    Some(text)
                }
            }
        } else {
            None
        };

        let (anchor, heading_title, anchor_change) = if let Some(heading) = choice.heading {
            check_digest(destination, heading.digest)?;
            let target_body_start = destination.doc.body_range().start;
            let target_body = destination.doc.body();
            let parsed = Markdown::parse(target_body);
            let heading = parsed
                .headings
                .iter()
                .find(|candidate| {
                    parsed.nodes[candidate.node].span.start + target_body_start == heading.byte
                })
                .ok_or_else(|| Error::conflict("no heading starts at the selected byte"))?;
            let title = parsed.heading_text(heading, target_body);
            if let Some(anchor) = &heading.anchor {
                if parsed
                    .headings
                    .iter()
                    .filter(|heading| {
                        heading
                            .anchor
                            .as_ref()
                            .is_some_and(|other| other.id == anchor.id)
                    })
                    .count()
                    != 1
                {
                    return Err(Error::conflict(format!(
                        "duplicate anchor {} in {}",
                        anchor.id,
                        destination.path.display()
                    )));
                }
                (Some(anchor.id.clone()), Some(title), None)
            } else {
                let selected =
                    allocate_section_anchor(&root, &mut inventory, &source, target.as_ref())?;
                if heading.title.is_empty() {
                    return Err(Error::invalid(
                        Some(&destination.path),
                        "give the heading a title before linking it",
                    ));
                }
                let change = BodyChange {
                    span: heading.title.end..heading.title.end,
                    text: format!(" {{#{selected}}}"),
                };
                (Some(selected), Some(title), Some(change))
            }
        } else {
            (None, None, None)
        };
        let id = destination.doc.id.as_str();
        let token = anchor
            .as_ref()
            .map_or_else(|| id.to_owned(), |anchor| format!("{id}#{anchor}"));
        let live = heading_title.as_deref().unwrap_or(&destination.doc.title);
        let label = if let Some(text) = mention {
            format!("|{}", escape_link_text(text))
        } else if let Some(label) = existing
            .and_then(|link| link.label.as_ref())
            .filter(|label| label.fixed)
        {
            format!("|{}", &body[label.span.clone()])
        } else if insert || require_match || existing.is_some_and(|link| link.label.is_some()) {
            format!(":{}", escape_link_text(live))
        } else {
            String::new()
        };
        let expected = NativeTarget::Note {
            id: id.into(),
            anchor,
        };
        let mut link_change = BodyChange {
            span,
            text: format!("[[{token}{label}]]"),
        };
        let updated = match patch_link(body, &markdown, existing, &link_change, &expected) {
            Err(_) if label.starts_with(':') => {
                // Some display text has no in-place spelling in this Markdown
                // context. Bare ID links still have the same dynamic display.
                link_change.text = format!("[[{token}]]");
                patch_link(body, &markdown, existing, &link_change, &expected)?
            }
            result => result?,
        };
        let mut updated_source = updated;
        let mut updated_target = None;
        if let Some(anchor_change) = anchor_change {
            let selected = match &expected {
                NativeTarget::Note {
                    anchor: Some(anchor),
                    ..
                } => anchor,
                _ => unreachable!("anchor change selects a section"),
            };
            if let Some(target) = target {
                let updated = patch(target.doc.body(), std::slice::from_ref(&anchor_change))?;
                validate_anchor(
                    &updated,
                    selected,
                    heading_title.as_deref().unwrap_or_default(),
                )?;
                updated_target = Some((target, updated));
            } else {
                let mut anchor_change = anchor_change;
                if anchor_change.span.start == link_change.span.start
                    || (link_change.span.start < anchor_change.span.start
                        && link_change.span.end > anchor_change.span.start)
                {
                    return Err(Error::invalid(
                        Some(&source.path),
                        "link and heading edits overlap",
                    ));
                }
                let anchor_precedes_link = anchor_change.span.start < link_change.span.start;
                let anchor_len = anchor_change.text.len();
                let shift = |at| at - link_change.span.len() + link_change.text.len();
                if link_change.span.end <= anchor_change.span.start {
                    anchor_change.span =
                        shift(anchor_change.span.start)..shift(anchor_change.span.end);
                }
                updated_source = patch(&updated_source, &[anchor_change])?;
                validate_anchor(
                    &updated_source,
                    selected,
                    heading_title.as_deref().unwrap_or_default(),
                )?;
                let mut adjusted = link_change;
                if anchor_precedes_link {
                    adjusted.span =
                        adjusted.span.start + anchor_len..adjusted.span.end + anchor_len;
                }
                validate_link(
                    &markdown,
                    existing,
                    &updated_source,
                    &adjusted,
                    Some(&expected),
                )?;
            }
        } else if let Some(target) = target {
            inventory.active.push(target);
        }
        self.publish_link(
            (&root, &companion, &inventory),
            source,
            updated_source,
            updated_target,
            mode,
        )
    }

    fn publish_link(
        &self,
        context: (&Directory, &Companion, &Inventory),
        source: Entry,
        body: String,
        target: Option<(Entry, String)>,
        mode: EditMode<'_>,
    ) -> Result<ChangeSet, Error> {
        let (target, target_body) = target.unzip();
        let mut edits = vec![(
            source,
            NoteEdit {
                body: Some(&body),
                title: None,
            },
        )];
        edits.extend(target.map(|target| {
            (
                target,
                NoteEdit {
                    body: target_body.as_deref(),
                    title: None,
                },
            )
        }));
        let (root, companion, inventory) = context;
        self.publish_edits(root, companion, inventory, edits, mode)
    }

    /// Show all changes a bulk fallback refresh would make to live sources.
    pub fn preview_fallback_refresh(&self) -> Result<FallbackPreview, Error> {
        let (root, _guard, companion, inventory) = self.scan(false)?;
        inventory.validate_ids(&companion)?;
        Ok(self.plan_fallbacks(&root, &inventory)?.0)
    }

    /// Recompute and compare the plan under the library write lock.
    pub fn apply_fallback_refresh(&self, expected: &str) -> Result<ChangeSet, Error> {
        let (root, _guard, companion, mut inventory) = self.scan(true)?;
        let (preview, bodies) = self.plan_fallbacks(&root, &inventory)?;
        if expected != preview.expected {
            return Err(Error::conflict(
                "fallback refresh changed since preview; review a fresh preview",
            ));
        }
        let (edits, remaining) = std::mem::take(&mut inventory.active)
            .into_iter()
            .partition::<Vec<_>, _>(|entry| bodies.contains_key(&entry.doc.id));
        inventory.active = remaining;
        let edits = edits
            .into_iter()
            .map(|entry| {
                let body = bodies.get(&entry.doc.id).map(String::as_str);
                (entry, NoteEdit { title: None, body })
            })
            .collect();
        self.publish_edits(&root, &companion, &inventory, edits, EditMode::Exact)
    }

    fn plan_fallbacks(
        &self,
        root: &Directory,
        inventory: &Inventory,
    ) -> Result<(FallbackPreview, BTreeMap<String, String>), Error> {
        let targets = SaveTargets::new(inventory, []);
        let mut changes = Vec::new();
        let mut bodies = BTreeMap::new();
        for entry in &inventory.active {
            let body = entry.doc.body();
            let edits = targets.changes(body);
            if edits.is_empty() {
                continue;
            }
            bodies.insert(entry.doc.id.clone(), patch(body, &edits)?);
            let base = entry.doc.body_range().start;
            let digest = checksum(entry.doc.source.as_bytes());
            for edit in edits {
                changes.push(FallbackChange {
                    id: entry.doc.id.clone(),
                    path: entry.path.to_string_lossy().into(),
                    digest: digest.clone(),
                    span: base + edit.span.start..base + edit.span.end,
                    before: body[edit.span].into(),
                    after: edit.text,
                });
            }
        }
        changes.sort_by(|a, b| (&a.id, a.span.start).cmp(&(&b.id, b.span.start)));
        let payload = serde_json::to_vec(&(self.id(), root.identity()?, &changes))
            .expect("fallback plan contains serializable data");
        Ok((
            FallbackPreview {
                expected: checksum(&payload),
                changes,
            },
            bodies,
        ))
    }
}

pub(super) fn check_digest(entry: &Entry, expected: &str) -> Result<(), Error> {
    if !valid_digest(expected) {
        return Err(Error::invalid(
            None,
            "expected the reviewed SHA-256 source digest",
        ));
    }
    if checksum(entry.doc.source.as_bytes()) != expected {
        return Err(Error::conflict(format!(
            "{} changed since the selection was reviewed",
            entry.path.display()
        )));
    }
    Ok(())
}

fn patch(body: &str, changes: &[BodyChange]) -> Result<String, Error> {
    let edits = changes
        .iter()
        .map(|change| {
            let expected = body.get(change.span.clone()).ok_or_else(|| {
                Error::invalid(
                    None,
                    "edit range is outside the Markdown body or splits a UTF-8 character",
                )
            })?;
            Ok(SourceEdit {
                span: change.span.clone(),
                expected,
                replacement: &change.text,
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    SourceMap::new(body)
        .apply(&edits)
        .map(|body| body.into_owned())
        .map_err(|error| Error::invalid(None, error.to_string()))
}

fn patch_link(
    body: &str,
    markdown: &Markdown,
    existing: Option<&NativeLink>,
    change: &BodyChange,
    expected: &NativeTarget,
) -> Result<String, Error> {
    let updated = patch(body, std::slice::from_ref(change))?;
    validate_link(markdown, existing, &updated, change, Some(expected))?;
    Ok(updated)
}

fn validate_link(
    before: &Markdown,
    existing: Option<&NativeLink>,
    updated: &str,
    change: &BodyChange,
    target: Option<&NativeTarget>,
) -> Result<(), Error> {
    let parsed = Markdown::parse(updated);
    let span = change.span.start..change.span.start + change.text.len();
    let actual = parsed.native_links.iter().find(|link| link.span == span);
    let expected_count =
        before.native_links.len() + usize::from(target.is_some()) - usize::from(existing.is_some());
    if parsed.native_links.len() != expected_count
        || actual.map(|link| &link.target) != target
        || !before
            .native_links
            .iter()
            .filter(|link| Some(&link.span) != existing.map(|link| &link.span))
            .map(|link| {
                (
                    &link.target,
                    link.label.as_ref().map(|label| (&label.text, label.fixed)),
                )
            })
            .eq(parsed
                .native_links
                .iter()
                .filter(|link| link.span != span)
                .map(|link| {
                    (
                        &link.target,
                        link.label.as_ref().map(|label| (&label.text, label.fixed)),
                    )
                }))
    {
        return Err(Error::invalid(
            None,
            "the selected edit would change link syntax outside the requested occurrence or produce an unreadable link",
        ));
    }
    Ok(())
}

fn validate_anchor(body: &str, id: &str, title: &str) -> Result<(), Error> {
    let parsed = Markdown::parse(body);
    let mut headings = parsed.headings.iter().filter(|heading| {
        heading
            .anchor
            .as_ref()
            .is_some_and(|anchor| anchor.id == id)
    });
    if headings
        .next()
        .is_none_or(|heading| parsed.heading_text(heading, body) != title)
        || headings.next().is_some()
    {
        return Err(Error::invalid(
            None,
            "the new anchor would change the heading text or remain ambiguous",
        ));
    }
    Ok(())
}

fn allocate_section_anchor(
    root: &Directory,
    inventory: &mut Inventory,
    source: &Entry,
    target: Option<&Entry>,
) -> Result<String, Error> {
    inventory.reserve_retained(root)?;
    let target = target.unwrap_or(source);
    allocate_anchor(|candidate| {
        let marker = format!("{{#{candidate}}}");
        let reference = format!("{}#{candidate}", target.doc.id);
        let contains = |bytes: &[u8], needle: &str| {
            bytes
                .windows(needle.len())
                .any(|part| part == needle.as_bytes())
        };
        contains(target.doc.source.as_bytes(), &marker)
            || std::iter::once(source)
                .chain(std::iter::once(target))
                .chain(&inventory.active)
                .chain(&inventory.trash)
                .any(|entry| contains(entry.doc.source.as_bytes(), &reference))
            || inventory
                .retained
                .iter()
                .any(|bytes| contains(bytes, &marker) || contains(bytes, &reference))
    })
}
