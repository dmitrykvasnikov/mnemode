use std::borrow::Cow;

use mnemode::markdown::Span;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::{markup::Decoration, outline::Projection};

struct Glyph {
    text: String,
    source: Span,
    column: usize,
    style: Style,
}

#[derive(Clone, Copy)]
struct Stop {
    at: usize,
    row: usize,
    column: usize,
}

pub(super) struct Layout {
    pub width: usize,
    rows: Vec<Vec<Glyph>>,
    stops: Vec<Stop>,
    column: usize,
}

pub(super) struct Display<'a> {
    pub cursor: super::buffer::Cursor,
    pub matches: &'a [Span],
    pub focused: bool,
    pub color: bool,
}

impl Layout {
    pub fn new(source: &str, decoration: &Decoration, width: usize) -> Self {
        Self::projected(
            source,
            decoration,
            width,
            &Projection {
                range: 0..source.len(),
                hidden: Vec::new(),
            },
        )
    }

    pub fn projected(
        source: &str,
        decoration: &Decoration,
        width: usize,
        projection: &Projection,
    ) -> Self {
        let mut layout = Self {
            width: width.max(1),
            rows: vec![Vec::new()],
            stops: Vec::new(),
            column: 0,
        };
        let mut pending = decoration.marks.iter().peekable();
        let mut active = Vec::new();
        let mut suffixes = decoration.suffixes.iter().peekable();
        let mut start = projection.range.start;
        layout.stop(start);
        for hidden in projection
            .hidden
            .iter()
            .map(|hidden| Some(&hidden.span))
            .chain([None])
        {
            let end = hidden.map_or(projection.range.end, |hidden| hidden.start);
            while suffixes.peek().is_some_and(|(at, _)| *at < start) {
                suffixes.next();
            }
            for (range, replacement) in decoration.parts_in(start..end) {
                let text = replacement.unwrap_or(&source[range.clone()]);
                if text.is_empty() {
                    layout.stop(range.start);
                }
                for (relative, cluster) in text.grapheme_indices(true) {
                    let span = if replacement.is_some() {
                        range.clone()
                    } else {
                        range.start + relative..range.start + relative + cluster.len()
                    };
                    active.retain(|mark: &&super::markup::Mark| mark.range.end > span.start);
                    while let Some(mark) = pending.next_if(|mark| mark.range.start < span.end) {
                        if mark.range.end > span.start {
                            active.push(mark);
                        }
                    }
                    let style = active
                        .iter()
                        .fold(Style::default(), |style, mark| style.patch(mark.style));
                    let stop = replacement.is_none() || relative == 0;
                    layout.push(cluster, span.clone(), style, stop);
                    if let Some((at, suffix)) = suffixes.next_if(|(at, _)| {
                        *at == span.end
                            && (replacement.is_none() || relative + cluster.len() == text.len())
                    }) {
                        layout.suffix(*at, suffix);
                    }
                }
                if let Some((at, suffix)) = suffixes.next_if(|(at, _)| *at == range.end) {
                    layout.suffix(*at, suffix);
                }
                layout.stop(range.end);
            }
            if let Some(hidden) = hidden {
                layout.stop(hidden.start);
                let style = Style::default().add_modifier(Modifier::DIM);
                for glyph in " [folded]".graphemes(true) {
                    layout.push(glyph, hidden.clone(), style, false);
                }
                if hidden.end < projection.range.end {
                    layout.push("\n", hidden.clone(), style, false);
                    layout.stop(hidden.end);
                }
                start = hidden.end;
            }
        }
        layout
    }

    fn suffix(&mut self, at: usize, suffix: &str) {
        for glyph in suffix.graphemes(true) {
            self.push(
                glyph,
                at..at,
                Style::default().add_modifier(Modifier::DIM),
                false,
            );
        }
    }

    fn stop(&mut self, at: usize) {
        let stop = Stop {
            at,
            row: self.rows.len() - 1,
            column: self.column,
        };
        if let Some(last) = self.stops.last_mut().filter(|last| last.at == at) {
            *last = stop;
        } else {
            self.stops.push(stop);
        }
    }

