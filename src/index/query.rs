mod dates;
mod predicates;
pub use predicates::has_predicates;
mod properties;
mod syntax;

use super::{
    Db, IndexedNote, NoteKind, Report, Snapshot, Sources, TagFacet, catalog, count_tags,
    projection::{SearchBody, context, excerpt},
    tag_key, update_with,
};
use crate::{
    Error,
    domain::{checksum, name_key},
    format::note::Document,
    markdown::{SourceMap, Span},
};
use jiff::{Timestamp, tz::TimeZone};
use predicates::{Predicate, Scope};
use serde::{Serialize, Serializer};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    path::{Path, PathBuf},
};
pub use syntax::with_tag_filter;
use syntax::{Kind, diagnostic};
use unicode_normalization::char::is_combining_mark;

#[derive(Clone, Copy, Debug)]
pub struct FindOptions<'a> {
    /// IANA name for calendar dates and rolling days or weeks.
    pub time_zone: &'a str,
    /// Capture one evaluation time for the whole query. Defaults to the current time.
    pub now: Option<Timestamp>,
}

impl Default for FindOptions<'_> {
    fn default() -> Self {
        Self {
            time_zone: "UTC",
            now: None,
        }
    }
}

#[derive(Debug)]
pub struct FindResult {
    pub report: Report,
    pub hits: Vec<SearchHit>,
    pub facets: Vec<TagFacet>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct SearchHit {
    pub id: String,
    pub title: String,
    pub folder_path: String,
    #[serde(serialize_with = "display_path")]
    pub path: PathBuf,
    pub digest: String,
    pub passages: Vec<SearchPassage>,
    pub metadata_matches: Vec<String>,
    pub preview: String,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct SearchPassage {
    /// Zero-based half-open UTF-8 bytes in the file identified by the hit's digest.
    pub span: Span,
    pub line: usize,
    pub column: usize,
    pub excerpt: String,
}

pub(super) fn display_path<S: Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&path.to_string_lossy())
}

/// Evaluate the shared query language against one reconciled ordinary-note snapshot.
pub fn find(
    path: impl AsRef<Path>,
    query: &str,
    options: FindOptions<'_>,
) -> Result<FindResult, Error> {
    find_checked(path.as_ref(), query, options, |_| Ok(())).map(|(result, ())| result)
}

pub(crate) fn validate_query(query: &str) -> Result<(), Error> {
    syntax::parse(query).map(|_| ())
}

pub(super) fn find_checked<T>(
    path: &Path,
    query: &str,
    options: FindOptions<'_>,
    verify: impl Fn(&Sources) -> Result<T, Error>,
) -> Result<(FindResult, T), Error> {
    let groups = syntax::parse(query)?;
    let zone = TimeZone::get(options.time_zone).map_err(|_| {
        diagnostic(
            query,
            0..0,
            format!(
                "unknown IANA time zone {:?}; use UTC or a name such as Europe/Kaliningrad",
                options.time_zone
            ),
        )
    })?;
    let now = options.now.unwrap_or_else(Timestamp::now);
    let read = |sources: &Sources, db: &Db, snapshot: Snapshot, compact: bool| {
        let scope = verify(sources)?;
        let context = Scope {
            query,
            companion: &sources.companion,
            snapshot: &snapshot,
            now,
            zone: &zone,
        };
        let terms = compile(db, &context, &groups)?;
        let candidates;
        let notes = if compact {
            // Every disjunct requires at least one positive text match.
            // Fetch the smallest such set per disjunct, then test all terms.
            let paths: HashSet<_> = terms
                .iter()
                .flat_map(|group| {
                    group
                        .iter()
                        .filter_map(|term| match &term.test {
                            Test::Words(_, paths) if !term.excluded => Some(paths),
                            _ => None,
                        })
                        .min_by_key(|paths| paths.len())
                        .expect("required text")
                        .iter()
                })
                .collect();
            candidates = db.candidates(&sources.companion, paths)?;
            &candidates
        } else {
            &snapshot.notes
        };
        let hits = evaluate(sources, notes, &terms)?;
        drop(terms);
        let ids: HashSet<_> = hits.iter().map(|hit| hit.id.as_str()).collect();
        let mut counts = BTreeMap::new();
        for note in notes
            .iter()
            .filter(|note| ids.contains(note.data.id.as_str()))
        {
            let tags: BTreeMap<_, _> = note
                .data
                .metadata
                .tags
                .iter()
                .map(|tag| (tag_key(tag), tag))
                .collect();
            count_tags(&mut counts, tags);
        }
        Ok((
            FindResult {
                report: snapshot.report,
                hits,
                facets: counts.into_values().collect(),
            },
            scope,
        ))
    };
    if local_text_query(&groups) {
        let sources = Sources::open(path, false, || Ok(()))?;
        if let Some(result) = catalog::read(&sources.root, &sources.companion, |db, catalog| {
            let snapshot = Snapshot {
                report: catalog.report(),
                notes: Vec::new(),
                facets: Vec::new(),
            };
            read(&sources, db, snapshot, true)
        }) {
            return result;
        }
    }
    update_with(path, false, &mut |_| true, |sources, db, snapshot| {
        read(sources, db, snapshot, false)
    })
}

