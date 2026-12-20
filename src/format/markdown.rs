//! Shared, source-preserving Markdown projection for library and editor readers.
mod inline;
mod sections;
mod source;
mod tasks;

pub use inline::escape_link_text;
pub(crate) use inline::valid_anchor;
pub use sections::{SectionChange, SectionEdit, relocate_patches};
pub use source::{PatchError, Position, SourceEdit, SourceMap, Span};
pub use tasks::{TaskCount, TaskProgress, TaskWork};

use caseless::Caseless;
use pulldown_cmark::{CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};
use std::collections::{HashMap, HashSet, hash_map::Entry};

pub use pulldown_cmark::{Alignment, BlockQuoteKind as Callout};

#[derive(Debug, Default)]
pub struct Markdown {
    pub nodes: Vec<Node>,
    pub headings: Vec<Heading>,
    pub tasks: Vec<Task>,
    pub native_links: Vec<NativeLink>,
    pub highlights: Vec<Highlight>,
    pub footnotes: Vec<Footnote>,
    pub reference_definitions: Vec<ReferenceDefinition>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug)]
pub struct Node {
    pub span: Span,
    /// Parent index in the preorder node list.
    pub parent: Option<usize>,
    pub kind: NodeKind,
}

#[derive(Debug)]
pub enum NodeKind {
    Paragraph,
    Heading(u8),
    Quote(Option<Callout>),
    CodeBlock {
        info: Option<String>,
    },
    HtmlBlock,
    InlineHtml,
    List(Option<u64>),
    Item,
    Checkbox(bool),
    FootnoteDefinition(String),
    FootnoteReference(String),
    Table(Vec<Alignment>),
    TableHead,
    TableRow,
    TableCell,
    Emphasis,
    Strong,
    Strikethrough,
    Link {
        destination: String,
        title: String,
        reference: String,
    },
    Image {
        destination: String,
        title: String,
        reference: String,
    },
    Text(String),
    InlineCode(String),
    SoftBreak,
    HardBreak,
    Rule,
}

#[derive(Debug)]
pub struct ReferenceDefinition {
    pub span: Span,
    pub label: String,
    pub destination: String,
    pub title: Option<String>,
}

#[derive(Debug)]
pub struct Footnote {
    /// Node indices for one definition and its uses, in source order.
    pub definition: usize,
    pub references: Vec<usize>,
}

#[derive(Debug)]
pub struct Heading {
    pub node: usize,
    /// Raw heading text, excluding heading syntax and its terminal anchor.
    pub title: Span,
    /// Opening ATX hashes or Setext underline.
    pub marker: Span,
    pub anchor: Option<Anchor>,
    /// From the physical heading line to the next peer/ancestor heading or EOF.
    /// Container headings are navigable but have no independent section range.
    pub section: Option<Span>,
    pub parent_section: Option<usize>,
}

#[derive(Debug)]
pub struct Anchor {
    pub id: String,
    pub span: Span,
}

#[derive(Debug, Eq, PartialEq)]
pub enum TaskKind {
    Section { heading: usize },
    Standalone { item: usize },
}

#[derive(Debug)]
pub struct Task {
    pub kind: TaskKind,
    pub completed: bool,
    /// Heading keyword or the single state byte inside the checkbox.
    pub marker: Span,
    /// Source text after the keyword, bounded by the first label line.
    pub label: Span,
}

#[derive(Debug)]
pub struct NativeLink {
    pub span: Span,
    pub target: NativeTarget,
    pub target_span: Span,
    pub label: Option<Label>,
}

#[derive(Debug, Eq, PartialEq)]
pub enum NativeTarget {
    Note { id: String, anchor: Option<String> },
    Topic(String),
}

#[derive(Debug)]
pub struct Label {
    pub text: String,
    pub fixed: bool,
    pub span: Span,
}

#[derive(Debug)]
pub struct Highlight {
    pub span: Span,
    pub content: Span,
}

#[derive(Debug)]
pub struct Diagnostic {
    pub span: Span,
    pub kind: DiagnosticKind,
}

#[derive(Debug, Eq, PartialEq)]
pub enum DiagnosticKind {
    LiteralHtml,
    UnsupportedCallout,
    UnsupportedDirective,
    DuplicateFootnote,
    InvalidAnchor,
    DuplicateAnchor,
    MalformedNativeLink,
}

impl Markdown {
    /// Parse standalone Markdown, such as an unsaved body. Spans start at byte zero.
    pub fn parse(body: &str) -> Self {
        Self::parse_body(body, 0)
    }

