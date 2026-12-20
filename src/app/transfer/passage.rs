//! Work in body coordinates. Stable IDs and anchors have fixed byte widths,
//! so target-only patches preserve all cut and insertion coordinates.
use super::{Choices, Entry, Error, Inventory, Span, Transfer, TransferPreview, TransferRange};
use crate::markdown::{DiagnosticKind, Heading, Markdown, NativeTarget, NodeKind, SourceMap};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct MergeBodies {
    pub body: String,
    pub offset: usize,
    pub anchors: BTreeMap<String, String>,
    pub referrers: BTreeMap<String, usize>,
    pub others: BTreeMap<String, String>,
}

pub(super) fn merge(
    inventory: &Inventory,
    source: &Entry,
    destination: &Entry,
    choices: &mut Choices<'_>,
) -> Result<MergeBodies, Error> {
    let src = Text::new(Some(source))?;
    let dst = Text::new(Some(destination))?;
    let source_id = source.doc.id.as_str();
    let destination_id = destination.doc.id.as_str();
    let written = |text: &Text<'_>| {
        text.parsed
            .headings
            .iter()
            .filter_map(|h| h.anchor.as_ref().map(|a| a.id.clone()))
            .collect::<BTreeSet<_>>()
    };
    let mut originals = written(&src);
    for entry in inventory.sources() {
        if entry.doc.body().contains(source_id) {
            for link in Markdown::parse(entry.doc.body()).native_links {
                if let NativeTarget::Note {
                    id,
                    anchor: Some(anchor),
                } = link.target
                    && id == source_id
                {
                    // Broken source anchors also get a mapping. Reserve an
                    // unoccupied target so redirecting one can't resolve it.
                    originals.insert(anchor);
                }
            }
        }
    }
    let occupied = reserved_anchors(inventory, destination_id, &dst.parsed);
    let mut reserved = occupied.union(&originals).cloned().collect::<BTreeSet<_>>();
    let mut anchors = BTreeMap::new();
    for old in originals {
        let next = if occupied.contains(&old) {
            let id = choices.choose(false, |s| reserved.contains(s))?;
            reserved.insert(id.clone());
            id
        } else {
            old.clone()
        };
        anchors.insert(old, next);
    }
    let mut referrers = BTreeMap::new();
    let mut retarget = |entry: &Entry, parsed: &Markdown| {
        let mut body = entry.doc.body().to_owned();
        for link in &parsed.native_links {
            if let NativeTarget::Note { id, anchor } = &link.target
                && id == source_id
            {
                let mut target = destination_id.to_owned();
                if let Some(anchor) = anchor {
                    target.push('#');
                    target.push_str(&anchors[anchor]);
                }
                body.replace_range(link.target_span.clone(), &target);
                *referrers.entry(entry.doc.id.clone()).or_default() += 1;
            }
        }
        body
    };
    let mut body = retarget(destination, &dst.parsed);
    let mut moved = retarget(source, &src.parsed);
    let mut signatures = facts(&dst.parsed, &body, 0..body.len());
    let mut moved_signatures = facts(&src.parsed, &moved, 0..moved.len());
    for (heading, signature) in src
        .parsed
        .headings
        .iter()
        .zip(&mut moved_signatures.headings)
    {
        if let Some(anchor) = &heading.anchor {
            let next = &anchors[&anchor.id];
            moved.replace_range(anchor.span.clone(), &format!("{{#{next}}}"));
            signature.anchor = Some(next.clone());
        }
    }
    signatures.extend(moved_signatures);
    if !moved.is_empty() {
        separate(&mut body);
    }
    let offset = body.len();
    body.push_str(&moved);
    verify(&body, &signatures)?;
    let mut others = BTreeMap::new();
    for entry in inventory.sources().filter(|e| {
        e.doc.id != source_id && e.doc.id != destination_id && e.doc.body().contains(source_id)
    }) {
        let parsed = Markdown::parse(entry.doc.body());
        let next = retarget(entry, &parsed);
        if next != entry.doc.body() {
            verify(&next, &facts(&parsed, &next, 0..next.len()))?;
            others.insert(entry.doc.id.clone(), next);
        }
    }
    Ok(MergeBodies {
        body,
        offset,
        anchors,
        referrers,
        others,
    })
}