// Only predicates independent of other notes may use the compact view.
// ID prefixes, relationship targets and broken links need the entire graph.
fn local_text_query(groups: &[Vec<syntax::Atom>]) -> bool {
    groups.iter().all(|group| {
        group
            .iter()
            .any(|atom| !atom.excluded && matches!(atom.kind, Kind::Text(_)))
            && group.iter().all(|atom| match &atom.kind {
                Kind::Text(_) => true,
                Kind::Field { name, .. } => matches!(
                    name.to_ascii_lowercase().as_str(),
                    "tag"
                        | "title"
                        | "alias"
                        | "folder"
                        | "created"
                        | "modified"
                        | "task"
                        | "tasks"
                        | "attachment"
                        | "attachments"
                        | "is"
                        | "status"
                        | "bookmark"
                        | "bookmarked"
                ),
            })
    })
}

enum Test<'a> {
    Words(Vec<String>, HashSet<PathBuf>),
    Field(Predicate<'a>),
}

struct Term<'a> {
    excluded: bool,
    test: Test<'a>,
}

impl Term<'_> {
    fn matches(&self, note: &IndexedNote) -> bool {
        let found = match &self.test {
            Test::Words(_, paths) => paths.contains(&note.path),
            Test::Field(test) => test(note),
        };
        found != self.excluded
    }
}

fn compile<'a>(
    db: &Db,
    scope: &Scope<'a>,
    groups: &[Vec<syntax::Atom>],
) -> Result<Vec<Vec<Term<'a>>>, Error> {
    let query = scope.query;
    groups
        .iter()
        .map(|group| {
            group
                .iter()
                .map(|atom| {
                    let test = match &atom.kind {
                        Kind::Text(text) => {
                            let words: Vec<_> = words(text).map(|(_, key)| encode(&key)).collect();
                            if words.is_empty() {
                                return Err(diagnostic(
                                    query,
                                    atom.span.clone(),
                                    "enter a word or phrase containing letters or numbers",
                                ));
                            }
                            let paths = db.matching_words(&words.join(" "))?;
                            Test::Words(words, paths)
                        }
                        Kind::Field { name, raw, value } => {
                            Test::Field(scope.field(name, raw, atom.span.clone(), value.clone())?)
                        }
                    };
                    Ok(Term {
                        excluded: atom.excluded,
                        test,
                    })
                })
                .collect::<Result<_, Error>>()
        })
        .collect()
}

fn evaluate(
    sources: &Sources,
    notes: &[IndexedNote],
    groups: &[Vec<Term<'_>>],
) -> Result<Vec<SearchHit>, Error> {
    let mut hits = Vec::new();
    for note in notes.iter().filter(|note| note.kind == NoteKind::Active) {
        let mut matched = groups
            .iter()
            .filter(|group| group.iter().all(|term| term.matches(note)))
            .peekable();
        if matched.peek().is_none() {
            continue;
        }
        let phrases: BTreeSet<_> = matched
            .flatten()
            .filter_map(|term| match &term.test {
                Test::Words(words, _) if !term.excluded => Some(words.as_slice()),
                _ => None,
            })
            .collect();
        let (passages, metadata_matches) = if phrases.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            passages(sources, note, &phrases)?
        };
        hits.push(SearchHit {
            id: note.data.id.clone(),
            title: note.data.title.clone(),
            folder_path: note
                .folder_path
                .clone()
                .expect("ordinary notes have a folder"),
            path: note.path.clone(),
            digest: note.digest.clone(),
            passages,
            metadata_matches,
            preview: note.data.preview.clone(),
        });
    }
    Ok(hits)
}

