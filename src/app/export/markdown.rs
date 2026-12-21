use crate::{
    Error,
    app::{
        Inventory,
        import::{
            links::{destination_span, percent_decode},
            local_path, parent,
        },
    },
    domain::valid_digest,
    format::note::{AttachmentTarget, Document, PropertyValue},
    markdown::{Markdown, NativeTarget, NodeKind, SourceEdit, SourceMap, Span},
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Projection<'a> {
    pub paths: BTreeMap<&'a str, String>,
    pub source_paths: BTreeMap<&'a str, &'a str>,
    ids_by_path: BTreeMap<&'a str, &'a str>,
    active: BTreeMap<&'a str, &'a Document>,
    trash: BTreeSet<&'a str>,
    anchors: BTreeMap<&'a str, BTreeMap<String, Option<String>>>,
    assets: &'a BTreeMap<&'a str, String>,
}

impl<'a> Projection<'a> {
    pub fn new(
        inventory: &'a Inventory,
        paths: BTreeMap<&'a str, String>,
        assets: &'a BTreeMap<&'a str, String>,
    ) -> Self {
        let active = inventory
            .active
            .iter()
            .map(|entry| (entry.doc.id.as_str(), &entry.doc))
            .collect::<BTreeMap<_, _>>();
        let source_paths = inventory
            .active
            .iter()
            .filter_map(|entry| Some((entry.doc.id.as_str(), entry.path.to_str()?)))
            .collect::<BTreeMap<_, _>>();
        let ids_by_path = source_paths.iter().map(|(id, path)| (*path, *id)).collect();
        let anchors = paths
            .keys()
            .map(|&id| {
                let body = active[id].body();
                let markdown = Markdown::parse(body);
                let mut anchors = BTreeMap::new();
                for heading in &markdown.headings {
                    if let Some(anchor) = &heading.anchor {
                        anchors
                            .entry(anchor.id.clone())
                            .and_modify(|label| *label = None)
                            .or_insert_with(|| Some(markdown.heading_text(heading, body)));
                    }
                }
                (id, anchors)
            })
            .collect();
        Self {
            paths,
            source_paths,
            ids_by_path,
            active,
            trash: inventory
                .trash
                .iter()
                .map(|entry| entry.doc.id.as_str())
                .collect(),
            anchors,
            assets,
        }
    }

