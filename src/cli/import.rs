use super::{
    Failure,
    metadata::{get, required, write_json},
};
use clap::{Arg, ArgAction, ArgMatches, Command};
use mnemode::{ImportOptions, ImportPreview, Library};
use std::{io::Write, path::Path};

pub(super) fn command() -> Command {
    Command::new("import")
        .about("Preview or apply a Markdown import or original export transfer")
        .arg(required("source").help("Markdown file, source directory, or original export"))
        .arg(
            Arg::new("dry-run")
                .long("dry-run")
                .action(ArgAction::SetTrue)
                .conflicts_with("expect")
                .help("Report the plan without importing"),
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
                .help("Include a root-relative Markdown path (repeatable, defaults to all)"),
        )
        .arg(
            Arg::new("asset")
                .long("asset")
                .action(ArgAction::Append)
                .help("Select a referenced root-relative asset (repeatable, defaults to bundled assets for transfer)"),
        )
        .arg(
            Arg::new("rename")
                .long("rename")
                .action(ArgAction::SetTrue)
                .help("Rename incoming title collisions by adding a numeric suffix"),
        )
        .arg(Arg::new("json").long("json").action(ArgAction::SetTrue))
}

pub(super) fn run(
    library: &Library,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let source = Path::new(get(args, "source"));
    let paths = |key| {
        args.get_many::<String>(key)
            .into_iter()
            .flatten()
            .cloned()
            .collect()
    };
    let options = ImportOptions {
        notes: paths("note"),
        assets: paths("asset"),
        rename_collisions: args.get_flag("rename"),
    };
    let json = args.get_flag("json");
    if let Some(expected) = args.get_one::<String>("expect") {
        let result = library.apply_import(source, &options, expected)?;
        if json {
            write_json(output, &result)?;
        } else {
            report(output, &result.preview)?;
            writeln!(
                output,
                "Imported {} note(s), installed {} new asset(s){}",
                result.notes,
                result.installed_assets,
                result
                    .operation
                    .map_or_else(String::new, |id| format!(" · revision {id}"))
            )?;
        }
    } else {
        let preview = library.preview_import(source, &options)?;
        if json {
            write_json(output, &preview)?;
        } else {
            report(output, &preview)?;
            writeln!(output, "Apply with --expect {}", preview.expected)?;
        }
    }
    Ok(())
}

fn report(output: &mut impl Write, preview: &ImportPreview) -> std::io::Result<()> {
    writeln!(output, "Source {:?}", preview.source)?;
    for folder in &preview.folders {
        writeln!(output, "Create virtual folder {folder:?}")?;
    }
    for note in &preview.notes {
        write!(output, "{:?} · {}", note.source, note.detail)?;
        if let Some(destination) = &note.destination {
            write!(
                output,
                " → {:?} / {:?} ({})",
                destination.folder,
                destination.title,
                destination.path.escape_debug()
            )?;
        }
        writeln!(output)?;
    }
    for detail in &preview.details {
        let clean = detail.replace(char::is_control, " ");
        writeln!(output, "{clean}")?;
    }
    Ok(())
}
