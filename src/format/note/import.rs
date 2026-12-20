use super::{Document, YamlNode, checked_header, quoted, scalar_string};
use crate::domain::{name_key, valid_short_id};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(crate) struct ImportSource<'a> {
    pub title: Option<String>,
    pub id: Option<String>,
    pub folder: Option<String>,
    pub aliases: Vec<String>,
    pub body: &'a str,
    pub opaque_body: bool,
    pub issues: Vec<String>,
    raw_header: Option<&'a str>,
    metadata: BTreeMap<&'static str, String>,
}

impl<'a> ImportSource<'a> {
    pub fn read(source: &'a str) -> Self {
        let input = source.strip_prefix('\u{feff}').unwrap_or(source);
        let mut result = Self {
            body: source,
            ..Self::default()
        };
        let Some((opening, rest)) = input.split_once('\n') else {
            return result;
        };
        if !matches!(opening, "---" | "---\r") {
            return result;
        }
        let mut end = 0;
        for line in rest.split_inclusive('\n') {
            if matches!(
                line,
                "---" | "---\n" | "---\r\n" | "..." | "...\n" | "...\r\n"
            ) {
                result.body = &rest[end + line.len()..];
                result.raw_header = Some(&source[..source.len() - result.body.len()]);
                result.read_header(&rest[..end]);
                return result;
            }
            end += line.len();
        }
        result.opaque_body = true;
        result.issues.push(
            "Opening YAML delimiter has no closing delimiter. Kept the entire source as Markdown."
                .into(),
        );
        result
    }

    fn read_header(&mut self, header: &str) {
        let fields = match checked_header(header) {
            Ok(fields) => fields,
            Err(error) => {
                self.issues.push(format!("Malformed or unsupported front matter preserved verbatim in imported_front_matter ({error})"));
                return;
            }
        };
        for (field, slot) in [
            ("title", &mut self.title),
            ("folder", &mut self.folder),
            ("id", &mut self.id),
        ] {
            if let Some(node) = fields.get(field) {
                *slot = scalar_string(node).filter(|value| {
                    if field == "id" {
                        valid_short_id(value)
                    } else {
                        name_key(value).is_ok()
                    }
                });
                if slot.is_none() {
                    self.issues.push(format!(
                        "Unsupported {field} preserved in imported_front_matter"
                    ));
                }
            }
        }
        for field in ["aliases", "tags"] {
            let Some(node) = fields.get(field) else {
                continue;
            };
            let mut keys = BTreeSet::new();
            let strings: Option<Vec<_>> = match node {
                YamlNode::Sequence(values) => values
                    .values()
                    .map(|value| {
                        let text = scalar_string(&value)?;
                        let key = name_key(&text).ok()?;
                        keys.insert(key).then_some(text)
                    })
                    .collect(),
                _ => None,
            };
            if let Some(strings) = strings {
                let values = strings
                    .iter()
                    .map(|s| quoted(s))
                    .collect::<Vec<_>>()
                    .join(", ");
                self.metadata.insert(field, format!("[{values}]"));
                if field == "aliases" {
                    self.aliases = strings;
                }
            } else {
                self.issues.push(format!(
                    "Unsupported {field} preserved in imported_front_matter"
                ));
            }
        }
        if let Some(node) = fields.get("description") {
            if let Some(description) = scalar_string(node) {
                self.metadata.insert("description", quoted(&description));
            } else {
                self.issues
                    .push("Unsupported description preserved in imported_front_matter".into());
            }
        }
        let mut archived = fields
            .keys()
            .map(String::as_str)
            .filter(|field| {
                !matches!(
                    *field,
                    "id" | "title" | "folder" | "aliases" | "tags" | "description"
                )
            })
            .collect::<Vec<_>>();
        archived.sort_unstable();
        if !archived.is_empty() {
            self.issues.push(format!(
                "Metadata preserved in imported_front_matter: {}",
                archived.join(", ")
            ));
        }
    }

    pub fn write(
        &self,
        envelope: Vec<u8>,
        fingerprint: &str,
        assets: &BTreeMap<String, String>,
        body: &str,
    ) -> Vec<u8> {
        use std::fmt::Write as _;
        let mut source = String::from_utf8(envelope).expect("generated source is UTF-8");
        source.truncate(source.len() - 4);
        writeln!(source, "import_fingerprint: {}", quoted(fingerprint)).unwrap();
        if let Some(header) = self.raw_header {
            writeln!(source, "imported_front_matter: {}", quoted(header)).unwrap();
        }
        for (key, value) in &self.metadata {
            writeln!(source, "{key}: {value}").unwrap();
        }
        if !assets.is_empty() {
            source.push_str("attachments:\n");
            for (key, name) in assets {
                writeln!(
                    source,
                    "  - kind: managed\n    sha256: {}\n    name: {}",
                    quoted(key),
                    quoted(name)
                )
                .unwrap();
            }
        }
        source.push_str("---\n");
        source.push_str(body);
        source.into_bytes()
    }
}

impl Document {
    pub(crate) fn import_fingerprint(&self) -> Option<String> {
        let yaml = self.yaml();
        let mapping = yaml.documents().next()?.as_mapping()?;
        scalar_string(&mapping.get("import_fingerprint")?)
    }
}
