use super::{
    Document, ExternalReference, PropertyType, decode_scalar, name_key, properties, quoted,
};
use crate::Error;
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
    References(&'a [ExternalReference]),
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
            Self::Related { .. } => "related",
            Self::References(_) => "references",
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
        match edit {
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
        let mut header = source_patch.unwrap_or_else(|| yaml.to_string());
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
        if self.untouched_metadata(field, expected_property.map(|(name, _)| name))
            != edited.untouched_metadata(field, expected_property.map(|(name, _)| name))
        {
            return Err(invalid("metadata edit would change untouched YAML fields"));
        }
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
        if self.source == edited.source {
            return Ok(None);
        }
        edited
            .edit(path, &self.title, self.body(), timestamp)
            .map(Some)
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
}

fn untouched_entries(mapping: &Mapping, field: &str) -> Vec<String> {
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
            (name != field).then(|| entry.to_string().trim_end_matches(['\r', '\n']).to_owned())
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
