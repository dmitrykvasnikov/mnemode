use crate::{Error, markdown::Span};

pub(super) struct Atom {
    pub kind: Kind,
    pub excluded: bool,
    pub span: Span,
}

pub(super) enum Kind {
    Text(String),
    Field {
        name: String,
        raw: String,
        value: Span,
    },
}

pub(super) fn diagnostic(query: &str, span: Span, detail: impl Into<String>) -> Error {
    Error::Query {
        range: query[..span.start].chars().count()..query[..span.end].chars().count(),
        detail: detail.into(),
    }
}

/// A disjunction of conjunctions. Exclusion belongs to one atom.
pub(super) fn parse(query: &str) -> Result<Vec<Vec<Atom>>, Error> {
    let mut groups = vec![Vec::new()];
    let mut next = 0;
    let mut negate = None;
    let mut pending = None;
    while let Some((offset, _)) = query[next..]
        .char_indices()
        .find(|&(_, ch)| !ch.is_whitespace())
    {
        let start = next + offset;
        let (end, colon) = scan(query, start)?;
        next = end;
        let word = &query[start..end];
        let group = groups.last_mut().expect("at least one group");
        match word {
            "OR" | "AND" if group.is_empty() || pending.is_some() || negate.is_some() => {
                return Err(diagnostic(
                    query,
                    start..end,
                    "put a search term on each side of AND or OR",
                ));
            }
            "OR" | "AND" => {
                pending = Some(start..end);
                if word == "OR" {
                    groups.push(Vec::new());
                }
            }
            "NOT" => {
                if negate.is_some() {
                    return Err(diagnostic(query, start..end, "use one NOT before a term"));
                }
                negate = Some(start..end);
            }
            _ => {
                let negative = word.starts_with('-');
                let begin = start + usize::from(negative);
                if begin == end || (negative && (negate.is_some() || word.starts_with("--"))) {
                    return Err(diagnostic(
                        query,
                        start..end,
                        "put one '-' immediately before the term to exclude, or write NOT TERM",
                    ));
                }
                let span = begin..end;
                let kind = if let Some(colon) = colon {
                    let field = &query[begin..colon];
                    let name = if field
                        .get(..5)
                        .is_some_and(|s| s.eq_ignore_ascii_case("prop."))
                    {
                        let decoded = decode(query, begin + 5..colon, false)?;
                        format!("prop.{decoded}")
                    } else {
                        if field.is_empty()
                            || field.contains(['"', '<', '>', '=', '!', '(', ')', '&', '|'])
                        {
                            return Err(diagnostic(
                                query,
                                begin..colon,
                                "use field:value or prop.\"field name\":value",
                            ));
                        }
                        field.to_owned()
                    };
                    let value = colon + 1..end;
                    if value.is_empty() {
                        return Err(diagnostic(
                            query,
                            colon..end,
                            "provide a value after ':' and quote values containing spaces",
                        ));
                    }
                    Kind::Field {
                        name,
                        raw: query[value.clone()].to_owned(),
                        value,
                    }
                } else if query[span.clone()].starts_with('#') {
                    Kind::Field {
                        name: "tag".into(),
                        raw: query[begin + 1..end].to_owned(),
                        value: begin + 1..end,
                    }
                } else {
                    if !query[span.clone()].starts_with('"')
                        && let Some(ch) =
                            query[span.clone()].find(['(', ')', '<', '>', '=', '&', '|', '!', '*'])
                    {
                        let message = match query.as_bytes()[begin + ch] {
                            b'(' | b')' => "remove parentheses; use NOT or -, then AND, then OR",
                            b'<' | b'>' | b'=' => {
                                "put comparisons after a field, for example rating:>=9"
                            }
                            b'*' => "wildcards are unsupported; use a word or a quoted phrase",
                            _ => "use AND, OR or NOT (or '-' immediately before an excluded term)",
                        };
                        let stop = begin
                            + ch
                            + query[begin + ch..end]
                                .bytes()
                                .take_while(|b| {
                                    matches!(b, b'<' | b'>' | b'=' | b'&' | b'|' | b'!')
                                })
                                .count()
                                .max(1);
                        return Err(diagnostic(query, begin + ch..stop, message));
                    }
                    Kind::Text(decode(query, span.clone(), false)?)
                };
                group.push(Atom {
                    kind,
                    excluded: negative || negate.take().is_some(),
                    span,
                });
                pending = None;
            }
        }
    }
    if let Some(span) = negate.or(pending) {
        return Err(diagnostic(
            query,
            span,
            "add a search term after the operator",
        ));
    }
    if groups[0].is_empty() {
        return Err(diagnostic(
            query,
            0..query.len(),
            "enter a word, phrase or field filter",
        ));
    }
    Ok(groups)
}

