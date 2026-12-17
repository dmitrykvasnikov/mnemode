use super::Companion;
use crate::Error;
use serde::de::IgnoredAny;
use serde_json::Value;
use std::ops::Range;

pub(crate) struct Member {
    pub name: String,
    span: Range<usize>,
    pub value: Range<usize>,
}

fn invalid() -> Error {
    Error::invalid(None, "cannot locate companion JSON edit spans")
}

fn skip_space(raw: &str, at: &mut usize) {
    *at += raw.as_bytes()[*at..]
        .iter()
        .take_while(|b| matches!(b, b' ' | b'\n' | b'\r' | b'\t'))
        .count();
}

fn take<'a>(raw: &'a str, at: &mut usize) -> Result<&'a str, Error> {
    skip_space(raw, at);
    let start = *at;
    let mut stream = serde_json::Deserializer::from_str(&raw[start..]).into_iter::<IgnoredAny>();
    stream.next().ok_or_else(invalid)?.map_err(|_| invalid())?;
    *at += stream.byte_offset();
    Ok(&raw[start..*at])
}

fn spans(raw: &str, object: bool) -> Result<Vec<Member>, Error> {
    let (open, close) = if object { (b'{', b'}') } else { (b'[', b']') };
    let mut at = 0;
    skip_space(raw, &mut at);
    if raw.as_bytes().get(at) != Some(&open) {
        return Err(invalid());
    }
    at += 1;
    skip_space(raw, &mut at);
    let mut members = Vec::new();
    while raw.as_bytes().get(at) != Some(&close) {
        let start = at;
        let name = if object {
            let name = serde_json::from_str(take(raw, &mut at)?).map_err(|_| invalid())?;
            skip_space(raw, &mut at);
            if raw.as_bytes().get(at) != Some(&b':') {
                return Err(invalid());
            }
            at += 1;
            name
        } else {
            String::new()
        };
        skip_space(raw, &mut at);
        let value_start = at;
        take(raw, &mut at)?;
        members.push(Member {
            name,
            span: start..at,
            value: value_start..at,
        });
        skip_space(raw, &mut at);
        match raw.as_bytes().get(at) {
            Some(b',') => {
                at += 1;
                skip_space(raw, &mut at);
            }
            Some(b) if *b == close => break,
            _ => return Err(invalid()),
        }
    }
    Ok(members)
}

pub(crate) fn object_spans(raw: &str) -> Result<Vec<Member>, Error> {
    spans(raw, true)
}

pub(crate) fn item_spans(raw: &str) -> Result<Vec<Range<usize>>, Error> {
    Ok(spans(raw, false)?.into_iter().map(|m| m.value).collect())
}

// Only known member values and necessary delimiters are changed. All
// other members retain their original bytes, including escaped keys.
pub(crate) fn replace_member(
    raw: &mut String,
    key: &str,
    value: Option<&Value>,
) -> Result<(), Error> {
    let fields = object_spans(raw)?;
    if let Some((index, member)) = fields.iter().enumerate().find(|(_, m)| m.name == key) {
        if let Some(value) = value {
            raw.replace_range(member.value.clone(), &value.to_string());
        } else {
            let range = match (fields.get(index + 1), index.checked_sub(1)) {
                (Some(next), _) => member.span.start..next.span.start,
                (None, Some(previous)) => fields[previous].span.end..member.span.end,
                (None, None) => member.span.clone(),
            };
            raw.replace_range(range, "");
        }
    } else if let Some(value) = value {
        let at = fields
            .last()
            .map_or_else(|| raw.find('{').expect("parsed object") + 1, |m| m.span.end);
        let comma = if fields.is_empty() { "" } else { "," };
        raw.insert_str(at, &format!("{comma} {}: {value}", Value::from(key)));
    }
    Ok(())
}

pub(crate) struct CompanionDraft(String);

impl CompanionDraft {
    pub(crate) fn new(companion: &Companion) -> Self {
        Self(String::from_utf8(companion.source.clone()).expect("validated UTF-8 companion"))
    }

    pub(crate) fn bytes(self) -> Vec<u8> {
        self.0.into_bytes()
    }

    pub(crate) fn capture_note(&mut self, id: Option<&str>) -> Result<(), Error> {
        replace_member(&mut self.0, "capture_note", id.map(Value::from).as_ref())
    }

