use super::{
    dates::Window,
    properties::{Operator, PropertyTest},
    syntax::{decode, diagnostic},
};
use crate::{
    AttachmentTarget, Error,
    domain::name_key,
    format::companion::Companion,
    index::{IndexedNote, LinkTarget, NoteKind, Snapshot, TaskState},
    markdown::Span,
};
use jiff::{Timestamp, tz::TimeZone};
use std::collections::BTreeSet;

pub(super) type Predicate<'a> = Box<dyn Fn(&IndexedNote) -> bool + 'a>;

pub(super) struct Scope<'a> {
    pub query: &'a str,
    pub companion: &'a Companion,
    pub snapshot: &'a Snapshot,
    pub now: Timestamp,
    pub zone: &'a TimeZone,
}

enum Has {
    Indexed(fn(&IndexedNote) -> bool),
    BrokenLinks,
    Tasks(TaskState),
}

const HAS: &[(&str, Has)] = &[
    ("links", Has::Indexed(|note| !note.data.links.is_empty())),
    (
        "related",
        Has::Indexed(|note| !note.data.metadata.related.is_empty()),
    ),
    ("broken-links", Has::BrokenLinks),
    ("tasks", Has::Tasks(TaskState::All)),
    ("open-tasks", Has::Tasks(TaskState::Open)),
    ("completed-tasks", Has::Tasks(TaskState::Completed)),
    (
        "attachments",
        Has::Indexed(|note| !note.data.attachments.is_empty()),
    ),
    (
        "managed-attachments",
        Has::Indexed(|note| {
            note.data
                .attachments
                .iter()
                .any(|entry| matches!(entry.target, AttachmentTarget::Managed { .. }))
        }),
    ),
    (
        "external-attachments",
        Has::Indexed(|note| {
            note.data
                .attachments
                .iter()
                .any(|entry| matches!(entry.target, AttachmentTarget::External { .. }))
        }),
    ),
];

pub fn has_predicates() -> impl Iterator<Item = &'static str> {
    HAS.iter().map(|(name, _)| *name)
}

fn tasks(state: TaskState) -> Predicate<'static> {
    Box::new(move |note| {
        note.data
            .tasks
            .iter()
            .any(|task| state.matches(task.completed))
    })
}

