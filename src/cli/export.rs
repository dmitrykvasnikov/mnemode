use super::{
    Failure,
    metadata::{get, required, write_json},
};
use clap::{Arg, ArgAction, ArgMatches, Command};
use mnemode::{ExportOptions, ExportPreview, Library};
use std::{io::Write, path::Path};

pub(super) fn command() -> Command {
    Command::new("export")
        .about("Preview or write an original or portable Markdown export")
        .arg(required("destination").help("New export directory"))
        .arg(
            Arg::new("dry-run")
                .long("dry-run")
                .action(ArgAction::SetTrue)
                .conflicts_with("expect")
                .help("Review export paths and links without writing"),
        )
        .arg(
            Arg::new("expect")
                .long("expect")
                .required_unless_present("dry-run")
                .help("Apply the reviewed dry-run token with the same selections"),
        )
        .arg(
            Arg::new("note")
                .long("note")
                .action(ArgAction::Append)
                .conflicts_with("folder")
                .help("Select a note by ID or unique prefix (repeatable)"),
        )
        .arg(
            Arg::new("folder")
                .long("folder")
                .help("Select a subtree by folder ID or absolute virtual path"),
        )
        .arg(
            Arg::new("portable")
                .long("portable")
                .action(ArgAction::SetTrue)
                .help("Render links and folder paths for reading in Markdown viewers"),
        )
        .arg(
            Arg::new("asset")
                .long("asset")
                .action(ArgAction::Append)
                .conflicts_with("no-assets")
                .help("Include a referenced managed SHA-256 digest (repeatable, defaults to all)"),
        )
        .arg(
            Arg::new("no-assets")
                .long("no-assets")
                .action(ArgAction::SetTrue)
                .help("Exclude all managed files"),
        )
        .arg(
            Arg::new("json")
                .long("json")
                .action(ArgAction::SetTrue)
                .help("Print the preview or result as JSON"),
        )
}

pub(super) fn run(
    library: &Library,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let destination = Path::new(get(args, "destination"));
    let selections = |key| {
        args.get_many::<String>(key)
            .into_iter()
            .flatten()
            .cloned()
            .collect()
    };
    let options = ExportOptions {
        notes: selections("note"),
        folder: args.get_one::<String>("folder").cloned(),
        portable: args.get_flag("portable"),
        assets: selections("asset"),
        no_assets: args.get_flag("no-assets"),
    };
    let expected = args.get_one::<String>("expect");
    let preview = if let Some(expected) = expected {
        library.apply_export(destination, &options, expected)?
    } else {
        library.preview_export(destination, &options)?
    };
    if args.get_flag("json") {
        write_json(output, &preview)?;
    } else {
        report(output, &preview)?;
        if expected.is_some() {
            writeln!(output, "Export published with mnemode-export.json")?;
        } else {
            writeln!(output, "Apply with --expect {}", preview.expected)?;
        }
    }
    Ok(())
}

fn report(output: &mut impl Write, preview: &ExportPreview) -> std::io::Result<()> {
    let export = &preview.manifest;
    writeln!(
        output,
        "{} export to {:?} · {} note(s), {} managed file(s)",
        if export.portable {
            "Portable"
        } else {
            "Original"
        },
        preview.destination,
        export.notes.len(),
        export.assets.len(),
    )?;
    for folder in &export.folders {
        writeln!(output, "Folder {:?} → {:?}", folder.name, folder.path)?;
    }
    for note in &export.notes {
        writeln!(
            output,
            "{} {:?} → {:?}",
            note.id, note.source_path, note.path
        )?;
    }
    for asset in &export.assets {
        writeln!(output, "Managed file {} → {:?}", asset.sha256, asset.path)?;
    }
    for detail in &export.details {
        writeln!(output, "{}", detail.replace(char::is_control, " "))?;
    }
    Ok(())
}
