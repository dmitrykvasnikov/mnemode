use crate::{
    Error,
    domain::{name_key, valid_library_id, valid_short_id},
    format::note::PropertyType,
};
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    fmt,
    path::Path,
};

pub(crate) struct Companion {
    pub id: String,
    pub inbox_folder: String,
    pub inbox_note: String,
    pub templates_folder: String,
    pub template_folders: HashSet<String>,
    pub folders: BTreeMap<String, Folder>,
    pub property_types: BTreeMap<String, PropertyType>,
    pub bookmarks: HashSet<String>,
    pub retired: HashSet<String>,
    pub source: Vec<u8>,
}

pub(crate) struct Folder {
    pub parent: Option<String>,
    pub name: String,
    pub key: String,
    pub overview: Option<String>,
    pub default_template: Option<String>,
}

impl Companion {
    pub fn new_bytes(
        id: &str,
        inbox_folder: &str,
        templates_folder: &str,
        inbox_note: &str,
    ) -> Vec<u8> {
        let mut bytes = serde_json::to_vec_pretty(&json!({
            "format": 1,
            "library_id": id,
            "inbox_folder": inbox_folder,
            "inbox_note": inbox_note,
            "templates_folder": templates_folder,
            "folders": [
                {"id": inbox_folder, "parent": null, "name": "Inbox"},
                {"id": templates_folder, "parent": null, "name": "Templates"}
            ],
            "property_types": {},
            "searches": [],
            "bookmarks": [],
            "retired_notes": []
        }))
        .expect("the companion consists of JSON values");
        bytes.push(b'\n');
        bytes
    }

    pub fn parse(path: &Path, source: Vec<u8>) -> Result<Self, Error> {
        let invalid = |detail: &str| Error::invalid(Some(path), detail);
        let CheckedJson(doc) = serde_json::from_slice(&source).map_err(|error| {
            Error::invalid(Some(path), format!("invalid companion JSON: {error}"))
        })?;
        match doc["format"].as_u64() {
            Some(1) => (),
            Some(version) => {
                return Err(Error::UnsupportedFormat {
                    path: path.into(),
                    version,
                });
            }
            None => return Err(invalid("format must be an unsigned integer")),
        }
        let id = doc["library_id"]
            .as_str()
            .filter(|id| valid_library_id(id))
            .ok_or_else(|| invalid("invalid library_id"))?;
        let short = |record: &Value, key: &str| -> Result<String, Error> {
            record[key]
                .as_str()
                .filter(|id| valid_short_id(id))
                .map(str::to_owned)
                .ok_or_else(|| invalid(&format!("invalid {key} ID")))
        };
        let inbox_folder = short(&doc, "inbox_folder")?;
        let templates_folder = short(&doc, "templates_folder")?;
        let inbox_note = short(&doc, "inbox_note")?;
        let mut folders = BTreeMap::new();
        let mut names = HashSet::new();
        for folder in doc["folders"]
            .as_array()
            .ok_or_else(|| invalid("folders must be an array"))?
        {
            let folder_id = short(folder, "id")?;
            let parent = match folder.get("parent") {
                Some(Value::Null) => None,
                Some(Value::String(id)) if valid_short_id(id) => Some(id.as_str()),
                _ => return Err(invalid("folder parent must be an ID or null")),
            };
            let name = folder["name"]
                .as_str()
                .ok_or_else(|| invalid("missing folder name"))?;
            let key = name_key(name).map_err(invalid)?;
            if !names.insert((parent, key.clone())) || folders.contains_key(&folder_id) {
                return Err(invalid("duplicate folder ID or sibling name"));
            }
            let optional = |field| folder.get(field).map(|_| short(folder, field)).transpose();
            folders.insert(
                folder_id,
                Folder {
                    parent: parent.map(str::to_owned),
                    name: name.into(),
                    key,
                    overview: optional("overview")?,
                    default_template: optional("default_template")?,
                },
            );
        }
        if inbox_folder == templates_folder
            || folders
                .get(&inbox_folder)
                .is_none_or(|f| f.parent.is_some())
            || folders
                .get(&templates_folder)
                .is_none_or(|f| f.parent.is_some())
        {
            return Err(invalid("Inbox and Templates must be distinct root folders"));
        }
        let mut template_folders = HashSet::new();
        for folder in folders.keys() {
            let mut visited = HashSet::new();
            let mut current = Some(folder.as_str());
            while let Some(ancestor) = current {
                if !visited.insert(ancestor) {
                    return Err(invalid("folder parent cycle"));
                }
                if ancestor == templates_folder {
                    template_folders.insert(folder.clone());
                }
                current = folders
                    .get(ancestor)
                    .ok_or_else(|| invalid("missing parent folder"))?
                    .parent
                    .as_deref();
            }
        }
        let id_set = |field: &str| {
            let mut ids = HashSet::new();
            for entry in doc[field]
                .as_array()
                .ok_or_else(|| invalid(&format!("{field} must be an array")))?
            {
                let id = entry
                    .as_str()
                    .filter(|id| valid_short_id(id))
                    .ok_or_else(|| invalid(&format!("invalid ID in {field}")))?;
                if !ids.insert(id.to_owned()) {
                    return Err(invalid(&format!("duplicate ID in {field}")));
                }
            }
            Ok(ids)
        };
        let retired = id_set("retired_notes")?;
        let bookmarks = id_set("bookmarks")?;
        if !doc["searches"].is_array() {
            return Err(invalid("searches must be an array"));
        }
        let property_types = doc["property_types"]
            .as_object()
            .ok_or_else(|| invalid("property_types must be an object"))?
            .iter()
            .map(|(name, value)| {
                name_key(name)
                    .map_err(|detail| invalid(&format!("property_types.{name}: {detail}")))?;
                let kind = value
                    .as_str()
                    .ok_or_else(|| {
                        invalid(&format!("property_types.{name} must be a type string"))
                    })?
                    .parse()
                    .map_err(|detail| invalid(&format!("property_types.{name}: {detail}")))?;
                Ok((name.clone(), kind))
            })
            .collect::<Result<_, Error>>()?;
        Ok(Self {
            id: id.into(),
            inbox_folder,
            inbox_note,
            templates_folder,
            template_folders,
            folders,
            property_types,
            bookmarks,
            retired,
            source,
        })
    }
}

// serde_json::Value alone would discard earlier values for duplicate member names.
pub(crate) struct CheckedJson(pub Value);

impl<'de> Deserialize<'de> for CheckedJson {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(UniqueMembers).map(Self)
    }
}

struct UniqueMembers;

impl<'de> Visitor<'de> for UniqueMembers {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON with unique member names in each object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut entries = serde_json::Map::new();
        while let Some((key, CheckedJson(value))) = map.next_entry::<String, CheckedJson>()? {
            if entries.insert(key.clone(), value).is_some() {
                return Err(de::Error::custom(format!("duplicate member {key:?}")));
            }
        }
        Ok(Value::Object(entries))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(CheckedJson(value)) = seq.next_element()? {
            values.push(value);
        }
        Ok(Value::Array(values))
    }

    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Value, E> {
        Ok(value.into())
    }
    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Value, E> {
        Ok(value.into())
    }
    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Value, E> {
        Ok(value.into())
    }
    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Value, E> {
        Ok(value.into())
    }
    fn visit_str<E: de::Error>(self, value: &str) -> Result<Value, E> {
        Ok(value.into())
    }
    fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
}
mod edit;
pub(crate) use edit::CompanionDraft;
