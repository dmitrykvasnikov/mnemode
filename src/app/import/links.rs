use super::{ImportNote, ImportOptions, Input, is_markdown, local_path, parent, stem};
use crate::{
    Error,
    app::{Entry, Inventory},
    domain::{checksum, name_key, valid_short_id},
    format::{companion::Companion, note::valid_basename},
    markdown::{Markdown, NativeTarget, NodeKind, SourceEdit, SourceMap, Span, escape_link_text},
    store::Directory,
};
use rustix::fs::OFlags;
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::Path,
};

type Selection<'a> = BTreeMap<&'a str, (usize, String)>;

struct Patch {
    span: Span,
    text: String,
}

struct Asset {
    digest: String,
    name: String,
}

pub(super) struct LinkPlan<'a> {
    tree: &'a Directory,
    library: &'a Directory,
    inventory: &'a Inventory,
    companion: &'a Companion,
    options: &'a ImportOptions,
    details: &'a mut Vec<String>,
    patches: BTreeMap<String, Vec<Patch>>,
    anchors: BTreeMap<String, BTreeMap<usize, String>>,
    attachments: BTreeMap<String, BTreeMap<String, String>>,
    assets: BTreeMap<String, Option<Asset>>,
    installs: BTreeMap<String, Vec<u8>>,
    dangling: BTreeMap<String, String>,
}

impl<'a> LinkPlan<'a> {
    pub fn new(
        tree: &'a Directory,
        library: &'a Directory,
        inventory: &'a Inventory,
        companion: &'a Companion,
        options: &'a ImportOptions,
        details: &'a mut Vec<String>,
    ) -> Self {
        Self {
            tree,
            library,
            inventory,
            companion,
            options,
            details,
            patches: BTreeMap::new(),
            anchors: BTreeMap::new(),
            attachments: BTreeMap::new(),
            assets: BTreeMap::new(),
            installs: BTreeMap::new(),
            dangling: BTreeMap::new(),
        }
    }

