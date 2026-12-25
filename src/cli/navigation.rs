use super::{Failure, json_flag, metadata::write_json};
use clap::{Arg, ArgAction, ArgGroup, ArgMatches, Command, value_parser};
use mnemode::{
    BranchEdit, Library, MergeChoices, MergeOverview, MergeSide, NavigationImpact, Note, NoteEdit,
    Transfer, TransferRange,
    external::{EditCopy, Editor},
    settings::EditorCommand,
};
use serde_json::{Value, json};
use std::io::{self, IsTerminal, Write};

fn required(name: &'static str) -> Arg {
    Arg::new(name).required(true)
}

fn option(name: &'static str) -> Arg {
    Arg::new(name).long(name)
}

fn branch(command: Command) -> Command {
    command
        .arg(json_flag())
        .arg(required("folder"))
        .arg(
            option("expect")
                .value_name("TOKEN")
                .help("Apply the reviewed preview"),
        )
        .arg(
            option("rewrite-search")
                .num_args(2)
                .value_names(["ID", "QUERY"])
                .action(ArgAction::Append)
                .help("Preview an explicit saved-query replacement with the branch change"),
        )
}

pub(super) fn folder_command() -> Command {
    Command::new("folder")
        .about("Manage virtual folders by ID, unique prefix or absolute virtual path")
        .subcommand_required(true)
        .subcommand(
            Command::new("create")
                .about("Create an empty folder")
                .arg(required("name"))
                .arg(option("parent").default_value("/")),
        )
        .subcommand(branch(
            Command::new("rename")
                .about("Preview or confirm a branch rename"),
        ).arg(required("name")))
        .subcommand(branch(
            Command::new("move")
                .about("Preview or confirm a branch move"),
        ).arg(required("parent").help("Destination folder or / for the root"))
         .arg(option("name").help("Choose a different sibling name")))
        .subcommand(branch(
            Command::new("demote")
                .about("Preview rehoming the overview, other notes and child folders before removing the folder")
                .arg(option("into").required(true).value_name("DESTINATION")),
        ))
        .subcommand(branch(
            Command::new("delete")
                .about("Preview or confirm removing a folder")
                .arg(
                    option("refile-to").help("Move direct notes and child branches to this folder"),
                ),
        ))
        .subcommand(
            Command::new("overview")
                .about("Assign an overview, or omit NOTE to clear it")
                .arg(required("folder"))
                .arg(Arg::new("note")),
        )
}

pub(super) fn tree_command() -> Command {
    Command::new("tree")
        .about("Show the virtual hierarchy, including empty folders and overviews")
        .arg(Arg::new("folder").help("Folder ID, unique prefix or absolute virtual path"))
        .arg(json_flag())
}

pub(super) fn show_command() -> Command {
    Command::new("show")
        .about("Write the Markdown body of a note")
        .arg(
            Arg::new("note")
                .help("Note ID, unique ID prefix or absolute virtual path (defaults to Inbox)"),
        )
}

pub(super) fn list_command() -> Command {
    Command::new("list")
        .about("List active note IDs, folder IDs and titles")
        .arg(json_flag())
}

