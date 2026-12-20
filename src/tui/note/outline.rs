use std::collections::BTreeMap;

use mnemode::{
    Library,
    markdown::{SectionChange, SourceMap, Span},
};
use ratatui_textarea::DataCursor;

use super::{NoteEditor, buffer::boundary, input::EditorCommand, layout::intersects};
use crate::tui::views::{Row, Target, View};

#[derive(Clone, Default)]
pub(super) struct Structure {
    folded: BTreeMap<usize, Fold>,
    narrowed: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fold {
    Body,
    Entire,
}

impl Structure {
    pub fn narrowed(&self) -> bool {
        self.narrowed.is_some()
    }

    pub fn relocate(&mut self, relocate: impl Fn(usize) -> usize) {
        self.folded = self
            .folded
            .iter()
            .map(|(&at, &fold)| (relocate(at), fold))
            .collect();
        self.narrowed = self.narrowed.map(relocate);
    }
}

#[derive(Default)]
pub(super) struct Projection {
    pub range: Span,
    pub hidden: Vec<Hidden>,
}

pub(super) struct Hidden {
    pub span: Span,
    fold: Fold,
}

impl Projection {
    pub fn allows(&self, range: &Span) -> bool {
        self.range.start <= range.start
            && range.end <= self.range.end
            && self
                .hidden
                .get(
                    self.hidden
                        .partition_point(|hidden| hidden.span.end <= range.start),
                )
                .is_none_or(|hidden| {
                    !(intersects(range, &hidden.span)
                        || (range.is_empty()
                            && hidden.fold == Fold::Entire
                            && range.start == hidden.span.start))
                })
    }
}

impl NoteEditor {
    pub(in crate::tui) fn outline_changed(&self) -> bool {
        self.outline_dirty.get()
    }

    pub(in crate::tui) fn outline(&self) -> View {
        self.outline_dirty.set(false);
        let body = self.visible_body();
        let disk = (self.review.as_ref().is_some_and(|review| review.show_disk))
            .then(|| mnemode::markdown::Markdown::parse(body));
        let parsed = disk.as_ref().unwrap_or(&self.parsed);
        let map = SourceMap::new(body);
        let mut selected = 0;
        let mut rows = Vec::new();
        let current = parsed.section_at(
            self.review
                .as_ref()
                .filter(|review| review.show_disk)
                .map_or(self.text.cursor.at, |review| review.disk.cursor.at),
            body.len(),
        );
        for (index, heading) in parsed.headings.iter().enumerate() {
            let at = heading
                .section
                .as_ref()
                .map_or_else(|| parsed.nodes[heading.node].span.start, |span| span.start);
            let Some(position) = map.position(at) else {
                continue;
            };
            let indent = "  ".repeat(usize::from(parsed.heading_level(index) - 1));
            let title = parsed.heading_text(heading, body);
            let title = if title.is_empty() {
                "(Untitled heading)"
            } else {
                &title
            };
            let folded = if self.review.is_none() && self.text.structure.folded.contains_key(&at) {
                " [folded]"
            } else {
                ""
            };
            if Some(index) == current {
                selected = rows.len();
            }
            rows.push(Row::new(
                format!("L{} {indent}{title}{folded}", position.line + 1),
                Target::Cursor(DataCursor(position.line, position.column)),
            ));
        }
        if rows.is_empty() {
            rows.push(Row::text("No headings"));
        }
        let mut view = View::new("Outline", rows);
        view.selected = selected;
        view
    }

    pub(super) fn project(&mut self) {
        let state = &mut self.text.structure;
        let source = &self.text.source;
        let mut projection = Projection {
            range: 0..source.len(),
            hidden: Vec::new(),
        };
        let mut narrow_found = false;
        let mut retained = BTreeMap::new();
        for heading in &self.parsed.headings {
            let Some(section) = &heading.section else {
                continue;
            };
            if state.narrowed == Some(section.start) {
                narrow_found = true;
                projection.range = section.clone();
                if section.end < source.len() {
                    // The next heading starts on the far side of this line ending.
                    projection.range.end -= ending_len(&source[..section.end]);
                }
            }
            if let Some(&fold) = state.folded.get(&section.start) {
                let end = self.parsed.nodes[heading.node].span.end;
                let start = match fold {
                    Fold::Entire => section.start,
                    Fold::Body if end < section.end => end - ending_len(&source[..end]),
                    Fold::Body => continue,
                };
                retained.insert(section.start, fold);
                projection.hidden.push(Hidden {
                    span: start..section.end,
                    fold,
                });
            }
        }
        state.folded = retained;
        if !narrow_found {
            state.narrowed = None;
        }
        let scope = &projection.range;
        let mut through = scope.start;
        projection.hidden.retain_mut(|hidden| {
            let hidden = &mut hidden.span;
            if hidden.start < through || hidden.start >= scope.end {
                return false;
            }
            hidden.end = hidden.end.min(scope.end);
            through = hidden.end;
            true
        });
        self.projection = projection;
        let at = self
            .text
            .cursor
            .at
            .clamp(self.projection.range.start, self.projection.range.end);
        if let Some(hidden) = self
            .projection
            .hidden
            .iter()
            .map(|hidden| &hidden.span)
            .find(|hidden| {
                hidden.contains(&at)
                    || (hidden.end == self.projection.range.end && at == hidden.end)
            })
        {
            self.text.cursor.move_to(hidden.start, false);
        } else if at != self.text.cursor.at {
            self.text.cursor.move_to(at, false);
        }
        if self
            .text
            .cursor
            .selection()
            .is_some_and(|span| !self.projection.allows(&span))
        {
            self.text.cursor.anchor = None;
        }
        *self.layout.get_mut() = None;
        self.outline_dirty.set(true);
        self.goal_column = None;
        self.update_matches();
    }