    pub fn resolve(
        &mut self,
        inputs: &[Input<'_>],
        rows: &[ImportNote],
        selected: &Selection<'_>,
        duplicates: &BTreeMap<&str, &Entry>,
    ) -> Result<(), Error> {
        let catalog = Catalog::new(inputs);
        for input in inputs
            .iter()
            .filter(|input| selected.contains_key(input.path))
        {
            let spans = wiki_spans(input);
            for diagnostic in &input.markdown.diagnostics {
                if diagnostic.kind == crate::markdown::DiagnosticKind::MalformedNativeLink
                    && !spans.contains(&diagnostic.span)
                {
                    self.report(
                        input.path,
                        format!(
                            "Unsupported wiki syntax at body byte {} preserved",
                            diagnostic.span.start
                        ),
                    );
                }
            }
            for span in spans {
                self.wiki(input, span, &catalog, rows, selected, duplicates)?;
            }
            for node in &input.markdown.nodes {
                let raw = &input.metadata.body[node.span.clone()];
                match &node.kind {
                    NodeKind::Image { .. } if raw.starts_with("![[") && raw.ends_with("]]") => {
                        self.wiki(
                            input,
                            node.span.start + 1..node.span.end,
                            &catalog,
                            rows,
                            selected,
                            duplicates,
                        )?;
                    }
                    NodeKind::Image {
                        destination,
                        reference,
                        ..
                    }
                    | NodeKind::Link {
                        destination,
                        reference,
                        ..
                    } if reference.is_empty() => {
                        let at = raw.rfind("](").map(|at| node.span.start + at + 2);
                        self.markdown_asset(input, destination, &node.span, at)?;
                    }
                    _ => (),
                }
            }
            for definition in &input.markdown.reference_definitions {
                let raw = &input.metadata.body[definition.span.clone()];
                let at = raw.find("]:").map(|at| definition.span.start + at + 2);
                self.markdown_asset(input, &definition.destination, &definition.span, at)?;
            }
        }
        Ok(())
    }

    fn wiki(
        &mut self,
        input: &Input<'_>,
        span: Span,
        catalog: &Catalog<'_, '_>,
        rows: &[ImportNote],
        selected: &Selection<'_>,
        duplicates: &BTreeMap<&str, &Entry>,
    ) -> Result<(), Error> {
        let body = input.metadata.body;
        let raw = &body[span.clone()];
        let content = &raw[2..raw.len() - 2];
        if content.starts_with('?') {
            return Ok(());
        }
        if span.start > 0
            && body.as_bytes()[span.start - 1] == b'!'
            && !escaped(body, span.start - 1)
        {
            let (target, label) = split(content, '|');
            let target = unescape(target);
            let Some(path) = local_path(parent(input.path), &target) else {
                self.report(
                    input.path,
                    format!("Out-of-root or unsupported embed {raw:?} preserved"),
                );
                return Ok(());
            };
            if is_markdown(Path::new(&path)) || target.contains(['#', ':']) || !target.contains('.')
            {
                self.report(
                    input.path,
                    format!("Unsupported transclusion {raw:?} preserved"),
                );
                return Ok(());
            }
            if let Some(key) = self.asset(input.path, &path)? {
                let label = unescape(
                    label.unwrap_or(Path::new(&path).file_name().unwrap().to_str().unwrap()),
                );
                let label = label
                    .replace('\\', "\\\\")
                    .replace('[', "\\[")
                    .replace(']', "\\]");
                self.patch(
                    input.path,
                    span.start - 1..span.end,
                    format!("![{label}](../files/{key})"),
                );
            }
            return Ok(());
        }
        let native = input
            .markdown
            .native_links
            .iter()
            .find(|link| link.span == span);
        let native_id = native.and_then(|link| match &link.target {
            NativeTarget::Note { id, .. } => Some(id.as_str()),
            NativeTarget::Topic(_) => None,
        });
        let (target, label) = split(content, '|');
        let (target, heading) = split(target, '#');
        let target = unescape(target.trim());
        let native_candidates = native_id.and_then(|id| catalog.ids.get(id));
        let native_syntax =
            native_candidates.is_some() || native_id.is_some_and(|_| content.contains([':', '#']));
        let candidates = if native_syntax {
            native_candidates.cloned().unwrap_or_default()
        } else {
            catalog.candidates(input.path, &target)
        };
        let [candidate] = candidates.as_slice() else {
            let status = if candidates.is_empty() {
                if target.contains('/') && local_path(parent(input.path), &target).is_none() {
                    "Out-of-root"
                } else {
                    "Unresolved"
                }
            } else {
                "Ambiguous"
            };
            self.report(
                input.path,
                format!(
                    "{status} wiki link {raw:?}{}",
                    if candidates.is_empty() {
                        String::new()
                    } else {
                        format!(
                            " ({})",
                            candidates
                                .iter()
                                .map(|n| n.path)
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    }
                ),
            );
            return self.keep_unbound(input.path, catalog, native, rows);
        };
        let (id, title, target_body, duplicate) =
            if let Some((index, _)) = selected.get(candidate.path) {
                let target = rows[*index].destination.as_ref().unwrap();
                (
                    target.id.as_str(),
                    target.title.as_str(),
                    candidate.metadata.body,
                    false,
                )
            } else if let Some(entry) = duplicates.get(candidate.path) {
                (
                    entry.doc.id.as_str(),
                    entry.doc.title.as_str(),
                    entry.doc.body(),
                    true,
                )
            } else {
                self.report(
                    input.path,
                    format!("Wiki link to excluded or skipped source {raw:?} preserved"),
                );
                return self.keep_unbound(input.path, catalog, native, rows);
            };
        let fragment = if native_syntax {
            native.and_then(|link| match &link.target {
                NativeTarget::Note { anchor, .. } => anchor.as_deref(),
                _ => None,
            })
        } else {
            heading
        };
        let target_markdown = duplicate.then(|| Markdown::parse(target_body));
        let markdown = target_markdown.as_ref().unwrap_or(&candidate.markdown);
        let mut fallback = title.to_owned();
        let mut link_target = id.to_owned();
        if let Some(fragment) = fragment {
            let fragment = unescape(fragment);
            let headings = markdown
                .headings
                .iter()
                .filter(|heading| {
                    heading.anchor.as_ref().is_some_and(|a| a.id == fragment)
                        || (!native_syntax
                            && name_key(&markdown.heading_text(heading, target_body)).ok()
                                == name_key(&fragment).ok()
                            && !fragment.trim().is_empty())
                })
                .collect::<Vec<_>>();
            let [heading] = headings.as_slice() else {
                self.report(
                    input.path,
                    format!("Missing or ambiguous wiki heading in {raw:?} preserved"),
                );
                return self.keep_unbound(input.path, catalog, native, rows);
            };
            let anchor = if let Some(anchor) = &heading.anchor {
                if markdown
                    .headings
                    .iter()
                    .filter(|h| h.anchor.as_ref().is_some_and(|a| a.id == anchor.id))
                    .count()
                    != 1
                {
                    self.report(input.path, format!("Duplicate anchor in {raw:?} preserved"));
                    return self.keep_unbound(input.path, catalog, native, rows);
                }
                anchor.id.clone()
            } else if duplicate
                || markdown.diagnostics.iter().any(|d| {
                    d.kind == crate::markdown::DiagnosticKind::InvalidAnchor
                        && d.span.start < heading.title.end
                        && d.span.end > heading.title.start
                })
            {
                self.report(
                    input.path,
                    format!("Wiki heading needs a checked anchor in {raw:?}"),
                );
                return Ok(());
            } else {
                self.anchor(candidate.path, id, heading.title.end, target_body)?
            };
            link_target.push('#');
            link_target.push_str(&anchor);
            fallback = markdown.heading_text(heading, target_body);
        }
        if native_syntax {
            let link = native.unwrap();
            if body[link.target_span.clone()] != link_target {
                self.patch(input.path, link.target_span.clone(), link_target.clone());
            }
        } else {
            let (separator, text) = label.map_or((':', fallback), |label| ('|', unescape(label)));
            if text.trim().is_empty() || text.contains(['\n', '\r']) {
                self.report(
                    input.path,
                    format!("Unsupported wiki label {raw:?} preserved"),
                );
                return Ok(());
            }
            self.patch(
                input.path,
                span,
                format!("[[{link_target}{separator}{}]]", escape_link_text(&text)),
            );
        }
        self.report(
            input.path,
            format!("{raw:?} resolves to {} ({link_target})", candidate.path),
        );
        Ok(())
    }

    // A native-looking unresolved source token must not silently bind to an
    // unrelated note that happens to own the same ID in the destination.
    fn keep_unbound(
        &mut self,
        source: &str,
        catalog: &Catalog<'_, '_>,
        native: Option<&crate::markdown::NativeLink>,
        rows: &[ImportNote],
    ) -> Result<(), Error> {
        let Some(link) = native else { return Ok(()) };
        let NativeTarget::Note { id, .. } = &link.target else {
            return Ok(());
        };
        if !self.inventory.reserves(id, self.companion) {
            return Ok(());
        }
        let available = |candidate: &str| {
            !catalog.ids.contains_key(candidate)
                && !rows
                    .iter()
                    .any(|row| row.destination.as_ref().is_some_and(|d| d.id == candidate))
                && !self.dangling.values().any(|id| id == candidate)
                && !self.inventory.reserves(candidate, self.companion)
        };
        let replacement = if let Some(existing) = self.dangling.get(id) {
            existing.clone()
        } else {
            let fresh = (0..1024)
                .map(|seq| {
                    let key = checksum(
                        format!("{}\0dangling\0{id}\0{seq}", self.companion.id).as_bytes(),
                    );
                    format!("i{}", &key[..7])
                })
                .find(|candidate| valid_short_id(candidate) && available(candidate))
                .ok_or_else(|| Error::conflict("could not reserve unused link ID"))?;
            self.dangling.insert(id.clone(), fresh.clone());
            fresh
        };
        if link.label.is_none() {
            self.patch(
                source,
                link.target_span.end..link.target_span.end,
                format!(":{id}"),
            );
        }
        self.patch(
            source,
            link.target_span.start..link.target_span.start + id.len(),
            replacement.clone(),
        );
        self.report(
            source,
            format!("Unbound ID {id} mapped to {replacement} to avoid a destination collision"),
        );
        Ok(())
    }

    fn anchor(&mut self, path: &str, id: &str, at: usize, body: &str) -> Result<String, Error> {
        let anchors = self.anchors.entry(path.into()).or_default();
        if let Some(anchor) = anchors.get(&at) {
            return Ok(anchor.clone());
        }
        let anchor = (0..4096)
            .map(|i| format!("i{i:03x}"))
            .find(|anchor| {
                !body.contains(&format!("{{#{anchor}}}"))
                    && !anchors.values().any(|current| current == anchor)
                    && !body.contains(&format!("#{anchor}"))
                    && !self
                        .inventory
                        .reserves(&format!("{id}#{anchor}"), self.companion)
            })
            .ok_or_else(|| Error::conflict("could not allocate unused heading anchor"))?;
        anchors.insert(at, anchor.clone());
        self.patch(path, at..at, format!(" {{#{anchor}}}"));
        Ok(anchor)
    }

    fn markdown_asset(
        &mut self,
        input: &Input<'_>,
        destination: &str,
        original: &Span,
        start: Option<usize>,
    ) -> Result<(), Error> {
        if destination.is_empty()
            || destination.starts_with('#')
            || destination.starts_with("//")
            || destination
                .split('/')
                .next()
                .is_some_and(|p| p.contains(':'))
        {
            return Ok(());
        }
        let (path, suffix) = destination
            .split_once(['#', '?'])
            .map_or((destination, ""), |(path, _)| {
                (path, &destination[path.len()..])
            });
        let Some(path) =
            percent_decode(path).and_then(|path| local_path(parent(input.path), &path))
        else {
            self.report(
                input.path,
                format!("Out-of-root or unsupported local link {destination:?} preserved"),
            );
            return Ok(());
        };
        if is_markdown(Path::new(&path)) {
            self.report(input.path, format!("Relative Markdown link {destination:?} preserved. Use a wiki link for import resolution."));
            return Ok(());
        }
        let range = destination_span(input.metadata.body, destination, original, start);
        if self.options.assets.contains(&path) && (range.is_none() || !suffix.is_empty()) {
            self.report(
                input.path,
                format!("Unsupported asset destination syntax {destination:?} preserved"),
            );
            return Ok(());
        }
        if let Some(key) = self.asset(input.path, &path)? {
            self.patch(input.path, range.unwrap(), format!("../files/{key}"));
        }
        Ok(())
    }

    fn asset(&mut self, note: &str, path: &str) -> Result<Option<String>, Error> {
        if !self.assets.contains_key(path) {
            let selected = self.options.assets.contains(path);
            let result = read_asset(self.tree, path, selected);
            let item = match result {
                Err(error) => {
                    self.report(
                        note,
                        format!("Missing or inaccessible asset {path:?} ({error})"),
                    );
                    None
                }
                Ok(None) => {
                    self.report(
                        note,
                        format!("Asset available, excluded by selection: {path:?}"),
                    );
                    None
                }
                Ok(Some(bytes)) => {
                    let name = path.rsplit('/').next().unwrap();
                    if !valid_basename(name) {
                        self.report(note, format!("Unsupported asset name {path:?}"));
                        self.assets.insert(path.to_owned(), None);
                        return Ok(None);
                    }
                    let key = checksum(&bytes);
                    let status = match self.library.managed_locations(&key)? {
                        (true, false) => {
                            compare_asset(&self.library.child("files")?, &key, &bytes)?;
                            "reuse"
                        }
                        (false, true) => {
                            compare_asset(
                                &self.library.child("trash")?.child("files")?,
                                &key,
                                &bytes,
                            )?;
                            "restore from Trash"
                        }
                        (false, false) => {
                            if let Some(previous) = self.installs.get(&key) {
                                if *previous != bytes {
                                    return Err(Error::conflict(
                                        "different selected assets share a digest",
                                    ));
                                }
                            } else {
                                self.installs.insert(key.clone(), bytes);
                            }
                            "copy"
                        }
                        (true, true) => {
                            return Err(Error::conflict(format!(
                                "duplicate managed asset {key} in live storage and Trash"
                            )));
                        }
                    };
                    self.report(note, format!("Asset {path:?} → files/{key} ({status})"));
                    Some(Asset {
                        digest: key,
                        name: name.to_owned(),
                    })
                }
            };
            self.assets.insert(path.into(), item);
        }
        let item = self.assets[path].as_ref();
        if let Some(asset) = item {
            self.attachments
                .entry(note.into())
                .or_default()
                .entry(asset.digest.clone())
                .or_insert_with(|| asset.name.clone());
        }
        Ok(item.map(|asset| asset.digest.clone()))
    }

    fn patch(&mut self, path: &str, span: Span, text: String) {
        self.patches
            .entry(path.into())
            .or_default()
            .push(Patch { span, text });
    }

    fn report(&mut self, path: &str, detail: String) {
        self.details.push(format!("{path:?}: {detail}"));
    }

    pub fn note<'b>(
        &mut self,
        input: &Input<'b>,
    ) -> Result<(Cow<'b, str>, BTreeMap<String, String>), Error> {
        let mut patches = self.patches.remove(input.path).unwrap_or_default();
        patches.sort_by_key(|patch| (patch.span.start, patch.span.end));
        let mut combined: Vec<Patch> = Vec::new();
        for patch in patches {
            if let Some(previous) = combined.last_mut()
                && previous.span == patch.span
                && previous.span.is_empty()
            {
                previous.text.push_str(&patch.text);
            } else {
                combined.push(patch);
            }
        }
        let edits = combined
            .iter()
            .map(|patch| SourceEdit {
                span: patch.span.clone(),
                expected: &input.metadata.body[patch.span.clone()],
                replacement: &patch.text,
            })
            .collect::<Vec<_>>();
        let body = SourceMap::new(input.metadata.body)
            .apply(&edits)
            .map_err(|error| {
                Error::conflict(format!(
                    "overlapping import rewrites in {:?}: {error}",
                    input.path
                ))
            })?;
        if let Some(anchors) = self.anchors.get(input.path) {
            let parsed = Markdown::parse(&body);
            for anchor in anchors.values() {
                if parsed
                    .headings
                    .iter()
                    .filter(|h| h.anchor.as_ref().is_some_and(|a| a.id == *anchor))
                    .count()
                    != 1
                {
                    return Err(Error::conflict(format!(
                        "cannot install unambiguous heading anchor in {:?}",
                        input.path
                    )));
                }
            }
        }
        Ok((
            body,
            self.attachments.remove(input.path).unwrap_or_default(),
        ))
    }

    pub fn finish(self) -> BTreeMap<String, Vec<u8>> {
        for selected in &self.options.assets {
            if !self.assets.contains_key(selected) {
                self.details.push(format!(
                    "Asset selection {selected:?} has no supported reference in chosen notes"
                ));
            }
        }
        self.installs
    }
}

struct Catalog<'a, 'b> {
    by_path: BTreeMap<&'a str, &'a Input<'b>>,
    names: BTreeMap<String, Vec<&'a Input<'b>>>,
    ids: BTreeMap<&'a str, Vec<&'a Input<'b>>>,
}

impl<'a, 'b> Catalog<'a, 'b> {
    fn new(inputs: &'a [Input<'b>]) -> Self {
        let mut index = Self {
            by_path: BTreeMap::new(),
            names: BTreeMap::new(),
            ids: BTreeMap::new(),
        };
        for input in inputs {
            index.by_path.insert(input.path, input);
            let names = [Some(stem(input.path)), input.metadata.title.as_deref()]
                .into_iter()
                .flatten()
                .chain(input.metadata.aliases.iter().map(String::as_str));
            for key in names
                .filter_map(|name| name_key(name).ok())
                .collect::<BTreeSet<_>>()
            {
                index.names.entry(key).or_default().push(input);
            }
            if let Some(id) = input.metadata.id.as_deref() {
                index.ids.entry(id).or_default().push(input);
            }
        }
        index
    }

