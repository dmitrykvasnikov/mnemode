use super::{Failure, warn_coverage};
use clap::{Arg, ArgAction, ArgMatches, Command, value_parser};
use mnemode::{
    Library, TaskChange, TaskEdit, TaskSelection, early_message,
    index::{TaskFilter, TaskState},
};
use std::io::{self, Write};

pub(super) fn command() -> Command {
    let edit = |name, help| {
        Command::new(name)
            .about(help)
            .arg(Arg::new("note").required(true).help("Full note ID"))
            .arg(
                Arg::new("byte")
                    .required(true)
                    .value_parser(value_parser!(usize))
                    .help("State marker byte in the full file"),
            )
            .arg(
                Arg::new("expect")
                    .long("expect")
                    .required(true)
                    .value_name("DIGEST")
                    .help("Reviewed source digest from tasks list"),
            )
    };
    Command::new("tasks")
        .about("List and edit explicit tasks in ordinary notes")
        .subcommand_required(true)
        .subcommand(
            Command::new("list")
                .about("List tasks and their source positions")
                .arg(
                    Arg::new("folder")
                        .long("folder")
                        .value_name("FOLDER")
                        .help("Filter by folder and its descendants"),
                )
                .arg(
                    Arg::new("note")
                        .long("note")
                        .value_name("NOTE")
                        .help("Filter by full note ID or unique ID prefix"),
                )
                .arg(
                    Arg::new("tag")
                        .long("tag")
                        .value_name("TAG")
                        .action(ArgAction::Append)
                        .help("Require a note tag; repeat to require multiple tags"),
                )
                .arg(
                    Arg::new("state")
                        .long("state")
                        .value_name("STATE")
                        .value_parser(value_parser!(TaskState))
                        .default_value("open")
                        .help("Show open, completed or all tasks"),
                )
                .arg(
                    Arg::new("json")
                        .long("json")
                        .action(ArgAction::SetTrue)
                        .help("Print an array with task details and source ranges"),
                ),
        )
        .subcommand(
            edit("complete", "Complete the task at a reviewed position").arg(
                Arg::new("allow-early")
                    .long("allow-early")
                    .action(ArgAction::SetTrue)
                    .help("Complete even when checklist items or subtasks remain open"),
            ),
        )
        .subcommand(edit("reopen", "Reopen the task at a reviewed position"))
}

pub(super) fn run(
    library: &Library,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let (command, args) = args.subcommand().expect("required task command");
    let value = |name| args.get_one::<String>(name).map(String::as_str);
    if command == "list" {
        let tags: Vec<_> = args
            .get_many::<String>("tag")
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect();
        let result = library.tasks(TaskFilter {
            folder: value("folder"),
            note: value("note"),
            tags: &tags,
            state: *args.get_one::<TaskState>("state").expect("default state"),
        })?;
        warn_coverage(&result.report);
        if args.get_flag("json") {
            serde_json::to_writer(&mut *output, &result.rows).map_err(io::Error::other)?;
            writeln!(output)?;
        } else {
            for row in result.rows {
                let state = if row.task.completed { "DONE" } else { "TODO" };
                writeln!(
                    output,
                    "{}\t{}\t{}\t{}\t{}\t{:?}\t{:?}\t{:?}\t{}",
                    row.note_id,
                    row.task.marker.start,
                    row.digest,
                    state,
                    row.task.line + 1,
                    row.path,
                    row.title,
                    row.task.label,
                    row.task.progress.display()
                )?;
            }
        }
    } else {
        let selection = TaskSelection {
            note: value("note").expect("required note"),
            byte: *args.get_one::<usize>("byte").expect("required byte"),
            digest: value("expect").expect("required digest"),
        };
        let edit = match command {
            "complete" if args.get_flag("allow-early") => TaskEdit::CompleteEarly,
            "complete" => TaskEdit::Complete,
            _ => TaskEdit::Reopen,
        };
        let (note, offer) = match library.edit_task(selection, edit)? {
            TaskChange::Early(progress) => {
                return Err(mnemode::Error::Invalid {
                    path: None,
                    detail: format!(
                        "{} Re-run with --allow-early to proceed.",
                        early_message(progress)
                    ),
                }
                .into());
            }
            TaskChange::Saved { note, offer } => (note, offer),
        };
        if let Some(byte) = offer {
            eprintln!(
                "Parent task at byte {byte} is ready to complete. List again for its current digest."
            );
        }
        writeln!(output, "{}", note.id())?;
    }
    Ok(())
}