pub(super) struct Changes<'a> {
    pub source: String,
    pub destination: String,
    pub others: Vec<(&'a Entry, String)>,
}

struct Text<'a> {
    body: &'a str,
    base: usize,
    parsed: Markdown,
}

impl<'a> Text<'a> {
    fn new(entry: Option<&'a Entry>) -> Result<Self, Error> {
        let body = entry.map_or("", |e| e.doc.body());
        let parsed = Markdown::parse(body);
        if parsed
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::DuplicateAnchor)
        {
            return Err(Error::conflict(
                "Resolve duplicate anchors before transferring",
            ));
        }
        Ok(Self {
            body,
            base: entry.map_or(0, |e| e.doc.body_range().start),
            parsed,
        })
    }

    fn section(&self, byte: usize) -> Result<(usize, &Heading), Error> {
        self.parsed
            .headings
            .iter()
            .enumerate()
            .find(|(_, h)| {
                h.section.is_some() && self.base + self.parsed.nodes[h.node].span.start == byte
            })
            .ok_or_else(|| Error::conflict("Choose the start byte of a document-level heading"))
    }

    fn range(&self, range: &TransferRange) -> Result<Span, Error> {
        match range {
            TransferRange::Section(at) => Ok(self.section(*at)?.1.section.clone().unwrap()),
            TransferRange::Selection(span) => {
                let invalid =
                    || Error::invalid(None, "Choose a nonempty UTF-8 selection within the body");
                let span = span.start.checked_sub(self.base).ok_or_else(invalid)?
                    ..span.end.checked_sub(self.base).ok_or_else(invalid)?;
                let map = SourceMap::new(self.body);
                if self
                    .body
                    .get(span.clone())
                    .is_none_or(|s| s.trim().is_empty())
                    || map.position(span.start).is_none()
                    || map.position(span.end).is_none()
                {
                    return Err(invalid());
                }
                Ok(span)
            }
        }
    }
}

pub(super) fn plan<'a>(
    inventory: &'a Inventory,
    source: &Entry,
    to: Option<&Entry>,
    action: &Transfer,
    choices: &mut Choices<'_>,
    preview: &mut TransferPreview,
) -> Result<Changes<'a>, Error> {
    let src = Text::new(Some(source))?;
    let dst = Text::new(to)?;
    let (cut, link, under) = match action {
        Transfer::Extract { range, link, .. } => (src.range(range)?, *link, None),
        Transfer::Refile {
            section,
            link,
            under,
            ..
        } => (src.range(&TransferRange::Section(*section))?, *link, *under),
        Transfer::Promote { .. } => unreachable!(),
    };
    preview.span = src.base + cut.start..src.base + cut.end;
    let refile = to.is_some();
    let (insert, delta, parent) = placement(&src, &dst, &cut, refile, under, preview)?;
    let moved = moving_headings(&src, &cut)?;
    let add_anchor = map_anchors(
        &moved,
        &cut,
        reserved_anchors(inventory, &preview.destination, &dst.parsed),
        choices,
        link,
        refile,
        preview,
    )?;

    let from = retarget(source, &src.parsed, preview).unwrap_or_else(|| src.body.to_owned());
    let destination = to
        .and_then(|e| retarget(e, &dst.parsed, preview))
        .unwrap_or_else(|| dst.body.to_owned());
    let mut others = vec![];
    if !preview.anchors.is_empty() {
        for entry in inventory.sources() {
            if entry.doc.id == preview.source || entry.doc.id == preview.destination {
                continue;
            }
            let parsed = Markdown::parse(entry.doc.body());
            if let Some(body) = retarget(entry, &parsed, preview) {
                let expected = facts(&parsed, &body, 0..body.len());
                verify(&body, &expected)?;
                others.push((entry, body));
            }
        }
        others.sort_by_key(|(e, _)| &e.doc.id);
    }

    let (from, text, passage) = cut_passage(&src, from, cut, &moved, delta, add_anchor, preview)?;
    let destination = insert_passage(&dst, destination, &text, passage, insert, parent, preview)?;
    preview.markdown = text;
    Ok(Changes {
        source: from,
        destination,
        others,
    })
}

