use std::collections::{BTreeMap, HashSet};

use super::{DiagnosticKind, Markdown, NodeKind, SourceEdit, SourceMap, Span, line_start};

#[derive(Clone, Copy)]
pub enum SectionChange {
    Move { down: bool },
    Depth { deeper: bool },
}

pub struct SectionEdit {
    pub source: String,
    offsets: Offsets,
}

enum Offsets {
    Swap {
        left: Span,
        right: Span,
        new_boundary: usize,
    },
    Patches(Vec<(Span, usize)>),
}

impl SectionEdit {
    /// Carry a cursor or heading start along with the edited source.
    pub fn relocate(&self, at: usize) -> usize {
        match &self.offsets {
            Offsets::Swap {
                left,
                right,
                new_boundary,
            } => {
                if left.contains(&at) {
                    (new_boundary + at - left.start).min(right.end)
                } else if right.contains(&at) || (at == right.end && at == self.source.len()) {
                    left.start + at - right.start
                } else {
                    at
                }
            }
            Offsets::Patches(patches) => relocate_patches(at, patches.iter().cloned()),
        }
    }
}

/// Map an offset through ordered, disjoint source replacements.
pub fn relocate_patches(at: usize, patches: impl IntoIterator<Item = (Span, usize)>) -> usize {
    let mut shift = 0;
    for (range, len) in patches {
        if at <= range.start {
            break;
        }
        if at < range.end {
            return (range.start + (at - range.start).min(len)).saturating_add_signed(shift);
        }
        shift += len as isize - range.len() as isize;
    }
    at.saturating_add_signed(shift)
}

impl Markdown {
    pub fn heading_level(&self, index: usize) -> u8 {
        match self.nodes[self.headings[index].node].kind {
            NodeKind::Heading(level) => level,
            _ => unreachable!("heading refers to a heading node"),
        }
    }

    /// The innermost independent section containing this source position.
    pub fn section_at(&self, at: usize, source_end: usize) -> Option<usize> {
        self.headings.iter().rposition(|heading| {
            heading
                .section
                .as_ref()
                .is_some_and(|span| span.contains(&at) || (at == span.end && at == source_end))
        })
    }

    pub fn sibling_section(&self, index: usize, next: bool) -> Option<usize> {
        let parent = self.headings[index].parent_section;
        let mut siblings =
            self.headings.iter().enumerate().filter(|(_, heading)| {
                heading.section.is_some() && heading.parent_section == parent
            });
        if next {
            siblings.find(|(other, _)| *other > index)
        } else {
            siblings.rfind(|(other, _)| *other < index)
        }
        .map(|(index, _)| index)
    }

