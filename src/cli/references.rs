use super::{Failure, warn_coverage};
use clap::{Arg, ArgAction, ArgGroup, ArgMatches, Command, value_parser};
use mnemode::{
    HeadingSelection, Library, LinkChoice, LinkEdit, LinkSelection, ReferenceField, index,
};
use serde::Serialize;
use serde_json::json;
use std::{io::Write, path::Path};

pub(super) fn command() -> Command {
    let source = || Arg::new("source").required(true).value_name("SOURCE");
    let target = || Arg::new("target").required(true).value_name("ID");
    let query = |name, about| Command::new(name).about(about);
    let expect = || {
        Arg::new("expect")
            .long("expect")
            .required(true)
            .value_name("SOURCE_DIGEST")
    };
    let edit = |name, about| {
        Command::new(name)
            .about(about)
            .arg(source())
            .arg(position("start", "START"))
            .arg(expect())
    };
    let choose = |command: Command| {
        command
            .arg(target())
            .arg(
                position("heading", "HEADING_BYTE")
                    .long("heading")
                    .required(false)
                    .requires("heading-expect"),
            )
            .arg(
                Arg::new("heading-expect")
                    .long("heading-expect")
                    .value_name("TARGET_DIGEST")
                    .requires("heading"),
            )
    };
    Command::new("link")
        .about("Inspect and edit stable references and research topics")
        .subcommand_required(true)
        .subcommand(
            query("source", "Show coordinates, digest and headings for a note").arg(source()),
        )
        .subcommand(query("outgoing", "Show links, display labels and destinations").arg(source()))
        .subcommand(query("backlinks", "Group backlinks by referring note").arg(target()))
        .subcommand(query(
            "missing",
            "List unresolved research topics and candidates",
        ))
        .subcommand(query(
            "broken",
            "List broken and conflicted link occurrences",
        ))
        .subcommand(query("trashed", "List link occurrences pointing to Trash"))
        .subcommand(
            query("mentions", "Find unlinked titles and aliases").arg(source().required(false)),
        )
        .subcommand(choose(edit(
            "insert",
            "Insert a link at a reviewed byte position",
        )))
        .subcommand(choose(
            edit("bind", "Bind a reviewed topic or mention").arg(position("end", "END")),
        ))
        .subcommand(choose(
            edit("retarget", "Change a stable link destination").arg(position("end", "END")),
        ))
        .subcommand(
            query(
                "repair",
                "Remove or retarget one broken metadata reference from link broken",
            )
            .arg(source())
            .arg(target().value_name("RECORDED_ID"))
            .arg(expect())
            .arg(
                position("related", "INDEX")
                    .long("related")
                    .required(false)
                    .help("Zero-based Related notes position"),
            )
            .arg(Arg::new("property").long("property").value_name("NAME"))
            .arg(
                position("index", "INDEX")
                    .long("index")
                    .required(false)
                    .requires("property")
                    .help("Zero-based list property position"),
            )
            .group(
                ArgGroup::new("field")
                    .args(["related", "property"])
                    .required(true),
            )
            .arg(Arg::new("remove").long("remove").action(ArgAction::SetTrue))
            .arg(Arg::new("to").long("to").value_name("NEW_ID"))
            .group(
                ArgGroup::new("change")
                    .args(["remove", "to"])
                    .required(true),
            ),
        )
        .subcommand(edit("remove", "Remove a reviewed link").arg(position("end", "END")))
        .subcommand(
            edit(
                "to-topic",
                "Explicitly convert a link into an unresolved topic",
            )
            .arg(position("end", "END"))
            .arg(Arg::new("topic").required(true)),
        )
        .subcommand(
            query(
                "refresh",
                "Preview or apply a grouped automatic fallback refresh",
            )
            .arg(Arg::new("expect").long("expect").value_name("TOKEN")),
        )
}

fn position(name: &'static str, value_name: &'static str) -> Arg {
    Arg::new(name)
        .required(true)
        .value_name(value_name)
        .value_parser(value_parser!(usize))
}

