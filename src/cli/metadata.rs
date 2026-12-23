use super::{Failure, diagnostic, json_flag};
use clap::{Arg, ArgAction, ArgMatches, Command, value_parser};
use mnemode::{Library, PropertyType, TagAction, index};
use serde::Serialize;
use std::io::{self, Write};

pub(super) fn required(name: &'static str) -> Arg {
    Arg::new(name).required(true)
}
pub(super) fn get<'a>(args: &'a ArgMatches, name: &str) -> &'a str {
    args.get_one::<String>(name).expect("required argument")
}

pub(super) fn metadata_command() -> Command {
    Command::new("metadata")
        .about("Inspect note metadata and look up titles or aliases")
        .subcommand_required(true)
        .subcommand(
            Command::new("show")
                .about("Print typed metadata and the current preview as JSON")
                .arg(required("note"))
                .arg(
                    Arg::new("preview-length")
                        .long("preview-length")
                        .value_parser(value_parser!(usize)),
                ),
        )
        .subcommand(
            Command::new("aliases")
                .about("Replace aliases, or clear them when none are supplied")
                .arg(required("note"))
                .arg(Arg::new("aliases").num_args(0..)),
        )
        .subcommand(
            Command::new("description")
                .about("Set a description, or clear it when text is omitted")
                .arg(required("note"))
                .arg(Arg::new("text")),
        )
        .subcommand(
            Command::new("resolve")
                .about("Resolve an exact title or alias; ambiguity requires a note ID")
                .arg(required("name")),
        )
}

pub(super) fn property_command() -> Command {
    Command::new("property")
        .about("Manage library field definitions and note values")
        .subcommand_required(true)
        .subcommand(
            Command::new("list")
                .about("List the exact field names and types")
                .arg(json_flag()),
        )
        .subcommand(
            Command::new("define")
                .about("Define a field or change its type if existing values fit")
                .arg(required("field"))
                .arg(required("type").value_parser(value_parser!(PropertyType))),
        )
        .subcommand(
            Command::new("set")
                .about("Set a field from one JSON value")
                .arg(required("note"))
                .arg(required("field"))
                .arg(required("value").allow_hyphen_values(true)),
        )
        .subcommand(
            Command::new("unset")
                .about("Remove a defined field from a note")
                .arg(required("note"))
                .arg(required("field")),
        )
}

pub(super) fn filters(command: Command) -> Command {
    command
        .arg(
            Arg::new("folder")
                .long("folder")
                .value_name("FOLDER")
                .help("Scope to a virtual folder and descendants"),
        )
        .arg(
            Arg::new("tag")
                .long("tag")
                .action(ArgAction::Append)
                .value_name("TAG")
                .help("Require a metadata tag (repeat for AND)"),
        )
}

pub(super) fn filter<'a>(
    args: &'a ArgMatches,
    tags: &'a [&'a str],
    phrase: Option<&'a str>,
) -> index::MetadataFilter<'a> {
    index::MetadataFilter {
        folder: args.get_one::<String>("folder").map(String::as_str),
        tags,
        phrase,
    }
}

pub(super) fn selected_tags(args: &ArgMatches) -> Vec<&str> {
    args.get_many::<String>("tag")
        .unwrap_or_default()
        .map(String::as_str)
        .collect()
}

pub(super) fn tag_command() -> Command {
    let change = |name, about| {
        Command::new(name)
            .about(about)
            .arg(json_flag())
            .arg(required("from"))
            .arg(required("to"))
            .arg(
                Arg::new("expect")
                    .long("expect")
                    .value_name("TOKEN")
                    .help("Apply the reviewed preview"),
            )
    };
    Command::new("tag")
        .about("Add, complete, rename or merge metadata tags")
        .subcommand_required(true)
        .subcommand(
            Command::new("add")
                .about("Add a tag to a note")
                .arg(required("note"))
                .arg(required("tag")),
        )
        .subcommand(filters(
            Command::new("complete")
                .about("List tags and counts matching a prefix")
                .arg(json_flag())
                .arg(Arg::new("prefix")),
        ))
        .subcommand(change("rename", "Preview or confirm renaming a tag"))
        .subcommand(change(
            "merge",
            "Preview or confirm merging into an existing tag",
        ))
}