pub(super) fn note_command() -> Command {
    let transfer = |name, about| {
        Command::new(name).about(about).arg(required("note")).arg(
            option("expect")
                .value_name("TOKEN")
                .help("Apply the same choices using the preview's expected token"),
        )
    };
    let link = || {
        option("link")
            .action(ArgAction::SetTrue)
            .help("Leave a stable link at the source")
    };
    let byte = |name| {
        option(name)
            .value_name("BYTE")
            .value_parser(value_parser!(usize))
    };
    Command::new("note")
        .about("Create notes and change their titles or virtual homes")
        .subcommand_required(true)
        .subcommand(show_command())
        .subcommand(list_command())
        .subcommand(
            transfer(
                "promote",
                "Preview making this note the overview of a new child folder",
            )
            .arg(option("name").help("Folder name (default is the note title)")),
        )
        .subcommand(
            transfer(
                "extract",
                "Preview extracting a section or selection into a fresh note",
            )
            .arg(required("title"))
            .arg(byte("section").help("Heading byte from link source"))
            .arg(
                option("range")
                    .num_args(2)
                    .value_names(["START", "END"])
                    .value_parser(value_parser!(usize))
                    .help("Half-open byte range in the full file"),
            )
            .group(
                ArgGroup::new("passage")
                    .args(["section", "range"])
                    .required(true),
            )
            .arg(
                option("folder")
                    .help("Destination folder or parent (default is the current folder)"),
            )
            .arg(
                option("overview")
                    .action(ArgAction::SetTrue)
                    .help("Create a child folder with this note as overview"),
            )
            .arg(link()),
        )
        .subcommand(
            transfer(
                "merge",
                "Preview combining two notes and moving the source to Trash",
            )
            .arg(required("destination").help("Note ID, unique title or absolute note path"))
            .arg(
                option("choose")
                    .num_args(2)
                    .value_names(["FIELD", "SIDE"])
                    .action(ArgAction::Append)
                    .help("Resolve a conflict using source or destination"),
            )
            .arg(
                option("overview")
                    .value_parser(["keep", "set", "clear"])
                    .default_value("keep")
                    .help("Retain, assign or clear the destination's overview designation"),
            ),
        )
        .subcommand(
            transfer(
                "refile",
                "Preview moving a section to another note. Use switch list for fuzzy matches",
            )
            .arg(
                required("byte")
                    .value_parser(value_parser!(usize))
                    .help("Heading byte from link source"),
            )
            .arg(required("destination").help("Destination ID or unique prefix"))
            .arg(byte("under").help("Parent heading byte from link source in destination"))
            .arg(link()),
        )
        .subcommand(super::capture::choices(
            Command::new("new")
                .about("Create a note and print its ID")
                .arg(required("title"))
                .arg(option("text").help("Markdown text, or omit to read a nonterminal stdin")),
        ))
        .subcommand(
            Command::new("edit")
                .about("Edit a private copy in the trusted editor or replace its body from stdin")
                .arg(required("note").help("Note ID, unique ID prefix or absolute virtual path"))
                .arg(option("stdin").action(ArgAction::SetTrue).help("Read a complete UTF-8 Markdown body from a pipe"))
                .after_help("Example: printf '%s\\n' 'Revised body' | mnemode --library ./notes note edit /Inbox/Inbox --stdin"),
        )
        .subcommand(
            Command::new("rename")
                .about("Rename a note by ID, unique ID prefix or absolute virtual path")
                .arg(required("note"))
                .arg(required("title")),
        )
        .subcommand(
            Command::new("move")
                .about("Move a note by ID, unique ID prefix or absolute virtual path")
                .arg(required("note"))
                .arg(required("folder"))
                .arg(option("title").help("Choose a different destination title")),
        )
}

pub(super) fn external_edit(
    library: &Library,
    note: &Note,
    command: Option<&EditorCommand>,
) -> Result<(), Failure> {
    let editor = Editor::resolve(command, library)?;
    let copy = EditCopy::prepare(note, note.body())?;
    let retained = |mut failure: Failure| {
        failure
            .detail
            .push_str(&format!(". Editor copy kept at {}", copy.path().display()));
        failure
    };
    let body =
        crate::tui::run_external_editor(&copy, &editor).map_err(|error| retained(error.into()))?;
    library
        .edit_note(
            note,
            NoteEdit {
                title: None,
                body: Some(&body),
            },
        )
        .map_err(|error| retained(error.into()))?;
    copy.retire()?;
    Ok(())
}

fn get<'a>(args: &'a ArgMatches, name: &str) -> Option<&'a str> {
    args.get_one::<String>(name).map(String::as_str)
}

pub(super) fn run_note(
    library: &Library,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let (command, args) = args.subcommand().expect("required note command");
    let note = match command {
        "show" => return run_show(library, args, output),
        "list" => return run_list(library, args, output),
        "edit" => {
            if io::stdin().is_terminal() {
                return Err(Failure::usage(
                    "note edit --stdin requires piped or redirected UTF-8 input",
                ));
            }
            let base = library.read_note(get(args, "note").unwrap())?;
            let body = super::capture::read_stdin(&io::stdin())?;
            library.edit_note(
                &base,
                NoteEdit {
                    title: None,
                    body: Some(&body),
                },
            )?
        }
        "promote" | "extract" | "refile" => return run_transfer(library, command, args, output),
        "merge" => return run_merge(library, args, output),
        "new" => return super::capture::run_new(library, args, output),
        "rename" => {
            let base = library.read_note(get(args, "note").unwrap())?;
            let rename = |title: &str| {
                library.edit_note(
                    &base,
                    NoteEdit {
                        title: Some(title),
                        body: None,
                    },
                )
            };
            match rename(get(args, "title").unwrap()) {
                Err(mnemode::Error::TitleCollision(collision))
                    if super::collision::interactive() =>
                {
                    let source = base.id();
                    let id = super::collision::resolve(
                        collision,
                        |title| rename(title).map(|note| note.id().into()),
                        |target, choices| {
                            let plan = library.preview_merge(source, &target.id, choices)?;
                            if plan.source.digest
                                != base
                                    .digest()
                                    .iter()
                                    .map(|byte| format!("{byte:02x}"))
                                    .collect::<String>()
                            {
                                return Err(mnemode::Error::Conflict {
                                    detail: "The source changed. Read the note again.".into(),
                                });
                            }
                            Ok(plan)
                        },
                        |target, choices, expected| {
                            library.apply_merge(source, &target.id, choices, expected)
                        },
                    )?;
                    writeln!(output, "{id}")?;
                    return Ok(());
                }
                result => result?,
            }
        }
        "move" => {
            let base = library.read_note(get(args, "note").unwrap())?;
            library.move_note(&base, get(args, "folder").unwrap(), get(args, "title"))?
        }
        _ => unreachable!("clap validates note commands"),
    };
    writeln!(output, "{}", note.id())?;
    Ok(())
}