    fn target(&self, id: &str, anchor: Option<&str>) -> Result<(&str, &str), &'static str> {
        if self.trash.contains(id) {
            return Err("target is in Trash");
        }
        let doc = self.active.get(id).ok_or("missing target")?;
        let path = self
            .paths
            .get(id)
            .ok_or("target is outside the export selection")?;
        let label = if let Some(anchor) = anchor {
            self.anchors[id]
                .get(anchor)
                .and_then(Option::as_deref)
                .ok_or("missing or duplicate section anchor")?
        } else {
            &doc.title
        };
        Ok((path, label))
    }

    pub fn note(
        &self,
        doc: &Document,
        portable: bool,
        properties: &BTreeMap<String, Result<PropertyValue, String>>,
        details: &mut Vec<String>,
    ) -> Result<Vec<u8>, Error> {
        let body = doc.body();
        let parsed = Markdown::parse(body);
        let source_path = self.source_paths.get(doc.id.as_str()).ok_or_else(|| {
            Error::invalid(None, format!("note {} has a non-UTF-8 source path", doc.id))
        })?;
        let path = &self.paths[doc.id.as_str()];
        let mut report = |message| details.push(format!("{path:?}: {message}"));
        let mut patches = Vec::new();
        for diagnostic in &parsed.diagnostics {
            report(format!(
                "{:?} at body byte {} kept for review",
                diagnostic.kind, diagnostic.span.start
            ));
        }
        if !parsed.highlights.is_empty() {
            report("Highlight syntax requires renderer support".into());
        }
        for link in &parsed.native_links {
            let NativeTarget::Note { id, anchor } = &link.target else {
                report(format!("Unresolved topic {:?}", &body[link.span.clone()]));
                continue;
            };
            match self.target(id, anchor.as_deref()) {
                Ok((target, live_label)) if portable => {
                    let label = link
                        .label
                        .as_ref()
                        .filter(|label| label.fixed)
                        .map_or(live_label, |label| label.text.as_str());
                    let label = if label.is_empty() { id } else { label };
                    let url = url_from(path, target, anchor.as_deref());
                    patches.push((link.span.clone(), markdown_link(label, &url)));
                }
                Ok(_) => (),
                Err(detail) => report(format!("{:?}: {detail}", &body[link.span.clone()])),
            }
        }
        if portable {
            for heading in &parsed.headings {
                if let Some(anchor) = &heading.anchor
                    && self.anchors[doc.id.as_str()][&anchor.id].is_some()
                {
                    patches.push((anchor.span.clone(), format!("<a id=\"{}\"></a>", anchor.id)));
                }
            }
        }

        for (destination, span, start) in markdown_destinations(body, &parsed) {
            let Some(local) = LocalLink::resolve(source_path, destination) else {
                if is_local(destination) {
                    report(format!(
                        "Unresolved local Markdown reference {destination:?}"
                    ));
                } else if (destination.starts_with('/') && !destination.starts_with("//"))
                    || destination
                        .get(..5)
                        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("file:"))
                {
                    report(format!("External file dependency {destination:?}"));
                }
                continue;
            };
            let target = if let Some(key) = local.asset() {
                self.assets.get(key).map(|path| path.as_str())
            } else {
                self.ids_by_path
                    .get(local.path.as_str())
                    .and_then(|id| self.paths.get(id))
                    .map(|path| path.as_str())
            };
            let Some(target) = target else {
                report(format!(
                    "Unavailable or excluded local Markdown reference {destination:?}"
                ));
                continue;
            };
            if !local.suffix.is_empty() && local.asset().is_none() {
                let verified = local.suffix.strip_prefix('#').is_some_and(|anchor| {
                    let id = self.ids_by_path[local.path.as_str()];
                    self.anchors[id].get(anchor).is_some_and(Option::is_some)
                });
                if !verified {
                    report(format!(
                        "Renderer-dependent Markdown destination suffix in {destination:?}"
                    ));
                }
            }
            if portable {
                if let Some(range) = destination_span(body, destination, &span, start) {
                    patches.push((
                        range,
                        format!("{}{}", url_from(path, target, None), local.suffix),
                    ));
                } else {
                    report(format!(
                        "Unsupported Markdown link syntax for {destination:?}"
                    ));
                }
            } else {
                report(format!(
                    "Markdown reference {destination:?} kept verbatim in original mode"
                ));
            }
        }

        let mut append = String::new();
        let related = match &doc.metadata {
            Ok(metadata) => metadata.related.as_slice(),
            Err(detail) => {
                report(format!("Unsupported note metadata: {detail}"));
                &[]
            }
        };
        let mut links = Vec::new();
        for id in related {
            match self.target(id, None) {
                Ok((target, label)) => {
                    links.push(markdown_link(label, &url_from(path, target, None)))
                }
                Err(detail) => report(format!("Related {id}: {detail}")),
            }
        }
        append_list(&mut append, "Related notes", links);
        let mut fields = Vec::new();
        for (name, value) in properties {
            let value = match value {
                Ok(value) => value,
                Err(detail) => {
                    report(format!("Property kept only in original Markdown: {detail}"));
                    continue;
                }
            };
            let targets = value
                .note_ids()
                .map(|id| match self.target(id, None) {
                    Ok((target, label)) => markdown_link(label, &url_from(path, target, None)),
                    Err(detail) => {
                        report(format!("Property {name:?} {id}: {detail}"));
                        id.to_owned()
                    }
                })
                .collect::<Vec<_>>();
            let value = if targets.is_empty() {
                escape_text(&value.edit_value().to_string())
            } else {
                targets.join(", ")
            };
            fields.push(format!("{} — {value}", escape_text(name)));
        }
        append_list(&mut append, "Properties", fields);
        let mut links = Vec::new();
        for attachment in &doc.attachments {
            match attachment {
                Ok(attachment) => match &attachment.target {
                    AttachmentTarget::Managed { sha256, name } => {
                        if let Some(target) = self.assets.get(sha256.as_str()) {
                            let label = attachment.title.as_deref().unwrap_or(name);
                            let mut link = markdown_link(label, &url_from(path, target, None));
                            if let Some(description) = &attachment.description {
                                link.push_str(" — ");
                                link.push_str(&escape_text(description));
                            }
                            links.push(link);
                        } else {
                            report(format!(
                                "Unavailable or excluded managed attachment {name:?} ({sha256})"
                            ));
                        }
                    }
                    AttachmentTarget::External { path } => {
                        report(format!("External attachment {path:?} left in place"))
                    }
                },
                Err(detail) => report(format!("Unsupported attachment: {detail}")),
            }
        }
        append_list(&mut append, "Attachments", links);
        match &doc.references {
            Ok(references) => append_list(
                &mut append,
                "References",
                references.iter().map(|reference| {
                    let mut citation = format!(
                        "{} — {}",
                        escape_text(&reference.title),
                        escape_text(&reference.url)
                    );
                    if let Some(comment) = &reference.comment {
                        citation.push_str(" — ");
                        citation.push_str(&escape_text(comment));
                    }
                    citation
                }),
            ),
            Err(detail) => report(format!("Unsupported external references: {detail}")),
        }
        if !portable {
            return Ok(doc.source.as_bytes().to_vec());
        }
        let body = apply_patches(body, &patches)?;
        let mut result = format!("# {}\n\n", escape_text(&doc.title));
        if let Ok(metadata) = &doc.metadata
            && let Some(description) = &metadata.description
        {
            result.push_str(&escape_text(description));
            result.push_str("\n\n");
        }
        if !append.is_empty() {
            result.push_str(append.trim_start_matches('\n'));
            result.push_str("\n---\n\n");
        }
        result.push_str(&body);
        Ok(result.into_bytes())
    }
}

