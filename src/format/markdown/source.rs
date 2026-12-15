use std::{borrow::Cow, fmt, ops::Range};

/// Half-open UTF-8 byte range in the exact source supplied to a reader.
pub type Span = Range<usize>;

/// Zero-based physical line and Unicode scalar column.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

/// Coordinates and checked replacements in the original UTF-8 source.
pub struct SourceMap<'a> {
    source: &'a str,
    lines: Vec<Span>,
}

pub struct SourceEdit<'a> {
    pub span: Span,
    pub expected: &'a str,
    pub replacement: &'a str,
}

#[derive(Debug, Eq, PartialEq)]
pub enum PatchError {
    InvalidRange(Span),
    ChangedSource(Span),
    OverlappingEdits(Span),
}

impl fmt::Display for PatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (detail, span) = match self {
            Self::InvalidRange(span) => ("invalid UTF-8 edit range", span),
            Self::ChangedSource(span) => ("source differs from expected text", span),
            Self::OverlappingEdits(span) => ("overlapping edits", span),
        };
        write!(f, "{detail} at bytes {}..{}", span.start, span.end)
    }
}

impl std::error::Error for PatchError {}

impl<'a> SourceMap<'a> {
    pub fn new(source: &'a str) -> Self {
        let mut lines = Vec::new();
        let mut start = 0;
        let mut bytes = source.bytes().enumerate().peekable();
        while let Some((end, byte)) = bytes.next() {
            if matches!(byte, b'\r' | b'\n') {
                lines.push(start..end);
                start = end + 1;
                if byte == b'\r' && bytes.next_if(|&(_, next)| next == b'\n').is_some() {
                    start += 1;
                }
            }
        }
        lines.push(start..source.len());
        Self { source, lines }
    }

    pub fn position(&self, byte: usize) -> Option<Position> {
        let line = self.lines.partition_point(|span| span.end < byte);
        let span = self.lines.get(line)?;
        let prefix = self.source.get(span.start..byte)?;
        Some(Position {
            line,
            column: prefix.chars().count(),
        })
    }

    pub fn offset(&self, position: Position) -> Option<usize> {
        let span = self.lines.get(position.line)?;
        let line = &self.source[span.clone()];
        line.char_indices()
            .map(|(byte, _)| byte)
            .chain(std::iter::once(line.len()))
            .nth(position.column)
            .map(|byte| span.start + byte)
    }

    /// Check all ranges and original slices, then copy only the changed bytes.
    pub fn apply(&self, edits: &[SourceEdit<'_>]) -> Result<Cow<'a, str>, PatchError> {
        let mut ordered: Vec<_> = edits.iter().collect();
        ordered.sort_by_key(|edit| (edit.span.start, edit.span.end));
        let mut previous: Option<&Span> = None;
        for edit in &ordered {
            let span = &edit.span;
            let original = self
                .source
                .get(span.clone())
                .ok_or_else(|| PatchError::InvalidRange(span.clone()))?;
            if [span.start, span.end]
                .into_iter()
                .any(|at| at > 0 && self.source.as_bytes().get(at - 1..at + 1) == Some(b"\r\n"))
            {
                return Err(PatchError::InvalidRange(span.clone()));
            }
            if previous.is_some_and(|last| last.end > span.start || last.start == span.start) {
                return Err(PatchError::OverlappingEdits(span.clone()));
            }
            if original != edit.expected {
                return Err(PatchError::ChangedSource(span.clone()));
            }
            previous = Some(span);
        }
        if ordered.iter().all(|edit| edit.expected == edit.replacement) {
            return Ok(Cow::Borrowed(self.source));
        }
        let mut result = String::with_capacity(self.source.len());
        let mut copied = 0;
        for edit in ordered {
            result.push_str(&self.source[copied..edit.span.start]);
            result.push_str(edit.replacement);
            copied = edit.span.end;
        }
        result.push_str(&self.source[copied..]);
        Ok(Cow::Owned(result))
    }
}
