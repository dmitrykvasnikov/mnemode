use clap::{Arg, ArgMatches, Command, value_parser};
use mnemode::{Error, Library};
use std::{
    io::{self, IsTerminal, Read, Write},
    path::PathBuf,
    process::ExitCode,
};

pub(crate) fn run() -> ExitCode {
    let interactive = io::stdin().is_terminal() && io::stdout().is_terminal();
    let matches = Command::new("mnemode")
        .version(env!("CARGO_PKG_VERSION"))
        .about(env!("CARGO_PKG_DESCRIPTION"))
        .subcommand_required(!interactive)
        .arg(
            Arg::new("library")
                .long("library")
                .value_name("PATH")
                .value_parser(value_parser!(PathBuf))
                .global(true)
                .help("Select a library directory for this invocation"),
        )
        .subcommand(
            Command::new("library")
                .about("Manage libraries")
                .subcommand_required(true)
                .subcommand(Command::new("create").about("Create a library at a fresh path")),
        )
        .subcommand(
            Command::new("capture")
                .about("Append a timestamped entry to Inbox")
                .arg(Arg::new("text").help("Quoted Markdown text (otherwise read UTF-8 stdin)")),
        )
        .subcommand(
            Command::new("show")
                .about("Write the Markdown body of a note")
                .arg(Arg::new("id").help("Note ID or unique prefix (defaults to Inbox)")),
        )
        .subcommand(Command::new("list").about("List active note IDs, folder IDs and titles"))
        .after_help("Open Inbox in a terminal: mnemode --library ./notes\nPipe capture: printf '%s\\n' 'A thought' | mnemode --library ./notes capture")
        .get_matches();

    match execute(&matches) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure { code, detail }) => {
            eprintln!("mnemode: {detail}");
            ExitCode::from(code)
        }
    }
}

fn execute(matches: &ArgMatches) -> Result<(), Failure> {
    let path = matches
        .get_one::<PathBuf>("library")
        .ok_or_else(|| Failure {
            code: 3,
            detail: "select a library with --library PATH".into(),
        })?;
    let Some((command, args)) = matches.subcommand() else {
        let library = Library::open(path)?;
        let inbox = library.inbox()?;
        return Ok(crate::tui::run(library, inbox)?);
    };
    let mut output = io::stdout().lock();
    match command {
        "library" => {
            Library::create(path)?;
        }
        "capture" => {
            let text = capture_text(args)?;
            let inbox = Library::open(path)?.capture(&text)?;
            writeln!(output, "{}", inbox.id())?;
        }
        "show" => {
            let library = Library::open(path)?;
            let note = match args.get_one::<String>("id") {
                Some(id) => library.read_note(id)?,
                None => library.inbox()?,
            };
            output.write_all(note.body().as_bytes())?;
        }
        "list" => {
            for note in Library::open(path)?.list_notes()? {
                let mut title = String::new();
                for ch in note.title().chars() {
                    if ch.is_control() || ch == '\\' {
                        title.extend(ch.escape_debug());
                    } else {
                        title.push(ch);
                    }
                }
                writeln!(output, "{}\t{}\t{title}", note.id(), note.folder())?;
            }
        }
        _ => unreachable!("clap validates subcommands"),
    }
    Ok(output.flush()?)
}

fn capture_text(args: &ArgMatches) -> Result<String, Failure> {
    let text = if let Some(text) = args.get_one::<String>("text") {
        text.clone()
    } else {
        let stdin = io::stdin();
        if stdin.is_terminal() {
            return Err(Failure::usage(
                "pass quoted text or pipe UTF-8 input to capture",
            ));
        }
        let mut text = String::new();
        if let Err(error) = stdin.lock().read_to_string(&mut text) {
            if error.kind() == io::ErrorKind::InvalidData {
                return Err(Failure::usage("capture input must be UTF-8"));
            }
            return Err(error.into());
        }
        text
    };
    if text.trim().is_empty() {
        return Err(Failure::usage("capture text is empty"));
    }
    Ok(text)
}

struct Failure {
    code: u8,
    detail: String,
}

impl Failure {
    fn usage(detail: &str) -> Self {
        Self {
            code: 2,
            detail: detail.into(),
        }
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        let code = match &error {
            Error::Missing { .. } => 3,
            Error::Conflict { .. } => 4,
            Error::Io { source, .. } if source.kind() == io::ErrorKind::NotFound => 3,
            _ => 1,
        };
        Self {
            code,
            detail: error.to_string(),
        }
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self {
            code: 1,
            detail: error.to_string(),
        }
    }
}
