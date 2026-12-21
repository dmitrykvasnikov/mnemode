use crate::{
    Error,
    domain::{name_key, valid_digest, valid_short_id},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    path::Path,
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use yaml_edit::{Mapping, SyntaxKind, YamlFile, YamlNode, lex};

mod attachment;
mod import;
pub(crate) use import::ImportSource;
mod metadata_edit;
pub(crate) use attachment::valid_basename;
pub use attachment::{Attachment, AttachmentTarget};
mod properties;
pub(crate) use metadata_edit::MetadataEdit;
use properties::scalar_string;
pub use properties::{PropertyType, PropertyValue, ScalarType};

#[derive(Clone)]
pub(crate) struct Document {
    pub id: String,
    pub title: String,
    pub folder: String,
    pub created: String,
    pub modified: String,
    pub title_key: String,
    pub source: String,
    pub attachments: Vec<Result<Attachment, String>>,
    pub references: Result<Vec<ExternalReference>, String>,
    pub metadata: Result<Metadata, &'static str>,
    // Unknown attachment syntax must block a future purge even if the
    // enclosing document can still be read and edited losslessly.
    pub managed: Result<Vec<String>, String>,
    body_start: usize,
    header: Range<usize>,
    id_span: Option<Range<usize>>,
    created_span: Option<Range<usize>>,
    title_span: Option<Range<usize>>,
    folder_span: Option<Range<usize>>,
    modified_span: Option<Range<usize>>,
    has_properties: bool,
    separator: &'static str,
}

/// Note metadata exposed to the projection. Property values retain their YAML
/// until library-defined property types can be applied.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Metadata {
    pub aliases: Vec<String>,
    pub tags: Vec<String>,
    pub description: Option<String>,
    pub related: Vec<String>,
    pub properties_yaml: Option<String>,
}

/// An authored external citation. The URL is treated as data.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalReference {
    pub url: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

impl ExternalReference {
    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        properties::valid_url(&self.url)
            .then_some(())
            .ok_or("expected an absolute URL")
    }

    fn read(node: YamlNode) -> Result<Self, String> {
        let mapping = node.as_mapping().ok_or("expected an object")?;
        let fields = mapping_fields(mapping)?;
        let string = |field| fields.get(field).and_then(scalar_string);
        let reference = Self {
            url: string("url").ok_or("url must be a string")?,
            title: string("title").ok_or("title must be a string")?,
            comment: if fields.contains_key("comment") {
                Some(string("comment").ok_or("comment must be a string")?)
            } else {
                None
            },
        };
        reference.validate()?;
        Ok(reference)
    }
}

fn read_references(node: Option<&YamlNode>) -> Result<Vec<ExternalReference>, String> {
    match node {
        Some(YamlNode::Sequence(values)) => values
            .values()
            .enumerate()
            .map(|(index, item)| {
                ExternalReference::read(item)
                    .map_err(|detail| format!("references[{index}]: {detail}"))
            })
            .collect(),
        None => Ok(Vec::new()),
        _ => unreachable!("validated references sequence"),
    }
}

impl Metadata {
    fn read(fields: &HashMap<String, YamlNode>) -> Result<Self, &'static str> {
        let list = |key| match fields.get(key) {
            Some(YamlNode::Sequence(values)) => {
                values.values().map(|node| scalar_string(&node)).collect()
            }
            None => Some(Vec::new()),
            _ => None,
        };
        let description = fields
            .get("description")
            .map(|node| scalar_string(node).ok_or("description must be a string"))
            .transpose()?;
        let related = list("related").ok_or("related must contain note IDs")?;
        if !related.iter().all(|id: &String| valid_short_id(id)) {
            return Err("related must contain full note IDs");
        }
        let aliases = list("aliases").ok_or("aliases must contain strings")?;
        let tags = list("tags").ok_or("tags must contain strings")?;
        if aliases.iter().any(|alias| name_key(alias).is_err()) {
            return Err("aliases must be nonempty, single-line names");
        }
        let mut keys = HashSet::new();
        for tag in &tags {
            let key = name_key(tag).map_err(|_| "tags must be nonempty, single-line names")?;
            if !keys.insert(key) {
                return Err("duplicate tags by comparison key");
            }
        }
        Ok(Self {
            aliases,
            tags,
            description,
            related,
            properties_yaml: fields.get("properties").map(ToString::to_string),
        })
    }
}