fn passages(
    sources: &Sources,
    note: &IndexedNote,
    phrases: &BTreeSet<&[String]>,
) -> Result<(Vec<SearchPassage>, Vec<String>), Error> {
    let changed = || {
        Error::conflict(format!(
            "source {:?} changed during search; rerun the query",
            note.path
        ))
    };
    let bytes = sources
        .root
        .read_active(&note.path)
        .map_err(|_| changed())?;
    if checksum(&bytes) != note.digest {
        return Err(changed());
    }
    let doc = Document::parse(&note.path, bytes)?;
    let body = SearchBody::from_document(&doc);
    let mut offset = 0;
    let mut spans = Vec::new();
    let mut unmatched = phrases.clone();
    for block in body.blocks() {
        let tokens = tokens(block);
        unmatched.retain(|phrase| {
            let source = locate(&tokens, phrase)
                .and_then(|span| body.source_span(offset + span.start..offset + span.end));
            if let Some(source) = source {
                spans.push(source);
                false
            } else {
                true
            }
        });
        if unmatched.is_empty() {
            break;
        }
        offset += block.len() + 1;
    }
    spans.sort_unstable_by_key(|span| (span.start, span.end));
    spans.dedup();
    let map = SourceMap::new(&doc.source);
    let passages = spans
        .into_iter()
        .take(3)
        .map(|span| {
            let region = context(&doc.source, &map, span.clone());
            SearchPassage {
                span,
                line: region.line,
                column: region.column,
                excerpt: region.excerpt,
            }
        })
        .collect();
    let metadata_matches = std::iter::once(&note.data.title)
        .chain(&note.data.metadata.aliases)
        .chain(&note.data.metadata.tags)
        .chain(note.data.metadata.description.iter())
        .filter_map(|text| {
            let tokens = tokens(text);
            let first = unmatched
                .iter()
                .filter_map(|phrase| locate(&tokens, phrase).map(|span| span.start))
                .min()?;
            Some(excerpt(text, first))
        })
        .take(3)
        .collect();
    Ok((passages, metadata_matches))
}

fn tokens(value: &str) -> Vec<(Span, String)> {
    words(value)
        .map(|(span, key)| (span, encode(&key)))
        .collect()
}

fn locate(tokens: &[(Span, String)], phrase: &[String]) -> Option<Span> {
    tokens
        .windows(phrase.len())
        .find(|window| window.iter().map(|(_, key)| key).eq(phrase))
        .map(|window| window[0].0.start..window[window.len() - 1].0.end)
}

pub(super) fn indexed_words<'a>(fields: impl Iterator<Item = &'a str>) -> String {
    let mut text = String::new();
    for field in fields {
        let mut tokens = words(field).peekable();
        if tokens.peek().is_none() {
            continue;
        }
        if !text.is_empty() {
            text.push_str("gap ");
        }
        for (_, key) in tokens {
            text.push_str(&encode(&key));
            text.push(' ');
        }
    }
    text
}

// Feed FTS5 opaque ASCII word keys so matching and source selection use the
// same Unicode folds and boundaries. "gap" can never be a user word key.
fn encode(key: &str) -> String {
    const HEX: &[u8] = b"0123456789abcdef";
    if key.len() > 1024 {
        return format!("x{}", checksum(key.as_bytes()));
    }
    let mut encoded = String::with_capacity(2 * key.len());
    for byte in key.bytes() {
        encoded.push(HEX[usize::from(byte >> 4)] as char);
        encoded.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    encoded
}

fn words(text: &str) -> impl Iterator<Item = (Span, String)> {
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_' || is_combining_mark(ch);
    let mut next = 0;
    std::iter::from_fn(move || {
        loop {
            let start = next + text[next..].find(is_word)?;
            let end = start
                + text[start..]
                    .find(|ch| !is_word(ch))
                    .unwrap_or(text.len() - start);
            next = end;
            let word = &text[start..end];
            if word.chars().any(char::is_alphanumeric) {
                return Some((start..end, name_key(word).expect("a word is a valid name")));
            }
        }
    })
}