pub(super) fn run_show(
    library: &Library,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let note = match get(args, "note") {
        Some(target) => library.read_note(target)?,
        None => library.inbox()?,
    };
    Ok(output.write_all(note.body().as_bytes())?)
}

fn note_summary(note: &Note) -> Value {
    json!({"id": note.id(), "folder": note.folder(), "title": note.title()})
}

pub(super) fn run_list(
    library: &Library,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let notes = library.list_notes()?;
    if args.get_flag("json") {
        return Ok(write_json(
            output,
            &notes.iter().map(note_summary).collect::<Vec<_>>(),
        )?);
    }
    for note in notes {
        let mut title = String::new();
        for ch in note.title().chars() {
            if ch.is_control() || ch == '\\' {
                title.extend(ch.escape_debug());
            } else {
                title.push(ch);
            }
        }
        writeln!(output, "{}\t{}\t{title}", note.id(), note.folder())?;
    }
    Ok(())
}

pub(super) fn run_tree(
    library: &Library,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let folders = library.tree(get(args, "folder"))?;
    if args.get_flag("json") {
        let rows: Vec<_> = folders.iter().map(|folder| json!({
            "id": folder.id, "path": folder.path, "depth": folder.depth, "overview": folder.overview,
            "notes": folder.notes.iter().map(note_summary).collect::<Vec<_>>()
        })).collect();
        return Ok(write_json(output, &rows)?);
    }
    for folder in folders {
        let indent = "  ".repeat(folder.depth);
        writeln!(output, "{indent}folder\t{}\t{:?}", folder.id, folder.path)?;
        for note in folder.notes {
            let kind = if folder.overview.as_deref() == Some(note.id()) {
                "overview"
            } else {
                "note"
            };
            writeln!(
                output,
                "{indent}  {kind}\t{}\t{:?}",
                note.id(),
                note.title()
            )?;
        }
    }
    Ok(())
}

pub(super) fn run_folder(
    library: &Library,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let (command, args) = args.subcommand().expect("required folder command");
    if command == "create" {
        writeln!(
            output,
            "{}",
            library.create_folder(get(args, "parent").unwrap(), get(args, "name").unwrap(),)?
        )?;
        return Ok(());
    }
    let folder = get(args, "folder").unwrap();
    let edit = match command {
        "overview" => return Ok(library.set_overview(folder, get(args, "note"))?),
        "rename" => BranchEdit::Rename(get(args, "name").unwrap()),
        "move" => BranchEdit::Move {
            parent: get(args, "parent").unwrap(),
            name: get(args, "name"),
        },
        "delete" => BranchEdit::Delete {
            refile_to: get(args, "refile-to"),
        },
        "demote" => BranchEdit::Demote {
            destination: get(args, "into").unwrap(),
        },
        _ => unreachable!("clap validates folder commands"),
    };
    let updates = args
        .get_many::<String>("rewrite-search")
        .unwrap_or_default()
        .map(String::as_str)
        .collect::<Vec<_>>();
    let updates = updates
        .chunks_exact(2)
        .map(|p| (p[0], p[1]))
        .collect::<Vec<_>>();
    if let Some(expected) = get(args, "expect") {
        let operation = library.apply_branch(folder, edit, &updates, expected)?;
        if args.get_flag("json") {
            write_json(output, &json!({ "operation": operation }))?;
        } else if let Some(operation) = operation {
            writeln!(output, "{operation}")?;
        }
        return Ok(());
    }
    let preview = library.preview_branch(folder, edit, &updates)?;
    if args.get_flag("json") {
        return Ok(write_json(output, &preview)?);
    }
    writeln!(output, "{}", preview.expected)?;
    if let Some(reason) = preview.blocked {
        writeln!(output, "blocked\t{reason}")?;
    }
    for impact in preview.impacts {
        match impact {
            NavigationImpact::Folder { id, from, to } => match to {
                Some(to) => writeln!(output, "folder\t{id}\t{from:?}\t{to:?}")?,
                None => writeln!(output, "folder\t{id}\t{from:?}\tremoved")?,
            },
            NavigationImpact::Overview {
                folder,
                note,
                retained,
            } => {
                let action = if retained { "keep" } else { "clear" };
                writeln!(output, "overview\t{folder}\t{note}\t{action}")?;
            }
            NavigationImpact::DefaultTemplate {
                folder,
                note,
                retained,
            } => {
                let action = if retained { "keep" } else { "clear" };
                writeln!(output, "default-template\t{folder}\t{note}\t{action}")?;
            }
            NavigationImpact::TemplateDestination { note, from, to } => {
                writeln!(output, "template-destination\t{note}\t{from:?}\t{to:?}")?;
            }
            NavigationImpact::Note {
                id,
                title,
                from,
                to,
                was_template,
                is_template,
            } => {
                let kind = |template| if template { "template" } else { "ordinary" };
                writeln!(
                    output,
                    "note\t{id}\t{title:?}\t{from:?}\t{to:?}\t{}\t{}",
                    kind(was_template),
                    kind(is_template)
                )?;
            }
            NavigationImpact::SavedSearch {
                id,
                name,
                query,
                replacement,
            } => match replacement {
                Some(to) => writeln!(output, "search-edit\t{id}\t{name:?}\t{query:?}\t{to:?}")?,
                None => writeln!(output, "search-review\t{id}\t{name:?}\t{query:?}")?,
            },
        }
    }
    Ok(())
}

