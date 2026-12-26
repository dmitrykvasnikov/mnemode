use super::{Failure, find, json_flag, metadata::write_json};
use clap::{Arg, ArgMatches, Command};
use mnemode::{Library, SwitchMatch};
use std::io::Write;

pub(super) fn switch_command() -> Command {
    Command::new("switch")
        .about("Find and open ordinary notes by name, alias, folder or ID")
        .subcommand_required(true)
        .subcommand(
            Command::new("list")
                .about("Rank matches or list recent notes")
                .arg(json_flag())
                .arg(Arg::new("query").value_name("QUERY").default_value("")),
        )
        .subcommand(
            Command::new("open")
                .about("Print a selected note body and record the open")
                .arg(note_id())
                .arg(
                    Arg::new("query")
                        .long("query")
                        .value_name("QUERY")
                        .help("Switcher text used to find the selected note"),
                ),
        )
}

pub(super) fn bookmark_command() -> Command {
    Command::new("bookmark")
        .about("Manage the library's ordered bookmarks")
        .subcommand_required(true)
        .subcommand(
            Command::new("list")
                .about("List bookmarks including unavailable targets")
                .arg(json_flag()),
        )
        .subcommand(
            Command::new("add")
                .about("Bookmark an ordinary note")
                .arg(note_id()),
        )
        .subcommand(
            Command::new("remove")
                .about("Remove a bookmark")
                .arg(note_id()),
        )
}

pub(super) fn search_command() -> Command {
    Command::new("search")
        .about("Manage and run named searches in this library")
        .subcommand_required(true)
        .subcommand(
            Command::new("list")
                .about("List saved IDs, names and query text")
                .arg(json_flag()),
        )
        .subcommand(
            Command::new("save")
                .about("Save a named search")
                .arg(name())
                .arg(query()),
        )
        .subcommand(
            Command::new("edit")
                .about("Replace query text")
                .arg(target())
                .arg(query()),
        )
        .subcommand(
            Command::new("rename")
                .about("Change the search name")
                .arg(target())
                .arg(name()),
        )
        .subcommand(
            Command::new("delete")
                .about("Delete a saved search")
                .arg(target()),
        )
        .subcommand(find::result_options(
            Command::new("run")
                .about("Run a saved search on current notes")
                .arg(target()),
        ))
        .subcommand(
            Command::new("history")
                .about("List recently run query text in this local library")
                .arg(json_flag()),
        )
}

fn note_id() -> Arg {
    Arg::new("id")
        .value_name("NOTE_ID")
        .required(true)
        .help("Full note ID or unique prefix")
}

fn target() -> Arg {
    Arg::new("target").value_name("ID_OR_NAME").required(true)
}

fn name() -> Arg {
    Arg::new("name").value_name("NAME").required(true)
}

fn query() -> Arg {
    Arg::new("query").value_name("QUERY").required(true)
}

pub(super) fn run_switch(
    path: &std::path::Path,
    overrides: mnemode::settings::Overrides,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let (command, args) = args.subcommand().expect("required subcommand");
    let (library, picker) = match command {
        "list" => {
            let (library, picker) = Library::open_switcher(path)?;
            (library, Some(picker))
        }
        "open" => (Library::open(path)?, None),
        _ => unreachable!("clap validates switch commands"),
    };
    super::preferences::warn(
        &mnemode::settings::Settings::load(Some(&library), overrides).diagnostics,
    );
    if let Some(picker) = picker {
        let notes = picker.rank(argument(args, "query"))?;
        if args.get_flag("json") {
            return Ok(write_json(output, &notes)?);
        }
        for note in notes {
            print_note(output, &note)?;
        }
    } else {
        let query = args.get_one::<String>("query").map(String::as_str);
        let note = library.open_switch_note(argument(args, "id"), query)?;
        output.write_all(note.body().as_bytes())?;
    }
    Ok(())
}

pub(super) fn run_bookmark(
    library: &Library,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let (command, args) = args.subcommand().expect("required subcommand");
    match command {
        "list" => {
            let bookmarks = library.bookmarks()?;
            if args.get_flag("json") {
                return Ok(write_json(output, &bookmarks)?);
            }
            for entry in bookmarks {
                if let Some(note) = entry.note {
                    print_note(output, &note)?;
                } else {
                    writeln!(output, "{}\tunavailable", entry.id)?;
                }
            }
        }
        "add" | "remove" => library.set_bookmark(argument(args, "id"), command == "add")?,
        _ => unreachable!("clap validates bookmark commands"),
    }
    Ok(())
}

pub(super) fn run_search(
    library: &Library,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let (command, args) = args.subcommand().expect("required subcommand");
    match command {
        "list" => {
            let searches = library.saved_searches()?;
            if args.get_flag("json") {
                return Ok(write_json(output, &searches)?);
            }
            for entry in searches {
                writeln!(output, "{}\t{:?}\t{:?}", entry.id, entry.name, entry.query)?;
            }
        }
        "save" => {
            let entry = library.save_search(argument(args, "name"), argument(args, "query"))?;
            writeln!(output, "{}", entry.id)?;
        }
        "edit" => library.edit_search(argument(args, "target"), argument(args, "query"))?,
        "rename" => library.rename_search(argument(args, "target"), argument(args, "name"))?,
        "delete" => library.delete_search(argument(args, "target"))?,
        "run" => {
            return find::print(
                library.run_search(argument(args, "target"), find::options(args))?,
                args,
                output,
            );
        }
        "history" => {
            let history = library.search_history()?;
            if args.get_flag("json") {
                return Ok(write_json(output, &history)?);
            }
            for query in history {
                writeln!(output, "{query:?}")?;
            }
        }
        _ => unreachable!("clap validates search commands"),
    }
    Ok(())
}

fn argument<'a>(args: &'a ArgMatches, name: &str) -> &'a str {
    args.get_one::<String>(name)
        .expect("required or default argument")
}

fn print_note(output: &mut impl Write, note: &SwitchMatch) -> Result<(), std::io::Error> {
    writeln!(
        output,
        "{}\t{:?}\t{:?}",
        note.id, note.folder_path, note.title
    )
}