impl Document {
    pub fn parse(path: &Path, bytes: Vec<u8>) -> Result<Self, Error> {
        let invalid = |detail: &str| Error::invalid(Some(path), detail);
        let source = String::from_utf8(bytes).map_err(|error| {
            invalid(&format!(
                "note is not UTF-8 at byte {}",
                error.utf8_error().valid_up_to()
            ))
        })?;
        let (bom_len, after_bom) = if let Some(stripped) = source.strip_prefix('\u{feff}') {
            (3, stripped)
        } else {
            (0, source.as_str())
        };
        let open = if after_bom.starts_with("---\r\n") {
            "\r\n"
        } else if after_bom.starts_with("---\n") {
            "\n"
        } else {
            return Err(invalid("expected opening front matter delimiter"));
        };
        let header_start = bom_len + 3 + open.len();
        let mut header_end = header_start;
        let mut closing = None;
        for line in source[header_start..].split_inclusive('\n') {
            if matches!(line, "---" | "---\n" | "---\r\n") {
                closing = Some(line.len());
                break;
            }
            header_end += line.len();
        }
        let closing = closing.ok_or_else(|| invalid("missing closing front matter delimiter"))?;
        let header = &source[header_start..header_end];
        let fields = checked_header(header).map_err(|detail| {
            invalid(&format!(
                "{detail} in front matter bytes {header_start}..{header_end}"
            ))
        })?;
        for field in ["aliases", "tags", "related", "references", "attachments"] {
            if fields.get(field).is_some_and(|node| !node.is_sequence()) {
                return Err(invalid(&format!("{field} must be a YAML sequence")));
            }
        }
        if fields
            .get("properties")
            .is_some_and(|node| !node.is_mapping())
        {
            return Err(invalid("properties must be a YAML mapping"));
        }
        let scalar = |key| -> Result<(String, Option<Range<usize>>), Error> {
            let node = fields
                .get(key)
                .ok_or_else(|| invalid(&format!("missing {key} field")))?;
            let scalar = node
                .as_scalar()
                .ok_or_else(|| invalid(&format!("{key} must be a scalar")))?;
            let pos = node.byte_range();
            let raw = header
                .get(pos.start as usize..pos.end as usize)
                .ok_or_else(|| invalid(&format!("invalid byte range for {key}")))?;
            let literal = raw.trim_end_matches([' ', '\t']);
            if literal.is_empty() || scalar.value() != raw {
                return Err(invalid(&format!("cannot locate value for {key}")));
            }
            let value = decode_scalar(scalar);
            let start = header_start + pos.start as usize;
            let span = (!scalar.is_block() && !literal.contains(['\r', '\n']))
                .then_some(start..start + literal.len());
            Ok((value, span))
        };
        let (id, id_span) = scalar("id")?;
        let (folder, folder_span) = scalar("folder")?;
        if !valid_short_id(&id) || !valid_short_id(&folder) {
            return Err(invalid("invalid id or folder field"));
        }
        let (title, title_span) = scalar("title")?;
        let title_key = name_key(&title).map_err(invalid)?;
        let timestamp = |key| {
            let (value, span) = scalar(key)?;
            let quoted = span
                .as_ref()
                .is_some_and(|span| source[span.clone()].starts_with(['"', '\'']));
            if !quoted || OffsetDateTime::parse(&value, &Rfc3339).is_err() {
                return Err(invalid(&format!(
                    "{key} must be a quoted RFC 3339 timestamp"
                )));
            }
            Ok((value, span))
        };
        let (created, created_span) = timestamp("created")?;
        let (modified, modified_span) = timestamp("modified")?;
        Ok(Self {
            managed: managed_digests(fields.get("attachments")),
            attachments: attachment::read(fields.get("attachments")),
            references: read_references(fields.get("references")),
            metadata: Metadata::read(&fields),
            id,
            title,
            folder,
            created,
            modified,
            title_key,
            header: header_start..header_end,
            id_span,
            created_span,
            body_start: header_end + closing,
            title_span,
            folder_span,
            modified_span,
            has_properties: fields.contains_key("properties"),
            separator: if closing == 3 { open } else { "" },
            source,
        })
    }