fn placement(
    src: &Text<'_>,
    dst: &Text<'_>,
    cut: &Span,
    refile: bool,
    under: Option<usize>,
    preview: &mut TransferPreview,
) -> Result<(usize, i8, Option<usize>), Error> {
    let position = if refile {
        let index = src.parsed.section_at(cut.start, src.body.len()).unwrap();
        let depth = src.parsed.heading_level(index);
        if let Some(byte) = under {
            let (i, h) = dst.section(byte)?;
            preview.parent = Some(dst.parsed.heading_text(h, dst.body));
            preview.parent_byte = Some(byte);
            (
                h.section.as_ref().unwrap().end,
                (dst.parsed.heading_level(i) + 1) as i8 - depth as i8,
                Some(i),
            )
        } else {
            // At EOF the new root must not accidentally become a child.
            let level = dst
                .parsed
                .headings
                .iter()
                .enumerate()
                .rfind(|(_, h)| h.section.is_some() && h.parent_section.is_none())
                .map_or(depth, |(i, _)| dst.parsed.heading_level(i).min(depth));
            (dst.body.len(), level as i8 - depth as i8, None)
        }
    } else {
        (0, 0, None)
    };

    Ok(position)
}

fn moving_headings<'a>(src: &'a Text<'_>, cut: &Span) -> Result<Vec<&'a Heading>, Error> {
    for group in &src.parsed.footnotes {
        let inside = |i: usize| cut.contains(&src.parsed.nodes[i].span.start);
        if group
            .references
            .iter()
            .any(|&i| inside(i) != inside(group.definition))
        {
            return Err(Error::conflict(
                "Keep a footnote and its references together",
            ));
        }
    }
    let mut moved = Vec::new();
    for h in &src.parsed.headings {
        let node = &src.parsed.nodes[h.node].span;
        if node.start < cut.end && cut.start < node.end {
            if node.start < cut.start
                || node.end > cut.end && !src.body[cut.end..node.end].trim().is_empty()
            {
                return Err(Error::conflict("Selection cuts through a heading"));
            }
            moved.push(h);
        }
    }
    Ok(moved)
}

fn map_anchors(
    moved: &[&Heading],
    cut: &Span,
    mut reserved: BTreeSet<String>,
    choices: &mut Choices<'_>,
    link: bool,
    refile: bool,
    preview: &mut TransferPreview,
) -> Result<Option<(usize, String)>, Error> {
    // Reserve all free originals before drawing a replacement for any collision.
    let collisions = reserved.clone();
    reserved.extend(
        moved
            .iter()
            .filter_map(|h| h.anchor.as_ref().map(|a| a.id.clone())),
    );
    let mut fresh = || {
        let id = choices.choose(false, |s| reserved.contains(s))?;
        reserved.insert(id.clone());
        Ok::<_, Error>(id)
    };
    for h in moved {
        if let Some(anchor) = &h.anchor {
            let id = if collisions.contains(&anchor.id) {
                fresh()?
            } else {
                anchor.id.clone()
            };
            preview.anchors.insert(anchor.id.clone(), id);
        }
    }
    let mut add_anchor = None;
    if link {
        let target = if refile {
            let root = moved[0];
            let id = if let Some(a) = &root.anchor {
                preview.anchors[&a.id].clone()
            } else {
                if root.title.is_empty() {
                    return Err(Error::conflict(
                        "Give the heading a title before linking it",
                    ));
                }
                let id = fresh()?;
                add_anchor = Some((root.title.end - cut.start, id.clone()));
                id
            };
            format!("{}#{id}", preview.destination)
        } else {
            preview.destination.clone()
        };
        preview.source_link = Some(format!("[[{target}]]"));
    }

    Ok(add_anchor)
}

