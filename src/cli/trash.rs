use super::{
    Failure,
    metadata::{get, required, write_json},
};
use clap::{Arg, ArgAction, ArgMatches, Command, value_parser};
use mnemode::{Error, Library, TrashAction};
use std::{
    io::{self, IsTerminal, Write},
    path::PathBuf,
};

pub(super) fn command() -> Command {
    let selection = |command: Command| {
        command
            .arg(
                Arg::new("note")
                    .help("Full note ID or unique prefix")
                    .required_unless_present("all"),
            )
            .arg(
                Arg::new("all")
                    .long("all")
                    .action(ArgAction::SetTrue)
                    .help("Select every trashed note")
                    .conflicts_with("note"),
            )
    };
    let expect = || {
        Arg::new("expect")
            .long("expect")
            .value_name("TOKEN")
            .help("Apply the exact plan returned by trash preview")
    };
    Command::new("trash")
        .about("Review, move, restore and permanently remove notes in this library")
        .subcommand_required(true)
        .subcommand(Command::new("list").about("List trashed notes as JSON"))
        .subcommand(selection(
            Command::new("preview")
                .about("Review incoming references, roles, managed file usage and retained history")
                .arg(required("action").value_parser(["move", "purge"])),
        ))
        .subcommand(
            Command::new("move")
                .about("Move an active note to Trash")
                .arg(required("note"))
                .arg(expect()),
        )
        .subcommand(
            Command::new("restore")
                .about("Restore a trashed note with its original ID")
                .arg(required("note"))
                .arg(
                    Arg::new("title")
                        .long("title")
                        .value_name("TITLE")
                        .help("Choose a different title"),
                )
                .arg(
                    Arg::new("folder")
                        .long("folder")
                        .value_name("FOLDER")
                        .help("Choose an existing folder"),
                ),
        )
        .subcommand(selection(
            Command::new("purge")
                .about("Permanently remove selected trashed notes")
                .arg(expect())
                .arg(
                    Arg::new("confirm")
                        .long("confirm")
                        .action(ArgAction::SetTrue)
                        .requires("expect")
                        .help("Explicitly confirm the reviewed purge"),
                )
                .arg(
                    Arg::new("backup")
                        .long("backup")
                        .value_name("NEW_DIRECTORY")
                        .value_parser(value_parser!(PathBuf))
                        .help("Save copies of the selected Markdown before purging"),
                ),
        ))
}

pub(super) fn run(
    library: &Library,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let (command, args) = args.subcommand().expect("required Trash command");
    match command {
        "list" => write_json(output, &library.trashed_notes()?)?,
        "restore" => {
            let restored = library.restore_trashed(
                get(args, "note"),
                args.get_one::<String>("folder").map(String::as_str),
                args.get_one::<String>("title").map(String::as_str),
            )?;
            for file in restored.unavailable_files {
                if file.status == mnemode::AttachmentStatus::Unavailable {
                    eprintln!(
                        "Managed file {} is damaged, duplicated or inaccessible. Run doctor before recovery.",
                        file.sha256
                    );
                } else if file.in_trash {
                    eprintln!(
                        "Managed file {} is recoverable individually from trash/files/{}. Run attachment restore {} {}.",
                        file.sha256,
                        file.sha256,
                        restored.note.id(),
                        file.sha256,
                    );
                } else {
                    eprintln!(
                        "Managed file {} is missing from files and Trash.",
                        file.sha256
                    );
                }
            }
            writeln!(output, "{}", restored.operation)?;
        }
        "preview" | "move" | "purge" => {
            let target = args.get_one::<String>("note").map(String::as_str);
            let mode = if command == "preview" {
                get(args, "action")
            } else {
                command
            };
            let purge = mode == "purge";
            let action = if purge {
                TrashAction::Purge(target)
            } else {
                TrashAction::Move(
                    target.ok_or_else(|| Failure::usage("preview move requires one note ID"))?,
                )
            };
            if command == "preview" {
                write_json(output, &library.preview_trash(action)?)?;
                return Ok(());
            }
            let expected = args.get_one::<String>("expect");
            let confirmed = !purge || args.get_flag("confirm");
            let backup = purge.then(|| args.get_one::<PathBuf>("backup")).flatten();
            let token = if let Some(expected) = expected.filter(|_| confirmed) {
                expected.clone()
            } else {
                if !(io::stdin().is_terminal()
                    && io::stdout().is_terminal()
                    && io::stderr().is_terminal())
                {
                    return Err(Failure::usage(if purge {
                        "purge requires --expect TOKEN from trash preview and --confirm. Use --backup NEW_DIRECTORY to save the selected Markdown first"
                    } else {
                        "move requires --expect TOKEN from trash preview"
                    }));
                }
                let preview = library.preview_trash(action)?;
                if expected.is_some_and(|expected| expected != &preview.expected) {
                    return Err(Error::Conflict {
                        detail: "Trash preview changed. Review it again".into(),
                    }
                    .into());
                }
                let mut stderr = io::stderr().lock();
                write_json(&mut stderr, &preview)?;
                if purge {
                    if backup.is_none() {
                        writeln!(
                            stderr,
                            "To save Markdown before permanent removal, cancel and repeat with --backup NEW_DIRECTORY."
                        )?;
                    }
                    write!(
                        stderr,
                        "Permanently remove these notes? Type purge to confirm. "
                    )?;
                } else {
                    write!(stderr, "Move this note to Trash? [y/N] ")?;
                }
                stderr.flush()?;
                drop(stderr);
                let mut answer = String::new();
                io::stdin().read_line(&mut answer)?;
                if (purge && answer.trim() != "purge")
                    || (!purge
                        && !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes"))
                {
                    return Err(Failure {
                        code: 130,
                        detail: "Trash operation cancelled".into(),
                    });
                }
                preview.expected
            };
            writeln!(
                output,
                "{}",
                library.apply_trash(action, &token, backup.map(PathBuf::as_path))?
            )?;
        }
        _ => unreachable!("clap validates Trash commands"),
    }
    Ok(())
}