    pub fn new_source(id: &str, title: &str, folder: &str, timestamp: &str, body: &str) -> Vec<u8> {
        format!(
            "---\nid: {id}\ntitle: {}\nfolder: {folder}\ncreated: {}\nmodified: {}\n---\n{body}",
            quoted(title),
            quoted(timestamp),
            quoted(timestamp)
        )
        .into_bytes()
    }

    pub fn body(&self) -> &str {
        &self.source[self.body_start..]
    }

    pub fn body_range(&self) -> Range<usize> {
        self.body_start..self.source.len()
    }

    fn yaml(&self) -> YamlFile {
        YamlFile::parse(&self.source[self.header.clone()])
            .to_result()
            .expect("validated note header")
    }

    pub fn typed_properties(
        &self,
        types: &BTreeMap<String, PropertyType>,
    ) -> BTreeMap<String, Result<PropertyValue, String>> {
        self.property_results(types, None)
    }

    pub fn property_results(
        &self,
        types: &BTreeMap<String, PropertyType>,
        only: Option<&str>,
    ) -> BTreeMap<String, Result<PropertyValue, String>> {
        if !self.has_properties {
            return BTreeMap::new();
        }
        let yaml = self.yaml();
        let mapping = yaml
            .documents()
            .next()
            .and_then(|doc| doc.as_mapping())
            .expect("validated note mapping");
        let Some(node) = mapping.get("properties") else {
            return BTreeMap::new();
        };
        properties::fields(&node)
            .into_iter()
            .filter(|(name, _)| only.is_none_or(|only| name == only))
            .map(|(name, node)| {
                let result = properties::read_value(
                    &name,
                    &node,
                    types.get(&name).copied(),
                    &self.source,
                    self.header.start,
                );
                (name, result)
            })
            .collect()
    }

    // History owns the metadata changes only when the rest of the header
    // matches the reviewed sides. Explicit title, folder and time edits have
    // their own checks and must not hide an external metadata edit.
    pub fn metadata_source(&self) -> String {
        let mut source = self.source[self.header.clone()].to_owned();
        let mut spans: Vec<_> = [&self.title_span, &self.folder_span, &self.modified_span]
            .into_iter()
            .flatten()
            .collect();
        spans.sort_by_key(|span| std::cmp::Reverse(span.start));
        for span in spans {
            source.replace_range(
                span.start - self.header.start..span.end - self.header.start,
                "",
            );
        }
        source
    }

    // A checkpoint is a private source image, without a new save timestamp.
    pub fn draft_source(&self, body: &str) -> String {
        let mut source = self.source[..self.body_start].to_owned();
        if !body.is_empty() {
            source.push_str(self.separator);
        }
        source.push_str(body);
        source
    }

    pub fn edit(
        &self,
        path: &Path,
        title: &str,
        body: &str,
        modified: &str,
    ) -> Result<Self, Error> {
        self.edit_in_folder(path, title, body, &self.folder, modified)
    }

    pub fn edit_in_folder(
        &self,
        path: &Path,
        title: &str,
        body: &str,
        folder: &str,
        modified: &str,
    ) -> Result<Self, Error> {
        self.rewrite(path, &self.id, title, body, folder, &self.created, modified)
    }

    pub fn copy_source(
        &self,
        path: &Path,
        id: &str,
        title: &str,
        body: &str,
        folder: &str,
        timestamp: &str,
    ) -> Result<Self, Error> {
        self.rewrite(path, id, title, body, folder, timestamp, timestamp)
    }

    pub(crate) fn transfer_origin(&self) -> Option<String> {
        let yaml = self.yaml();
        let mapping = yaml.documents().next()?.as_mapping()?;
        scalar_string(&mapping.get("transfer_origin")?).filter(|value| valid_digest(value))
    }

