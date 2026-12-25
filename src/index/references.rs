use super::{IndexedNote, Link, LinkTarget, NoteKind, Snapshot, SourceContext};
use crate::{
    Error, NoteCandidate, PropertyValue, ReferenceField, domain::name_key, markdown::Span,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization::char::is_combining_mark;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkStatus {
    Resolved,
    Topic,
    Trashed,
    Broken,
    Conflicted,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ReferenceSource<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub folder_path: Option<&'a str>,
    pub path: String,
    pub digest: &'a str,
}

impl<'a> From<&'a IndexedNote> for ReferenceSource<'a> {
    fn from(note: &'a IndexedNote) -> Self {
        Self {
            id: &note.data.id,
            title: &note.data.title,
            folder_path: note.folder_path.as_deref(),
            path: note.path.to_string_lossy().into(),
            digest: &note.digest,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct LinkOccurrence<'a> {
    pub source: ReferenceSource<'a>,
    pub span: &'a Span,
    pub context: &'a SourceContext,
    pub target: &'a LinkTarget,
    pub status: LinkStatus,
    pub label: String,
    pub fixed: bool,
    pub destination: Option<ReferenceSource<'a>>,
    pub heading: Option<&'a Span>,
}

/// Keep the inline JSON shape and identify header occurrences by field instead of a body span.
#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum ReferenceOccurrence<'a> {
    Inline(LinkOccurrence<'a>),
    Metadata {
        source: ReferenceSource<'a>,
        field: ReferenceField,
        target: LinkTarget,
        status: LinkStatus,
    },
}

impl<'a> ReferenceOccurrence<'a> {
    pub fn source(&self) -> &ReferenceSource<'a> {
        match self {
            Self::Inline(link) => &link.source,
            Self::Metadata { source, .. } => source,
        }
    }
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct Backlinks<'a> {
    pub target: &'a str,
    pub sources: Vec<BacklinkSource<'a>>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct BacklinkSource<'a> {
    pub source: ReferenceSource<'a>,
    pub occurrences: Vec<LinkOccurrence<'a>>,
    pub related: bool,
    pub properties: BTreeSet<&'a str>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct MissingTopic<'a> {
    pub topic: &'a str,
    pub source_count: usize,
    pub occurrences: Vec<LinkOccurrence<'a>>,
    pub candidates: Vec<NoteCandidate>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct Mention<'a> {
    pub source: ReferenceSource<'a>,
    pub span: Span,
    pub context: SourceContext,
    pub text: &'a str,
    pub candidates: Vec<NoteCandidate>,
}

pub(super) struct Targets<'a> {
    notes: BTreeMap<&'a str, &'a IndexedNote>,
    conflicted: &'a BTreeSet<String>,
}

impl<'a> Targets<'a> {
    pub(super) fn new(notes: &'a [IndexedNote], conflicted: &'a BTreeSet<String>) -> Self {
        Self {
            notes: notes
                .iter()
                .map(|note| (note.data.id.as_str(), note))
                .collect(),
            conflicted,
        }
    }

    pub(super) fn resolve(
        &self,
        id: &str,
        anchor: Option<&str>,
    ) -> (
        LinkStatus,
        Option<&'a IndexedNote>,
        Option<&'a super::Section>,
    ) {
        if self.conflicted.contains(id) {
            return (LinkStatus::Conflicted, None, None);
        }
        let Some(&note) = self.notes.get(id) else {
            return (LinkStatus::Broken, None, None);
        };
        let status = if note.kind == NoteKind::Trash {
            LinkStatus::Trashed
        } else {
            LinkStatus::Resolved
        };
        let Some(anchor) = anchor else {
            return (status, Some(note), None);
        };
        let mut matches = note
            .data
            .sections
            .iter()
            .filter(|section| section.anchor.as_deref() == Some(anchor));
        match (matches.next(), matches.next()) {
            (Some(section), None) => (status, Some(note), Some(section)),
            _ if status == LinkStatus::Trashed => (status, Some(note), None),
            (None, _) => (LinkStatus::Broken, Some(note), None),
            _ => (LinkStatus::Conflicted, Some(note), None),
        }
    }
}

/// Reference queries over a complete, unfiltered index snapshot.
pub struct ReferenceQueries<'a> {
    snapshot: &'a Snapshot,
    targets: Targets<'a>,
}

impl Snapshot {
    /// Use a snapshot from [super::refresh] so the query can see all targets and sources.
    pub fn references(&self) -> ReferenceQueries<'_> {
        ReferenceQueries {
            snapshot: self,
            targets: Targets::new(&self.notes, &self.report.conflicted_ids),
        }
    }
}

