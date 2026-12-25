use super::{
    Companion, Document, Entry, Inventory, Library, NewDocument, Note, Version, name_key,
    note_path, now, references, valid_short_id,
};
use crate::{
    Error,
    domain::checksum,
    format::{
        companion::CompanionDraft,
        markdown::{Markdown, NodeKind, TaskKind},
    },
};
use serde::Serialize;
use serde_json::{Value, json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Clone, Copy, Debug, Default)]
pub enum TemplateChoice<'a> {
    #[default]
    Default,
    Blank,
    Use(&'a str),
}

#[derive(Clone, Copy, Debug)]
pub enum CaptureDestination<'a> {
    Quick,
    Task,
    Append(&'a str),
    NewNote {
        title: Option<&'a str>,
        folder: Option<&'a str>,
        template: TemplateChoice<'a>,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct CaptureRequest<'a> {
    pub destination: CaptureDestination<'a>,
    pub text: &'a str,
    pub clipboard: Option<&'a str>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CapturePreview {
    pub expected: String,
    pub target: Option<String>,
    pub folder: String,
    pub title: String,
    pub template: Option<String>,
    pub body: String,
    /// Byte offset from the start of the new Markdown body.
    pub cursor: Option<usize>,
}

#[derive(Debug)]
pub struct Captured {
    pub note: Note,
    pub cursor: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct TemplateInfo {
    pub id: String,
    pub title: String,
    pub folder: String,
    pub destination: Option<String>,
}

pub(super) struct Plan {
    pub(super) preview: CapturePreview,
    pub(super) folder: String,
    pub(super) body: String,
    target: Option<usize>,
    pub(super) template: Option<usize>,
}

impl Plan {
    fn check_title(&self, companion: &Companion, inventory: &Inventory) -> Result<(), Error> {
        if self.target.is_none() {
            inventory.check_title(
                companion,
                &self.folder,
                &name_key(&self.preview.title).map_err(|detail| Error::invalid(None, detail))?,
                None,
            )?;
        }
        Ok(())
    }
}

impl<'a> CaptureRequest<'a> {
    pub fn with_title(self, title: &'a str) -> Self {
        let destination = match self.destination {
            CaptureDestination::NewNote {
                folder, template, ..
            } => CaptureDestination::NewNote {
                title: Some(title),
                folder,
                template,
            },
            other => other,
        };
        Self {
            destination,
            ..self
        }
    }
}

impl Library {
    pub fn templates(&self) -> Result<Vec<TemplateInfo>, Error> {
        let (_, _guard, companion, inventory) = self.scan(false)?;
        inventory.validate_ids(&companion)?;
        let mut templates = inventory
            .active
            .iter()
            .filter(|entry| companion.template_folders.contains(&entry.doc.folder))
            .map(|entry| {
                let doc = &entry.doc;
                TemplateInfo {
                    id: doc.id.clone(),
                    title: doc.title.clone(),
                    folder: companion.folder_path(&doc.folder),
                    destination: companion.template_destinations.get(&doc.id).map(|id| {
                        if companion.folders.contains_key(id) {
                            companion.folder_path(id)
                        } else {
                            id.clone()
                        }
                    }),
                }
            })
            .collect::<Vec<_>>();
        templates.sort_by(|a, b| (&a.folder, &a.title).cmp(&(&b.folder, &b.title)));
        Ok(templates)
    }

    pub fn set_default_template(&self, folder: &str, target: Option<&str>) -> Result<(), Error> {
        let (root, _guard, companion, inventory) = self.scan(true)?;
        let folder = companion.resolve_folder(folder)?;
        if target.is_some() && companion.template_folders.contains(folder) {
            return Err(Error::invalid(
                None,
                "choose an ordinary folder for the default",
            ));
        }
        let note = target
            .map(|target| {
                template(&inventory, &companion, target).map(|entry| entry.doc.id.as_str())
            })
            .transpose()?;
        let mut draft = CompanionDraft::new(&companion);
        if companion.folders[folder].default_template.as_deref() != note {
            draft.folder(folder, &[("default_template", note.map(Value::from))])?;
        }
        self.publish_navigation(&root, companion, draft.bytes(), Vec::new())?;
        Ok(())
    }

    pub fn set_template_destination(
        &self,
        target: &str,
        folder: Option<&str>,
    ) -> Result<(), Error> {
        let (root, _guard, companion, inventory) = self.scan(true)?;
        let note = template(&inventory, &companion, target)?;
        let folder = folder
            .map(|target| {
                companion
                    .resolve_folder(target)
                    .and_then(|id| ordinary_folder(&companion, id))
            })
            .transpose()?;
        let mut draft = CompanionDraft::new(&companion);
        if companion
            .template_destinations
            .get(&note.doc.id)
            .map(String::as_str)
            != folder
        {
            draft.template_destination(&note.doc.id, folder)?;
        }
        self.publish_navigation(&root, companion, draft.bytes(), Vec::new())?;
        Ok(())
    }

    pub fn set_capture_target(&self, target: Option<&str>) -> Result<(), Error> {
        let (root, _guard, companion, inventory) = self.scan(true)?;
        let id = target
            .map(|target| {
                ordinary_note(&inventory, &companion, target)
                    .map(|index| inventory.active[index].doc.id.as_str())
            })
            .transpose()?
            .filter(|id| *id != companion.inbox_note);
        let mut draft = CompanionDraft::new(&companion);
        if companion.capture_note.as_deref() != id {
            draft.capture_note(id)?;
        }
        self.publish_navigation(&root, companion, draft.bytes(), Vec::new())?;
        Ok(())
    }

    pub fn save_as_template(
        &self,
        target: &str,
        title: Option<&str>,
        folder: Option<&str>,
    ) -> Result<Note, Error> {
        let (root, _guard, companion, mut inventory) = self.scan(true)?;
        let source = inventory.lookup(target, &companion)?;
        let folder = match folder {
            Some(folder) => companion.resolve_folder(folder)?,
            None => &companion.templates_folder,
        };
        if !companion.template_folders.contains(folder) {
            return Err(Error::invalid(
                None,
                "save template copies in the Templates branch",
            ));
        }
        let doc = source.doc.clone();
        let title = title.unwrap_or(&doc.title);
        inventory.active.push(source);
        self.publish_new_note(
            &root,
            &companion,
            inventory,
            NewDocument {
                title,
                folder,
                body: doc.body(),
                timestamp: &now()?,
                source: Some(&doc),
            },
            None,
            |_| Ok(()),
        )
    }

    pub fn preview_capture(&self, request: CaptureRequest<'_>) -> Result<CapturePreview, Error> {
        let (_, _guard, companion, inventory) = self.scan(false)?;
        inventory.validate_ids(&companion)?;
        let plan = self.plan_capture(request, &companion, &inventory, &now()?)?;
        plan.check_title(&companion, &inventory)?;
        Ok(plan.preview)
    }

    pub fn capture_to(
        &self,
        request: CaptureRequest<'_>,
        expected: Option<&str>,
    ) -> Result<Captured, Error> {
        let timestamp = capture_time(expected)?;
        let (root, _guard, companion, mut inventory) = self.scan(true)?;
        let plan = self.plan_capture(request, &companion, &inventory, &timestamp)?;
        plan.check_title(&companion, &inventory)?;
        if expected.is_some_and(|expected| expected != plan.preview.expected) {
            return Err(Error::conflict(
                "capture preview changed; preview again before saving",
            ));
        }
        let note = if let Some(index) = plan.target {
            let current = inventory.active.swap_remove(index);
            let revised = current.doc.edit(
                &root.path.join(&current.path),
                &current.doc.title,
                &plan.body,
                &timestamp,
            )?;
            let version = Version {
                path: note_path(&current.path)?,
                before: Some(current.doc),
                after: revised.clone(),
            };
            root.publish(self.id(), vec![version], false, self.revision_limit)?;
            self.snapshot(Entry {
                path: current.path,
                doc: revised,
            })
        } else {
            let source = plan
                .template
                .map(|index| inventory.active[index].doc.clone());
            self.publish_new_note(
                &root,
                &companion,
                inventory,
                NewDocument {
                    title: &plan.preview.title,
                    folder: &plan.folder,
                    body: &plan.body,
                    timestamp: &timestamp,
                    source: source.as_ref(),
                },
                None,
                |_| Ok(()),
            )?
        };
        Ok(Captured {
            note,
            cursor: plan.preview.cursor,
        })
    }

    pub(super) fn plan_capture(
        &self,
        request: CaptureRequest<'_>,
        companion: &Companion,
        inventory: &Inventory,
        timestamp: &str,
    ) -> Result<Plan, Error> {
        let CaptureRequest {
            destination,
            text,
            clipboard,
        } = request;
        let mut source = None;
        let mut cursor = None;
        let target;
        let folder;
        let title;
        let fragment;
        let body;
        if let CaptureDestination::NewNote {
            title: requested,
            folder: home,
            template: choice,
        } = destination
        {
            source = match choice {
                TemplateChoice::Use(target) => Some(template(inventory, companion, target)?),
                _ => None,
            };
            let configured =
                source.and_then(|entry| companion.template_destinations.get(&entry.doc.id));
            folder = if let Some(home) = home {
                companion.resolve_folder(home)?
            } else if let Some(configured) = configured {
                ordinary_folder(companion, configured)?
            } else {
                &companion.inbox_folder
            };
            if matches!(choice, TemplateChoice::Default)
                && !companion.template_folders.contains(folder)
                && let Some(id) = &companion.folders[folder].default_template
            {
                source = Some(template(inventory, companion, id)?);
            }
            if source.is_some() {
                ordinary_folder(companion, folder)?;
            }
            title = match requested {
                Some(title) => title.into(),
                None if !text.trim().is_empty() => inferred_title(text)?,
                None if source.is_some() => source.unwrap().doc.title.clone(),
                None => return Err(Error::invalid(None, "enter capture text or a note title")),
            };
            name_key(&title).map_err(|detail| Error::invalid(None, detail))?;
            let mut expanded = String::new();
            if let Some(entry) = source {
                (expanded, cursor) = expand(
                    &entry.doc,
                    &title,
                    &companion.folder_path(folder),
                    timestamp,
                    clipboard,
                )?;
            }
            append_block(&mut expanded, text);
            fragment = expanded.clone();
            body = expanded;
            target = None;
        } else {
            if text.trim().is_empty() {
                return Err(Error::invalid(None, "capture text is empty"));
            }
            let index = match destination {
                CaptureDestination::Quick => match &companion.capture_note {
                    Some(id) => ordinary_note(inventory, companion, id)?,
                    None => inventory.inbox_index(companion)?,
                },
                CaptureDestination::Task => inventory.inbox_index(companion)?,
                CaptureDestination::Append(target) => ordinary_note(inventory, companion, target)?,
                CaptureDestination::NewNote { .. } => unreachable!(),
            };
            let current = &inventory.active[index];
            folder = &current.doc.folder;
            title = current.doc.title.clone();
            let content = match destination {
                CaptureDestination::Quick => format!("## {timestamp}\n\n{text}"),
                CaptureDestination::Task => task_fragment(text),
                _ => text.into(),
            };
            let mut updated = current.doc.body().to_owned();
            let start = append_block(&mut updated, &content);
            if matches!(destination, CaptureDestination::Task) {
                let markdown = Markdown::parse(&updated);
                if !markdown.tasks.iter().any(|task| {
                    matches!(task.kind, TaskKind::Standalone { item } if markdown.nodes[item].span.start == start)
                }) {
                    return Err(Error::conflict("Inbox cannot accept a standalone task at its end. Check for an open code block or markup."));
                }
            }
            let targets = references::SaveTargets::new(
                inventory,
                [(current, current.doc.title.as_str(), updated.as_str())],
            );
            let (updated, start) = targets
                .refresh_append(&updated, start)
                .unwrap_or((updated, start));
            fragment = updated[start..].to_owned();
            body = updated;
            target = Some(index);
        }
        let base = target.map(|index| &inventory.active[index].doc);
        let template_id = source.map(|entry| entry.doc.id.clone());
        let folder_path = companion.folder_path(folder);
        let signature = json!([
            "capture",
            self.id(),
            self.scope.directory,
            folder,
            folder_path,
            title,
            timestamp,
            base.map(|doc| (&doc.id, checksum(doc.source.as_bytes()))),
            source.map(|entry| (&entry.doc.id, checksum(entry.doc.source.as_bytes()))),
            checksum(body.as_bytes()),
            cursor
        ]);
        let expected = format!("{timestamp}/{}", checksum(signature.to_string().as_bytes()));
        Ok(Plan {
            preview: CapturePreview {
                expected,
                target: base.map(|doc| doc.id.clone()),
                folder: folder_path,
                title,
                template: template_id,
                body: fragment,
                cursor,
            },
            folder: folder.into(),
            body,
            target,
            template: source.map(|entry| {
                inventory
                    .active
                    .iter()
                    .position(|candidate| candidate.doc.id == entry.doc.id)
                    .expect("template in inventory")
            }),
        })
    }
}

pub(super) fn capture_time(expected: Option<&str>) -> Result<String, Error> {
    match expected {
        Some(expected) => expected
            .split_once('/')
            .map(|(at, _)| at)
            .filter(|at| {
                OffsetDateTime::parse(at, &Rfc3339).is_ok_and(|time| time.offset().is_utc())
            })
            .map(str::to_owned)
            .ok_or_else(|| Error::conflict("invalid capture preview token")),
        None => now(),
    }
}

fn template<'a>(
    inventory: &'a Inventory,
    companion: &Companion,
    target: &str,
) -> Result<&'a Entry, Error> {
    let index = resolve_note(inventory, companion, target, true)?;
    Ok(&inventory.active[index])
}

pub(super) fn ordinary_note(
    inventory: &Inventory,
    companion: &Companion,
    target: &str,
) -> Result<usize, Error> {
    resolve_note(inventory, companion, target, false)
}

fn resolve_note(
    inventory: &Inventory,
    companion: &Companion,
    target: &str,
    templates: bool,
) -> Result<usize, Error> {
    let eligible =
        |entry: &Entry| companion.template_folders.contains(&entry.doc.folder) == templates;
    if valid_short_id(target) {
        return inventory.lookup_index(target, companion).and_then(|index| {
            if eligible(&inventory.active[index]) {
                Ok(index)
            } else {
                Err(Error::invalid(
                    None,
                    if templates {
                        "choose a note in Templates"
                    } else {
                        "choose an ordinary note"
                    },
                ))
            }
        });
    }
    let (home, title) = if let Some(path) = target.strip_prefix('/') {
        let mut parts = super::navigation::path_components(path)?;
        let title = parts.pop().expect("path has a component");
        (Some(companion.resolve_components(&parts)?), title)
    } else {
        (None, target.into())
    };
    let key = name_key(&title).map_err(|detail| Error::invalid(None, detail))?;
    let matches = inventory
        .active
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            eligible(entry)
                && home.is_none_or(|id| entry.doc.folder == id)
                && (entry.doc.title_key == key
                    || (home.is_none() && entry.doc.id.starts_with(target)))
        })
        .collect::<Vec<_>>();
    match matches.as_slice() {
        [] => Err(Error::missing(format!("no matching note for {target:?}"))),
        [(index, _)] => Ok(*index),
        _ => Err(Error::conflict(format!(
            "ambiguous note {target:?}. Choose an ID or path: {}",
            matches
                .iter()
                .map(|(_, entry)| format!(
                    "{} ({}/{})",
                    entry.doc.id,
                    companion.folder_path(&entry.doc.folder),
                    entry.doc.title
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

fn ordinary_folder<'a>(companion: &Companion, id: &'a str) -> Result<&'a str, Error> {
    if !companion.folders.contains_key(id) {
        return Err(Error::missing(format!(
            "template destination {id} is missing; choose a folder or update the template destination"
        )));
    }
    if companion.template_folders.contains(id) {
        return Err(Error::invalid(
            None,
            "choose a destination outside Templates",
        ));
    }
    Ok(id)
}

fn inferred_title(text: &str) -> Result<String, Error> {
    let markdown = Markdown::parse(text);
    let mut start = None;
    let mut title = String::new();
    for node in &markdown.nodes {
        if matches!(
            node.kind,
            NodeKind::Paragraph | NodeKind::Heading(_) | NodeKind::Item
        ) {
            if !title.trim().is_empty() {
                break;
            }
            start = Some(node.span.start);
        }
        if start.is_none() {
            continue;
        }
        match &node.kind {
            NodeKind::Text(value) | NodeKind::InlineCode(value) => {
                if let Some(line) = value
                    .split(['\n', '\r', '\u{0085}', '\u{2028}', '\u{2029}', '\0'])
                    .next()
                {
                    title.push_str(line);
                    if line.len() < value.len() {
                        break;
                    }
                }
            }
            NodeKind::SoftBreak | NodeKind::HardBreak if !title.trim().is_empty() => break,
            _ => {}
        }
    }
    let candidate = if title.trim().is_empty() {
        text.split(['\n', '\r', '\u{0085}', '\u{2028}', '\u{2029}', '\0'])
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or_default()
    } else {
        title.trim()
    };
    name_key(candidate).map_err(|_| Error::invalid(None, "enter a title for this capture"))?;
    Ok(candidate.into())
}

fn task_fragment(text: &str) -> String {
    let mut lines = text.trim_start().split_inclusive('\n');
    let mut item = format!("- [ ] TODO {}", lines.next().unwrap_or_default());
    for line in lines {
        item.push_str("  ");
        item.push_str(line);
    }
    item
}

fn append_block(body: &mut String, text: &str) -> usize {
    if !body.is_empty() && !text.is_empty() {
        if !body.ends_with('\n') {
            body.push('\n');
        }
        if !(body.ends_with("\n\n") || body.ends_with("\n\r\n")) {
            body.push('\n');
        }
    }
    let start = body.len();
    body.push_str(text);
    start
}

fn expand(
    template: &Document,
    title: &str,
    folder: &str,
    timestamp: &str,
    clipboard: Option<&str>,
) -> Result<(String, Option<usize>), Error> {
    let mut body = String::new();
    let mut cursor = None;
    let mut rest = template.body();
    while let Some((prefix, after)) = rest.split_once("{{") {
        body.push_str(prefix);
        let tokens = [
            ("title}}", title),
            ("date}}", &timestamp[..10]),
            (
                "time}}",
                timestamp[11..]
                    .split('.')
                    .next()
                    .unwrap_or_default()
                    .trim_end_matches('Z'),
            ),
            ("datetime}}", timestamp),
            ("folder}}", folder),
        ];
        if let Some(after) = after.strip_prefix("cursor}}") {
            cursor.get_or_insert(body.len());
            rest = after;
        } else if let Some(after) = after.strip_prefix("clipboard}}") {
            let text = clipboard
                .filter(|text| !text.trim().is_empty())
                .ok_or(Error::ClipboardRequired)?;
            body.push_str(text);
            rest = after;
        } else if let Some((suffix, value)) = tokens
            .iter()
            .find_map(|(token, value)| after.strip_prefix(token).map(|suffix| (suffix, *value)))
        {
            body.push_str(value);
            rest = suffix;
        } else {
            body.push_str("{{");
            rest = after;
        }
    }
    body.push_str(rest);
    Ok((body, cursor))
}
