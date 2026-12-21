use super::{
    Failure,
    metadata::{get, required, write_json},
};
use clap::{Arg, ArgAction, ArgMatches, Command};
use mnemode::{Library, restore_backup, verify_backup};
use std::{io::Write, path::Path};

const WARNING: &str = "Backups contain sensitive text, including private Scratch, drafts, editor copies, history, settings and external paths. Keep them private.";

fn archive(command: Command) -> Command {
    command
        .arg(required("archive").help("Backup directory"))
        .arg(
            Arg::new("json")
                .long("json")
                .action(ArgAction::SetTrue)
                .help("Print the verified manifest"),
        )
}

pub(super) fn command() -> Command {
    Command::new("backup")
        .about("Create or verify an offline library backup")
        .subcommand_required(true)
        .subcommand(archive(Command::new("create")
            .about("Back up the selected library to a new directory")
            .after_help(WARNING)))
        .subcommand(archive(Command::new("verify")
            .about("Check the manifest and all payloads without restoring")))
        .after_help("mnemode --library ./notes backup create ./backup\nmnemode backup verify ./backup --json\nmnemode restore ./backup ./recovered")
}

pub(super) fn restore_command() -> Command {
    archive(Command::new("restore"))
        .about("Verify a backup, restore to a fresh directory and rebuild the index")
        .arg(required("destination").help("New library directory"))
        .after_help("mnemode restore ./backup ./recovered\nRestores private state into a separate local scope. Never replaces an existing library.")
}

pub(super) fn run(
    command: &str,
    args: &ArgMatches,
    library: Option<&Path>,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let (action, args) = args.subcommand().unwrap_or((command, args));
    let archive = Path::new(get(args, "archive"));
    if action != "create" && library.is_some() {
        return Err(Failure::usage(
            "omit --library for backup verify and restore. Pass a new destination to restore",
        ));
    }
    let (result, message) = match action {
        "create" => {
            let path = library.ok_or_else(|| Failure {
                code: 3,
                detail: "select a library with --library PATH".into(),
            })?;
            eprintln!("mnemode: {WARNING}");
            (
                Library::open(path)?.backup(archive)?,
                "Created verified backup",
            )
        }
        "verify" => (verify_backup(archive)?, "Verified backup"),
        "restore" => (
            restore_backup(archive, Path::new(get(args, "destination")))?,
            "Restored and checked library",
        ),
        _ => unreachable!("clap validates backup commands"),
    };
    if args.get_flag("json") {
        write_json(output, &result)?;
    } else {
        let c = result.counts;
        writeln!(
            output,
            "{message} · {} · {} files",
            result.library_id,
            result.files.len()
        )?;
        writeln!(
            output,
            "{} notes, {} templates, {} in Trash, {} folders, {} searches, {} bookmarks",
            c.active, c.templates, c.trash, c.folders, c.searches, c.bookmarks
        )?;
        writeln!(
            output,
            "{} tasks, {} links, {} revisions, {} managed files, {} files in Trash",
            c.tasks, c.links, c.revisions, c.managed, c.trashed_files
        )?;
        for path in result.private_state {
            writeln!(output, "Private {path:?}")?;
        }
        for path in result.external_dependencies {
            writeln!(output, "External file required separately {path:?}")?;
        }
    }
    Ok(output.flush()?)
}
