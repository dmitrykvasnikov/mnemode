use super::{
    Diagnostic, DiagnosticKind, Highlight, Label, Markdown, NativeLink, NativeTarget, Span,
};
use crate::domain::valid_short_id;

fn reserved(byte: u8) -> bool {
    matches!(byte, b'\\' | b'[' | b']' | b'#' | b':' | b'|' | b'?')
}

/// Escape literal text for a native link label.
pub fn escape_link_text(text: &str) -> String {
    let mut escaped = String::new();
    for ch in text.chars() {
        if ch.is_ascii() && reserved(ch as u8) {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

pub(super) fn valid_anchor(id: &str) -> bool {
    id.len() == 4
        && id.as_bytes()[0].is_ascii_lowercase()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

fn escaped(source: &str, at: usize) -> bool {
    source.as_bytes()[..at]
        .iter()
        .rev()
        .take_while(|&&byte| byte == b'\\')
        .count()
        % 2
        != 0
}

pub(super) fn scan(parsed: &mut Markdown, source: &str, span: Span, base: usize) {
    let bytes = source.as_bytes();
    let mut at = span.start;
    let mut highlight_start = None;
    while at < span.end {
        match bytes[at] {
            b'[' if bytes[at..span.end].starts_with(b"[[") => {
                if escaped(source, at) {
                    at += 1;
                    continue;
                }
                let (end, link) = native_link(source, at, span.end, base);
                match link {
                    Some(link) => parsed.native_links.push(link),
                    None => parsed.diagnostics.push(Diagnostic {
                        span: base + at..base + end,
                        kind: DiagnosticKind::MalformedNativeLink,
                    }),
                }
                at = end;
            }
            b'=' => {
                let start = at;
                while at < span.end && bytes[at] == b'=' {
                    at += 1;
                }
                if at - start != 2 || escaped(source, start) {
                    continue;
                }
                if let Some(open) = highlight_start {
                    let content: &str = &source[open + 2..start];
                    if !content.starts_with(char::is_whitespace)
                        && !content.ends_with(char::is_whitespace)
                    {
                        parsed.highlights.push(Highlight {
                            span: base + open..base + at,
                            content: base + open + 2..base + start,
                        });
                        highlight_start = None;
                        continue;
                    }
                }
                highlight_start = Some(start);
            }
            b'\r' | b'\n' => {
                highlight_start = None;
                at += 1;
            }
            _ => at += 1,
        }
    }
}

fn native_link(
    source: &str,
    start: usize,
    limit: usize,
    base: usize,
) -> (usize, Option<NativeLink>) {
    let bytes = source.as_bytes();
    let mut at = start + 2;
    let mut depth = 1;
    let mut nested = false;
    let mut separators = Vec::new();
    while at < limit {
        match bytes[at] {
            b'\r' | b'\n' => break,
            b'\\' if at + 1 < limit && reserved(bytes[at + 1]) => at += 2,
            b'[' if bytes[at..limit].starts_with(b"[[") => {
                depth += 1;
                nested = true;
                at += 2;
            }
            b']' if bytes[at..limit].starts_with(b"]]") => {
                depth -= 1;
                if depth == 0 {
                    let payload = start + 2..at;
                    let span = base + start..base + at + 2;
                    let link = (!nested)
                        .then(|| classify(source, payload, &separators, base, span))
                        .flatten();
                    return (at + 2, link);
                }
                at += 2;
            }
            byte => {
                if depth == 1 && matches!(byte, b'#' | b':' | b'|' | b'?' | b'[' | b']') {
                    separators.push(at);
                }
                at += 1;
            }
        }
    }
    (at, None)
}

fn classify(
    source: &str,
    payload: Span,
    separators: &[usize],
    base: usize,
    span: Span,
) -> Option<NativeLink> {
    let raw = &source[payload.clone()];
    let first = separators.first().copied().unwrap_or(payload.end);
    let id = &source[payload.start..first];
    let (target, target_span, label) = if valid_short_id(id) {
        let (anchor, rest, target_end) = if source.as_bytes().get(first) == Some(&b'#') {
            let end = separators.get(1).copied().unwrap_or(payload.end);
            let anchor = &source[first + 1..end];
            if !valid_anchor(anchor) {
                return None;
            }
            (Some(anchor.to_owned()), &separators[1..], end)
        } else {
            (None, separators, first)
        };
        let label = match rest {
            [] => None,
            [at] if matches!(source.as_bytes()[*at], b':' | b'|') => {
                let text = &source[at + 1..payload.end];
                if text.trim().is_empty() {
                    return None;
                }
                Some(Label {
                    fixed: source.as_bytes()[*at] == b'|',
                    span: base + at + 1..base + payload.end,
                    text: decode(text),
                })
            }
            _ => return None,
        };
        (
            NativeTarget::Note {
                id: id.to_owned(),
                anchor,
            },
            payload.start..target_end,
            label,
        )
    } else {
        let forced = raw.starts_with('?');
        let start = payload.start + usize::from(forced);
        let text = &source[start..payload.end];
        if separators.len() != usize::from(forced) || text.trim().is_empty() {
            return None;
        }
        (NativeTarget::Topic(decode(text)), start..payload.end, None)
    };
    Some(NativeLink {
        span,
        target,
        target_span: base + target_span.start..base + target_span.end,
        label,
    })
}

fn decode(text: &str) -> String {
    let mut chars = text.chars().peekable();
    let mut decoded = String::with_capacity(text.len());
    while let Some(ch) = chars.next() {
        if ch == '\\'
            && let Some(next) = chars.next_if(|ch| ch.is_ascii() && reserved(*ch as u8))
        {
            decoded.push(next);
        } else {
            decoded.push(ch);
        }
    }
    decoded
}