    /// Plan a local change using the original body passed to `Markdown::parse`.
    pub fn edit_section(
        &self,
        source: &str,
        index: usize,
        change: SectionChange,
    ) -> Result<SectionEdit, &'static str> {
        let section = self
            .headings
            .get(index)
            .and_then(|heading| heading.section.as_ref())
            .ok_or("Choose a document section")?;
        let (edit, affected, delta, expected_end) = match change {
            SectionChange::Move { down } => {
                let other = self
                    .sibling_section(index, down)
                    .ok_or("No sibling section in that direction")?;
                let peer = self.headings[other].section.as_ref().unwrap();
                let (left, right) = if down {
                    (section, peer)
                } else {
                    (peer, section)
                };
                let (edit, boundary) = swap(source, left, right)?;
                (
                    edit,
                    left.start..right.end,
                    0,
                    if down { right.end } else { boundary },
                )
            }
            SectionChange::Depth { deeper } => {
                let delta = if deeper { 1 } else { -1 };
                let edit = self.change_depth(source, section, delta)?;
                let end = section.end + edit.source.len() - source.len();
                (edit, section.clone(), delta, end)
            }
        };
        let duplicate_anchors: HashSet<_> = self
            .diagnostics
            .iter()
            .filter(|item| item.kind == DiagnosticKind::DuplicateAnchor)
            .map(|item| &source[item.span.clone()])
            .collect();
        if self
            .headings
            .iter()
            .filter(|heading| affected.contains(&self.nodes[heading.node].span.start))
            .filter_map(|heading| heading.anchor.as_ref())
            .any(|anchor| duplicate_anchors.contains(&source[anchor.span.clone()]))
        {
            return Err("Resolve duplicate anchors in the affected sections first");
        }
        // At a new boundary an unclosed fence, Setext underline or list can
        // change what the parser sees. Check the planned structure before editing.
        let parsed = Self::parse(&edit.source);
        let mut after = parsed.headings.iter().enumerate();
        let mut expected = self.headings.iter().enumerate().collect::<Vec<_>>();
        expected.sort_by_key(|(_, heading)| edit.relocate(self.nodes[heading.node].span.start));
        for (old_index, old) in expected {
            let Some((new_index, new)) = after.next() else {
                return Err("Edit would change a section boundary");
            };
            let old_start = self.nodes[old.node].span.start;
            let new_start = parsed.nodes[new.node].span.start;
            let new_level = self.heading_level(old_index).saturating_add_signed(
                if old.section.is_some() && affected.contains(&old_start) {
                    delta
                } else {
                    0
                },
            );
            let old_anchor = old.anchor.as_ref().map(|anchor| &anchor.id);
            let new_anchor = new.anchor.as_ref().map(|anchor| &anchor.id);
            let parent = |markdown: &Self, index: Option<usize>| {
                index.map(|index| markdown.headings[index].section.as_ref().unwrap().start)
            };
            let moved_parent_changed = matches!(change, SectionChange::Move { .. })
                && parent(self, old.parent_section).map(|start| edit.relocate(start))
                    != parent(&parsed, new.parent_section);
            if new_start != edit.relocate(old_start)
                || parsed.heading_level(new_index) != new_level
                || source[old.title.clone()] != edit.source[new.title.clone()]
                || old_anchor != new_anchor
                || old.section.is_some() != new.section.is_some()
                || moved_parent_changed
                || (index == old_index && new.section.as_ref().unwrap().end != expected_end)
            {
                return Err("Edit would change a section boundary");
            }
        }
        if after.next().is_some() {
            return Err("Edit would change a section boundary");
        }
        if matches!(change, SectionChange::Move { .. }) {
            // Moving duplicate definitions across each other can silently change links.
            if reference_targets(self) != reference_targets(&parsed) {
                return Err("Move would change a Markdown reference definition");
            }
        }
        Ok(edit)
    }

    pub(crate) fn change_depth(
        &self,
        source: &str,
        section: &Span,
        delta: i8,
    ) -> Result<SectionEdit, &'static str> {
        let mut replacements = Vec::new();
        for (index, heading) in self.headings.iter().enumerate() {
            if !heading
                .section
                .as_ref()
                .is_some_and(|span| section.contains(&span.start))
            {
                continue;
            }
            let level = self.heading_level(index).saturating_add_signed(delta);
            if !(1..=6).contains(&level) {
                return Err("Heading depth must stay between 1 and 6");
            }
            let marker = &source[heading.marker.clone()];
            let start = self.nodes[heading.node].span.start;
            let hashes = "#".repeat(usize::from(level));
            if marker.starts_with('#') {
                replacements.push((heading.marker.clone(), hashes));
            } else if level <= 2 {
                let byte = if level == 1 { "=" } else { "-" };
                replacements.push((heading.marker.clone(), byte.repeat(marker.len())));
            } else {
                let underline = line_start(source, heading.marker.start);
                let title_line = &source[start..underline];
                let line = title_line.trim_end_matches(['\r', '\n']);
                if line.contains(['\r', '\n']) {
                    return Err("A multiline Setext heading cannot be demoted to depth 3");
                }
                let end = heading.marker.end;
                let suffix = &source[end..self.nodes[heading.node].span.end];
                let trailing = suffix.trim_end_matches(['\r', '\n']);
                let closing = if line.trim_end().ends_with('#') {
                    " #"
                } else {
                    ""
                };
                replacements.push((start..start, format!("{hashes} ")));
                replacements.push((
                    start + line.len()..end + trailing.len(),
                    format!("{closing}{trailing}"),
                ));
            }
        }
        let patches: Vec<_> = replacements
            .iter()
            .map(|(span, replacement)| SourceEdit {
                span: span.clone(),
                expected: &source[span.clone()],
                replacement,
            })
            .collect();
        let next = SourceMap::new(source)
            .apply(&patches)
            .map_err(|_| "Edit crosses a source boundary")?
            .into_owned();
        Ok(SectionEdit {
            source: next,
            offsets: Offsets::Patches(
                replacements
                    .into_iter()
                    .map(|(range, text)| (range, text.len()))
                    .collect(),
            ),
        })
    }
}

fn reference_targets(markdown: &Markdown) -> BTreeMap<&str, (&str, Option<&str>)> {
    markdown
        .reference_definitions
        .iter()
        .map(|definition| {
            (
                definition.label.as_str(),
                (definition.destination.as_str(), definition.title.as_deref()),
            )
        })
        .collect()
}

fn swap(source: &str, left: &Span, right: &Span) -> Result<(SectionEdit, usize), &'static str> {
    if left.end != right.start {
        return Err("Sections are not adjacent");
    }
    let mut first = &source[left.clone()];
    let second = &source[right.clone()];
    let mut separator = "";
    if !second.ends_with(['\r', '\n']) {
        // A final unterminated line needs a separator when moved into the document.
        let ending = if first.ends_with("\r\n") { 2 } else { 1 };
        let split = first.len() - ending;
        (first, separator) = first.split_at(split);
    }
    let replacement = format!("{second}{separator}{first}");
    let boundary = left.start + second.len() + separator.len();
    let span = left.start..right.end;
    let next = SourceMap::new(source)
        .apply(&[SourceEdit {
            expected: &source[span.clone()],
            span,
            replacement: &replacement,
        }])
        .map_err(|_| "Edit crosses a source boundary")?
        .into_owned();
    Ok((
        SectionEdit {
            source: next,
            offsets: Offsets::Swap {
                left: left.clone(),
                right: right.clone(),
                new_boundary: boundary,
            },
        },
        boundary,
    ))
}