fn append_list(out: &mut String, heading: &str, lines: impl IntoIterator<Item = String>) {
    let mut lines = lines.into_iter().peekable();
    if lines.peek().is_some() {
        out.push_str(&format!("\n\n## {heading}\n\n"));
        for line in lines {
            out.push_str(&format!("- {line}\n"));
        }
    }
}

pub(in crate::app) fn apply_patches<'a>(
    body: &'a str,
    patches: &[(Span, String)],
) -> Result<std::borrow::Cow<'a, str>, Error> {
    let edits = patches
        .iter()
        .map(|(span, replacement)| SourceEdit {
            span: span.clone(),
            replacement,
            expected: &body[span.clone()],
        })
        .collect::<Vec<_>>();
    SourceMap::new(body)
        .apply(&edits)
        .map_err(|error| Error::conflict(format!("cannot rewrite Markdown: {error}")))
}

pub(in crate::app) fn markdown_destinations<'a>(
    body: &'a str,
    parsed: &'a Markdown,
) -> impl Iterator<Item = (&'a str, Span, Option<usize>)> {
    let inline = parsed.nodes.iter().filter_map(move |node| {
        let destination = match &node.kind {
            NodeKind::Image {
                destination,
                reference,
                ..
            }
            | NodeKind::Link {
                destination,
                reference,
                ..
            } if reference.is_empty() => destination,
            _ => return None,
        };
        let at = body[node.span.clone()]
            .rfind("](")
            .map(|at| node.span.start + at + 2);
        Some((destination.as_str(), node.span.clone(), at))
    });
    let definitions = parsed.reference_definitions.iter().map(move |definition| {
        let at = body[definition.span.clone()]
            .find("]:")
            .map(|at| definition.span.start + at + 2);
        (definition.destination.as_str(), definition.span.clone(), at)
    });
    inline.chain(definitions)
}

pub(in crate::app) struct LocalLink<'a> {
    pub path: String,
    pub suffix: &'a str,
}

fn is_local(destination: &str) -> bool {
    !destination.is_empty()
        && !destination.starts_with(['#', '/'])
        && !destination
            .split('/')
            .next()
            .is_some_and(|part| part.contains(':'))
}

impl<'a> LocalLink<'a> {
    pub fn resolve(source: &str, destination: &'a str) -> Option<Self> {
        if !is_local(destination) {
            return None;
        }
        let end = destination.find(['#', '?']).unwrap_or(destination.len());
        let path = local_path(parent(source), &percent_decode(&destination[..end])?)?;
        Some(Self {
            path,
            suffix: &destination[end..],
        })
    }

    pub fn asset(&self) -> Option<&str> {
        self.path
            .strip_prefix("files/")
            .filter(|key| valid_digest(key))
    }
}

pub(in crate::app) fn url_from(source: &str, target: &str, anchor: Option<&str>) -> String {
    if source == target
        && let Some(anchor) = anchor
    {
        return format!("#{anchor}");
    }
    let from = parent(source)
        .split('/')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    let to = target.split('/').collect::<Vec<_>>();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut url = "../".repeat(from.len() - common);
    for byte in to[common..].join("/").bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') {
            url.push(char::from(byte));
        } else {
            use std::fmt::Write as _;
            write!(url, "%{byte:02X}").unwrap();
        }
    }
    if let Some(anchor) = anchor {
        url.push('#');
        url.push_str(anchor);
    }
    url
}

fn markdown_link(label: &str, url: &str) -> String {
    format!("[{}]({url})", escape_text(label))
}

fn escape_text(text: &str) -> String {
    let mut result = String::new();
    for ch in text.chars() {
        if ch.is_ascii_punctuation() {
            result.push('\\');
        }
        result.push(if ch.is_control() { ' ' } else { ch });
    }
    result
}