    fn candidates(&self, source: &str, target: &str) -> Vec<&'a Input<'b>> {
        if target.is_empty() {
            return vec![self.by_path[source]];
        }
        if !target.contains('/') {
            let title = if is_markdown(Path::new(target)) {
                stem(target)
            } else {
                target
            };
            return name_key(title)
                .ok()
                .and_then(|key| self.names.get(&key))
                .cloned()
                .unwrap_or_default();
        }
        let target_is_relative = target.starts_with("./") || target.starts_with("../");
        let roots = [Some(parent(source)), (!target_is_relative).then_some("")];
        let mut found = BTreeMap::new();
        for base in roots.into_iter().flatten() {
            if let Some(path) = local_path(base, target) {
                for candidate in [
                    path.clone(),
                    format!("{path}.md"),
                    format!("{path}.markdown"),
                ] {
                    if let Some(input) = self.by_path.get(candidate.as_str()) {
                        found.insert(input.path, *input);
                    }
                }
            }
        }
        found.into_values().collect()
    }
}

fn wiki_spans(input: &Input<'_>) -> Vec<Span> {
    let source = input.metadata.body;
    let mut spans = input
        .markdown
        .native_links
        .iter()
        .map(|link| link.span.clone())
        .collect::<Vec<_>>();
    spans.extend(
        input
            .markdown
            .diagnostics
            .iter()
            .filter(|d| d.kind == crate::markdown::DiagnosticKind::MalformedNativeLink)
            .filter_map(|d| {
                let raw = &source[d.span.clone()];
                let payload = raw.strip_prefix("[[")?.strip_suffix("]]")?;
                (!payload.is_empty() && !payload.contains(['[', ']', '\r', '\n']))
                    .then(|| d.span.clone())
            }),
    );
    spans.sort_by_key(|span| span.start);
    spans
}