fn cut_passage(
    src: &Text<'_>,
    mut from: String,
    cut: Span,
    moved: &[&Heading],
    delta: i8,
    add_anchor: Option<(usize, String)>,
    preview: &TransferPreview,
) -> Result<(String, String, Facts), Error> {
    let mut expected = facts(&src.parsed, &from, 0..cut.start);
    let mut replacement = String::new();
    if let Some(link) = &preview.source_link {
        replacement.push_str(link);
        expected.links.push(link.clone());
        if from[cut.clone()].ends_with('\n') {
            replacement.push_str(if from[cut.clone()].ends_with("\r\n") {
                "\r\n"
            } else {
                "\n"
            });
        }
    }
    expected.extend(facts(&src.parsed, &from, cut.end..from.len()));
    let mut passage = facts(&src.parsed, &from, cut.clone());
    let mut text = from[cut.clone()].to_owned();
    for (heading, signature) in moved.iter().zip(&mut passage.headings) {
        if let Some(a) = &heading.anchor {
            let next = &preview.anchors[&a.id];
            text.replace_range(
                a.span.start - cut.start..a.span.end - cut.start,
                &format!("{{#{next}}}"),
            );
            signature.anchor = Some(next.clone());
        }
        if heading.section.is_some() {
            signature.level = signature.level.saturating_add_signed(delta);
        }
    }
    if let Some((at, id)) = add_anchor {
        text.insert_str(at, &format!(" {{#{id}}}"));
        passage.headings[0].anchor = Some(id);
    }
    if delta != 0 {
        text = Markdown::parse(&text)
            .change_depth(&text, &(0..text.len()), delta)
            .map_err(Error::conflict)?
            .source;
    }
    from.replace_range(cut, &replacement);
    verify(&from, &expected)?;
    Ok((from, text, passage))
}

fn insert_passage(
    dst: &Text<'_>,
    destination: String,
    text: &str,
    passage: Facts,
    insert: usize,
    parent: Option<usize>,
    preview: &mut TransferPreview,
) -> Result<String, Error> {
    let mut combined = facts(&dst.parsed, &destination, 0..insert);
    let root_index = combined.headings.len();
    combined.extend(passage);
    combined.extend(facts(&dst.parsed, &destination, insert..destination.len()));
    if preview.destination_digest.is_some() {
        let mut next = destination[..insert].to_owned();
        separate(&mut next);
        let start = next.len();
        preview.offset = start;
        next.push_str(text);
        if insert < destination.len() {
            separate(&mut next);
            next.push_str(&destination[insert..]);
        }
        let parsed = verify(&next, &combined)?;
        let root = &parsed.headings[root_index];
        if root.parent_section != parent || root.section.as_ref().is_none_or(|r| r.start != start) {
            return Err(Error::conflict(
                "Refile would change the intended parent section",
            ));
        }
        Ok(next)
    } else {
        verify(text, &combined)?;
        Ok(text.to_owned())
    }
}

fn separate(text: &mut String) {
    if text.is_empty() {
        return;
    }
    let ending = if text.contains("\r\n") { "\r\n" } else { "\n" };
    if !text.ends_with('\n') {
        text.push_str(ending);
    }
    if !text.ends_with("\n\n") && !text.ends_with("\n\r\n") {
        text.push_str(ending);
    }
}

fn reserved_anchors(inventory: &Inventory, target: &str, dst: &Markdown) -> BTreeSet<String> {
    let mut ids: BTreeSet<_> = dst
        .headings
        .iter()
        .filter_map(|h| h.anchor.as_ref().map(|a| a.id.clone()))
        .collect();
    let prefix = format!("{target}#");
    // A reference to an absent anchor must stay broken. A literal example
    // of the same syntax in code does not claim the anchor.
    let reserve_links = |parsed: Markdown, ids: &mut BTreeSet<String>| {
        for link in parsed.native_links {
            if let NativeTarget::Note {
                id,
                anchor: Some(anchor),
            } = link.target
                && id == target
            {
                ids.insert(anchor);
            }
        }
    };
    for entry in inventory
        .sources()
        .filter(|e| e.doc.body().contains(&prefix))
    {
        reserve_links(Markdown::parse(entry.doc.body()), &mut ids);
    }
    for bytes in &inventory.retained {
        if bytes.starts_with(b"---") || bytes.starts_with(b"\xef\xbb\xbf---") {
            if !bytes.windows(target.len()).any(|s| s == target.as_bytes()) {
                continue;
            }
            if let Ok(doc) = super::Document::parse(std::path::Path::new("revision"), bytes.clone())
            {
                let parsed = Markdown::parse(doc.body());
                if doc.id == target {
                    ids.extend(
                        parsed
                            .headings
                            .iter()
                            .filter_map(|h| h.anchor.as_ref().map(|a| a.id.clone())),
                    );
                }
                reserve_links(parsed, &mut ids);
            }
        }
    }
    ids
}