pub(super) fn run(
    path: &Path,
    open: impl FnOnce() -> Result<Library, mnemode::Error>,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let (command, args) = args.subcommand().expect("required link command");
    let text = |name| {
        args.get_one::<String>(name)
            .expect("required link argument")
            .as_str()
    };
    match command {
        "outgoing" | "backlinks" | "missing" | "broken" | "trashed" | "mentions" => {
            let snapshot = index::refresh(path)?;
            warn_coverage(&snapshot.report);
            let references = snapshot.references();
            match command {
                "outgoing" => write_json(output, &references.outgoing(text("source"))?)?,
                "backlinks" => write_json(output, &references.backlinks(text("target"))?)?,
                "missing" => write_json(output, &references.missing())?,
                "broken" => write_json(output, &references.broken())?,
                "trashed" => write_json(output, &references.trashed())?,
                "mentions" => write_json(
                    output,
                    &references.mentions(args.get_one::<String>("source").map(String::as_str))?,
                )?,
                _ => unreachable!("checked query command"),
            }
        }
        "source" => {
            let note = open()?.read_note(text("source"))?;
            let parsed = note.markdown();
            let headings: Vec<_> = parsed
                .headings
                .iter()
                .map(|heading| {
                    json!({
                        "byte": parsed.nodes[heading.node].span.start,
                        "title": &note.source()[heading.title.clone()],
                        "anchor": heading.anchor.as_ref().map(|anchor| &anchor.id),
                    })
                })
                .collect();
            let digest: String = note
                .digest()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            write_json(
                output,
                &json!({
                    "id": note.id(),
                    "path": note.relative_path().to_string_lossy(),
                    "digest": digest,
                    "body": note.body_range(),
                    "headings": headings,
                }),
            )?;
        }
        "repair" => {
            let field = match args.get_one::<usize>("related") {
                Some(&index) => ReferenceField::Related { index },
                None => ReferenceField::Property {
                    name: text("property").to_owned(),
                    index: args.get_one::<usize>("index").copied(),
                },
            };
            let operation = open()?.repair_reference(
                text("source"),
                text("expect"),
                &field,
                text("target"),
                args.get_one::<String>("to").map(String::as_str),
            )?;
            write_json(output, &json!({ "operation": operation }))?;
        }
        "refresh" => {
            let library = open()?;
            if let Some(expected) = args.get_one::<String>("expect") {
                let applied = library.apply_fallback_refresh(expected)?;
                write_json(output, &json!({ "operation": applied.operation }))?;
            } else {
                write_json(output, &library.preview_fallback_refresh()?)?;
            }
        }
        _ => {
            let start = *args.get_one::<usize>("start").expect("required start");
            let end = if command == "insert" {
                start
            } else {
                *args.get_one::<usize>("end").expect("required end")
            };
            let selection = LinkSelection {
                source: text("source"),
                digest: text("expect"),
                span: start..end,
            };
            let choice = || LinkChoice {
                id: text("target"),
                heading: args
                    .get_one::<usize>("heading")
                    .map(|&byte| HeadingSelection {
                        byte,
                        digest: text("heading-expect"),
                    }),
            };
            let edit = match command {
                "insert" => LinkEdit::Insert(choice()),
                "bind" => LinkEdit::Bind(choice()),
                "retarget" => LinkEdit::Retarget(choice()),
                "remove" => LinkEdit::Remove,
                "to-topic" => LinkEdit::ToTopic(text("topic")),
                _ => unreachable!("checked link edit"),
            };
            let applied = open()?.edit_link(selection, edit)?;
            write_json(output, &json!({ "operation": applied.operation }))?;
        }
    }
    Ok(())
}

fn write_json(output: &mut impl Write, value: &impl Serialize) -> Result<(), Failure> {
    serde_json::to_writer(&mut *output, value).map_err(|error| Failure {
        code: 1,
        detail: format!("write link result: {error}"),
    })?;
    Ok(writeln!(output)?)
}