impl<'a> ReferenceQueries<'a> {
    /// Resolve a target independently of the referring note's saved source.
    pub fn target_label(&self, id: &str, anchor: Option<&str>) -> (LinkStatus, Option<&'a str>) {
        let (status, note, heading) = self.targets.resolve(id, anchor);
        (status, live_label(status, note, heading))
    }

    pub fn select_id<'b>(&self, id: &'b str) -> Result<&'b str, Error>
    where
        'a: 'b,
    {
        if id.len() == 8 && crate::domain::valid_short_id(id) {
            return Ok(id);
        }
        if id.is_empty()
            || id.len() >= 8
            || !id.starts_with(|ch: char| ch.is_ascii_lowercase())
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        {
            return Err(Error::invalid(None, "expected a full note ID or ID prefix"));
        }
        let matches = self
            .targets
            .notes
            .keys()
            .copied()
            .chain(self.targets.conflicted.iter().map(String::as_str))
            .filter(|candidate| candidate.starts_with(id))
            .collect::<BTreeSet<_>>();
        match matches.len() {
            0 => Err(Error::missing(format!("no note matches {id:?}"))),
            1 => Ok(matches.into_iter().next().expect("single match")),
            _ => Err(Error::conflict(format!(
                "ambiguous note ID {id:?}: {matches:?}"
            ))),
        }
    }

    pub fn outgoing(&self, source: &str) -> Result<Vec<LinkOccurrence<'a>>, Error> {
        let source = self.select_id(source)?;
        let (status, note, _) = self.targets.resolve(source, None);
        if status == LinkStatus::Conflicted {
            return Err(Error::conflict(format!(
                "conflicted note ID {source}; see doctor for paths"
            )));
        }
        let note = note.ok_or_else(|| Error::missing(format!("no note matches {source:?}")))?;
        Ok(note
            .data
            .links
            .iter()
            .map(|link| self.occurrence(note, link))
            .collect())
    }

    pub fn backlinks<'b>(&self, target: &'b str) -> Result<Backlinks<'b>, Error>
    where
        'a: 'b,
    {
        let target = self.select_id(target)?;
        let sources =
            self.ordinary()
                .filter_map(|note| {
                    let occurrences: Vec<_> = note.data.links.iter()
                .filter(|link| matches!(&link.target, LinkTarget::Note { id, .. } if id == target))
                .map(|link| self.occurrence(note, link))
                .collect();
                    let related = note.data.metadata.related.iter().any(|id| id == target);
                    let properties: BTreeSet<_> = note
                        .data
                        .property_references()
                        .filter_map(|(name, id)| (id == target).then_some(name))
                        .collect();
                    (!occurrences.is_empty() || related || !properties.is_empty()).then(|| {
                        BacklinkSource {
                            source: note.into(),
                            occurrences,
                            related,
                            properties,
                        }
                    })
                })
                .collect();
        Ok(Backlinks { target, sources })
    }

    pub fn missing(&self) -> Vec<MissingTopic<'a>> {
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for note in self.ordinary() {
            for link in &note.data.links {
                if let LinkTarget::Topic(topic) = &link.target {
                    let key = name_key(topic).unwrap_or_else(|_| topic.clone());
                    groups
                        .entry(key)
                        .or_default()
                        .push((topic.as_str(), self.occurrence(note, link)));
                }
            }
        }
        let names = self.names();
        let mut topics: Vec<_> = groups
            .into_iter()
            .map(|(key, group)| {
                let topic = group[0].0;
                let source_count = group
                    .iter()
                    .map(|(_, row)| row.source.id)
                    .collect::<BTreeSet<_>>()
                    .len();
                MissingTopic {
                    topic,
                    source_count,
                    occurrences: group.into_iter().map(|(_, row)| row).collect(),
                    candidates: names.get(&key).cloned().unwrap_or_default(),
                }
            })
            .collect();
        topics.sort_by(|left, right| {
            right
                .occurrences
                .len()
                .cmp(&left.occurrences.len())
                .then_with(|| left.topic.cmp(right.topic))
        });
        topics
    }

    pub fn broken(&self) -> Vec<ReferenceOccurrence<'a>> {
        self.with_status(&[LinkStatus::Broken, LinkStatus::Conflicted])
    }

    pub fn trashed(&self) -> Vec<ReferenceOccurrence<'a>> {
        self.with_status(&[LinkStatus::Trashed])
    }

    fn with_status(&self, statuses: &[LinkStatus]) -> Vec<ReferenceOccurrence<'a>> {
        let mut rows = Vec::new();
        for note in self.ordinary() {
            rows.extend(
                note.data
                    .links
                    .iter()
                    .map(|link| self.occurrence(note, link))
                    .filter(|row| statuses.contains(&row.status))
                    .map(ReferenceOccurrence::Inline),
            );
            let mut add = |id: &str, field| {
                let (status, _, _) = self.targets.resolve(id, None);
                if statuses.contains(&status) {
                    rows.push(ReferenceOccurrence::Metadata {
                        source: note.into(),
                        field,
                        target: LinkTarget::Note {
                            id: id.into(),
                            anchor: None,
                        },
                        status,
                    });
                }
            };
            for (index, id) in note.data.metadata.related.iter().enumerate() {
                add(id, ReferenceField::Related { index });
            }
            for (name, value) in &note.data.properties {
                for (i, id) in value.note_ids().enumerate() {
                    let index = matches!(value, PropertyValue::List(_)).then_some(i);
                    add(
                        id,
                        ReferenceField::Property {
                            name: name.clone(),
                            index,
                        },
                    );
                }
            }
        }
        rows
    }

    /// Find title and alias matches in literal prose. A candidate is always explicit.
    pub fn mentions(&self, in_source: Option<&str>) -> Result<Vec<Mention<'a>>, Error> {
        let source = in_source.map(|id| self.select_id(id)).transpose()?;
        let names = self.names();
        let mut matches = Vec::new();
        for note in self
            .ordinary()
            .filter(|note| source.is_none_or(|id| id == note.data.id))
        {
            for run in &note.data.prose {
                let (folded, boundaries) = fold_with_offsets(&run.text);
                for &(at, original) in &boundaries[..boundaries.len() - 1] {
                    let tail = &folded[at..];
                    let first = first_unit(tail);
                    if first.trim().is_empty() {
                        continue;
                    }
                    for (key, candidates) in names
                        .range(first.to_owned()..)
                        .take_while(|(key, _)| key.starts_with(first))
                    {
                        if !tail.starts_with(key) {
                            continue;
                        }
                        let Ok(end) = boundaries
                            .binary_search_by_key(&(at + key.len()), |&(folded, _)| folded)
                        else {
                            continue;
                        };
                        let stop = boundaries[end].1;
                        let candidates: Vec<_> = candidates
                            .iter()
                            .filter(|candidate| candidate.id != note.data.id)
                            .cloned()
                            .collect();
                        if candidates.is_empty() {
                            continue;
                        }
                        let prefix = &run.text[..original];
                        let before = prefix
                            .chars()
                            .rev()
                            .take(60)
                            .map(char::len_utf8)
                            .sum::<usize>();
                        matches.push(Mention {
                            source: note.into(),
                            span: run.start + original..run.start + stop,
                            context: SourceContext {
                                line: run.context.line,
                                column: run.context.column + prefix.chars().count(),
                                excerpt: run.text[original - before..].chars().take(180).collect(),
                            },
                            text: &run.text[original..stop],
                            candidates,
                        });
                    }
                }
            }
        }
        Ok(matches)
    }

    fn ordinary(&self) -> impl Iterator<Item = &'a IndexedNote> {
        self.snapshot.notes.iter().filter(|note| {
            note.kind == NoteKind::Active && !self.targets.conflicted.contains(&note.data.id)
        })
    }

    fn names(&self) -> BTreeMap<String, Vec<NoteCandidate>> {
        let mut names = BTreeMap::<_, Vec<_>>::new();
        for note in self.ordinary() {
            let keys: BTreeSet<_> = std::iter::once(&note.data.title)
                .chain(&note.data.metadata.aliases)
                .filter_map(|name| name_key(name).ok())
                .collect();
            for key in keys {
                names.entry(key).or_default().push(NoteCandidate {
                    id: note.data.id.clone(),
                    title: note.data.title.clone(),
                    folder_path: note
                        .folder_path
                        .clone()
                        .expect("ordinary note has a folder"),
                });
            }
        }
        for candidates in names.values_mut() {
            candidates.sort_by(|a, b| {
                (&a.folder_path, &a.title, &a.id).cmp(&(&b.folder_path, &b.title, &b.id))
            });
        }
        names
    }

    fn occurrence(&self, source: &'a IndexedNote, link: &'a Link) -> LinkOccurrence<'a> {
        let (status, destination, heading, label) = match &link.target {
            LinkTarget::Topic(topic) => (LinkStatus::Topic, None, None, topic.clone()),
            LinkTarget::Note { id, anchor } => {
                let (status, note, heading) = self.targets.resolve(id, anchor.as_deref());
                let live = live_label(status, note, heading);
                let fallback = || {
                    anchor
                        .as_ref()
                        .map_or_else(|| id.clone(), |anchor| format!("{id}#{anchor}"))
                };
                let label = if link.fixed {
                    link.label.clone().unwrap_or_else(fallback)
                } else {
                    live.or(link.label.as_deref())
                        .map_or_else(fallback, str::to_owned)
                };
                (status, note, heading, label)
            }
        };
        LinkOccurrence {
            source: source.into(),
            span: &link.span,
            context: &link.context,
            target: &link.target,
            status,
            label,
            fixed: link.fixed,
            destination: destination.map(Into::into),
            heading: heading.map(|section| &section.heading),
        }
    }
}

