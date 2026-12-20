use super::{
    Failure,
    metadata::{get, required, write_json},
};
use clap::{Arg, ArgAction, ArgMatches, Command, value_parser};
use mnemode::{AttachmentAction, AttachmentInput, AttachmentTarget, Library};
use std::{io::Write, num::NonZeroUsize, path::Path};

pub(super) fn command() -> Command {
    let metadata = |command: Command| {
        command
            .arg(required("note"))
            .arg(Arg::new("title").long("title"))
            .arg(Arg::new("description").long("description"))
    };
    let destructive = |command: Command| {
        command
            .arg(required("id"))
            .arg(
                Arg::new("expect")
                    .long("expect")
                    .required(true)
                    .help("Token from attachment preview"),
            )
            .arg(
                Arg::new("confirm")
                    .long("confirm")
                    .required(true)
                    .action(ArgAction::SetTrue),
            )
            .arg(
                Arg::new("backup")
                    .long("backup")
                    .value_name("NEW_DIRECTORY")
                    .help("Save the selected file or revision before removal"),
            )
    };
    Command::new("attachment")
        .about("Attach, detach, open and recover files")
        .subcommand_required(true)
        .subcommand(Command::new("preview")
            .about("Review purge SHA256 or expire OPERATION including affected notes and revision pins")
            .arg(required("action").value_parser(["purge","expire"])).arg(required("id")))
        .subcommand(destructive(Command::new("expire").about("Permanently expire one reviewed revision group by operation ID")))
        .subcommand(destructive(Command::new("purge").about("Permanently delete one reviewed, unpinned Trash file by SHA-256")))
        .subcommand(
            metadata(Command::new("import").about("Copy a file into managed storage"))
                .arg(required("path")),
        )
        .subcommand(
            metadata(Command::new("link").about("Record the absolute path of an external file"))
                .arg(required("path")),
        )
        .subcommand(metadata(
            Command::new("paste-image").about("Import a PNG from the desktop clipboard"),
        ))
        .subcommand(
            Command::new("list")
                .about("List attachments and check file availability")
                .arg(required("note"))
                .arg(Arg::new("json").long("json").action(ArgAction::SetTrue)),
        )
        .subcommand(
            Command::new("trash").about("List managed files in Trash and their reference counts as JSON")
        )
        .subcommand(
            Command::new("restore")
                .about("Recover one managed file from Trash for a selected note")
                .arg(required("note"))
                .arg(required("sha256"))
                .arg(Arg::new("name").long("name").help("Basename when creating a new attachment record")),
        )
        .subcommand(
            Command::new("detach")
                .about("Remove one listed entry and move the last managed copy to Trash")
                .arg(required("note"))
                .arg(required("number").value_parser(value_parser!(NonZeroUsize)))
                .arg(Arg::new("expect").long("expect").help("Require the note_sha256 from list --json")),
        )
        .subcommand(
            Command::new("open")
                .about("Open a listed attachment using the system application")
                .arg(required("note"))
                .arg(required("number").value_parser(value_parser!(NonZeroUsize))),
        )
}

pub(super) fn run(
    library: &Library,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let (command, args) = args.subcommand().expect("required attachment command");
    if matches!(command, "preview" | "purge" | "expire") {
        let mode = if command == "preview" {
            get(args, "action")
        } else {
            command
        };
        let action = if mode == "purge" {
            AttachmentAction::Purge(get(args, "id"))
        } else {
            AttachmentAction::Expire(get(args, "id"))
        };
        if command == "preview" {
            write_json(output, &library.preview_attachment(action)?)?;
        } else {
            let backup = args.get_one::<String>("backup").map(Path::new);
            writeln!(
                output,
                "{}",
                library.apply_attachment(action, get(args, "expect"), backup)?
            )?;
        }
        return Ok(());
    }
    if command == "trash" {
        return Ok(write_json(output, &library.attachment_trash()?)?);
    }
    let note = library.read_note(get(args, "note"))?;
    match command {
        "list" => {
            let rows = library.attachment_rows(&note)?;
            if args.get_flag("json") {
                write_json(output, &rows)?;
            } else {
                for row in rows {
                    let attachment = &row.attachment;
                    let (kind, location) = match &attachment.target {
                        AttachmentTarget::Managed { sha256, .. } => ("managed", sha256),
                        AttachmentTarget::External { path } => ("external", path),
                    };
                    writeln!(
                        output,
                        "{}\t{kind}\t{}\t{:?}\t{location:?}\t{:?}\t{:?}",
                        row.number,
                        row.status.label(),
                        attachment.target.name(),
                        attachment.title.as_deref().unwrap_or(""),
                        attachment.description.as_deref().unwrap_or("")
                    )?;
                }
            }
        }
        "detach" => {
            if let Some(expected) = args.get_one::<String>("expect")
                && &note
                    .digest()
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
                    != expected
            {
                return Err(mnemode::Error::Conflict {
                    detail: "Attachment list changed. Review it again".into(),
                }
                .into());
            }
            let number = args.get_one::<NonZeroUsize>("number").unwrap().get();
            writeln!(output, "{}", library.detach_attachment(&note, number)?)?;
        }
        "restore" => {
            let saved = library.restore_attachment(
                &note,
                get(args, "sha256"),
                args.get_one::<String>("name").map(String::as_str),
            )?;
            writeln!(output, "{}", saved.id())?;
        }
        "open" => {
            let number = args
                .get_one::<NonZeroUsize>("number")
                .expect("required attachment number");
            let status = crate::attachment_open::open(library, &note, number.get())?.wait()?;
            if !status.success() {
                return Err(Failure {
                    code: 1,
                    detail: format!(
                        "System opener failed ({status}). Check the desktop file association."
                    ),
                });
            }
        }
        _ => {
            let image;
            let source = match command {
                "import" => AttachmentInput::Import(Path::new(get(args, "path"))),
                "link" => AttachmentInput::External(Path::new(get(args, "path"))),
                "paste-image" => {
                    image = crate::clipboard::read_image().map_err(Failure::usage)?;
                    AttachmentInput::Bytes {
                        name: "clipboard.png",
                        bytes: &image,
                    }
                }
                _ => unreachable!("clap validates attachment commands"),
            };
            let saved = library.add_attachment(
                &note,
                source,
                args.get_one::<String>("title").cloned(),
                args.get_one::<String>("description").cloned(),
            )?;
            writeln!(output, "{}", saved.id())?;
        }
    }
    Ok(())
}