impl<'a> Scope<'a> {
    pub fn field(
        &self,
        name: &str,
        raw: &str,
        span: Span,
        value_span: Span,
    ) -> Result<Predicate<'a>, Error> {
        let field = name.to_ascii_lowercase();
        let problem = |detail: &str| diagnostic(self.query, value_span.clone(), detail);
        let (op, prefix) = Operator::parse(raw).ok_or_else(|| {
            let width = raw
                .bytes()
                .take_while(|b| matches!(b, b'<' | b'>' | b'=' | b'!'))
                .count();
            diagnostic(
                self.query,
                value_span.start..value_span.start + width,
                "use one comparison operator: =, !=, <, <=, > or >=",
            )
        })?;
        let value = decode(
            self.query,
            value_span.start + prefix..value_span.end,
            field == "folder",
        )?;
        let simple = |test: Predicate<'a>| {
            if prefix == 0 {
                Ok(test)
            } else {
                Err(problem(
                    "this filter uses field:value; remove the comparison operator",
                ))
            }
        };
        let companion = self.companion;
        let predicate: Predicate<'a> = match field.as_str() {
            "folder" => {
                if value == "/" {
                    return simple(Box::new(|_| true));
                }
                let folder = self.folder(&value).map_err(|error| match error {
                    Error::Invalid { detail, .. } => {
                        diagnostic(self.query, value_span.clone(), detail)
                    }
                    other => other,
                })?;
                let branch: BTreeSet<_> = folder
                    .into_iter()
                    .flat_map(|id| {
                        companion.folders.keys().filter(move |child| {
                            companion.ancestors(child).any(|ancestor| ancestor == id)
                        })
                    })
                    .collect();
                return simple(Box::new(move |note| branch.contains(&note.data.folder)));
            }
            "title" | "alias" | "tag" => {
                let key = name_key(&value).map_err(problem)?;
                let matches = move |name: &str| name_key(name).as_ref() == Ok(&key);
                match field.as_str() {
                    "title" => Box::new(move |note| matches(&note.data.title)),
                    "alias" => Box::new(move |note| {
                        note.data.metadata.aliases.iter().any(|name| matches(name))
                    }),
                    _ => Box::new(move |note| {
                        note.data.metadata.tags.iter().any(|name| matches(name))
                    }),
                }
            }
            "created" | "modified" => {
                let window = Window::parse(&value, self.now, self.zone).map_err(problem)?;
                Box::new(move |note| {
                    window.contains(if field == "created" {
                        &note.data.created
                    } else {
                        &note.data.modified
                    })
                })
            }
            "has" => {
                let value = value.to_ascii_lowercase();
                let Some((_, entry)) = HAS.iter().find(|(name, _)| *name == value) else {
                    return Err(problem(&format!(
                        "unknown has: predicate; choose {}",
                        has_predicates().collect::<Vec<_>>().join(", ")
                    )));
                };
                match entry {
                    Has::Indexed(test) => Box::new(test),
                    Has::Tasks(state) => tasks(*state),
                    Has::BrokenLinks => {
                        let broken: BTreeSet<_> = self
                            .snapshot
                            .references()
                            .broken()
                            .into_iter()
                            .map(|link| link.source().id)
                            .collect();
                        Box::new(move |note| broken.contains(note.data.id.as_str()))
                    }
                }
            }
            "is" | "status" => match value.to_ascii_lowercase().as_str() {
                "active" => Box::new(|note| note.kind == NoteKind::Active),
                "inbox" => Box::new(move |note| note.data.id == companion.inbox_note),
                "overview" => Box::new(move |note| {
                    companion
                        .folders
                        .get(&note.data.folder)
                        .is_some_and(|folder| folder.overview.as_ref() == Some(&note.data.id))
                }),
                "bookmarked" => Box::new(move |note| companion.bookmarks.contains(&note.data.id)),
                "trash" | "trashed" | "template" | "scratch" => Box::new(|_| false),
                _ => {
                    return Err(problem(
                        "use active, inbox, overview, bookmarked, trash, template or scratch",
                    ));
                }
            },
            "bookmark" | "bookmarked" => {
                let expected = match value.to_ascii_lowercase().as_str() {
                    "true" => true,
                    "false" => false,
                    _ => return Err(problem("use true or false for bookmarked")),
                };
                Box::new(move |note| companion.bookmarks.contains(&note.data.id) == expected)
            }
            "id" | "links-to" | "linked-from" | "related" | "references" => {
                let id = self
                    .target(&value, field != "id")
                    .map_err(|error| match error {
                        Error::Invalid { detail, .. } => {
                            diagnostic(self.query, value_span.clone(), detail)
                        }
                        other => other,
                    })?;
                match field.as_str() {
                    "id" => Box::new(move |note| note.data.id == id),
                    "links-to" => Box::new(move |note| links_to(note, &id)),
                    "linked-from" => {
                        let destinations: BTreeSet<_> = self
                            .snapshot
                            .notes
                            .iter()
                            .find(|note| note.data.id == id)
                            .into_iter()
                            .flat_map(|note| &note.data.links)
                            .filter_map(|link| match &link.target {
                                LinkTarget::Note { id, .. } => Some(id.as_str()),
                                LinkTarget::Topic(_) => None,
                            })
                            .collect();
                        Box::new(move |note| destinations.contains(note.data.id.as_str()))
                    }
                    "related" => Box::new(move |note| note.data.metadata.related.contains(&id)),
                    _ => Box::new(move |note| {
                        links_to(note, &id)
                            || note.data.metadata.related.contains(&id)
                            || note
                                .data
                                .property_references()
                                .any(|(_, target)| target == id)
                    }),
                }
            }
            "task" | "tasks" => tasks(value.parse().map_err(problem)?),
            "attachment" | "attachments" => {
                let key = attachment_key(&value).map_err(problem)?;
                Box::new(move |note| {
                    note.data.attachments.iter().any(|entry| {
                        std::iter::once(entry.target.name())
                            .chain(entry.title.as_deref())
                            .chain(entry.description.as_deref())
                            .any(|value| {
                                attachment_key(value)
                                    .is_ok_and(|candidate| candidate.contains(&key))
                            })
                    })
                })
            }
            _ => {
                let property = if field.starts_with("prop.") {
                    &name[5..]
                } else {
                    name
                };
                let Some(&kind) = companion.property_types.get(property) else {
                    return Err(diagnostic(
                        self.query,
                        span.start..value_span.start - 1,
                        format!(
                            "unknown field {name:?}; use a reserved filter or an exact declared property name"
                        ),
                    ));
                };
                let test = PropertyTest::compile(kind, op, &value, self.now, self.zone)
                    .map_err(problem)?;
                let property = property.to_owned();
                return Ok(Box::new(move |note| {
                    note.data
                        .properties
                        .get(&property)
                        .is_some_and(|value| test.matches(value))
                }));
            }
        };
        simple(predicate)
    }

    fn folder(&self, target: &str) -> Result<Option<&'a str>, Error> {
        let absolute = format!("/{target}");
        let target = if target.starts_with('/') {
            target
        } else {
            &absolute
        };
        match self.companion.resolve_folder(target) {
            Ok(id) => Ok(Some(id)),
            Err(Error::Missing { .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn target(&self, value: &str, names: bool) -> Result<String, Error> {
        let references = self.snapshot.references();
        match references.select_id(value) {
            Ok(id) => return Ok(id.to_owned()),
            Err(Error::Missing { .. } | Error::Invalid { .. }) if names => (),
            Err(Error::Missing { .. }) => return Ok(value.to_owned()),
            Err(error) => return Err(error),
        }
        let key = name_key(value).map_err(|detail| Error::invalid(None, detail))?;
        let matches = self
            .snapshot
            .notes
            .iter()
            .filter(|note| {
                note.kind == NoteKind::Active
                    && std::iter::once(&note.data.title)
                        .chain(&note.data.metadata.aliases)
                        .any(|name| name_key(name).as_ref() == Ok(&key))
            })
            .collect::<Vec<_>>();
        match matches.as_slice() {
            [note] => Ok(note.data.id.clone()),
            [] => Err(Error::missing(format!(
                "no relationship target matches {value:?}; use a full note ID"
            ))),
            notes => Err(Error::conflict(format!(
                "ambiguous relationship target {value:?}; use a full note ID: {}",
                notes
                    .iter()
                    .map(|note| format!(
                        "{} ({:?})",
                        note.data.id,
                        note.folder_path.as_deref().unwrap_or("/")
                    ))
                    .collect::<Vec<_>>()
                    .join(", ")
            ))),
        }
    }
}

fn links_to(note: &IndexedNote, target: &str) -> bool {
    note.data
        .links
        .iter()
        .any(|link| matches!(&link.target, LinkTarget::Note { id, .. } if id == target))
}

fn attachment_key(value: &str) -> Result<String, &'static str> {
    name_key(&value.split_whitespace().collect::<Vec<_>>().join(" "))
}
