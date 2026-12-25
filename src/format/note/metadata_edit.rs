use super::{
    Attachment, Document, ExternalReference, PropertyType, decode_scalar, name_key, properties,
    quoted,
};
use crate::{Error, ReferenceField, ScalarType};
use serde_json::Value;
use std::{collections::BTreeMap, path::Path};
use yaml_edit::{Mapping, YamlFile, YamlNode};

pub(crate) enum MetadataEdit<'a> {
    Property {
        name: &'a str,
        value: Option<&'a Value>,
    },
    Aliases(&'a [String]),
    Description(Option<&'a str>),
    Related {
        id: &'a str,
        add: bool,
    },
    RelatedList(&'a [String]),
    References(&'a [ExternalReference]),
    Attach(&'a Attachment),
    Detach(usize),
    AddTag(&'a str),
    ChangeTag {
        index: usize,
        replacement: Option<&'a str>,
    },
}

impl MetadataEdit<'_> {
    fn field(&self) -> &'static str {
        match self {
            Self::Property { .. } => "properties",
            Self::Aliases(_) => "aliases",
            Self::Description(_) => "description",
            Self::Related { .. } | Self::RelatedList(_) => "related",
            Self::References(_) => "references",
            Self::Attach(_) | Self::Detach(_) => "attachments",
            Self::AddTag(_) | Self::ChangeTag { .. } => "tags",
        }
    }
}

impl Document {
    pub(crate) fn edit_metadata(
        &self,
        path: &Path,
        edit: MetadataEdit<'_>,
        types: &BTreeMap<String, PropertyType>,
        timestamp: &str,
    ) -> Result<Option<Self>, Error> {
        let invalid = |detail: &str| Error::invalid(Some(path), detail);
        let yaml = self.yaml();
        let mapping = yaml
            .documents()
            .next()
            .and_then(|doc| doc.as_mapping())
            .expect("validated note mapping");
        let meta = || self.metadata.clone().map_err(invalid);
        let field = edit.field();
        let mut source_patch = None;
        let mut expected_metadata = None;
        let mut expected_property = None;
        let mut expected_references = None;
        let mut expected_attachments = None;
        match edit {
            MetadataEdit::RelatedList(ids) => {
                let mut before = meta()?;
                if before.related == ids {
                    return Ok(None);
                }
                before.related = ids.to_vec();
                mapping.set(field, value_node(&json_literal(&serde_json::json!(ids))));
                expected_metadata = Some(before);
            }
            MetadataEdit::Property { name, value } => {
                let mut fields = mapping.get("properties");
                let existing = fields
                    .as_ref()
                    .and_then(|node| properties::fields(node).remove(name));
                if existing.is_none() && value.is_none() {
                    return Ok(None);
                }
                if !types.contains_key(name) {
                    return Err(invalid(&format!(
                        "properties.{name}: no library field definition"
                    )));
                }
                if fields.is_none() {
                    mapping.set("properties", value_node("{}"));
                    fields = mapping.get("properties");
                }
                let fields = fields
                    .as_ref()
                    .and_then(YamlNode::as_mapping)
                    .ok_or_else(|| invalid("cannot locate properties mapping"))?;
                if let Some(value) = value {
                    fields.set(name, value_node(&json_literal(value)));
                } else if fields.entries().count() == 1 {
                    mapping.set("properties", value_node("{}"));
                } else {
                    fields.remove(name);
                }
                expected_property = Some((name, value.is_some()));
            }
            MetadataEdit::Aliases(values) => {
                let mut before = meta()?;
                if before.aliases == values {
                    return Ok(None);
                }
                before.aliases = values.to_vec();
                let literal = format!(
                    "[{}]",
                    values
                        .iter()
                        .map(|value| quoted(value))
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                mapping.set("aliases", value_node(&literal));
                expected_metadata = Some(before);
            }
            MetadataEdit::Description(value) => {
                let mut before = meta()?;
                if before.description.as_deref() == value {
                    return Ok(None);
                }
                before.description = value.map(str::to_owned);
                if let Some(value) = value {
                    mapping.set("description", value_node(&quoted(value)));
                } else {
                    mapping.remove("description");
                }
                expected_metadata = Some(before);
            }
            MetadataEdit::Related { id, add } => {
                let mut before = meta()?;
                if add {
                    if before.related.iter().any(|entry| entry == id) {
                        return Ok(None);
                    }
                    before.related.push(id.to_owned());
                    if let Some(YamlNode::Sequence(values)) = mapping.get(field) {
                        values.push(value_node(&quoted(id)));
                    } else {
                        mapping.set(field, value_node(&format!("[{}]", quoted(id))));
                    }
                } else {
                    let Some(YamlNode::Sequence(values)) = mapping.get(field) else {
                        return Ok(None);
                    };
                    let matches: Vec<_> = before
                        .related
                        .iter()
                        .enumerate()
                        .filter_map(|(index, entry)| (entry == id).then_some(index))
                        .collect();
                    if matches.is_empty() {
                        return Ok(None);
                    }
                    before.related.retain(|entry| entry != id);
                    if before.related.is_empty() {
                        mapping.set(field, value_node("[]"));
                    } else {
                        for index in matches.into_iter().rev() {
                            values.remove(index);
                        }
                    }
                }
                expected_metadata = Some(before);
            }
            MetadataEdit::References(values) => {
                if self.references.as_deref() == Ok(values) {
                    return Ok(None);
                }
                let literal = json_literal(&serde_json::json!(values));
                mapping.set(field, value_node(&literal));
                expected_references = Some(values);
            }
            MetadataEdit::Detach(index) => {
                let Some(YamlNode::Sequence(entries)) = mapping.get(field) else {
                    return Err(invalid("cannot locate attachments"));
                };
                let mut expected = self.attachments.clone();
                let mut raw = attachment_values(mapping.get(field).as_ref());
                if index >= expected.len() || raw.len() != expected.len() {
                    return Err(invalid("cannot locate the selected attachment"));
                }
                expected.remove(index).map_err(|detail| invalid(&detail))?;
                raw.remove(index);
                if expected.is_empty() {
                    mapping.set(field, value_node("[]"));
                } else {
                    entries.remove(index);
                }
                expected_attachments = Some((expected, raw));
            }
            MetadataEdit::Attach(attachment) => {
                if self
                    .attachments
                    .iter()
                    .any(|entry| entry.as_ref() == Ok(attachment))
                {
                    return Ok(None);
                }
                let literal = json_literal(&serde_json::json!(attachment));
                let mut expected = self.attachments.clone();
                expected.push(Ok(attachment.clone()));
                let old_entries = attachment_values(mapping.get(field).as_ref());
                if let Some(YamlNode::Sequence(entries)) = mapping.get(field) {
                    entries.push(value_node(&literal));
                } else {
                    mapping.set(field, value_node(&format!("[{literal}]")));
                }
                expected_attachments = Some((expected, old_entries));
            }
            MetadataEdit::AddTag(tag) => {
                let mut before = meta()?;
                let key = name_key(tag).map_err(invalid)?;
                if before
                    .tags
                    .iter()
                    .any(|tag| name_key(tag).as_ref() == Ok(&key))
                {
                    return Ok(None);
                }
                before.tags.push(tag.to_owned());
                if let Some(YamlNode::Sequence(tags)) = mapping.get("tags") {
                    tags.push(value_node(&quoted(tag)));
                } else {
                    mapping.set("tags", value_node(&format!("[{}]", quoted(tag))));
                }
                expected_metadata = Some(before);
            }
            MetadataEdit::ChangeTag { index, replacement } => {
                let mut before = meta()?;
                let Some(YamlNode::Sequence(tags)) = mapping.get("tags") else {
                    return Err(invalid("cannot locate tags sequence"));
                };
                if let Some(value) = replacement {
                    before.tags[index] = value.to_owned();
                    let existing = tags
                        .get(index)
                        .ok_or_else(|| invalid("cannot locate tag"))?;
                    let span = existing.byte_range();
                    let raw = &self.source[self.header.start + span.start as usize
                        ..self.header.start + span.end as usize];
                    if raw.contains(['\n', '\r']) {
                        tags.set(index, value_node(&quoted(value)));
                    } else {
                        // Preserve the sequence's style and comment bytes around the changed scalar.
                        let mut header = self.source[self.header.clone()].to_owned();
                        header.replace_range(
                            span.start as usize
                                ..span.start as usize + raw.trim_end_matches([' ', '\t']).len(),
                            &quoted(value),
                        );
                        source_patch = Some(header);
                    }
                } else {
                    before.tags.remove(index);
                    tags.remove(index);
                }
                expected_metadata = Some(before);
            }
        }
        let edited = self.checked_metadata(
            path,
            source_patch.unwrap_or_else(|| yaml.to_string()),
            field,
            expected_property.map(|(name, _)| name),
        )?;
        if let Some(expected) = expected_metadata {
            let actual = edited.metadata.as_ref().map_err(|detail| invalid(detail))?;
            if actual != &expected {
                return Err(invalid("metadata edit failed round-trip validation"));
            }
        }
        if let Some((name, present)) = expected_property {
            let actual = edited.property_results(types, Some(name)).remove(name);
            if actual.is_some() != present {
                return Err(invalid("property edit failed round-trip validation"));
            }
            let before = self.property_results(types, Some(name)).remove(name);
            let actual = actual.transpose().map_err(|detail| invalid(&detail))?;
            if before.is_some_and(|before| before.ok() == actual && actual.is_some()) {
                return Ok(None);
            }
        }
        if let Some(values) = expected_references
            && edited.references.as_deref() != Ok(values)
        {
            return Err(invalid("references edit failed round-trip validation"));
        }
        if let Some((expected, raw_entries)) = expected_attachments {
            let (_, fields) = edited.metadata_fields();
            let actual_entries = attachment_values(fields.get(field));
            if expected != edited.attachments || !actual_entries.starts_with(&raw_entries) {
                return Err(invalid("attachment edit failed round-trip validation"));
            }
        }
        if self.source == edited.source {
            return Ok(None);
        }
        edited
            .edit(path, &self.title, self.body(), timestamp)
            .map(Some)
    }

    /// Patch one reviewed scalar or sequence element, then verify the complete
    /// ordered field. Repeated note IDs are valid in typed lists.
    pub(crate) fn repair_reference(
        &self,
        path: &Path,
        types: &BTreeMap<String, PropertyType>,
        field: &ReferenceField,
        old: &str,
        replacement: Option<&str>,
        timestamp: &str,
    ) -> Result<Self, Error> {
        let stale = || {
            Error::conflict(
                "reference field, type or recorded ID changed. Review Broken links again",
            )
        };
        let (key, name, index) = match field {
            ReferenceField::Related { index } => ("related", None, Some(*index)),
            ReferenceField::Property { name, index } => ("properties", Some(name.as_str()), *index),
        };
        let read_ids = |doc: &Self| -> Result<Vec<String>, Error> {
            let Some(name) = name else {
                return Ok(doc
                    .metadata
                    .as_ref()
                    .map_err(|detail| Error::invalid(Some(path), *detail))?
                    .related
                    .clone());
            };
            let kind = if index.is_some() {
                PropertyType::List(ScalarType::Note)
            } else {
                PropertyType::Scalar(ScalarType::Note)
            };
            if types.get(name) != Some(&kind) {
                return Err(stale());
            }
            let value = doc
                .property_results(types, Some(name))
                .remove(name)
                .and_then(Result::ok)
                .ok_or_else(stale)?;
            Ok(value.note_ids().map(str::to_owned).collect())
        };
        let mut ids = read_ids(self)?;
        let at = index.unwrap_or(0);
        if ids.get(at).map(String::as_str) != Some(old) {
            return Err(stale());
        }
        // Unset a scalar or keep an explicitly empty list through the normal property edit.
        if replacement.is_none()
            && ids.len() == 1
            && let Some(name) = name
        {
            let empty = Value::Array(Vec::new());
            let edit = MetadataEdit::Property {
                name,
                value: index.map(|_| &empty),
            };
            return self
                .edit_metadata(path, edit, types, timestamp)?
                .ok_or_else(stale);
        }

        let yaml = self.yaml();
        let mapping = yaml
            .documents()
            .next()
            .and_then(|doc| doc.as_mapping())
            .expect("validated note mapping");
        let node = mapping.get(key).ok_or_else(stale)?;
        let value = match name {
            Some(name) => properties::fields(&node).remove(name).ok_or_else(stale)?,
            None => node,
        };
        let header = if let Some(id) = replacement {
            if name.is_none() && (id == self.id || ids.iter().any(|other| other == id)) {
                return Err(Error::invalid(
                    Some(path),
                    "choose a distinct note not already in Related notes",
                ));
            }
            ids[at] = id.to_owned();
            let item = match index {
                Some(i) => value
                    .as_sequence()
                    .and_then(|seq| seq.get(i))
                    .ok_or_else(stale)?,
                None => value,
            };
            let range = item.byte_range();
            let mut header = self.source[self.header.clone()].to_owned();
            let start = range.start as usize;
            let raw = header.get(start..range.end as usize).ok_or_else(stale)?;
            let literal = raw.trim_end_matches([' ', '\t']);
            if literal.contains(['\n', '\r'])
                || item
                    .as_scalar()
                    .is_none_or(|s| s.value() != raw || s.is_block())
            {
                return Err(Error::invalid(
                    Some(path),
                    "cannot safely patch this reference scalar",
                ));
            }
            let end = start + literal.len();
            let replacement = if literal == old {
                id.to_owned()
            } else {
                quoted(id)
            };
            header.replace_range(start..end, &replacement);
            header
        } else {
            ids.remove(at);
            if ids.is_empty() {
                mapping.set(key, value_node("[]"));
            } else {
                value.as_sequence().ok_or_else(stale)?.remove(at);
            }
            yaml.to_string()
        };
        let edited = self.checked_metadata(path, header, key, name)?;
        if read_ids(&edited)? != ids {
            return Err(Error::invalid(
                Some(path),
                "reference edit failed round-trip validation",
            ));
        }
        edited.edit(path, &self.title, self.body(), timestamp)
    }

    fn checked_metadata(
        &self,
        path: &Path,
        mut header: String,
        field: &str,
        property: Option<&str>,
    ) -> Result<Self, Error> {
        let invalid = |detail: &str| Error::invalid(Some(path), detail);
        let old_header = &self.source[self.header.clone()];
        let line_end = if old_header
            .split_inclusive('\n')
            .all(|line| line.ends_with("\r\n"))
        {
            header = header.replace("\r\n", "\n").replace('\n', "\r\n");
            "\r\n"
        } else {
            "\n"
        };
        if !header.ends_with('\n') {
            header.push_str(line_end);
        }
        let mut proposed = self.source.clone();
        proposed.replace_range(self.header.clone(), &header);
        let edited = Self::parse(path, proposed.into_bytes())?;
        if edited.id != self.id
            || edited.title != self.title
            || edited.folder != self.folder
            || edited.created != self.created
            || edited.modified != self.modified
            || edited.body() != self.body()
        {
            return Err(invalid(
                "metadata edit changed the note identity, timestamps or body",
            ));
        }
        if self.untouched_metadata(field, property) != edited.untouched_metadata(field, property) {
            return Err(invalid("metadata edit would change untouched YAML fields"));
        }
        Ok(edited)
    }

    fn untouched_metadata(&self, field: &str, property: Option<&str>) -> Vec<String> {
        let yaml = self.yaml();
        let mapping = yaml
            .documents()
            .next()
            .and_then(|doc| doc.as_mapping())
            .expect("validated note mapping");
        let mut entries = untouched_entries(&mapping, field);
        if let Some(property) = property
            && let Some(YamlNode::Mapping(properties)) = mapping.get("properties")
        {
            entries.extend(untouched_entries(&properties, property));
        }
        entries
    }

    pub(crate) fn extension_fields(&self) -> BTreeMap<String, String> {
        let (_, fields) = self.metadata_fields();
        fields
            .into_iter()
            .filter(|(name, _)| {
                !matches!(
                    name.as_str(),
                    "id" | "title"
                        | "folder"
                        | "created"
                        | "modified"
                        | "tags"
                        | "aliases"
                        | "description"
                        | "properties"
                        | "related"
                        | "references"
                        | "attachments"
                )
            })
            .map(|(name, value)| (name, value.to_string().trim_end().to_owned()))
            .collect()
    }

    pub(crate) fn opaque_properties(
        &self,
        types: &BTreeMap<String, PropertyType>,
    ) -> BTreeMap<String, String> {
        let (_, fields) = self.metadata_fields();
        fields
            .get("properties")
            .into_iter()
            .flat_map(properties::fields)
            .filter(|(name, _)| !types.contains_key(name))
            .map(|(name, node)| (name, node.to_string().trim_end().to_owned()))
            .collect()
    }

    fn metadata_fields(&self) -> (Mapping, std::collections::HashMap<String, YamlNode>) {
        let mapping = self
            .yaml()
            .documents()
            .next()
            .and_then(|d| d.as_mapping())
            .expect("validated note mapping");
        let fields = super::mapping_fields(&mapping).expect("validated note fields");
        (mapping, fields)
    }

    pub(crate) fn merge_extensions(
        &self,
        path: &Path,
        source: &Self,
        fields_to_copy: &[String],
        properties_to_copy: &[String],
    ) -> Result<Self, Error> {
        let yaml = self.yaml();
        let mapping = yaml
            .documents()
            .next()
            .and_then(|d| d.as_mapping())
            .expect("validated note mapping");
        let target = super::mapping_fields(&mapping).expect("validated note fields");
        let (_, source_fields) = source.metadata_fields();
        let mut changed = fields_to_copy.to_vec();
        for field in fields_to_copy {
            mapping.set(field, source_fields[field].clone());
        }
        let mut expected_properties = target
            .get("properties")
            .map(properties::fields)
            .unwrap_or_default();
        if !properties_to_copy.is_empty() {
            let incoming = properties::fields(&source_fields["properties"]);
            if mapping.get("properties").is_none() {
                mapping.set("properties", value_node("{}"));
            }
            let node = mapping.get("properties").expect("present properties");
            let properties = node.as_mapping().expect("validated properties mapping");
            for name in properties_to_copy {
                properties.set(name, incoming[name].clone());
                expected_properties.insert(name.clone(), incoming[name].clone());
            }
            changed.push("properties".into());
        }
        let mut expected_attachments = attachment_values(target.get("attachments"));
        if let Some(YamlNode::Sequence(incoming)) = source_fields.get("attachments") {
            if let Some(YamlNode::Sequence(existing)) = mapping.get("attachments") {
                for item in incoming.values() {
                    let value = item.to_string().trim().to_owned();
                    if !expected_attachments.contains(&value) {
                        existing.push(item);
                        expected_attachments.push(value);
                    }
                }
            } else {
                mapping.set("attachments", source_fields["attachments"].clone());
                expected_attachments = attachment_values(source_fields.get("attachments"));
            }
            changed.push("attachments".into());
        }
        if changed.is_empty() {
            return Ok(self.clone());
        }
        let old_header = &self.source[self.header.clone()];
        let mut header = yaml.to_string();
        if old_header
            .split_inclusive('\n')
            .all(|line| line.ends_with("\r\n"))
        {
            header = header.replace("\r\n", "\n").replace('\n', "\r\n");
        }
        if !header.ends_with('\n') {
            header.push_str(if old_header.ends_with("\r\n") {
                "\r\n"
            } else {
                "\n"
            });
        }
        let mut proposed = self.source.clone();
        proposed.replace_range(self.header.clone(), &header);
        let edited = Self::parse(path, proposed.into_bytes())?;
        let (old_mapping, _) = self.metadata_fields();
        let (new_mapping, actual) = edited.metadata_fields();
        let unchanged = |mapping: &Mapping| {
            mapping
                .entries()
                .filter_map(|entry| {
                    let key = entry.key_node().and_then(|k| k.as_scalar().cloned())?;
                    (!changed.contains(&decode_scalar(&key))).then(|| entry.to_string())
                })
                .collect::<Vec<_>>()
        };
        let extensions = edited.extension_fields();
        let requested = source.extension_fields();
        let property_values = |fields: BTreeMap<String, YamlNode>| {
            fields
                .into_iter()
                .map(|(name, node)| (name, node.to_string().trim_end().to_owned()))
                .collect::<BTreeMap<_, _>>()
        };
        if self.body() != edited.body()
            || unchanged(&old_mapping) != unchanged(&new_mapping)
            || fields_to_copy
                .iter()
                .any(|key| extensions.get(key) != requested.get(key))
            || expected_attachments != attachment_values(actual.get("attachments"))
            || (!properties_to_copy.is_empty()
                && property_values(expected_properties)
                    != property_values(
                        actual
                            .get("properties")
                            .map(properties::fields)
                            .unwrap_or_default(),
                    ))
        {
            return Err(Error::conflict(
                "Cannot merge extension fields or attachments without changing authored YAML",
            ));
        }
        Ok(edited)
    }
}

fn attachment_values(node: Option<&YamlNode>) -> Vec<String> {
    match node {
        Some(YamlNode::Sequence(sequence)) => sequence
            .values()
            .map(|item| item.to_string().trim().to_owned())
            .collect(),
        _ => vec![],
    }
}

fn untouched_entries(mapping: &Mapping, field: &str) -> Vec<String> {
    let flow = mapping.to_string().trim_start().starts_with('{');
    mapping
        .entries()
        .filter_map(|entry| {
            let name = decode_scalar(
                entry
                    .key_node()
                    .and_then(|key| key.as_scalar().cloned())
                    .as_ref()
                    .expect("validated string key"),
            );
            (name != field).then(|| {
                // In a flow map the separator belongs to the preceding entry.
                // Adding or removing its neighbor can change just that suffix.
                let raw = entry.to_string();
                let text = raw.trim_end_matches(['\r', '\n']);
                if flow && let Some(value) = text.trim_end_matches([' ', '\t']).strip_suffix(',') {
                    return value.to_owned();
                }
                text.to_owned()
            })
        })
        .collect()
}

fn value_node(literal: &str) -> YamlNode {
    YamlFile::parse(&format!("value: {literal}\n"))
        .to_result()
        .expect("serialized literal is valid YAML")
        .documents()
        .next()
        .and_then(|doc| doc.as_mapping())
        .and_then(|mapping| mapping.get("value"))
        .expect("serialized value is present")
}

fn json_literal(value: &Value) -> String {
    match value {
        Value::String(value) => quoted(value),
        Value::Array(values) => format!(
            "[{}]",
            values
                .iter()
                .map(json_literal)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Object(members) => format!(
            "{{{}}}",
            members
                .iter()
                .map(|(key, value)| { format!("{}: {}", quoted(key), json_literal(value)) })
                .collect::<Vec<_>>()
                .join(", ")
        ),
        value => value.to_string(),
    }
}