pub(super) fn run_metadata(
    library: &Library,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let (command, args) = args.subcommand().expect("required metadata command");
    match command {
        "show" => {
            let id = get(args, "note");
            let note = library.inspect_metadata(
                id,
                args.get_one::<usize>("preview-length")
                    .copied()
                    .unwrap_or(index::DEFAULT_PREVIEW_LENGTH),
            )?;
            for detail in note.diagnostics() {
                diagnostic(&format!("note {}: {detail}", note.id));
            }
            write_json(
                output,
                &serde_json::json!({
                    "id": note.id, "title": note.title, "folder": note.folder,
                    "created": note.created, "modified": note.modified,
                    "aliases": note.metadata.aliases, "tags": note.metadata.tags,
                    "description": note.metadata.description, "preview": note.preview,
                    "properties": note.properties, "related": note.metadata.related,
                }),
            )?;
        }
        "aliases" => {
            let base = library.read_note(get(args, "note"))?;
            let aliases = args
                .get_many::<String>("aliases")
                .unwrap_or_default()
                .cloned()
                .collect::<Vec<_>>();
            library.set_aliases(&base, &aliases)?;
        }
        "description" => {
            let base = library.read_note(get(args, "note"))?;
            library.set_description(&base, args.get_one::<String>("text").map(String::as_str))?;
        }
        "resolve" => write_json(output, &library.resolve_note_name(get(args, "name"))?)?,
        _ => unreachable!("clap validates metadata commands"),
    }
    Ok(())
}

pub(super) fn run_property(
    library: &Library,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let (command, args) = args.subcommand().expect("required property command");
    match command {
        "list" => {
            let types = library.property_types()?;
            if args.get_flag("json") {
                let rows: Vec<_> = types
                    .iter()
                    .map(|(name, kind)| serde_json::json!({"name": name, "type": kind.to_string()}))
                    .collect();
                return Ok(write_json(output, &rows)?);
            }
            for (name, kind) in types {
                writeln!(output, "{name:?}\t{kind}")?;
            }
        }
        "define" => {
            let kind = *args
                .get_one::<PropertyType>("type")
                .expect("required field type");
            if let Some(operation) = library.define_property(get(args, "field"), kind)? {
                writeln!(output, "{operation}")?;
            }
        }
        "set" | "unset" => {
            let base = library.read_note(get(args, "note"))?;
            let value = if command == "set" {
                Some(serde_json::from_str(get(args, "value")).map_err(|error| {
                    Failure::usage(&format!("expected one JSON property value: {error}"))
                })?)
            } else {
                None
            };
            library.set_property(&base, get(args, "field"), value.as_ref())?;
        }
        _ => unreachable!("clap validates property commands"),
    }
    Ok(())
}

pub(super) fn run_tag(
    library: &Library,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let (command, args) = args.subcommand().expect("required tag command");
    match command {
        "add" => {
            let base = library.read_note(get(args, "note"))?;
            library.add_tag(&base, get(args, "tag"))?;
        }
        "complete" => {
            let tags = selected_tags(args);
            let prefix = args.get_one::<String>("prefix").map_or("", String::as_str);
            let snapshot = index::complete_tags(library.path(), filter(args, &tags, None), prefix)?;
            super::warn_coverage(&snapshot.report);
            if args.get_flag("json") {
                return Ok(write_json(output, &snapshot.facets)?);
            }
            for facet in snapshot.facets {
                writeln!(output, "{:?}\t{}", facet.tag, facet.count)?;
            }
        }
        "rename" | "merge" => {
            let action = if command == "rename" {
                TagAction::Rename
            } else {
                TagAction::Merge
            };
            let from = get(args, "from");
            let to = get(args, "to");
            if let Some(expected) = args.get_one::<String>("expect") {
                let operation = library.apply_tag(action, from, to, expected)?;
                if args.get_flag("json") {
                    write_json(output, &serde_json::json!({ "operation": operation }))?;
                } else if let Some(operation) = operation {
                    writeln!(output, "{operation}")?;
                }
            } else {
                let preview = library.preview_tag(action, from, to)?;
                if args.get_flag("json") {
                    return Ok(write_json(output, &preview)?);
                }
                writeln!(output, "{}", preview.expected)?;
                writeln!(
                    output,
                    "tag\t{:?}\t{}",
                    preview.destination,
                    preview.affected.len()
                )?;
                for note in preview.affected {
                    writeln!(
                        output,
                        "{}\t{:?}\t{:?}",
                        note.id, note.folder_path, note.title
                    )?;
                }
            }
        }
        _ => unreachable!("clap validates tag commands"),
    }
    Ok(())
}

pub(super) fn write_json(output: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    serde_json::to_writer(&mut *output, value)?;
    writeln!(output)
}
