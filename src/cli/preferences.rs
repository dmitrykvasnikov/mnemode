use super::Failure;
use crate::tui::keymap::Keymap;
use clap::{Arg, ArgAction, ArgMatches, Command, value_parser};
use mnemode::{
    Library,
    settings::{self, Overrides, Profile, Settings},
};
use serde_json::json;
use std::{
    io::{self, Write},
    num::NonZeroUsize,
};

pub(super) fn flags(command: Command) -> Command {
    command
        .arg(
            Arg::new("profile")
                .long("profile")
                .global(true)
                .value_parser(["default", "emacs", "vim"])
                .help("Select a keyboard profile for this run"),
        )
        .arg(
            Arg::new("color")
                .long("color")
                .global(true)
                .value_parser(value_parser!(bool))
                .help("Enable or disable editor color for this run"),
        )
        .arg(
            Arg::new("tabs")
                .long("tabs")
                .global(true)
                .value_parser(value_parser!(bool))
                .help("Show or hide editor tabs for this run"),
        )
}

pub(super) fn overrides(matches: &ArgMatches) -> Overrides {
    Overrides {
        profile: matches
            .get_one::<String>("profile")
            .map(|profile| match profile.as_str() {
                "emacs" => Profile::Emacs,
                "vim" => Profile::Vim,
                _ => Profile::Default,
            }),
        color: matches.get_one::<bool>("color").copied(),
        tabs: matches.get_one::<bool>("tabs").copied(),
        revision_limit: matches.get_one::<NonZeroUsize>("revision-limit").copied(),
    }
}

pub(super) fn command() -> Command {
    fn local() -> Arg {
        Arg::new("local")
            .long("local")
            .action(ArgAction::SetTrue)
            .help("Select settings private to the current library")
    }
    Command::new("settings")
        .about("Inspect effective preferences and key bindings")
        .arg(
            Arg::new("json")
                .long("json")
                .action(ArgAction::SetTrue)
                .help("Write structured effective settings"),
        )
        .subcommand(
            Command::new("path")
                .about("Print the editable settings path, creating its private directory")
                .arg(local()),
        )
        .subcommand(
            Command::new("reset")
                .about("Move settings to a backup and restore inherited values")
                .arg(local()),
        )
}

pub(super) fn run(
    library: Option<&Library>,
    overrides: Overrides,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    match args.subcommand() {
        Some(("path", args)) => {
            writeln!(
                output,
                "{}",
                settings::path(library, args.get_flag("local"))?.display()
            )?;
        }
        Some(("reset", args)) => {
            for path in settings::reset(library, args.get_flag("local"))? {
                writeln!(output, "{}", path.display())?;
            }
        }
        None => {
            let settings = Settings::load(library, overrides);
            let keys = Keymap::build(&settings);
            let values = settings.values();
            warn(&settings.diagnostics);
            warn(&keys.diagnostics);
            if args.get_flag("json") {
                serde_json::to_writer(&mut *output, &json!({
                    "values": values,
                    "user_path": settings.user_path,
                    "library_path": settings.library_path,
                    "bindings": keys.report(),
                    "diagnostics": settings.diagnostics.iter().chain(&keys.diagnostics).collect::<Vec<_>>(),
                })).map_err(io::Error::other)?;
                writeln!(output)?;
            } else {
                for line in settings.lines(None) {
                    writeln!(output, "{line}")?;
                }
                for line in keys.help() {
                    writeln!(output, "{line}")?;
                }
            }
        }
        _ => unreachable!("validated settings subcommand"),
    }
    Ok(())
}

pub(super) fn warn(diagnostics: &[String]) {
    for error in diagnostics {
        eprintln!("mnemode: settings: {}", error.escape_debug());
    }
}