    pub fn heading_text(&self, heading: &Heading, source: &str) -> String {
        let mut text = String::new();
        let link_start = self
            .native_links
            .partition_point(|link| link.span.end <= heading.title.start);
        let mut links = self.native_links[link_start..].iter().peekable();
        let mut through = heading.title.start;
        for node in self.nodes[heading.node + 1..]
            .iter()
            .take_while(|node| node.span.start < heading.title.end)
        {
            if node.span.end <= through {
                continue;
            }
            match &node.kind {
                NodeKind::Text(value) | NodeKind::InlineCode(value) => {
                    if let Some(link) = links.next_if(|link| link.span.start == node.span.start) {
                        let label = match (&link.label, &link.target) {
                            (Some(label), _) => label.text.as_str(),
                            (None, NativeTarget::Topic(topic)) => topic,
                            _ => &source[link.target_span.clone()],
                        };
                        text.push_str(label);
                        through = link.span.end;
                    } else if node.span.start >= through && node.span.end <= heading.title.end {
                        text.push_str(value);
                    } else {
                        text.push_str(
                            &source[node.span.start.max(through)
                                ..node.span.end.min(heading.title.end)],
                        );
                    }
                }
                NodeKind::SoftBreak | NodeKind::HardBreak => text.push(' '),
                _ => (),
            }
        }
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Contiguous literal prose suitable for a checked source replacement.
    pub(crate) fn prose_ranges(&self, source: &str) -> Vec<Span> {
        let mut excluded =
            self.native_links
                .iter()
                .map(|link| link.span.clone())
                .chain(self.headings.iter().filter_map(|heading| {
                    heading.anchor.as_ref().map(|anchor| anchor.span.clone())
                }))
                .chain(
                    self.diagnostics
                        .iter()
                        .filter(|diagnostic| {
                            matches!(
                                diagnostic.kind,
                                DiagnosticKind::MalformedNativeLink | DiagnosticKind::InvalidAnchor
                            )
                        })
                        .map(|diagnostic| diagnostic.span.clone()),
                )
                .collect::<Vec<_>>();
        excluded.sort_unstable_by_key(|span| span.start);
        let mut ranges: Vec<Span> = Vec::new();
        let mut literal = Vec::with_capacity(self.nodes.len());
        for node in &self.nodes {
            let skip = matches!(
                node.kind,
                NodeKind::CodeBlock { .. }
                    | NodeKind::HtmlBlock
                    | NodeKind::Link { .. }
                    | NodeKind::Image { .. }
            ) || node.parent.is_some_and(|parent| literal[parent]);
            literal.push(skip);
            if skip
                || !matches!(&node.kind, NodeKind::Text(text) if text == &source[node.span.clone()])
            {
                continue;
            }
            if let Some(last) = ranges.last_mut().filter(|last| last.end == node.span.start) {
                last.end = node.span.end;
            } else {
                ranges.push(node.span.clone());
            }
        }
        let mut blocked = excluded.iter().peekable();
        let mut result = Vec::new();
        for mut span in ranges {
            while let Some(other) = blocked.peek().filter(|other| other.start < span.end) {
                if other.start > span.start {
                    result.push(span.start..other.start);
                }
                span.start = span.start.max(other.end);
                if other.end > span.end {
                    break;
                }
                blocked.next();
            }
            if span.start < span.end {
                result.push(span);
            }
        }
        result
    }

    pub(crate) fn parse_body(body: &str, base: usize) -> Self {
        let options = Options::ENABLE_TABLES
            | Options::ENABLE_STRIKETHROUGH
            | Options::ENABLE_TASKLISTS
            | Options::ENABLE_FOOTNOTES
            | Options::ENABLE_GFM
            | Options::ENABLE_WIKILINKS;
        let parser = Parser::new_ext(body, options);
        let mut reader = Reader {
            body,
            base,
            parsed: Self::default(),
            stack: Vec::new(),
            sections: Vec::new(),
            anchors: HashSet::new(),
            text_run: None,
        };
        reader.parsed.reference_definitions = parser
            .reference_definitions()
            .iter()
            .map(|(label, definition)| ReferenceDefinition {
                span: shifted(&definition.span, base),
                label: label.to_owned(),
                destination: definition.dest.to_string(),
                title: definition.title.as_ref().map(ToString::to_string),
            })
            .collect();
        reader
            .parsed
            .reference_definitions
            .sort_by_key(|definition| definition.span.start);
        let mut events = parser.into_offset_iter().peekable();
        while let Some((event, span)) = events.next() {
            match event {
                Event::Start(Tag::Link {
                    link_type: LinkType::WikiLink { .. },
                    ..
                }) => {
                    // The native grammar interprets this raw token in the surrounding text run.
                    // The parser's Obsidian payload and label are deliberately discarded.
                    reader.text(&span);
                    reader.push(NodeKind::Text(body[span.clone()].to_owned()), &span);
                    let mut depth = 1;
                    for (event, _) in events.by_ref() {
                        match event {
                            Event::Start(_) => depth += 1,
                            Event::End(_) => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            _ => (),
                        }
                    }
                }
                Event::Start(tag) => reader.start(tag, &span),
                Event::End(tag) => reader.end(tag),
                Event::Text(text) => {
                    reader.text(&span);
                    reader.push(NodeKind::Text(text.into_string()), &span);
                }
                Event::TaskListMarker(completed) => {
                    if let Some((Event::Text(_), text_span)) = events.peek() {
                        reader.list_task(completed, &span, text_span.start);
                    }
                    reader.leaf(NodeKind::Checkbox(completed), &span);
                }
                Event::Code(code) => reader.leaf(NodeKind::InlineCode(code.into_string()), &span),
                Event::Html(_) => (), // The enclosing HTML block carries the full literal source.
                Event::InlineHtml(_) => {
                    reader.leaf(NodeKind::InlineHtml, &span);
                    reader.report(DiagnosticKind::LiteralHtml, &span);
                }
                Event::FootnoteReference(label) => {
                    reader.leaf(NodeKind::FootnoteReference(label.into_string()), &span);
                }
                Event::SoftBreak => reader.leaf(NodeKind::SoftBreak, &span),
                Event::HardBreak => reader.leaf(NodeKind::HardBreak, &span),
                Event::Rule => reader.leaf(NodeKind::Rule, &span),
                Event::InlineMath(_) | Event::DisplayMath(_) => unreachable!("math is disabled"),
            }
        }
        reader.flush_text();
        reader.parsed.join_footnotes();
        reader
            .parsed
            .diagnostics
            .sort_by_key(|diagnostic| diagnostic.span.start);
        reader.parsed
    }

    fn join_footnotes(&mut self) {
        let mut definitions = HashMap::new();
        for (index, node) in self.nodes.iter().enumerate() {
            if let NodeKind::FootnoteDefinition(label) = &node.kind {
                let key: String = label.chars().default_case_fold().collect();
                let group = self.footnotes.len();
                match definitions.entry(key) {
                    Entry::Vacant(slot) => {
                        slot.insert(Some(group));
                    }
                    Entry::Occupied(mut slot) => {
                        slot.insert(None);
                        self.diagnostics.push(Diagnostic {
                            span: node.span.clone(),
                            kind: DiagnosticKind::DuplicateFootnote,
                        });
                    }
                }
                self.footnotes.push(Footnote {
                    definition: index,
                    references: Vec::new(),
                });
            }
        }
        for (index, node) in self.nodes.iter().enumerate() {
            if let NodeKind::FootnoteReference(label) = &node.kind {
                let key: String = label.chars().default_case_fold().collect();
                if let Some(Some(group)) = definitions.get(&key) {
                    self.footnotes[*group].references.push(index);
                }
            }
        }
    }
}

struct Frame {
    node: usize,
    literal: bool,
}

struct Reader<'a> {
    body: &'a str,
    base: usize,
    parsed: Markdown,
    stack: Vec<Frame>,
    sections: Vec<(u8, usize)>,
    anchors: HashSet<String>,
    text_run: Option<Span>,
}

