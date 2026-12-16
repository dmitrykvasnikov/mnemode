use super::{Failure, warn_coverage};
use clap::{Arg, ArgAction, ArgMatches, Command};
use mnemode::{
    Library,
    index::{FindOptions, FindResult},
};
use std::{io::Write, path::Path};

pub(super) fn command() -> Command {
    result_options(Command::new("find")
        .about("Find passages and filter ordinary notes")
        .arg(Arg::new("query").value_name("QUERY").required(true)
            .help("One shell argument with words, phrases, or filters"))
        .after_help("Example: mnemode --library ./notes find '\"replication lag\" -windows folder:Linux'\nUse -- before a query beginning with '-'. AND binds more tightly than OR."))
}

pub(super) fn result_options(command: Command) -> Command {
    command
        .arg(
            Arg::new("json")
                .long("json")
                .action(ArgAction::SetTrue)
                .help("Print an array with note paths, digests and passage coordinates"),
        )
        .arg(
            Arg::new("time-zone")
                .long("time-zone")
                .value_name("IANA_ZONE")
                .default_value("UTC")
                .help("Time zone for local dates and rolling days or weeks"),
        )
}

pub(super) fn options(args: &ArgMatches) -> FindOptions<'_> {
    FindOptions {
        time_zone: args
            .get_one::<String>("time-zone")
            .expect("default time zone"),
        ..FindOptions::default()
    }
}

pub(super) fn run(path: &Path, args: &ArgMatches, output: &mut impl Write) -> Result<(), Failure> {
    let query = args.get_one::<String>("query").expect("required query");
    print(
        Library::search_path(path, query, options(args))?,
        args,
        output,
    )
}

pub(super) fn print(
    result: FindResult,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    warn_coverage(&result.report);
    if args.get_flag("json") {
        serde_json::to_writer(&mut *output, &result.hits).map_err(std::io::Error::other)?;
        writeln!(output)?;
        return Ok(());
    }
    for hit in result.hits {
        writeln!(
            output,
            "{}\t{:?}\t{:?}\t{:?}",
            hit.id, hit.folder_path, hit.path, hit.title
        )?;
        for passage in &hit.passages {
            writeln!(
                output,
                "  {}:{}\t{:?}",
                passage.line + 1,
                passage.column + 1,
                passage.excerpt
            )?;
        }
        for metadata in &hit.metadata_matches {
            writeln!(output, "  {:?}", metadata)?;
        }
        if hit.passages.is_empty() && hit.metadata_matches.is_empty() && !hit.preview.is_empty() {
            writeln!(output, "  {:?}", hit.preview)?;
        }
    }
    Ok(())
}
