use super::{
    Failure,
    metadata::{get, required, write_json},
};
use clap::{Arg, ArgAction, ArgMatches, Command};
use mnemode::{ExternalReference, Library, RelatedAction};
use std::io::{self, IsTerminal, Write};

pub(super) fn related_command() -> Command {
    let change = |name, about| {
        Command::new(name)
            .about(about)
            .arg(required("note"))
            .arg(required("target"))
            .arg(
                Arg::new("reciprocal")
                    .long("reciprocal")
                    .help("Apply the same change to the reverse entry")
                    .action(ArgAction::SetTrue)
                    .conflicts_with("one-way"),
            )
            .arg(
                Arg::new("one-way")
                    .long("one-way")
                    .help("Change only the source list")
                    .action(ArgAction::SetTrue),
            )
            .arg(
                Arg::new("remember")
                    .long("remember")
                    .help("Save the answer separately for this action in this local library")
                    .action(ArgAction::SetTrue),
            )
    };
    Command::new("related")
        .about("List and edit curated note relationships")
        .subcommand_required(true)
        .subcommand(
            Command::new("list")
                .about("List curated target IDs as JSON")
                .arg(required("note")),
        )
        .subcommand(change(
            "add",
            "Add a related note with an optional reciprocal entry",
        ))
        .subcommand(change(
            "remove",
            "Remove an entry with an optional reciprocal removal",
        ))
}

pub(super) fn reference_command() -> Command {
    Command::new("reference")
        .about("List and edit external citations")
        .subcommand_required(true)
        .subcommand(
            Command::new("list")
                .about("List external citations as JSON")
                .arg(required("note")),
        )
        .subcommand(
            Command::new("set")
                .about("Replace the ordered reference list with a JSON array")
                .arg(required("note"))
                .arg(required("entries")),
        )
}

pub(super) fn run_related(
    library: &Library,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let (command, args) = args.subcommand().expect("required related command");
    let source = get(args, "note");
    if command == "list" {
        return Ok(write_json(output, &library.related_notes(source)?)?);
    }
    let action = if command == "add" {
        RelatedAction::Add
    } else {
        RelatedAction::Remove
    };
    let edit = library.prepare_related(source, get(args, "target"), action)?;
    let explicit = if args.get_flag("reciprocal") {
        Some(true)
    } else if args.get_flag("one-way") {
        Some(false)
    } else {
        None
    };
    let mut remember = args.get_flag("remember");
    let choice = if let Some(value) = explicit {
        value
    } else if !edit.needs_choice() {
        if remember {
            return Err(Failure::usage(
                "--remember requires an answer or an explicit choice",
            ));
        }
        false
    } else if let Some(value) = library.related_preference(action)? {
        value
    } else if io::stdin().is_terminal() && io::stdout().is_terminal() && io::stderr().is_terminal()
    {
        let (source, target) = edit.titles();
        let prompt = if action == RelatedAction::Add {
            format!("Also add {source:?} to {target:?}'s related notes?")
        } else {
            format!("Also remove {source:?} from {target:?}'s related notes?")
        };
        let value = ask(&prompt)?;
        remember = remember || ask("Remember this answer for this library?")?;
        value
    } else {
        return Err(Failure::usage("choose --reciprocal or --one-way"));
    };
    let operation = library.apply_related(&edit, choice)?;
    if let Some(operation) = &operation {
        writeln!(output, "{operation}")?;
    }
    if remember {
        library
            .remember_related_preference(action, choice)
            .map_err(|error| Failure {
                code: 1,
                detail: if let Some(operation) = operation {
                    format!(
                        "revision {operation} committed; could not remember the choice: {error}"
                    )
                } else {
                    format!("could not remember the choice: {error}")
                },
            })?;
    }
    Ok(())
}

pub(super) fn run_reference(
    library: &Library,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let (command, args) = args.subcommand().expect("required reference command");
    let note = get(args, "note");
    if command == "list" {
        write_json(output, &library.external_references(note)?)?;
    } else {
        let entries: Vec<ExternalReference> =
            serde_json::from_str(get(args, "entries")).map_err(|error| {
                Failure::usage(&format!("expected a JSON array of references: {error}"))
            })?;
        let base = library.read_note(note)?;
        library.set_external_references(&base, &entries)?;
    }
    Ok(())
}

fn ask(question: &str) -> Result<bool, Failure> {
    loop {
        eprint!("{question} [y/n] ");
        io::stderr().flush()?;
        let mut line = String::new();
        if io::stdin().read_line(&mut line)? == 0 {
            return Err(Failure::usage("no answer received"));
        }
        match line.trim().to_ascii_lowercase().as_str() {
            "y" | "yes" => return Ok(true),
            "n" | "no" => return Ok(false),
            _ => {}
        }
    }
}