    /// An explicit jump reveals its destination and keeps unrelated folds.
    pub(super) fn reveal(&mut self, at: usize) {
        if at < self.projection.range.start || at > self.projection.range.end {
            self.text.structure.narrowed = None;
        }
        let folded = &mut self.text.structure.folded;
        for heading in &self.parsed.headings {
            if let Some(section) = &heading.section
                && let Some(&fold) = folded.get(&section.start)
                && (fold == Fold::Entire || self.parsed.nodes[heading.node].span.end <= at)
                && (section.contains(&at) || (at == section.end && at == self.text.source.len()))
            {
                folded.remove(&section.start);
            }
        }
        self.text
            .cursor
            .move_to(boundary(&self.text.source, at), false);
        self.project();
    }

    pub(in crate::tui) fn fold_depth(&mut self, depth: Option<u8>) {
        let state = &mut self.text.structure;
        let range = &self.projection.range;
        state.folded.retain(|at, _| !range.contains(at));
        for (index, heading) in self.parsed.headings.iter().enumerate() {
            let Some(section) = &heading.section else {
                continue;
            };
            if !range.contains(&section.start) {
                continue;
            }
            let fold = match depth {
                Some(depth) => match self.parsed.heading_level(index).cmp(&depth) {
                    std::cmp::Ordering::Less => None,
                    std::cmp::Ordering::Equal => Some(Fold::Body),
                    std::cmp::Ordering::Greater => Some(Fold::Entire),
                },
                None if heading.parent_section.is_none_or(|parent| {
                    let parent = self.parsed.headings[parent].section.as_ref().unwrap();
                    parent.start < range.start
                }) =>
                {
                    Some(Fold::Body)
                }
                None => None,
            };
            if let Some(fold) = fold {
                state.folded.insert(section.start, fold);
            }
        }
        self.project();
        self.message = depth.map_or_else(
            || "Folded sections".into(),
            |depth| format!("Folded to heading depth {depth}"),
        );
    }

    pub(super) fn outline_command(&mut self, library: &Library, command: EditorCommand) {
        use EditorCommand::*;
        match command {
            FoldAll => return self.fold_depth(None),
            UnfoldAll => {
                self.text
                    .structure
                    .folded
                    .retain(|at, _| !self.projection.range.contains(at));
                self.project();
                self.message = "Unfolded sections".into();
                return;
            }
            Widen => {
                self.text.structure.narrowed = None;
                self.project();
                self.message = "Widened to full note".into();
                return;
            }
            _ => {}
        }

        let Some(index) = self
            .parsed
            .section_at(self.text.cursor.at, self.text.source.len())
        else {
            self.message = "Place the cursor in a section".into();
            return;
        };
        let heading = &self.parsed.headings[index];
        let section = heading.section.as_ref().unwrap();
        let start = section.start;
        match command {
            ParentSection | PreviousSection | NextSection => {
                let target = if command == ParentSection {
                    heading.parent_section
                } else {
                    self.parsed.sibling_section(index, command == NextSection)
                };
                if let Some(target) = target {
                    let at = self.parsed.headings[target].section.as_ref().unwrap().start;
                    self.reveal(at);
                } else {
                    self.message = if command == ParentSection {
                        "No parent section"
                    } else {
                        "No sibling section in that direction"
                    }
                    .into();
                }
            }
            FoldSection | UnfoldSection => {
                if command == FoldSection {
                    self.text.structure.folded.insert(start, Fold::Body);
                } else {
                    self.text.structure.folded.remove(&start);
                }
                self.project();
            }
            Narrow => {
                self.text.structure.narrowed = Some(start);
                self.project();
            }
            SectionUp | SectionDown | Promote | Demote => {
                let change = match command {
                    SectionUp | SectionDown => SectionChange::Move {
                        down: command == SectionDown,
                    },
                    _ => SectionChange::Depth {
                        deeper: command == Demote,
                    },
                };
                if let SectionChange::Move { down } = change
                    && self.text.structure.narrowed.is_some()
                    && let Some(sibling) = self.parsed.sibling_section(index, down)
                    && !self.projection.range.contains(
                        &self.parsed.headings[sibling]
                            .section
                            .as_ref()
                            .unwrap()
                            .start,
                    )
                {
                    self.message = "Widen the note to move across sections".into();
                    return;
                }
                match self.parsed.edit_section(&self.text.source, index, change) {
                    Ok(edit) => {
                        let at = edit.relocate(self.text.cursor.at);
                        let mut structure = self.text.structure.clone();
                        structure.relocate(|at| edit.relocate(at));
                        if self.text.edit(edit.source, at) {
                            self.text.structure = structure;
                            self.exact_save = true;
                            self.changed(library);
                            self.message = match command {
                                Promote => "Promoted section",
                                Demote => "Demoted section",
                                _ => "Moved section",
                            }
                            .into();
                        } else {
                            self.text.structure = structure;
                            self.project();
                        }
                    }
                    Err(message) => self.message = message.into(),
                }
            }
            _ => unreachable!("outline action expected"),
        }
    }
}

fn ending_len(source: &str) -> usize {
    if source.ends_with("\r\n") {
        2
    } else {
        usize::from(source.ends_with(['\r', '\n']))
    }
}
