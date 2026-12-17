use super::Failure;
use clap::{Arg, ArgAction, ArgMatches, Command};
use mnemode::{
    BranchEdit, Library, NavigationImpact, NoteEdit,
    external::{EditCopy, Editor},
    settings::EditorCommand,
};
use std::io::{self, Read, Write};

fn required(name: &'static str) -> Arg {
    Arg::new(name).required(true)
}

fn option(name: &'static str) -> Arg {
    Arg::new(name).long(name)
}

fn branch(command: Command) -> Command {
    command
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
                .about("Preview or confirm a branch rename")
                .arg(required("name")),
        ))
        .subcommand(branch(
            Command::new("move")
                .about("Preview or confirm a branch move")
                .arg(required("parent").help("Destination folder or / for the root"))
                .arg(option("name").help("Choose a different sibling name")),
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
}

pub(super) fn note_command() -> Command {
    Command::new("note")
        .about("Create notes and change their titles or virtual homes")
        .subcommand_required(true)
        .subcommand(
            Command::new("new")
                .about("Create a note and print its ID")
                .arg(required("title"))
                .arg(option("folder"))
                .arg(option("text").help("Markdown text, or omit to read a nonterminal stdin")),
        )
        .subcommand(
            Command::new("edit")
                .about("Edit a private note copy in the trusted external editor")
                .arg(required("note")),
        )
        .subcommand(
            Command::new("rename")
                .about("Rename a note by ID or unique prefix")
                .arg(required("note"))
                .arg(required("title")),
        )
        .subcommand(
            Command::new("move")
                .about("Move a note by ID or unique prefix")
                .arg(required("note"))
                .arg(required("folder"))
                .arg(option("title").help("Choose a different destination title")),
        )
}

pub(super) fn external_edit(
    library: &Library,
    target: &str,
    command: Option<&EditorCommand>,
) -> Result<(), Failure> {
    let editor = Editor::resolve(command, library)?;
    let note = library.read_note(target)?;
    let copy = EditCopy::prepare(&note, note.body())?;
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
            &note,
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
    use std::io::IsTerminal;
    let (command, args) = args.subcommand().expect("required note command");
    let note = match command {
        "new" => {
            let mut input = String::new();
            if get(args, "text").is_none()
                && !io::stdin().is_terminal()
                && let Err(error) = io::stdin().lock().read_to_string(&mut input)
            {
                if error.kind() == io::ErrorKind::InvalidData {
                    return Err(Failure::usage("note input must be UTF-8"));
                }
                return Err(error.into());
            }
            library.create_note(
                get(args, "title").unwrap(),
                get(args, "folder"),
                get(args, "text").unwrap_or(&input),
            )?
        }
        "rename" => {
            let base = library.read_note(get(args, "note").unwrap())?;
            library.edit_note(
                &base,
                NoteEdit {
                    title: get(args, "title"),
                    body: None,
                },
            )?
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

pub(super) fn run_tree(
    library: &Library,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    for folder in library.tree(get(args, "folder"))? {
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
        if let Some(operation) = library.apply_branch(folder, edit, &updates, expected)? {
            writeln!(output, "{operation}")?;
        }
        return Ok(());
    }
    let preview = library.preview_branch(folder, edit, &updates)?;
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