    pub(crate) fn transfer_copy(
        &self,
        path: &Path,
        id: &str,
        title: &str,
        body: &str,
        folder: &str,
        origin: &str,
    ) -> Result<Self, Error> {
        let copy = self.rewrite(path, id, title, body, folder, &self.created, &self.modified)?;
        let mut bytes = copy.source.clone();
        let fields =
            checked_header(&copy.source[copy.header.clone()]).expect("validated note header");
        if let Some(node) = fields.get("transfer_origin") {
            let at = node.byte_range();
            let span = copy.header.start + at.start as usize..copy.header.start + at.end as usize;
            let literal = &copy.source[span.clone()];
            let trimmed = literal.trim_end_matches([' ', '\t']);
            if node
                .as_scalar()
                .is_none_or(|value| value.is_block() || value.value() != literal)
                || trimmed.is_empty()
                || trimmed.contains(['\r', '\n'])
            {
                return Err(Error::invalid(
                    Some(path),
                    "cannot safely patch transfer_origin",
                ));
            }
            bytes.replace_range(span.start..span.start + trimmed.len(), &quoted(origin));
        } else {
            let newline = if copy.source[..copy.header.start].ends_with("\r\n") {
                "\r\n"
            } else {
                "\n"
            };
            bytes.insert_str(
                copy.header.start,
                &format!("transfer_origin: {}{newline}", quoted(origin)),
            );
        }
        let copy = Self::parse(path, bytes.into_bytes())?;
        if copy.transfer_origin().as_deref() != Some(origin) || copy.body() != body {
            return Err(Error::invalid(
                Some(path),
                "transferred note failed round-trip validation",
            ));
        }
        Ok(copy)
    }

    #[allow(clippy::too_many_arguments)]
    fn rewrite(
        &self,
        path: &Path,
        id: &str,
        title: &str,
        body: &str,
        folder: &str,
        created: &str,
        modified: &str,
    ) -> Result<Self, Error> {
        let needs_span = |field: &str| {
            Error::invalid(
                Some(path),
                format!("cannot safely patch the {field} scalar"),
            )
        };
        let mut patches = vec![(
            self.modified_span
                .clone()
                .ok_or_else(|| needs_span("modified"))?,
            quoted(modified),
        )];
        if id != self.id {
            patches.push((
                self.id_span.clone().ok_or_else(|| needs_span("id"))?,
                id.into(),
            ));
            patches.push((
                self.created_span
                    .clone()
                    .ok_or_else(|| needs_span("created"))?,
                quoted(created),
            ));
        }
        if title != self.title {
            patches.push((
                self.title_span.clone().ok_or_else(|| needs_span("title"))?,
                quoted(title),
            ));
        }
        if folder != self.folder {
            patches.push((
                self.folder_span
                    .clone()
                    .ok_or_else(|| needs_span("folder"))?,
                folder.into(),
            ));
        }
        patches.sort_by_key(|(span, _)| span.start);
        let mut edited = String::new();
        let mut copied = 0;
        for (span, value) in patches {
            edited.push_str(&self.source[copied..span.start]);
            edited.push_str(&value);
            copied = span.end;
        }
        edited.push_str(&self.source[copied..self.body_start]);
        if !body.is_empty() {
            edited.push_str(self.separator);
        }
        edited.push_str(body);

        let parsed = Self::parse(path, edited.into_bytes())?;
        if parsed.id != id
            || parsed.folder != folder
            || parsed.created != created
            || parsed.title != title
            || parsed.modified != modified
            || parsed.body() != body
        {
            return Err(Error::invalid(
                Some(path),
                "edited note failed round-trip validation",
            ));
        }
        Ok(parsed)
    }
}

fn managed_digests(node: Option<&YamlNode>) -> Result<Vec<String>, String> {
    let mut pins = Vec::new();
    let Some(YamlNode::Sequence(items)) = node else {
        return Ok(pins);
    };
    for item in items.values() {
        let YamlNode::Mapping(mapping) = item else {
            return Err("invalid attachment entry".into());
        };
        let fields = mapping_fields(&mapping)?;
        let field = |key| {
            fields
                .get(key)
                .and_then(|v| v.as_scalar())
                .map(decode_scalar)
        };
        match field("kind").as_deref() {
            Some("external") => (),
            Some("managed") => pins.push(
                field("sha256")
                    .filter(|s| valid_digest(s))
                    .ok_or("invalid managed attachment digest")?,
            ),
            _ => return Err("unknown attachment kind".into()),
        }
    }
    Ok(pins)
}