fn run_merge(library: &Library, args: &ArgMatches, output: &mut impl Write) -> Result<(), Failure> {
    let source = get(args, "note").unwrap();
    let destination = get(args, "destination").unwrap();
    let mut choices = MergeChoices {
        overview: match get(args, "overview") {
            Some("set") => MergeOverview::Set,
            Some("clear") => MergeOverview::Clear,
            _ => MergeOverview::Keep,
        },
        ..MergeChoices::default()
    };
    choose_merge_fields(args, &mut choices)?;
    let encoded = if let Some(expected) = get(args, "expect") {
        serde_json::to_string(&library.apply_merge(source, destination, &choices, expected)?)
    } else {
        serde_json::to_string(&library.preview_merge(source, destination, &choices)?)
    };
    writeln!(output, "{}", encoded.unwrap())?;
    Ok(())
}

pub(super) fn choose_merge_fields(
    args: &ArgMatches,
    choices: &mut MergeChoices,
) -> Result<(), Failure> {
    let values = args
        .get_many::<String>("choose")
        .unwrap_or_default()
        .collect::<Vec<_>>();
    for pair in values.chunks_exact(2) {
        let side = match pair[1].as_str() {
            "source" => MergeSide::Source,
            "destination" => MergeSide::Destination,
            _ => {
                return Err(Failure::usage(
                    "Choose source or destination for each merge field",
                ));
            }
        };
        if choices.fields.insert(pair[0].clone(), side).is_some() {
            return Err(Failure::usage("Supply only one choice per merge field"));
        }
    }
    Ok(())
}

fn run_transfer(
    library: &Library,
    command: &str,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let source = get(args, "note").unwrap();
    let action = match command {
        "promote" => Transfer::Promote {
            name: get(args, "name").map(str::to_owned),
        },
        "extract" => {
            let range = if let Some(&start) = args.get_one::<usize>("section") {
                TransferRange::Section(start)
            } else {
                let mut bytes = args.get_many::<usize>("range").unwrap().copied();
                TransferRange::Selection(bytes.next().unwrap()..bytes.next().unwrap())
            };
            Transfer::Extract {
                range,
                title: get(args, "title").unwrap().into(),
                folder: get(args, "folder").map(str::to_owned),
                overview: args.get_flag("overview"),
                link: args.get_flag("link"),
            }
        }
        "refile" => Transfer::Refile {
            section: *args.get_one::<usize>("byte").unwrap(),
            destination: get(args, "destination").unwrap().into(),
            under: args.get_one::<usize>("under").copied(),
            link: args.get_flag("link"),
        },
        _ => unreachable!(),
    };
    if let Some(expected) = get(args, "expect") {
        let applied = library.apply_transfer(source, &action, expected)?;
        writeln!(output, "{}", serde_json::to_string(&applied).unwrap())?;
    } else {
        let preview = library.preview_transfer(source, &action)?;
        writeln!(output, "{}", serde_json::to_string(&preview).unwrap())?;
    }
    Ok(())
}
