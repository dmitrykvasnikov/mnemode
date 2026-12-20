use super::query::indexed_words;
use crate::{
    Attachment, PropertyType, PropertyValue,
    format::note::Document,
    markdown::{
        DiagnosticKind, Markdown, NativeTarget, NodeKind, SourceMap, Span, TaskKind, TaskProgress,
    },
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const DEFAULT_PREVIEW_LENGTH: usize = 200;

pub use crate::format::note::Metadata;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub level: u8,
    pub title: String,
    pub heading: Span,
    pub section: Option<Span>,
    pub anchor: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub span: Span,
    pub context: SourceContext,
    pub target: LinkTarget,
    pub label: Option<String>,
    pub fixed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SourceContext {
    pub line: usize,
    pub column: usize,
    pub excerpt: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) struct Prose {
    pub start: usize,
    pub context: SourceContext,
    pub text: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum LinkTarget {
    Note { id: String, anchor: Option<String> },
    Topic(String),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub span: Span,
    pub marker: Span,
    pub section: bool,
    pub completed: bool,
    pub label: String,
    pub progress: TaskProgress,
    /// Zero-based physical line containing the state marker.
    pub line: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct NoteData {
    pub id: String,
    pub folder: String,
    pub title: String,
    pub created: String,
    pub modified: String,
    pub metadata: Metadata,
    pub properties: BTreeMap<String, PropertyValue>,
    pub preview: String,
    pub sections: Vec<Section>,
    pub links: Vec<Link>,
    pub tasks: Vec<Task>,
    pub managed: Vec<String>,
    pub attachments: Vec<Attachment>,
    pub(super) prose: Vec<Prose>,
    pub(crate) problems: Vec<String>,
    pub(crate) metadata_complete: bool,
}

impl NoteData {
    pub(crate) fn project(
        doc: Document,
        types: &BTreeMap<String, PropertyType>,
        preview_length: usize,
    ) -> (Self, SearchText) {
        let markdown = Markdown::parse_body(doc.body(), doc.body_range().start);
        let mut problems = Vec::new();
        let mut properties = BTreeMap::new();
        let mut metadata_complete = doc.metadata.is_ok();
        for (name, value) in doc.typed_properties(types) {
            match value {
                Ok(value) => {
                    properties.insert(name, value);
                }
                Err(detail) => {
                    metadata_complete &= !types.contains_key(&name);
                    problems.push(detail);
                }
            }
        }
        let mut problem = |detail: &str| problems.push(detail.to_owned());
        let metadata = doc.metadata.unwrap_or_else(|detail| {
            problem(detail);
            Metadata::default()
        });
        let managed = doc.managed.unwrap_or_else(|detail| {
            problem(&detail);
            Vec::new()
        });
        let attachments = doc
            .attachments
            .into_iter()
            .filter_map(|entry| match entry {
                Ok(attachment) => Some(attachment),
                Err(detail) => {
                    problem(&detail);
                    None
                }
            })
            .collect();
        for diagnostic in &markdown.diagnostics {
            let kind = match diagnostic.kind {
                DiagnosticKind::DuplicateAnchor => "duplicate anchor",
                DiagnosticKind::InvalidAnchor => "invalid anchor",
                DiagnosticKind::MalformedNativeLink => "malformed native link",
                _ => continue,
            };
            problem(&format!("{kind} at byte {}", diagnostic.span.start));
        }

        let sections = markdown
            .headings
            .iter()
            .map(|heading| {
                let node = &markdown.nodes[heading.node];
                let NodeKind::Heading(level) = node.kind else {
                    unreachable!("heading projection points to a heading node");
                };
                Section {
                    level,
                    title: markdown.heading_text(heading, &doc.source),
                    heading: node.span.clone(),
                    section: heading.section.clone(),
                    anchor: heading.anchor.as_ref().map(|anchor| anchor.id.clone()),
                }
            })
            .collect();

        let map = SourceMap::new(&doc.source);
        let links = markdown
            .native_links
            .iter()
            .map(|link| Link {
                span: link.span.clone(),
                context: context(&doc.source, &map, link.span.clone()),
                target: match &link.target {
                    NativeTarget::Note { id, anchor } => LinkTarget::Note {
                        id: id.clone(),
                        anchor: anchor.clone(),
                    },
                    NativeTarget::Topic(topic) => LinkTarget::Topic(topic.clone()),
                },
                label: link.label.as_ref().map(|label| label.text.clone()),
                fixed: link.label.as_ref().is_some_and(|label| label.fixed),
            })
            .collect();

        let prose_regions = markdown
            .prose_ranges(&doc.source)
            .into_iter()
            .map(|span| Prose {
                start: span.start,
                context: context(&doc.source, &map, span.clone()),
                text: doc.source[span].to_owned(),
            })
            .collect();

        let tasks = markdown
            .tasks
            .iter()
            .zip(markdown.task_work())
            .map(|(task, work)| {
                let (node, section) = match task.kind {
                    TaskKind::Section { heading } => (markdown.headings[heading].node, true),
                    TaskKind::Standalone { item } => (item, false),
                };
                Task {
                    span: markdown.nodes[node].span.clone(),
                    marker: task.marker.clone(),
                    section,
                    progress: work.progress,
                    completed: task.completed,
                    label: doc.source[task.label.clone()].trim().to_owned(),
                    line: map.position(task.marker.start).expect("parsed marker").line,
                }
            })
            .collect();

        let (body, prose) = text(&markdown, &doc.source);
        let preview = metadata.description.clone().unwrap_or_else(|| {
            prose
                .split_whitespace()
                .enumerate()
                .flat_map(|(index, word)| {
                    (index > 0).then_some(' ').into_iter().chain(word.chars())
                })
                .take(preview_length)
                .collect()
        });
        let fields = metadata
            .aliases
            .iter()
            .chain(&metadata.tags)
            .map(String::as_str)
            .chain(metadata.description.as_deref());
        let legacy = fields
            .clone()
            .chain(std::iter::once(body.text.as_str()))
            .collect::<Vec<_>>()
            .join("\n")
            .replace('\0', "\n");
        let words = indexed_words(
            std::iter::once(doc.title.as_str())
                .chain(fields)
                .chain(body.blocks()),
        );
        (
            Self {
                id: doc.id,
                folder: doc.folder,
                title: doc.title,
                created: doc.created,
                modified: doc.modified,
                metadata,
                properties,
                preview,
                sections,
                links,
                tasks,
                managed,
                attachments,
                prose: prose_regions,
                problems,
                metadata_complete,
            },
            SearchText { legacy, words },
        )
    }

    /// Outgoing full IDs from declared scalar and list note properties.
    pub fn property_references(&self) -> impl Iterator<Item = (&str, &str)> {
        self.properties
            .iter()
            .flat_map(|(name, value)| value.note_ids().map(|id| (name.as_str(), id)))
    }

    pub fn diagnostics(&self) -> &[String] {
        &self.problems
    }
}

pub(super) fn context(source: &str, map: &SourceMap<'_>, span: Span) -> SourceContext {
    let position = map.position(span.start).expect("parsed source position");
    SourceContext {
        line: position.line,
        column: position.column,
        excerpt: excerpt(source, span.start),
    }
}

pub(super) fn excerpt(source: &str, start: usize) -> String {
    let left = |ch| ch != '\r' && ch != '\n';
    let prefix = source[..start]
        .chars()
        .rev()
        .take_while(|&ch| left(ch))
        .take(60)
        .map(char::len_utf8)
        .sum::<usize>();
    source[start - prefix..]
        .chars()
        .take_while(|&ch| left(ch))
        .take(180)
        .collect()
}

#[derive(Default)]
pub(crate) struct SearchText {
    pub(super) legacy: String,
    pub(super) words: String,
}

#[derive(Default)]
pub(super) struct SearchBody {
    pub text: String,
    pieces: Vec<(Span, Span, bool)>,
}

impl SearchBody {
    pub fn from_document(doc: &Document) -> Self {
        let markdown = Markdown::parse_body(doc.body(), doc.body_range().start);
        text(&markdown, &doc.source).0
    }

    fn push(&mut self, text: &str, span: Span, source: &str) {
        if !text.is_empty() {
            let start = self.text.len();
            self.text.push_str(text);
            let literal = text == &source[span.clone()];
            self.pieces.push((start..self.text.len(), span, literal));
        }
    }

    pub fn blocks(&self) -> impl Iterator<Item = &str> {
        self.text.split('\0')
    }

    pub fn source_span(&self, range: Span) -> Option<Span> {
        let at = |byte: usize| {
            self.pieces
                .get(self.pieces.partition_point(|(text, _, _)| text.end <= byte))
        };
        let (first, start, exact_start) = at(range.start)?;
        let (last, end, exact_end) = at(range.end.checked_sub(1)?)?;
        let start = if *exact_start {
            start.start + range.start - first.start
        } else {
            start.start
        };
        let end = if *exact_end {
            end.start + range.end - last.start
        } else {
            end.end
        };
        Some(start..end)
    }
}

fn text(markdown: &Markdown, source: &str) -> (SearchBody, String) {
    // Replace native link syntax with the authored label or unresolved topic.
    // Stable IDs and anchors stay in their own projections.
    let mut replacements: Vec<_> = markdown
        .native_links
        .iter()
        .map(|link| {
            let label =
                link.label
                    .as_ref()
                    .map(|label| label.text.as_str())
                    .or(match &link.target {
                        NativeTarget::Topic(topic) => Some(topic.as_str()),
                        _ => None,
                    });
            (link.span.clone(), label.unwrap_or(" "))
        })
        .chain(markdown.headings.iter().filter_map(|heading| {
            heading
                .anchor
                .as_ref()
                .map(|anchor| (anchor.span.clone(), " "))
        }))
        .chain(markdown.highlights.iter().flat_map(|highlight| {
            [
                (highlight.span.start..highlight.content.start, ""),
                (highlight.content.end..highlight.span.end, ""),
            ]
        }))
        .collect();
    replacements.sort_unstable_by_key(|(span, _)| span.start);

    let mut body = SearchBody::default();
    let mut prose = String::new();
    let mut parents = Vec::with_capacity(markdown.nodes.len());
    let mut skipped = Vec::with_capacity(markdown.nodes.len());
    let mut edits = replacements.iter().peekable();
    for node in &markdown.nodes {
        let in_prose = match node.kind {
            NodeKind::Paragraph => true,
            _ => node.parent.is_some_and(|parent| parents[parent]),
        };
        parents.push(in_prose);
        let skip = matches!(
            node.kind,
            NodeKind::CodeBlock { .. } | NodeKind::Image { .. } | NodeKind::InlineCode(_)
        ) || node.parent.is_some_and(|parent| skipped[parent]);
        skipped.push(skip);

        let value = match &node.kind {
            NodeKind::Text(value) | NodeKind::InlineCode(value) => value.as_str(),
            NodeKind::SoftBreak | NodeKind::HardBreak => "\n",
            NodeKind::Paragraph
            | NodeKind::Heading(_)
            | NodeKind::CodeBlock { .. }
            | NodeKind::Item
            | NodeKind::TableCell => {
                body.text.push('\0');
                if in_prose {
                    prose.push('\n');
                }
                continue;
            }
            _ => continue,
        };
        while edits
            .peek()
            .is_some_and(|(span, _)| span.end <= node.span.start)
        {
            edits.next();
        }
        let mut rest = node.span.clone();
        let mut append = |fragment: &str, span: Span| {
            body.push(fragment, span, source);
            if in_prose && !skip {
                prose.push_str(fragment);
            }
        };
        while let Some((span, label)) = edits.peek().filter(|(span, _)| span.start < rest.end) {
            if span.start >= rest.start {
                append(&source[rest.start..span.start], rest.start..span.start);
                append(label, span.clone());
            }
            rest.start = span.end.min(rest.end);
            if span.end > rest.end {
                break;
            }
            edits.next();
        }
        if rest.start == node.span.start {
            append(value, node.span.clone());
        } else {
            append(&source[rest.clone()], rest);
        }
    }
    (body, prose)
}
