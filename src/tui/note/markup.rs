use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

use mnemode::{
    Library,
    index::{self, LinkStatus},
    markdown::{Callout, Markdown, NativeTarget, NodeKind, Span, escape_link_text},
};
use ratatui::style::{Color, Modifier, Style};
use unicode_segmentation::UnicodeSegmentation;

use super::View;

type Target = (String, Option<String>);

#[derive(Default)]
pub(super) struct Labels {
    targets: BTreeMap<Target, (LinkStatus, Option<String>)>,
}

impl Labels {
    pub fn refresh(&mut self, library: &Library, markdown: &Markdown, force: bool) {
        let keys: BTreeSet<_> = markdown
            .native_links
            .iter()
            .filter_map(|link| match &link.target {
                NativeTarget::Note { id, anchor } => Some((id.clone(), anchor.clone())),
                NativeTarget::Topic(_) => None,
            })
            .collect();
        if !force && keys.iter().all(|target| self.targets.contains_key(target)) {
            return;
        }
        if keys.is_empty() {
            self.targets.clear();
        } else if let Ok(snapshot) = index::refresh(library.path()) {
            let references = snapshot.references();
            self.targets = keys
                .into_iter()
                .map(|target| {
                    let (status, title) = references.target_label(&target.0, target.1.as_deref());
                    (target, (status, title.map(str::to_owned)))
                })
                .collect();
        }
    }
}

pub(super) struct Mark {
    pub range: Span,
    pub style: Style,
}

pub(super) struct Replacement {
    pub range: Span,
    pub text: String,
}

#[derive(Default)]
pub(super) struct Decoration {
    pub marks: Vec<Mark>,
    pub replacements: Vec<Replacement>,
    pub suffixes: Vec<(usize, String)>,
    /// Nonempty native tokens whose syntax is hidden even while editing.
    pub links: Vec<ProtectedLink>,
}

pub(super) struct ProtectedLink {
    pub range: Span,
    pub label: Option<Span>,
}

