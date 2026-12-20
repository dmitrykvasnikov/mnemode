use super::{mapping_fields, scalar_string};
use serde::{Deserialize, Serialize};
use std::path::Path;
use yaml_edit::YamlNode;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Attachment {
    #[serde(flatten)]
    pub target: AttachmentTarget,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum AttachmentTarget {
    Managed { sha256: String, name: String },
    External { path: String },
}

impl AttachmentTarget {
    pub fn name(&self) -> &str {
        match self {
            Self::Managed { name, .. } => name,
            Self::External { path } => Path::new(path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(path),
        }
    }
}

pub(crate) fn valid_basename(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\0'])
}

pub(super) fn read(node: Option<&YamlNode>) -> Vec<Result<Attachment, String>> {
    let Some(YamlNode::Sequence(values)) = node else {
        return Vec::new();
    };
    values
        .values()
        .enumerate()
        .map(|(index, item)| {
            parse(item).map_err(|detail| format!("attachments[{index}]: {detail}"))
        })
        .collect()
}

fn parse(node: YamlNode) -> Result<Attachment, String> {
    let mapping = node.as_mapping().ok_or("expected an object")?;
    let fields = mapping_fields(mapping)?;
    let string = |field| fields.get(field).and_then(scalar_string);
    let optional = |field| {
        if fields.contains_key(field) {
            string(field)
                .map(Some)
                .ok_or_else(|| format!("{field} must be a string"))
        } else {
            Ok(None)
        }
    };
    let target = match string("kind").as_deref() {
        Some("managed") => AttachmentTarget::Managed {
            sha256: string("sha256")
                .filter(|value| super::valid_digest(value))
                .ok_or("expected a lowercase SHA-256 digest")?,
            name: string("name")
                .filter(|value| valid_basename(value))
                .ok_or("managed attachment name must be a basename")?,
        },
        Some("external") => AttachmentTarget::External {
            path: string("path")
                .filter(|value| Path::new(value).is_absolute() && !value.contains('\0'))
                .ok_or("external attachment path must be absolute")?,
        },
        _ => return Err("unknown attachment kind".into()),
    };
    Ok(Attachment {
        target,
        title: optional("title")?,
        description: optional("description")?,
    })
}