fn escaped(source: &str, at: usize) -> bool {
    source.as_bytes()[..at]
        .iter()
        .rev()
        .take_while(|&&b| b == b'\\')
        .count()
        % 2
        != 0
}

fn split(text: &str, separator: char) -> (&str, Option<&str>) {
    text.char_indices()
        .find(|&(at, ch)| ch == separator && !escaped(text, at))
        .map_or((text, None), |(at, _)| (&text[..at], Some(&text[at + 1..])))
}

fn unescape(source: &str) -> String {
    let mut output = String::new();
    let mut chars = source.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\'
            && let Some(literal) = chars.next_if(|ch| "\\[]#:|?".contains(*ch))
        {
            output.push(literal);
        } else {
            output.push(ch);
        }
    }
    output
}

pub(in crate::app) fn destination_span(
    body: &str,
    destination: &str,
    original: &Span,
    start: Option<usize>,
) -> Option<Span> {
    let range = start.and_then(|start| {
        let raw = &body[start..original.end];
        let literal = raw.trim_start_matches([' ', '\t', '\r', '\n']);
        let offset = start + raw.len() - literal.len();
        if literal.starts_with('<')
            && literal[1..]
                .strip_prefix(destination)
                .is_some_and(|s| s.starts_with('>'))
        {
            return Some(offset + 1..offset + 1 + destination.len());
        }
        literal
            .strip_prefix(destination)
            .filter(|s| s.is_empty() || s.starts_with(|c: char| c.is_whitespace() || c == ')'))
            .map(|_| offset..offset + destination.len())
    });
    range.filter(|range| {
        let placeholder = "../files/mnemode-import-check";
        let mut probe = body[original.clone()].to_owned();
        probe.replace_range(
            range.start - original.start..range.end - original.start,
            placeholder,
        );
        let parsed = Markdown::parse(&probe);
        parsed.nodes.iter().any(|node| match &node.kind {
            NodeKind::Image { destination, .. } | NodeKind::Link { destination, .. } => {
                destination == placeholder
            }
            _ => false,
        }) || parsed
            .reference_definitions
            .iter()
            .any(|definition| definition.destination == placeholder)
    })
}

