use std::{collections::VecDeque, ops::Range};

use unicode_segmentation::UnicodeSegmentation;

use super::outline::Structure;

const MAX_HISTORY: usize = 128;
const HISTORY_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Default)]
pub(super) struct Cursor {
    pub at: usize,
    pub anchor: Option<usize>,
}

impl Cursor {
    pub fn selection(self) -> Option<Range<usize>> {
        let anchor = self.anchor.filter(|&anchor| anchor != self.at)?;
        Some(anchor.min(self.at)..anchor.max(self.at))
    }

    pub fn move_to(&mut self, at: usize, extend: bool) {
        self.anchor = extend.then_some(self.anchor.unwrap_or(self.at));
        self.at = at;
    }
}

#[derive(Default)]
struct History {
    entries: VecDeque<(String, Cursor, Structure)>,
    bytes: usize,
}

impl History {
    fn push(&mut self, source: String, cursor: Cursor, structure: Structure) {
        self.bytes += source.len();
        self.entries.push_back((source, cursor, structure));
        while self.entries.len() > MAX_HISTORY
            || (self.entries.len() > 1 && self.bytes > HISTORY_BYTES)
        {
            if let Some((source, _, _)) = self.entries.pop_front() {
                self.bytes -= source.len();
            }
        }
    }

    fn pop(&mut self) -> Option<(String, Cursor, Structure)> {
        let (source, cursor, structure) = self.entries.pop_back()?;
        self.bytes -= source.len();
        Some((source, cursor, structure))
    }
}

pub(super) struct Buffer {
    pub source: String,
    pub cursor: Cursor,
    pub structure: Structure,
    undo: History,
    redo: History,
}

impl Buffer {
    pub fn new(source: String) -> Self {
        Self {
            source,
            cursor: Cursor::default(),
            structure: Structure::default(),
            undo: History::default(),
            redo: History::default(),
        }
    }

    pub fn edit(&mut self, source: String, at: usize) -> bool {
        if self.source == source {
            self.cursor.move_to(boundary(&self.source, at), false);
            return false;
        }
        let previous = std::mem::replace(&mut self.source, source);
        self.undo
            .push(previous, self.cursor, self.structure.clone());
        self.redo = History::default();
        self.cursor.move_to(boundary(&self.source, at), false);
        true
    }

    pub fn undo(&mut self, backwards: bool) -> bool {
        let (from, to) = if backwards {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let Some((source, cursor, structure)) = from.pop() else {
            return false;
        };
        to.push(
            std::mem::replace(&mut self.source, source),
            self.cursor,
            std::mem::replace(&mut self.structure, structure),
        );
        self.cursor = cursor;
        true
    }
}

pub(super) fn boundary(source: &str, at: usize) -> usize {
    if at >= source.len() {
        return source.len();
    }
    // Only the containing physical line can have a cluster spanning this byte.
    let start = source.as_bytes()[..at]
        .iter()
        .rposition(|&byte| byte == b'\n')
        .map_or(0, |pos| pos + 1);
    source[start..]
        .grapheme_indices(true)
        .map(|(pos, _)| start + pos)
        .take_while(|&pos| pos <= at)
        .last()
        .unwrap_or(start)
}