fn live_label<'a>(
    status: LinkStatus,
    note: Option<&'a IndexedNote>,
    heading: Option<&'a super::Section>,
) -> Option<&'a str> {
    if status == LinkStatus::Resolved {
        heading
            .map(|section| section.title.as_str())
            .or_else(|| note.map(|note| note.data.title.as_str()))
    } else {
        None
    }
}

fn first_unit(text: &str) -> &str {
    let Some(first) = text.chars().next() else {
        return text;
    };
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_' || is_combining_mark(ch);
    if is_word(first) {
        &text[..text.find(|ch| !is_word(ch)).unwrap_or(text.len())]
    } else {
        &text[..first.len_utf8()]
    }
}

// Fold whole words before mapping their boundaries, so an expanded character or
// a decomposed accent cannot be selected in pieces.
fn fold_with_offsets(text: &str) -> (String, Vec<(usize, usize)>) {
    let mut folded = String::new();
    let mut boundaries = Vec::new();
    let mut original = 0;
    while original < text.len() {
        let unit = first_unit(&text[original..]);
        boundaries.push((folded.len(), original));
        match name_key(unit) {
            Ok(key) => folded.push_str(&key),
            Err(_) => folded.push_str(unit),
        }
        original += unit.len();
    }
    boundaries.push((folded.len(), original));
    (folded, boundaries)
}

pub(crate) fn matches_name(text: &str, name: &str) -> bool {
    name_key(text).is_ok_and(|key| name_key(name).as_ref() == Ok(&key))
}

pub(crate) fn word_boundaries(text: &str, span: Span) -> bool {
    let (_, boundaries) = fold_with_offsets(text);
    [span.start, span.end].into_iter().all(|byte| {
        boundaries
            .binary_search_by_key(&byte, |&(_, original)| original)
            .is_ok()
    })
}