/// Intersect a tag with an entire query, including every arm of a disjunction.
pub fn with_tag_filter(query: &str, tag: &str) -> Result<String, Error> {
    parse(query)?;
    let filter = format!("#\"{}\"", tag.replace('\\', "\\\\").replace('"', "\\\""));
    let mut arms = Vec::new();
    let mut begin = 0;
    let mut end = 0;
    while let Some((offset, _)) = query[end..]
        .char_indices()
        .find(|&(_, ch)| !ch.is_whitespace())
    {
        let start = end + offset;
        end = scan(query, start)?.0;
        if &query[start..end] == "OR" {
            arms.push(format!("{} {filter}", query[begin..start].trim()));
            begin = end;
        }
    }
    arms.push(format!("{} {filter}", query[begin..].trim()));
    Ok(arms.join(" OR "))
}

fn scan(query: &str, start: usize) -> Result<(usize, Option<usize>), Error> {
    let mut chars = query[start..].char_indices().peekable();
    let mut quote = None;
    let mut colon = None;
    let tag = query[start..].starts_with('#') || query[start..].starts_with("-#");
    while let Some((offset, ch)) = chars.next() {
        let at = start + offset;
        if ch == '"' {
            quote = if quote.is_some() { None } else { Some(at) };
        } else if quote.is_some() && ch == '\\' {
            chars.next_if(|&(_, next)| matches!(next, '"' | '\\'));
        } else if quote.is_none() {
            if ch.is_whitespace() {
                return Ok((at, colon));
            }
            if ch == ':' && !tag {
                colon.get_or_insert(at);
            }
        }
    }
    match quote {
        Some(begin) => Err(diagnostic(
            query,
            begin..query.len(),
            "close the double quote",
        )),
        None => Ok((query.len(), colon)),
    }
}

pub(super) fn decode(query: &str, span: Span, path: bool) -> Result<String, Error> {
    let raw = &query[span.clone()];
    let problem = || {
        diagnostic(
            query,
            span.clone(),
            "quote the whole value and escape literal quotes with \\\"",
        )
    };
    let value = if let Some(quoted) = raw.strip_prefix('"') {
        let mut chars = quoted.chars().peekable();
        let mut value = String::new();
        loop {
            match chars.next() {
                Some('"') if chars.peek().is_none() => break,
                Some('"') | None => return Err(problem()),
                Some('\\') if chars.peek() == Some(&'"') => {
                    chars.next();
                    value.push('"');
                }
                Some('\\') if chars.peek() == Some(&'\\') => {
                    chars.next();
                    value.push('\\');
                    if path {
                        value.push('\\');
                    }
                }
                Some(ch) => value.push(ch),
            }
        }
        value
    } else {
        if raw.contains('"') {
            return Err(problem());
        }
        raw.to_owned()
    };
    if value.trim().is_empty() || value.contains('\0') {
        return Err(diagnostic(
            query,
            span,
            "provide a nonempty value without NUL",
        ));
    }
    Ok(value)
}