impl Reader<'_> {
    fn push(&mut self, kind: NodeKind, span: &Span) -> usize {
        let index = self.parsed.nodes.len();
        self.parsed.nodes.push(Node {
            span: shifted(span, self.base),
            parent: self.stack.last().map(|frame| frame.node),
            kind,
        });
        index
    }

    fn leaf(&mut self, kind: NodeKind, span: &Span) {
        self.flush_text();
        self.push(kind, span);
    }

    fn report(&mut self, kind: DiagnosticKind, span: &Span) {
        self.parsed.diagnostics.push(Diagnostic {
            span: shifted(span, self.base),
            kind,
        });
    }

    fn text(&mut self, span: &Span) {
        if self.stack.last().is_some_and(|frame| frame.literal) || span.is_empty() {
            return;
        }
        match &mut self.text_run {
            Some(run) => run.end = run.end.max(span.end),
            None => self.text_run = Some(span.clone()),
        }
    }

    fn flush_text(&mut self) {
        let Some(span) = self.text_run.take() else {
            return;
        };
        inline::scan(&mut self.parsed, self.body, span.clone(), self.base);
        let raw = &self.body[span.clone()];
        let line = raw.trim_end_matches([' ', '\t']);
        if line.starts_with(":::")
            && line
                .as_bytes()
                .get(3)
                .is_none_or(|b| b.is_ascii_alphabetic() || b.is_ascii_whitespace())
            && self.body[line_start(self.body, span.start)..span.start]
                .trim()
                .is_empty()
        {
            self.report(DiagnosticKind::UnsupportedDirective, &span);
        }
    }

    fn start(&mut self, tag: Tag<'_>, span: &Span) {
        if !matches!(tag, Tag::Emphasis | Tag::Strong | Tag::Strikethrough) {
            self.flush_text();
        }
        let literal = self.stack.last().is_some_and(|frame| frame.literal)
            || matches!(
                tag,
                Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::Link { .. } | Tag::Image { .. }
            );
        let kind = match tag {
            Tag::Paragraph => NodeKind::Paragraph,
            Tag::Heading { level, .. } => NodeKind::Heading(level as u8),
            Tag::BlockQuote(callout) => {
                let first = first_line(&self.body[span.clone()]);
                if callout.is_none()
                    && let Some(marker) = first
                        .strip_prefix('>')
                        .map(|rest| rest.trim_start_matches([' ', '\t']))
                    && marker.starts_with("[!")
                    && let Some(end) = marker.find(']')
                {
                    let start = span.start + first.len() - marker.len();
                    self.report(
                        DiagnosticKind::UnsupportedCallout,
                        &(start..start + end + 1),
                    );
                }
                NodeKind::Quote(callout)
            }
            Tag::CodeBlock(kind) => NodeKind::CodeBlock {
                info: match kind {
                    CodeBlockKind::Indented => None,
                    CodeBlockKind::Fenced(info) => Some(info.into_string()),
                },
            },
            Tag::HtmlBlock => {
                self.report(DiagnosticKind::LiteralHtml, span);
                NodeKind::HtmlBlock
            }
            Tag::List(start) => NodeKind::List(start),
            Tag::Item => NodeKind::Item,
            Tag::FootnoteDefinition(label) => NodeKind::FootnoteDefinition(label.into_string()),
            Tag::Table(alignments) => NodeKind::Table(alignments),
            Tag::TableHead => NodeKind::TableHead,
            Tag::TableRow => NodeKind::TableRow,
            Tag::TableCell => NodeKind::TableCell,
            Tag::Emphasis => NodeKind::Emphasis,
            Tag::Strong => NodeKind::Strong,
            Tag::Strikethrough => NodeKind::Strikethrough,
            Tag::Link {
                dest_url,
                title,
                id,
                ..
            } => NodeKind::Link {
                destination: dest_url.into_string(),
                title: title.into_string(),
                reference: id.into_string(),
            },
            Tag::Image {
                dest_url,
                title,
                id,
                ..
            } => NodeKind::Image {
                destination: dest_url.into_string(),
                title: title.into_string(),
                reference: id.into_string(),
            },
            _ => unreachable!("only enabled Markdown features emit tags"),
        };
        let node = if self.stack.is_empty()
            && let NodeKind::CodeBlock { info } = &kind
        {
            let line = line_start(self.body, span.start);
            let prefix = &self.body[line..span.start];
            let start = if prefix.bytes().all(|byte| matches!(byte, b' ' | b'\t')) {
                line
            } else {
                span.start
            };
            let end = if info.is_some() && !self.body[span.clone()].ends_with(['\r', '\n']) {
                span.end + line_ending_len(&self.body[span.end..])
            } else {
                span.end
            };
            self.push(kind, &(start..end))
        } else {
            self.push(kind, span)
        };
        if let NodeKind::Heading(level) = self.parsed.nodes[node].kind {
            self.heading(node, level, span);
        }
        self.stack.push(Frame { node, literal });
    }

    fn end(&mut self, tag: TagEnd) {
        if !matches!(
            tag,
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough
        ) {
            self.flush_text();
        }
        self.stack.pop();
    }

    fn heading(&mut self, node: usize, level: u8, span: &Span) {
        let heading = self.parsed.headings.len();
        let raw = &self.body[span.clone()];
        let (marker, content) = heading_parts(raw, level);
        let mut title = span.start + content.start..span.start + content.end;
        let mut anchor = None;
        let text = &self.body[title.clone()];
        if let Some(at) = text.rfind("{#")
            && text[..at].ends_with(char::is_whitespace)
            && let Some(id) = text[at + 2..].strip_suffix('}')
            && !id.contains('}')
        {
            let marker_span = title.start + at..title.end;
            if inline::valid_anchor(id) {
                if !self.anchors.insert(id.to_owned()) {
                    self.report(DiagnosticKind::DuplicateAnchor, &marker_span);
                }
                anchor = Some(Anchor {
                    id: id.to_owned(),
                    span: shifted(&marker_span, self.base),
                });
                title.end = title.start + text[..at].trim_end().len();
            } else {
                self.report(DiagnosticKind::InvalidAnchor, &marker_span);
            }
        }
        let marker = span.start + marker.start..span.start + marker.end;

        let mut parent_section = None;
        let mut section = None;
        if self.stack.is_empty() {
            let start = self.base + line_start(self.body, span.start);
            while let Some(&(_, index)) = self.sections.last().filter(|&&(depth, _)| depth >= level)
            {
                self.parsed.headings[index].section.as_mut().unwrap().end = start;
                self.sections.pop();
            }
            parent_section = self.sections.last().map(|&(_, index)| index);
            section = Some(start..self.base + self.body.len());
            self.sections.push((level, heading));
        }
        self.parsed.headings.push(Heading {
            node,
            title: shifted(&title, self.base),
            marker: shifted(&marker, self.base),
            anchor,
            section,
            parent_section,
        });
        let text = &self.body[title.clone()];
        for (word, completed) in [("TODO", false), ("DONE", true)] {
            if starts_word(text, word) {
                let start = title.start + word.len();
                self.parsed.tasks.push(Task {
                    kind: TaskKind::Section { heading },
                    completed,
                    marker: self.base + title.start..self.base + start,
                    label: self.label_span(start, title.end),
                });
            }
        }
    }

    fn list_task(&mut self, completed: bool, span: &Span, text_start: usize) {
        let mut parents = self.stack.iter().rev();
        let parent = parents.next().expect("checkbox has a parent").node;
        let item = if matches!(self.parsed.nodes[parent].kind, NodeKind::Paragraph) {
            parents
                .next()
                .expect("checkbox paragraph has a list item")
                .node
        } else {
            parent
        };
        if starts_word(&self.body[text_start..], "TODO") {
            self.parsed.tasks.push(Task {
                kind: TaskKind::Standalone { item },
                completed,
                marker: self.base + span.end - 2..self.base + span.end - 1,
                label: self.label_span(text_start + "TODO".len(), self.body.len()),
            });
        }
    }

    fn label_span(&self, start: usize, end: usize) -> Span {
        let line = first_line(&self.body[start..end]);
        shifted(&(start..start + line.len()), self.base)
    }
}