fn checked_header(header: &str) -> Result<HashMap<String, YamlNode>, String> {
    if u32::try_from(header.len()).is_err() {
        return Err("front matter is too large".into());
    }
    let mut offset = 0;
    for (kind, token) in lex(header) {
        if matches!(
            kind,
            SyntaxKind::ANCHOR
                | SyntaxKind::REFERENCE
                | SyntaxKind::MERGE_KEY
                | SyntaxKind::DIRECTIVE
                | SyntaxKind::TAG
                | SyntaxKind::DOC_START
                | SyntaxKind::DOC_END
                | SyntaxKind::UNTERMINATED_STRING
        ) || (kind == SyntaxKind::STRING
            && token.starts_with('"')
            && !valid_quoted_escapes(token))
        {
            return Err(format!(
                "unsupported or malformed YAML at header offset {offset}"
            ));
        }
        offset += token.len();
    }
    let yaml = YamlFile::parse(header)
        .to_result()
        .map_err(|error| error.to_string())?;
    if yaml.to_string() != header {
        return Err("YAML parser did not retain the complete header".into());
    }
    let mut documents = yaml.documents();
    let mapping = documents
        .next()
        .and_then(|doc| doc.as_mapping())
        .ok_or("front matter must be a YAML mapping")?;
    if documents.next().is_some() {
        return Err("expected one YAML mapping".into());
    }
    mapping_fields(&mapping)
}

fn mapping_fields(mapping: &Mapping) -> Result<HashMap<String, YamlNode>, String> {
    let mut fields = HashMap::new();
    for entry in mapping.entries() {
        let key = entry
            .key_node()
            .and_then(|node| {
                let scalar = node.as_scalar()?;
                let raw = scalar.value();
                let non_string = matches!(
                    lex(raw.trim()).as_slice(),
                    [(
                        SyntaxKind::BOOL | SyntaxKind::INT | SyntaxKind::FLOAT | SyntaxKind::NULL,
                        _
                    )]
                );
                (!non_string).then(|| decode_scalar(scalar))
            })
            .ok_or("YAML keys must be strings")?;
        let value = entry.value_node().ok_or("invalid YAML mapping value")?;
        if fields.contains_key(&key) {
            return Err(format!("duplicate YAML key {key:?}"));
        }
        validate_value(&value)?;
        fields.insert(key, value);
    }
    Ok(fields)
}

fn validate_value(node: &YamlNode) -> Result<(), String> {
    match node {
        YamlNode::Mapping(mapping) => {
            mapping_fields(mapping)?;
        }
        YamlNode::Sequence(sequence) => {
            for item in sequence.values() {
                validate_value(&item)?;
            }
        }
        YamlNode::Scalar(_) => (),
        _ => return Err("unsupported YAML value".into()),
    }
    Ok(())
}

fn decode_scalar(scalar: &yaml_edit::Scalar) -> String {
    let raw = scalar.value();
    if raw.starts_with('"')
        && let Ok(value) = serde_json::from_str::<String>(&raw)
    {
        return value;
    }
    scalar.as_string()
}

// yaml-edit intentionally treats unknown escapes as literal text. Reject them
// here so a tolerant read cannot authorize rewriting a malformed document.
fn valid_quoted_escapes(token: &str) -> bool {
    let Some(content) = token.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return false;
    };
    let mut chars = content.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            continue;
        }
        let digits = match chars.next() {
            Some('x') => 2,
            Some('u') => 4,
            Some('U') => 8,
            Some(
                '0' | 'a' | 'b' | 't' | 'n' | 'v' | 'f' | 'r' | 'e' | ' ' | '"' | '/' | '\\' | 'N'
                | '_' | 'L' | 'P' | '\t' | '\n' | '\r',
            ) => continue,
            _ => return false,
        };
        let mut code = 0;
        for _ in 0..digits {
            let Some(digit) = chars.next().and_then(|c| c.to_digit(16)) else {
                return false;
            };
            code = code * 16 + digit;
        }
        if char::from_u32(code).is_none() {
            return false;
        }
    }
    true
}

fn quoted(value: &str) -> String {
    // JSON leaves some characters literal that YAML treats as breaks or rejects.
    let encoded = serde_json::to_string(value).expect("a string is JSON serializable");
    let mut quoted = String::with_capacity(encoded.len());
    for ch in encoded.chars() {
        if matches!(
            ch,
            '\u{007f}'..='\u{009f}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}'
        ) {
            use std::fmt::Write;
            write!(quoted, "\\u{:04x}", ch as u32).unwrap();
        } else {
            quoted.push(ch);
        }
    }
    quoted
}
