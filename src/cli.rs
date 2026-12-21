use clap::{Arg, ArgMatches, Command, value_parser};
use mnemode::{Error, Library, index, settings::Settings};
use std::{
    io::{self, IsTerminal, Write},
    num::NonZeroUsize,
    path::PathBuf,
    process::ExitCode,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(crate) fn run() -> ExitCode {
    let interactive = io::stdin().is_terminal() && io::stdout().is_terminal();
    let matches = preferences::flags(Command::new("mnemode"))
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
        .arg(Arg::new("revision-limit").long("revision-limit").global(true)
            .value_name("N").value_parser(value_parser!(NonZeroUsize))
            .help("Retain N distinct saves per note after writes (default 20, minimum 1)"))
        .subcommand(backup::command())
        .subcommand(backup::restore_command())
        .subcommand(history_command())
        .subcommand(capture::template_command())
        .subcommand(preferences::command())
        .subcommand(trash::command())
        .subcommand(navigation::folder_command())
        .subcommand(navigation::note_command())
        .subcommand(navigation::tree_command())
        .subcommand(metadata::metadata_command())
        .subcommand(metadata::property_command())
        .subcommand(metadata::tag_command())
        .subcommand(references::command())
        .subcommand(relationships::related_command())
        .subcommand(relationships::reference_command())
        .subcommand(attachments::command())
        .subcommand(import::command())
        .subcommand(export::command())
        .subcommand(index_command())
        .subcommand(find::command())
        .subcommand(tasks::command())
        .subcommand(discovery::switch_command())
        .subcommand(discovery::bookmark_command())
        .subcommand(discovery::search_command())
        .subcommand(Command::new("doctor").about("Check library health and index freshness without writing"))
        .subcommand(
            Command::new("library")
                .about("Manage libraries")
                .subcommand_required(true)
                .subcommand(Command::new("create").about("Create a library at a fresh path"))
                .subcommand(Command::new("open").about("Open the selected library in the terminal editor"))
                .subcommand(Command::new("capture-target")
                    .about("Set the quick capture note, or omit NOTE to reset to Inbox")
                    .arg(Arg::new("note"))),
        )
        .subcommand(capture::capture_command())
        .subcommand(
            Command::new("show")
                .about("Write the Markdown body of a note")
                .arg(Arg::new("id").help("Note ID or unique prefix (defaults to Inbox)")),
        )
        .subcommand(Command::new("list").about("List active note IDs, folder IDs and titles"))
        .after_help("Open Home in a terminal: mnemode --library ./notes\nPipe capture: printf '%s\\n' 'A thought' | mnemode --library ./notes capture")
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
    let overrides = preferences::overrides(matches);
    let command = matches.subcommand();
    let interactive = io::stdin().is_terminal() && io::stdout().is_terminal();
    let selected_path = matches.get_one::<PathBuf>("library");
    if let Some((name @ ("backup" | "restore"), args)) = command {
        return backup::run(
            name,
            args,
            selected_path.map(PathBuf::as_path),
            &mut io::stdout().lock(),
        )
        .map_err(|mut failure| {
            // Diagnostics may quote keys from an untrusted archive.
            failure.detail = failure.detail.replace(char::is_control, " ");
            failure
        });
    }
    if let Some(("settings", args)) = command {
        let library = selected_path.map(Library::open).transpose()?;
        return preferences::run(library.as_ref(), overrides, args, &mut io::stdout().lock());
    }
    let path = match selected_path {
        Some(path) => path,
        None if command.is_none() && interactive => {
            return Ok(crate::tui::run(None, overrides)?);
        }
        None => {
            return Err(Failure {
                code: 3,
                detail: "select a library with --library PATH".into(),
            });
        }
    };
    let open = || -> Result<Library, Error> {
        let library = Library::open(path)?;
        let settings = Settings::load(Some(&library), overrides);
        preferences::warn(&settings.diagnostics);
        Ok(library.with_revision_limit(settings.revision_limit.value))
    };
    if command.is_none()
        || command
            .is_some_and(|(name, args)| name == "library" && args.subcommand_name() == Some("open"))
    {
        if !interactive {
            return Err(Failure::usage(
                "library open requires terminal input and output",
            ));
        }
        let library = Library::open(path)?;
        if let Err(error) = index::refresh_if_present(path) {
            eprintln!("mnemode: index refresh failed: {error}");
        }
        return Ok(crate::tui::run(Some(library), overrides)?);
    }
    let (command, args) = command.expect("noninteractive command");
    if command == "note"
        && let Some(("edit", args)) = args.subcommand()
    {
        if !interactive {
            return Err(Failure::usage(
                "note edit requires terminal input and output",
            ));
        }
        let library = Library::open(path)?;
        let settings = Settings::load(Some(&library), overrides);
        preferences::warn(&settings.diagnostics);
        return navigation::external_edit(
            &library.with_revision_limit(settings.revision_limit.value),
            args.get_one::<String>("note").expect("required note"),
            settings.editor.value.as_ref(),
        );
    }
    let mut output = io::stdout().lock();
    match command {
        "library" => {
            if let Some(("capture-target", args)) = args.subcommand() {
                open()?.set_capture_target(capture::get(args, "note"))?;
            } else {
                Library::create(path)?;
            }
        }
        "history" => history(&open()?, args, &mut output)?,
        "trash" => trash::run(&open()?, args, &mut output)?,
        "folder" => navigation::run_folder(&open()?, args, &mut output)?,
        "note" => navigation::run_note(&open()?, args, &mut output)?,
        "tree" => navigation::run_tree(&open()?, args, &mut output)?,
        "metadata" => metadata::run_metadata(&open()?, args, &mut output)?,
        "property" => metadata::run_property(&open()?, args, &mut output)?,
        "tag" => metadata::run_tag(&open()?, args, &mut output)?,
        "related" => relationships::run_related(&open()?, args, &mut output)?,
        "import" => import::run(&open()?, args, &mut output)?,
        "export" => export::run(&open()?, args, &mut output)?,
        "attachment" => attachments::run(&open()?, args, &mut output)?,
        "reference" => relationships::run_reference(&open()?, args, &mut output)?,
        "link" => references::run(path, open, args, &mut output)?,
        "doctor" => index_report(&index::doctor(path)?, &mut output)?,
        "index" => run_index(path, args, &mut output)?,
        "find" => find::run(path, args, &mut output)?,
        "tasks" => tasks::run(&open()?, args, &mut output)?,
        "switch" => discovery::run_switch(&open()?, args, &mut output)?,
        "bookmark" => discovery::run_bookmark(&open()?, args, &mut output)?,
        "search" => discovery::run_search(&open()?, args, &mut output)?,
        "capture" => capture::run_capture(&open()?, args, &mut output)?,
        "template" => capture::run_template(&open()?, args, &mut output)?,
        "show" => {
            let library = open()?;
            let note = match args.get_one::<String>("id") {
                Some(id) => library.read_note(id)?,
                None => library.inbox()?,
            };
            output.write_all(note.body().as_bytes())?;
        }
        "list" => {
            for note in open()?.list_notes()? {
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

fn index_command() -> Command {
    Command::new("index")
        .about("Inspect and rebuild the disposable index")
        .subcommand_required(true)
        .subcommand(
            Command::new("status").about("Compare the index with source files without writing"),
        )
        .subcommand(
            Command::new("rebuild").about("Rebuild the index from source; press Ctrl+C to cancel"),
        )
        .subcommand(metadata::filters(
            Command::new("list")
                .about("Refresh and list discoverable notes with source paths")
                .arg(
                    Arg::new("phrase")
                        .long("phrase")
                        .value_name("TEXT")
                        .help("Match a literal full-text token phrase"),
                )
                .arg(
                    Arg::new("facets")
                        .long("facets")
                        .action(clap::ArgAction::SetTrue)
                        .help("Append tag counts for the matching notes"),
                ),
        ))
}

fn run_index(
    path: &std::path::Path,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let (command, args) = args.subcommand().expect("required index command");
    match command {
        "status" => index_report(&index::status(path)?, output)?,
        "rebuild" => {
            use signal_hook::consts::{SIGINT, SIGTERM};
            let cancelled = Arc::new(AtomicBool::new(false));
            for signal in [SIGINT, SIGTERM] {
                signal_hook::flag::register(signal, Arc::clone(&cancelled))?;
            }
            let mut last = None;
            let report = index::rebuild(path, |progress| {
                if last != Some(progress) && progress.files % 100 == 0 {
                    let phase = match progress.phase {
                        index::Phase::Scan => "Scanning",
                        index::Phase::Verify => "Verifying",
                    };
                    eprintln!("{phase} index sources ({} files)", progress.files);
                    last = Some(progress);
                }
                !cancelled.load(Ordering::Relaxed)
            })?;
            index_report(&report, output)?;
        }
        "list" => {
            let phrase = args.get_one::<String>("phrase").map(String::as_str);
            let tags = metadata::selected_tags(args);
            let filter = metadata::filter(args, &tags, phrase);
            let facets = args.get_flag("facets");
            let snapshot = match (
                facets || filter.folder.is_some() || !tags.is_empty(),
                phrase,
            ) {
                (true, _) => index::filter(path, filter)?,
                (false, Some(phrase)) => index::search(path, phrase)?,
                (false, None) => index::refresh(path)?,
            };
            warn_coverage(&snapshot.report);
            for note in snapshot
                .notes
                .iter()
                .filter(|note| note.kind == index::NoteKind::Active)
            {
                writeln!(
                    output,
                    "{}\t{}\t{:?}\t{:?}",
                    note.data.id, note.data.folder, note.path, note.data.title
                )?;
            }
            if facets {
                for facet in snapshot.facets {
                    writeln!(output, "tag\t{:?}\t{}", facet.tag, facet.count)?;
                }
            }
        }
        _ => unreachable!("clap validates index commands"),
    }
    Ok(())
}

fn warn_coverage(report: &index::Report) {
    if !report.complete {
        eprintln!("mnemode: index coverage is incomplete; run doctor for affected paths");
    }
}

fn index_report(report: &index::Report, output: &mut impl Write) -> io::Result<()> {
    writeln!(output, "index\t{}", report.state.as_str())?;
    writeln!(
        output,
        "coverage\t{}",
        if report.complete {
            "complete"
        } else {
            "incomplete"
        }
    )?;
    writeln!(output, "files\t{}", report.files)?;
    writeln!(output, "active\t{}", report.active)?;
    writeln!(output, "templates\t{}", report.templates)?;
    writeln!(output, "trash\t{}", report.trash)?;
    writeln!(output, "pending_recovery\t{}", report.pending_recovery)?;
    for issue in &report.issues {
        eprintln!("mnemode: {:?}: {}", issue.path, issue.detail);
    }
    Ok(())
}

fn history_command() -> Command {
    let operation = || {
        Arg::new("operation")
            .required(true)
            .help("Full operation ID from history list")
    };
    let before = || {
        Arg::new("before")
            .long("before")
            .action(clap::ArgAction::SetTrue)
            .help("Select the version before the edit")
    };
    Command::new("history")
        .about("Inspect and reverse saved edits")
        .subcommand_required(true)
        .subcommand(Command::new("list").about("List retained groups, newest first"))
        .subcommand(
            Command::new("preview")
                .arg(operation())
                .about("Print a restore token and the affected note versions"),
        )
        .subcommand(
            Command::new("show")
                .arg(operation())
                .arg(
                    Arg::new("id")
                        .required(true)
                        .help("Full note ID or library.json"),
                )
                .arg(before())
                .about("Write one saved Markdown source or library companion"),
        )
        .subcommand(
            Command::new("restore")
                .arg(operation())
                .arg(before())
                .arg(
                    Arg::new("expect")
                        .long("expect")
                        .required(true)
                        .value_name("TOKEN")
                        .help("First line of history preview for this group"),
                )
                .about("Restore the group's saved content or navigation as a new change"),
        )
        .subcommand(
            Command::new("undo")
                .arg(operation())
                .about("Reverse the entire edit if all saved versions are still current"),
        )
}

fn history(library: &Library, args: &ArgMatches, output: &mut impl Write) -> Result<(), Failure> {
    let (command, args) = args.subcommand().expect("required history command");
    if command == "list" {
        for revision in library.revisions()? {
            let kind = if revision.transfer {
                "transfer"
            } else if revision.companion {
                "companion"
            } else if revision.autosave {
                "idle"
            } else {
                "save"
            };
            writeln!(
                output,
                "{}\t{}\t{kind}\t{}",
                revision.operation,
                revision.saved,
                revision.notes.join(",")
            )?;
        }
        return Ok(());
    }
    let op = args.get_one::<String>("operation").unwrap();
    match command {
        "show" => {
            let id = args.get_one::<String>("id").unwrap();
            let preview = library.preview_revision(op)?;
            if id == "library.json" {
                let change = preview.companion.ok_or_else(|| Failure {
                    code: 3,
                    detail: "library.json is absent from the revision".into(),
                })?;
                let bytes = if args.get_flag("before") {
                    change.before
                } else {
                    change.after
                };
                return Ok(output.write_all(&bytes)?);
            }
            let entry = preview
                .entries
                .into_iter()
                .find(|e| e.after.id() == id)
                .ok_or_else(|| Failure {
                    code: 3,
                    detail: format!("note {id:?} is absent from the revision"),
                })?;
            let note = if entry.trash_move {
                &entry.after
            } else if args.get_flag("before") {
                entry.original().ok_or_else(|| Failure {
                    code: 3,
                    detail: "note did not exist before creation".into(),
                })?
            } else {
                entry.saved().ok_or_else(|| Failure {
                    code: 3,
                    detail: "extracted note was withdrawn".into(),
                })?
            };
            output.write_all(note.source().as_bytes())?;
        }
        "preview" => {
            let preview = library.preview_revision(op)?;
            writeln!(output, "{}", preview.expected)?;
            writeln!(output, "note\tbefore\tsaved\tcurrent")?;
            let hash = |note: Option<&mnemode::Note>| {
                note.map_or_else(
                    || "-".into(),
                    |n| {
                        n.digest()
                            .iter()
                            .map(|b| format!("{b:02x}"))
                            .collect::<String>()
                    },
                )
            };
            for entry in preview.entries {
                let absent = || {
                    if entry.trash_move {
                        format!("trash:{}", hash(Some(&entry.after)))
                    } else {
                        "-".into()
                    }
                };
                let current = hash(entry.current.as_ref());
                let current = if entry.trash_move
                    && entry
                        .current
                        .as_ref()
                        .is_some_and(|note| note.relative_path().starts_with("trash"))
                {
                    format!("trash:{current}")
                } else {
                    current
                };
                writeln!(
                    output,
                    "{}\t{}\t{}\t{}",
                    entry.after.id(),
                    entry.original().map_or_else(absent, |n| hash(Some(n))),
                    entry.saved().map_or_else(absent, |n| hash(Some(n))),
                    current
                )?;
            }
            if let Some(change) = preview.companion {
                let [before, after, current] = change.digests();
                writeln!(output, "library.json\t{before}\t{after}\t{current}")?;
            }
        }
        "restore" => {
            let expected = args.get_one::<String>("expect").unwrap();
            let operation = if args.get_flag("before") {
                library.restore_before(op, expected)?
            } else {
                library.restore_revision(op, expected)?
            };
            writeln!(output, "{operation}")?;
        }
        "undo" => writeln!(output, "{}", library.undo_revision(op)?)?,
        _ => unreachable!("clap validates history commands"),
    }
    Ok(())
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
            Error::Cancelled => 130,
            Error::Query { .. } => 2,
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
mod attachments;
mod backup;
mod capture;
mod discovery;
mod export;
mod find;
mod import;
mod metadata;
mod navigation;
mod preferences;
mod references;
mod relationships;
mod tasks;
mod trash;