fn retarget(entry: &Entry, parsed: &Markdown, preview: &mut TransferPreview) -> Option<String> {
    let mut body = None;
    for link in &parsed.native_links {
        if let NativeTarget::Note {
            id,
            anchor: Some(anchor),
        } = &link.target
            && id == &preview.source
            && let Some(next) = preview.anchors.get(anchor)
        {
            body.get_or_insert_with(|| entry.doc.body().to_owned())
                .replace_range(
                    link.target_span.clone(),
                    &format!("{}#{next}", preview.destination),
                );
            *preview.referrers.entry(entry.doc.id.clone()).or_default() += 1;
        }
    }
    body
}

// Compare parsed semantics in source order. This also rejects moves across
// unclosed fences and split Markdown references whose definitions stay behind.
#[derive(PartialEq)]
struct HeadingFact {
    level: u8,
    title: String,
    anchor: Option<String>,
    independent: bool,
}

#[derive(Default, PartialEq)]
struct Facts {
    headings: Vec<HeadingFact>,
    links: Vec<String>,
    references: Vec<(String, String, String)>,
    definitions: Vec<(String, String, Option<String>)>,
}

impl Facts {
    fn extend(&mut self, other: Self) {
        self.headings.extend(other.headings);
        self.links.extend(other.links);
        self.references.extend(other.references);
        self.definitions.extend(other.definitions);
    }
}

fn facts(parsed: &Markdown, body: &str, span: Span) -> Facts {
    let mut result = Facts::default();
    for (i, h) in parsed.headings.iter().enumerate() {
        if span.contains(&parsed.nodes[h.node].span.start) {
            result.headings.push(HeadingFact {
                level: parsed.heading_level(i),
                title: body[h.title.clone()].into(),
                anchor: h.anchor.as_ref().map(|a| a.id.clone()),
                independent: h.section.is_some(),
            });
        }
    }
    for link in &parsed.native_links {
        if span.contains(&link.span.start) {
            result.links.push(body[link.span.clone()].into());
        }
    }
    for def in &parsed.reference_definitions {
        if span.contains(&def.span.start) {
            result.definitions.push((
                def.label.clone(),
                def.destination.clone(),
                def.title.clone(),
            ));
        }
    }
    for node in &parsed.nodes {
        if !span.contains(&node.span.start) {
            continue;
        }
        match &node.kind {
            NodeKind::Link {
                destination,
                title,
                reference,
            }
            | NodeKind::Image {
                destination,
                title,
                reference,
            } => result
                .references
                .push((destination.clone(), title.clone(), reference.clone())),
            NodeKind::FootnoteReference(label) => {
                result
                    .references
                    .push(("footnote".into(), label.clone(), String::new()))
            }
            NodeKind::FootnoteDefinition(label) => {
                result
                    .references
                    .push(("definition".into(), label.clone(), String::new()))
            }
            _ => (),
        }
    }
    result
}

fn verify(body: &str, expected: &Facts) -> Result<Markdown, Error> {
    let parsed = Markdown::parse(body);
    if facts(&parsed, body, 0..body.len()) != *expected
        || parsed.diagnostics.iter().any(|d| {
            matches!(
                d.kind,
                DiagnosticKind::DuplicateAnchor | DiagnosticKind::DuplicateFootnote
            )
        })
    {
        return Err(Error::conflict(
            "Transfer would reinterpret a heading, anchor or link. Check Markdown boundaries and definitions",
        ));
    }
    Ok(parsed)
}
