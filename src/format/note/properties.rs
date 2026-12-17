use super::{decode_scalar, mapping_fields};
use crate::{domain::valid_short_id, markdown::SourceMap};
use iri_string::types::IriStr;
use serde::{Deserialize, Serialize};
use serde_json::Number;
use std::{collections::BTreeMap, fmt, str::FromStr};
use time::{Date, Month, OffsetDateTime, format_description::well_known::Rfc3339};
use yaml_edit::{SyntaxKind, YamlNode, lex};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScalarType {
    Text,
    Number,
    Boolean,
    Date,
    DateTime,
    Url,
    Note,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PropertyType {
    Scalar(ScalarType),
    List(ScalarType),
}

impl FromStr for PropertyType {
    type Err = &'static str;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        let scalar = |name| match name {
            "text" => Ok(ScalarType::Text),
            "number" => Ok(ScalarType::Number),
            "boolean" => Ok(ScalarType::Boolean),
            "date" => Ok(ScalarType::Date),
            "datetime" => Ok(ScalarType::DateTime),
            "url" => Ok(ScalarType::Url),
            "note" => Ok(ScalarType::Note),
            _ => Err("expected text, number, boolean, date, datetime, url, note or list<T>"),
        };
        match name
            .strip_prefix("list<")
            .and_then(|item| item.strip_suffix('>'))
        {
            Some(item) => scalar(item).map(Self::List),
            None => scalar(name).map(Self::Scalar),
        }
    }
}

impl fmt::Display for PropertyType {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Self::Scalar(scalar) | Self::List(scalar)) = self;
        let name = match scalar {
            ScalarType::Text => "text",
            ScalarType::Number => "number",
            ScalarType::Boolean => "boolean",
            ScalarType::Date => "date",
            ScalarType::DateTime => "datetime",
            ScalarType::Url => "url",
            ScalarType::Note => "note",
        };
        match self {
            Self::Scalar(_) => out.write_str(name),
            Self::List(_) => write!(out, "list<{name}>"),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "lowercase")]
pub enum PropertyValue {
    Text(String),
    Number(Number),
    Boolean(bool),
    Date(String),
    DateTime(String),
    Url(String),
    Note(String),
    List(Vec<PropertyValue>),
}

impl PropertyValue {
    /// Return the untagged JSON value accepted by the property edit operation.
    pub fn edit_value(&self) -> serde_json::Value {
        use serde_json::Value;
        match self {
            Self::Text(value)
            | Self::Date(value)
            | Self::DateTime(value)
            | Self::Url(value)
            | Self::Note(value) => Value::String(value.clone()),
            Self::Number(value) => Value::Number(value.clone()),
            Self::Boolean(value) => Value::Bool(*value),
            Self::List(values) => Value::Array(values.iter().map(Self::edit_value).collect()),
        }
    }

    pub(crate) fn note_ids(&self) -> impl Iterator<Item = &str> {
        let elements = match self {
            Self::List(values) => values.as_slice(),
            value => std::slice::from_ref(value),
        };
        elements.iter().filter_map(|value| match value {
            Self::Note(id) => Some(id.as_str()),
            _ => None,
        })
    }
}

pub(super) fn scalar_string(node: &YamlNode) -> Option<String> {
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
}

fn parse_scalar(node: &YamlNode, kind: ScalarType) -> Option<PropertyValue> {
    let scalar = node.as_scalar()?;
    let raw = scalar.value();
    let literal = raw.trim_end_matches([' ', '\t']);
    let quoted = literal.starts_with(['"', '\'']);
    Some(match kind {
        ScalarType::Text => PropertyValue::Text(scalar_string(node)?),
        ScalarType::Number => {
            if !literal
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e' | b'E'))
            {
                return None;
            }
            let number = literal
                .parse()
                .ok()
                .or_else(|| Number::from_f64(literal.parse().ok()?))?;
            PropertyValue::Number(number)
        }
        ScalarType::Boolean => PropertyValue::Boolean(match literal {
            "true" => true,
            "false" => false,
            _ => return None,
        }),
        ScalarType::Date => {
            let value = decode_scalar(scalar);
            if !quoted || !valid_date(&value) {
                return None;
            }
            PropertyValue::Date(value)
        }
        ScalarType::DateTime => {
            let value = decode_scalar(scalar);
            if !quoted || OffsetDateTime::parse(&value, &Rfc3339).is_err() {
                return None;
            }
            PropertyValue::DateTime(value)
        }
        ScalarType::Url => {
            let value = scalar_string(node)?;
            valid_url(&value).then_some(PropertyValue::Url(value))?
        }
        ScalarType::Note => {
            let value = scalar_string(node)?;
            if !valid_short_id(&value) {
                return None;
            }
            PropertyValue::Note(value)
        }
    })
}

fn valid_date(value: &str) -> bool {
    let [y1, y2, y3, y4, b'-', m1, m2, b'-', d1, d2] = value.as_bytes() else {
        return false;
    };
    if ![y1, y2, y3, y4, m1, m2, d1, d2]
        .into_iter()
        .all(u8::is_ascii_digit)
    {
        return false;
    }
    let year = value[..4].parse().expect("four decimal digits");
    let month = value[5..7].parse::<u8>().expect("two decimal digits");
    let day = value[8..].parse().expect("two decimal digits");
    Month::try_from(month).is_ok_and(|month| Date::from_calendar_date(year, month, day).is_ok())
}

pub(super) fn read_value(
    name: &str,
    node: &YamlNode,
    kind: Option<PropertyType>,
    source: &str,
    offset: usize,
) -> Result<PropertyValue, String> {
    let problem = |node: &YamlNode, item: Option<usize>, detail: String| {
        let byte = offset + node.byte_range().start as usize;
        let location = SourceMap::new(source).position(byte).map_or_else(
            || format!("byte {byte}"),
            |position| format!("line {}, column {}", position.line + 1, position.column + 1),
        );
        let index = item.map_or_else(String::new, |i| format!("[{i}]"));
        format!(
            "properties.{}{index} at {location}: {detail}",
            name.escape_debug()
        )
    };
    let Some(kind) = kind else {
        return Err(problem(node, None, "no library field definition".into()));
    };
    let error = |node: &YamlNode, item| problem(node, item, format!("expected {kind}"));
    match kind {
        PropertyType::Scalar(kind) => parse_scalar(node, kind).ok_or_else(|| error(node, None)),
        PropertyType::List(scalar) => {
            let sequence = node.as_sequence().ok_or_else(|| error(node, None))?;
            sequence
                .values()
                .enumerate()
                .map(|(index, item)| {
                    parse_scalar(&item, scalar).ok_or_else(|| error(&item, Some(index)))
                })
                .collect::<Result<_, _>>()
                .map(PropertyValue::List)
        }
    }
}

pub(super) fn fields(node: &YamlNode) -> BTreeMap<String, YamlNode> {
    let mapping = node.as_mapping().expect("parsed properties mapping");
    mapping_fields(mapping)
        .expect("validated property mapping")
        .into_iter()
        .collect()
}

pub(super) fn valid_url(value: &str) -> bool {
    let Ok(iri) = IriStr::new(value) else {
        return false;
    };
    !["http", "https", "ftp"]
        .iter()
        .any(|scheme| iri.scheme_str().eq_ignore_ascii_case(scheme))
        || iri
            .authority_components()
            .is_some_and(|authority| !authority.host().is_empty())
}