impl Decoration {
    pub fn new(source: &str, markdown: &Markdown, labels: &Labels, view: View) -> Self {
        if view == View::Raw {
            return Self::default();
        }
        let mut result = Self::default();
        let style = Style::default();
        let bold = style.add_modifier(Modifier::BOLD);
        let link_style = style.fg(Color::Cyan).add_modifier(Modifier::UNDERLINED);
        for (index, node) in markdown.nodes.iter().enumerate() {
            let kind = &node.kind;
            let range = node.span.clone();
            let emphasis = match kind {
                NodeKind::Heading(_) | NodeKind::TableHead | NodeKind::Checkbox(_) => bold,
                NodeKind::Emphasis => style.add_modifier(Modifier::ITALIC),
                NodeKind::Strong => bold,
                NodeKind::Strikethrough => style.add_modifier(Modifier::CROSSED_OUT),
                NodeKind::Link { .. }
                | NodeKind::Image { .. }
                | NodeKind::FootnoteDefinition(_)
                | NodeKind::FootnoteReference(_) => link_style,
                NodeKind::InlineCode(_) => style.fg(Color::Green).add_modifier(Modifier::BOLD),
                NodeKind::Quote(Some(callout)) => {
                    let label = match callout {
                        Callout::Note => "Note",
                        Callout::Tip => "Tip",
                        Callout::Important => "Important",
                        Callout::Warning => "Warning",
                        Callout::Caution => "Caution",
                    };
                    let line = source[range.clone()]
                        .split(['\n', '\r'])
                        .next()
                        .unwrap_or("");
                    if let Some(start) = line.find("[!")
                        && let Some(end) = line[start..].find(']')
                    {
                        let marker = range.start + start..range.start + start + end + 1;
                        result.replace(marker.clone(), format!("[{label}]"));
                        result.mark(marker, bold.fg(Color::Yellow));
                    }
                    continue;
                }
                NodeKind::CodeBlock { info } => {
                    result.mark(range, style.fg(Color::Gray));
                    if info.as_deref().is_some_and(known_language) {
                        for part in code_parts(markdown, index) {
                            for token in CODE_TOKENS.find_iter(&source[part.span.clone()]) {
                                let token_style = match token.as_str().chars().next() {
                                    Some('#' | '/') => {
                                        style.fg(Color::Green).add_modifier(Modifier::ITALIC)
                                    }
                                    Some('"' | '\'') => style.fg(Color::Yellow),
                                    Some(ch) if ch.is_ascii_digit() => style.fg(Color::Magenta),
                                    _ => bold.fg(Color::Cyan),
                                };
                                result.mark(
                                    part.span.start + token.start()..part.span.start + token.end(),
                                    token_style,
                                );
                            }
                        }
                    }
                    continue;
                }
                _ => continue,
            };
            result.mark(range, emphasis);
            if view == View::Read {
                let delimiters = match kind {
                    NodeKind::Emphasis => 1,
                    NodeKind::Strong | NodeKind::Strikethrough => 2,
                    _ => 0,
                };
                let range = &node.span;
                let original = &source[range.clone()];
                if delimiters != 0
                    && original.len() > delimiters * 2
                    && let Some(byte @ (b'*' | b'_' | b'~')) = original.bytes().next()
                    && original.bytes().take(delimiters).all(|ch| ch == byte)
                    && original.bytes().rev().take(delimiters).all(|ch| ch == byte)
                {
                    result.replace(range.start..range.start + delimiters, "");
                    result.replace(range.end - delimiters..range.end, "");
                }
            }
        }
        if view == View::Read {
            for heading in &markdown.headings {
                if heading.marker.end <= heading.title.start {
                    result.replace(heading.marker.start..heading.title.start, "");
                } else {
                    result.replace(heading.marker.clone(), "");
                }
                if let Some(anchor) = &heading.anchor {
                    result.replace(heading.title.end..anchor.span.end, "");
                }
            }
        }
        for item in &markdown.highlights {
            result.mark(
                item.content.clone(),
                bold.fg(Color::Yellow).add_modifier(Modifier::UNDERLINED),
            );
            if view == View::Read {
                result.replace(item.span.start..item.content.start, "");
                result.replace(item.content.end..item.span.end, "");
            }
        }
        for link in &markdown.native_links {
            let NativeTarget::Note { id, anchor } = &link.target else {
                result.mark(link.span.clone(), link_style);
                continue;
            };
            let (status, title) = labels
                .targets
                .get(&(id.clone(), anchor.clone()))
                .map_or((None, None), |(status, title)| {
                    (Some(*status), title.as_deref())
                });
            let label = link.label.as_ref();
            let fixed = label.filter(|label| label.fixed);
            result.mark(link.span.clone(), link_style);
            if status == Some(LinkStatus::Resolved)
                && let Some(fixed) = fixed
            {
                result.replace(link.span.start..fixed.span.start, "");
                for (relative, cluster) in escaped_clusters(&source[fixed.span.clone()]) {
                    let start = fixed.span.start + relative;
                    result.replace(start..start + 1 + cluster.len(), cluster);
                }
                result.replace(fixed.span.end..link.span.end, "");
            } else {
                let display = fixed
                    .map(|label| label.text.as_str())
                    .or(title)
                    .or_else(|| label.map(|label| label.text.as_str()))
                    .unwrap_or(&source[link.target_span.clone()]);
                let suffix = match status {
                    Some(LinkStatus::Resolved | LinkStatus::Topic) => "",
                    Some(LinkStatus::Trashed) => " [Trashed]",
                    Some(LinkStatus::Broken) => " [Broken]",
                    Some(LinkStatus::Conflicted) => " [Conflicted]",
                    None => " [Unverified]",
                };
                result.replace(link.span.clone(), format!("{display}{suffix}"));
            }
            result.links.push(ProtectedLink {
                range: link.span.clone(),
                label: fixed
                    .filter(|_| status == Some(LinkStatus::Resolved))
                    .map(|label| label.span.clone()),
            });
        }
        for (task, work) in markdown.tasks.iter().zip(markdown.task_work()) {
            if let mnemode::markdown::TaskKind::Section { heading } = task.kind {
                let progress = work.progress;
                let start = markdown.nodes[markdown.headings[heading].node].span.start;
                let line = source[start..]
                    .split(['\n', '\r'])
                    .next()
                    .expect("first line");
                result
                    .suffixes
                    .push((start + line.len(), format!("  {}", progress.display())));
            }
        }
        result.marks.sort_by_key(|mark| mark.range.start);
        result
            .replacements
            .sort_by_key(|replacement| replacement.range.start);
        result
    }

    fn mark(&mut self, range: Span, style: Style) {
        self.marks.push(Mark { range, style });
    }

    fn replace(&mut self, range: Span, text: impl Into<String>) {
        self.replacements.push(Replacement {
            range,
            text: text.into(),
        });
    }

