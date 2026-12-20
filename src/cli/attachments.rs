use super::{
    Failure,
    metadata::{get, required, write_json},
};
use clap::{Arg, ArgAction, ArgMatches, Command, value_parser};
use mnemode::{AttachmentInput, AttachmentTarget, Library};
use std::{io::Write, num::NonZeroUsize, path::Path};

pub(super) fn command() -> Command {
    let metadata = |command: Command| {
        command
            .arg(required("note"))
            .arg(Arg::new("title").long("title"))
            .arg(Arg::new("description").long("description"))
    };
    Command::new("attachment")
        .about("Import, link, list and open files attached to a note")
        .subcommand_required(true)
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