fn first_line(source: &str) -> &str {
    source.split(['\r', '\n']).next().unwrap_or("")
}

fn line_start(source: &str, at: usize) -> usize {
    source[..at].rfind(['\r', '\n']).map_or(0, |end| end + 1)
}

fn line_ending_len(source: &str) -> usize {
    if source.starts_with("\r\n") {
        2
    } else {
        usize::from(source.starts_with(['\r', '\n']))
    }
}
fn starts_word(source: &str, word: &str) -> bool {
    source
        .strip_prefix(word)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
}

fn shifted(span: &Span, base: usize) -> Span {
    base + span.start..base + span.end
}

fn heading_parts(raw: &str, level: u8) -> (Span, Span) {
    let line = first_line(raw);
    let hashes = "#".repeat(usize::from(level));
    if let Some(rest) = line.strip_prefix(&hashes)
        && (rest.is_empty() || rest.starts_with([' ', '\t']))
    {
        let trimmed = rest.trim_end_matches([' ', '\t']);
        let without_hashes = trimmed.trim_end_matches('#');
        let content = if without_hashes.ends_with([' ', '\t']) {
            without_hashes.trim_matches([' ', '\t'])
        } else {
            trimmed.trim_start_matches([' ', '\t'])
        };
        let start = hashes.len() + (rest.len() - rest.trim_start_matches([' ', '\t']).len());
        return (0..hashes.len(), start..start + content.len());
    }

    let end = raw.trim_end_matches(['\r', '\n', ' ', '\t']).len();
    let line_start = line_start(raw, end);
    let underline = &raw[line_start..end];
    // Nested Setext headings can have quote/list prefixes on the underline.
    let marker_len = underline
        .bytes()
        .rev()
        .take_while(|&b| matches!(b, b'=' | b'-'))
        .count();
    let text = raw[..line_start].trim_end_matches(['\r', '\n', ' ', '\t']);
    (end - marker_len..end, 0..text.len())
}