    pub fn parts<'a>(&'a self, source: &'a str) -> impl Iterator<Item = (Span, Option<&'a str>)> {
        self.parts_in(0..source.len())
    }

    pub fn parts_in(&self, range: Span) -> impl Iterator<Item = (Span, Option<&str>)> {
        let mut at = range.start;
        let start = self
            .replacements
            .partition_point(|item| item.range.end <= range.start);
        self.replacements[start..]
            .iter()
            .take_while(move |item| item.range.start < range.end)
            .map(Some)
            .chain([None])
            .flat_map(move |next| {
                let before = at..next.map_or(range.end, |item| item.range.start.max(at));
                let replaced = next.map(|item| {
                    let part = item.range.start.max(at)..item.range.end.min(range.end);
                    at = part.end;
                    let text = (part == item.range).then_some(item.text.as_str());
                    (part, text)
                });
                [(!before.is_empty()).then_some((before, None)), replaced]
                    .into_iter()
                    .flatten()
            })
    }

    pub fn matches(&self, source: &str, query: &str) -> Vec<Span> {
        if query.is_empty() {
            return Vec::new();
        }
        let mut visible = String::new();
        let parts: Vec<_> = self
            .parts(source)
            .filter_map(|(range, text)| {
                let value = text.unwrap_or(&source[range.clone()]);
                if value.is_empty() {
                    return None;
                }
                let start = visible.len();
                visible.push_str(value);
                Some((start..visible.len(), range, text.is_some()))
            })
            .collect();
        let mut matches: Vec<_> = visible
            .match_indices(query)
            .map(|(start, _)| {
                let end = start + query.len();
                let (display, source, atomic) =
                    &parts[parts.partition_point(|(range, _, _)| range.end <= start)];
                let from = if *atomic {
                    source.start
                } else {
                    source.start + start - display.start
                };
                let (display, source, atomic) =
                    &parts[parts.partition_point(|(range, _, _)| range.end < end)];
                let to = if *atomic {
                    source.end
                } else {
                    source.start + end - display.start
                };
                from..to
            })
            .collect();
        matches.dedup();
        matches
    }
}

fn escaped_clusters(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut chars = text.grapheme_indices(true).peekable();
    std::iter::from_fn(move || {
        while let Some((at, ch)) = chars.next() {
            if ch == "\\"
                && let Some((_, next)) = chars.next_if(|&(_, next)| {
                    matches!(
                        next.as_bytes().first(),
                        Some(b'\\' | b'[' | b']' | b'#' | b':' | b'|' | b'?')
                    )
                })
            {
                return Some((at, next));
            }
        }
        None
    })
}

pub(super) fn code_at(markdown: &Markdown, source: &str, at: usize) -> Option<String> {
    let (index, _) = markdown.nodes.iter().enumerate().find(|(_, node)| {
        matches!(node.kind, NodeKind::CodeBlock { .. })
            && (node.span.contains(&at) || (at == node.span.end && at == source.len()))
    })?;
    let mut code = String::new();
    for part in code_parts(markdown, index) {
        let NodeKind::Text(text) = &part.kind else {
            continue;
        };
        // A CR removed by the parser leaves a gap before a text run that
        // starts with LF. Trust parsed text for CommonMark's deindentation.
        if text.starts_with('\n')
            && let Some(previous) = part.span.start.checked_sub(1)
            && source.get(previous..part.span.start + 1) == Some("\r\n")
        {
            code.push('\r');
        }
        code.push_str(text);
    }
    Some(code)
}

fn code_parts(
    markdown: &Markdown,
    parent: usize,
) -> impl Iterator<Item = &mnemode::markdown::Node> {
    markdown.nodes[parent + 1..]
        .iter()
        .take_while(move |node| node.parent == Some(parent))
}

fn known_language(info: &str) -> bool {
    matches!(
        info.split_whitespace().next(),
        Some(
            "rust"
                | "rs"
                | "python"
                | "py"
                | "js"
                | "javascript"
                | "ts"
                | "typescript"
                | "c"
                | "cpp"
                | "sh"
                | "bash"
                | "json"
        )
    )
}

static CODE_TOKENS: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r#"//[^\r\n]*|#[^\r\n]*|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|\b[0-9][0-9._]*\b|\b(?:as|async|await|break|class|const|continue|def|else|enum|false|fn|for|from|function|if|impl|import|in|let|loop|match|mut|null|pub|return|self|struct|true|use|var|while)\b"#)
        .expect("static code token pattern")
});

pub(super) fn label_edit(
    source: &str,
    link: &ProtectedLink,
    range: &Span,
    text: &str,
) -> Result<String, &'static str> {
    if let Some(label) = &link.label
        && label.start <= range.start
        && range.end <= label.end
    {
        if text.contains(['\n', '\r']) {
            return Err("A link label fits on one line");
        }
        let remaining = [
            &source[label.start..range.start],
            text,
            &source[range.end..label.end],
        ];
        if remaining.iter().all(|part| part.trim().is_empty()) {
            return Err("A link label needs text");
        }
        return Ok(escape_link_text(text));
    }
    Err("Link syntax protected. Use Raw edit")
}