pub(in crate::app) fn percent_decode(path: &str) -> Option<String> {
    let mut output = Vec::new();
    let mut bytes = path.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = char::from(bytes.next()?).to_digit(16)?;
            let low = char::from(bytes.next()?).to_digit(16)?;
            output.push((high * 16 + low) as u8);
        } else {
            output.push(byte);
        }
    }
    String::from_utf8(output).ok()
}

pub(super) fn read_asset(
    root: &Directory,
    path: &str,
    selected: bool,
) -> Result<Option<Vec<u8>>, Error> {
    let mut parts = path.split('/');
    let name = parts.next_back().unwrap();
    let mut dir = root.child(".")?;
    for part in parts {
        dir = dir.child(part)?;
    }
    let (mut file, _) = dir.open_regular(name.as_ref(), OFlags::RDONLY)?;
    if selected {
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|e| crate::store::io_error("read selected asset", &dir.path.join(name), e))?;
        Ok(Some(bytes))
    } else {
        Ok(None)
    }
}

pub(super) fn compare_asset(dir: &Directory, key: &str, bytes: &[u8]) -> Result<(), Error> {
    if dir.read(key.as_ref())? != bytes {
        return Err(Error::conflict(format!(
            "managed asset {key} differs from selected source bytes"
        )));
    }
    Ok(())
}