    fn push(&mut self, cluster: &str, source: Span, style: Style, stop: bool) {
        if matches!(cluster, "\r\n" | "\n" | "\r") {
            if stop {
                self.stop(source.start);
            }
            self.rows.push(Vec::new());
            self.column = 0;
            return;
        }
        let text = safe_glyph(cluster, self.column, self.width);
        let width = text.width();
        if self.column + width > self.width {
            self.rows.push(Vec::new());
            self.column = 0;
        }
        let text = safe_glyph(cluster, self.column, self.width);
        if stop {
            self.stop(source.start);
        }
        let column = self.column;
        self.column += text.width();
        self.rows.last_mut().expect("display row").push(Glyph {
            text: text.into_owned(),
            source,
            column,
            style,
        });
    }

    fn location(&self, at: usize) -> Stop {
        self.stops[self
            .stops
            .partition_point(|stop| stop.at <= at)
            .saturating_sub(1)]
    }

    pub fn snap(&self, at: usize) -> usize {
        self.location(at).at
    }

    pub fn snap_forward(&self, at: usize) -> usize {
        let index = self.stops.partition_point(|stop| stop.at < at);
        self.stops[index.min(self.stops.len() - 1)].at
    }

    pub fn step(&self, at: usize, forward: bool) -> usize {
        let index = if forward {
            self.stops.partition_point(|stop| stop.at <= at)
        } else {
            self.stops
                .partition_point(|stop| stop.at < at)
                .saturating_sub(1)
        };
        self.stops[index.min(self.stops.len() - 1)].at
    }

    pub fn vertical(&self, at: usize, delta: isize, goal: &mut Option<usize>) -> usize {
        let here = self.location(at);
        let column = *goal.get_or_insert(here.column);
        let row = here
            .row
            .saturating_add_signed(delta)
            .min(self.rows.len() - 1);
        let start = self.stops.partition_point(|stop| stop.row < row);
        let end = self.stops.partition_point(|stop| stop.row <= row);
        self.stops[start..end]
            .iter()
            .min_by_key(|stop| stop.column.abs_diff(column))
            .map_or_else(
                || {
                    self.stops[if delta.is_negative() {
                        start.saturating_sub(1)
                    } else {
                        end.min(self.stops.len() - 1)
                    }]
                    .at
                },
                |stop| stop.at,
            )
    }

    pub fn render(&self, frame: &mut Frame, area: Rect, top: &mut usize, display: Display<'_>) {
        let Display {
            cursor,
            matches,
            focused,
            color,
        } = display;
        let height = usize::from(area.height);
        let at = self.location(cursor.at);
        *top = (*top).min(at.row).max((at.row + 1).saturating_sub(height));
        let selection = cursor.selection();
        for (row, glyphs) in self.rows.iter().skip(*top).take(height).enumerate() {
            for glyph in glyphs {
                let mut style = glyph.style;
                if !color {
                    style.fg = None;
                    style.bg = None;
                }
                if selection
                    .as_ref()
                    .is_some_and(|span| intersects(span, &glyph.source))
                {
                    style = style.add_modifier(Modifier::REVERSED);
                } else if matches
                    .get(matches.partition_point(|span| span.end <= glyph.source.start))
                    .is_some_and(|span| intersects(span, &glyph.source))
                {
                    style = style.add_modifier(Modifier::UNDERLINED | Modifier::BOLD);
                }
                let x = area.x + glyph.column as u16;
                frame.buffer_mut().set_stringn(
                    x,
                    area.y + row as u16,
                    &glyph.text,
                    self.width - glyph.column,
                    style,
                );
            }
        }
        if focused {
            frame.set_cursor_position((
                area.x + at.column.min(self.width - 1) as u16,
                area.y + (at.row - *top) as u16,
            ));
        }
    }
}

pub(super) fn intersects(a: &Span, b: &Span) -> bool {
    a.start < b.end && b.start < a.end
}

fn safe_glyph(text: &str, column: usize, width: usize) -> Cow<'_, str> {
    if text == "\t" {
        return " ".repeat((4 - column % 4).min(width)).into();
    }
    if text.chars().any(char::is_control) || text.width() > width {
        return "�".into();
    }
    if text.width() == 0 {
        return format!("◌{text}").into();
    }
    text.into()
}