    pub(crate) fn template_destination(
        &mut self,
        id: &str,
        folder: Option<&str>,
    ) -> Result<(), Error> {
        let value = folder.map(Value::from);
        if let Ok(span) = self.collection("template_destinations") {
            let mut record = self.0[span.clone()].to_owned();
            replace_member(&mut record, id, value.as_ref())?;
            self.0.replace_range(span, &record);
        } else if let Some(value) = value {
            let first = Value::Object([(id.into(), value)].into_iter().collect());
            replace_member(&mut self.0, "template_destinations", Some(&first))?;
        }
        Ok(())
    }

    pub(crate) fn define_property(&mut self, name: &str, kind: &str) -> Result<(), Error> {
        let span = self.collection("property_types")?;
        let mut definitions = self.0[span.clone()].to_owned();
        replace_member(&mut definitions, name, Some(&Value::from(kind)))?;
        self.0.replace_range(span, &definitions);
        Ok(())
    }

    fn collection(&self, name: &str) -> Result<std::ops::Range<usize>, Error> {
        object_spans(&self.0)?
            .into_iter()
            .find(|member| member.name == name)
            .map(|member| member.value)
            .ok_or_else(|| Error::invalid(None, format!("missing {name} collection")))
    }

    pub(crate) fn records(
        &self,
        name: &str,
    ) -> Result<Vec<(std::ops::Range<usize>, Value)>, Error> {
        let array = self.collection(name)?;
        item_spans(&self.0[array.clone()])?
            .into_iter()
            .map(|item| {
                let span = array.start + item.start..array.start + item.end;
                let value = serde_json::from_str(&self.0[span.clone()]).map_err(|error| {
                    Error::invalid(None, format!("invalid {name} record: {error}"))
                })?;
                Ok((span, value))
            })
            .collect()
    }

    pub(crate) fn edit_record(
        &mut self,
        name: &str,
        id: &str,
        fields: &[(&str, Option<Value>)],
    ) -> Result<(), Error> {
        let mut matches = self
            .records(name)?
            .into_iter()
            .filter(|(_, record)| record["id"] == id);
        let (span, _) = matches
            .next()
            .ok_or_else(|| Error::missing(format!("no {name} record with ID {id}")))?;
        if matches.next().is_some() {
            return Err(Error::conflict(format!(
                "duplicate {name} record with ID {id}"
            )));
        }
        let mut raw = self.0[span.clone()].to_owned();
        for (field, value) in fields {
            replace_member(&mut raw, field, value.as_ref())?;
        }
        self.0.replace_range(span, &raw);
        Ok(())
    }

    pub(crate) fn folder(
        &mut self,
        id: &str,
        fields: &[(&str, Option<Value>)],
    ) -> Result<(), Error> {
        self.edit_record("folders", id, fields)
    }

    pub(crate) fn append_folder(&mut self, folder: Value) -> Result<(), Error> {
        self.append_item("folders", &folder)
    }

    pub(crate) fn retire_notes(&mut self, ids: &[&str]) -> Result<(), Error> {
        for id in ids {
            self.append_item("retired_notes", &Value::from(*id))?;
        }
        Ok(())
    }

    pub(crate) fn append_item(&mut self, name: &str, item: &Value) -> Result<(), Error> {
        let array = self.collection(name)?;
        let items = item_spans(&self.0[array.clone()])?;
        let (at, comma) = items
            .last()
            .map_or((array.start + 1, ""), |last| (array.start + last.end, ","));
        self.0.insert_str(at, &format!("{comma}\n    {item}"));
        Ok(())
    }

    pub(crate) fn remove_folder(&mut self, id: &str) -> Result<(), Error> {
        self.remove_item("folders", |record| record["id"] == id)
    }

    pub(crate) fn remove_item(
        &mut self,
        collection: &str,
        matches: impl Fn(&Value) -> bool,
    ) -> Result<(), Error> {
        let records = self.records(collection)?;
        let (index, (span, _)) = records
            .iter()
            .enumerate()
            .find(|(_, (_, record))| matches(record))
            .ok_or_else(|| Error::missing(format!("no matching item in {collection}")))?;
        let range = match (records.get(index + 1), index.checked_sub(1)) {
            (Some((next, _)), _) => span.start..next.start,
            (None, Some(previous)) => records[previous].0.end..span.end,
            _ => span.clone(),
        };
        self.0.replace_range(range, "");
        Ok(())
    }
}
