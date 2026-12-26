use clap::{Arg, ArgMatches, Command, value_parser};
use mnemode::{Error, Library, index, settings::Settings};
use serde_json::json;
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
        .subcommand(Command::new("doctor").about("Check library health and index freshness without writing")
            .arg(json_flag()))
        .subcommand(
            Command::new("library")
                .about("Manage libraries")
                .subcommand_required(true)
                .subcommand(Command::new("create").about("Create a library at a fresh path"))
                .subcommand(Command::new("open").about("Open the selected library in the terminal editor"))
                .subcommand(Command::new("list").about("Discover libraries directly inside a directory without opening them")
                    .arg(Arg::new("directory").value_name("DIRECTORY").default_value(".")
                        .value_parser(value_parser!(PathBuf)))
                    .arg(json_flag()))
                .subcommand(Command::new("capture-target")
                    .about("Set the quick capture note, or omit NOTE to reset to Inbox")
                    .arg(Arg::new("note"))),
        )
        .subcommand(capture::capture_command())
        .subcommand(navigation::show_command())
        .subcommand(navigation::list_command())
        .after_help("Create: mnemode --library ./notes library create\nOpen Home: mnemode --library ./notes\nCapture: printf '%s\\n' 'A thought' | mnemode --library ./notes capture\nSearch: mnemode --library ./notes find --json 'A thought'")
        .try_get_matches();
    let matches = match matches {
        Ok(matches) => matches,
        Err(error) if error.use_stderr() => {
            eprint!("{}", escape_controls(&error.to_string(), true));
            return ExitCode::from(2);
        }
        Err(error) => {
            return match write!(io::stdout().lock(), "{error}") {
                Ok(()) => ExitCode::SUCCESS,
                Err(_) => ExitCode::FAILURE,
            };
        }
    };

    match execute(&matches) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure { code, detail }) => {
            diagnostic(&detail);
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
        );
    }
    if let Some(("library", args)) = command
        && let Some(("list", args)) = args.subcommand()
    {
        if selected_path.is_some() {
            return Err(Failure::usage(
                "library list takes DIRECTORY instead of --library",
            ));
        }
        let parent = args
            .get_one::<PathBuf>("directory")
            .expect("default directory");
        let found = Library::discover(parent)?;
        for issue in found.issues {
            diagnostic(&format!("{issue}"));
        }
        let mut output = io::stdout().lock();
        if args.get_flag("json") {
            let rows: Vec<_> = found
                .libraries
                .iter()
                .map(|library| json!({"id": library.id, "path": library.path.to_string_lossy()}))
                .collect();
            metadata::write_json(&mut output, &rows)?;
        } else {
            for library in found.libraries {
                writeln!(output, "{}\t{:?}", library.id, library.path)?;
            }
        }
        return Ok(output.flush()?);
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
            diagnostic(&format!("index refresh failed: {error}"));
        }
        return Ok(crate::tui::run(Some(library), overrides)?);
    }
    let (command, args) = command.expect("noninteractive command");
    if command == "note"
        && let Some(("edit", args)) = args.subcommand()
        && !args.get_flag("stdin")
    {
        if !interactive {
            return Err(Failure::usage(
                "note edit requires terminal input and output",
            ));
        }
        let library = Library::open(path)?;
        let note = library.read_note(args.get_one::<String>("note").expect("required note"))?;
        let settings = Settings::load(Some(&library), overrides);
        preferences::warn(&settings.diagnostics);
        return navigation::external_edit(
            &library.with_revision_limit(settings.revision_limit.value),
            &note,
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
        "doctor" => index_report(&index::doctor(path)?, args.get_flag("json"), &mut output)?,
        "index" => run_index(path, args, &mut output)?,
        "find" => find::run(path, args, &mut output)?,
        "tasks" => tasks::run(&open()?, args, &mut output)?,
        "switch" => discovery::run_switch(path, overrides, args, &mut output)?,
        "bookmark" => discovery::run_bookmark(&open()?, args, &mut output)?,
        "search" => discovery::run_search(&open()?, args, &mut output)?,
        "capture" => capture::run_capture(&open()?, args, &mut output)?,
        "template" => capture::run_template(&open()?, args, &mut output)?,
        "show" => navigation::run_show(&open()?, args, &mut output)?,
        "list" => navigation::run_list(&open()?, args, &mut output)?,
        _ => unreachable!("clap validates subcommands"),
    }
    Ok(output.flush()?)
}

fn json_flag() -> Arg {
    Arg::new("json")
        .long("json")
        .action(clap::ArgAction::SetTrue)
        .help("Write one JSON document")
}

fn escape_controls(text: &str, multiline: bool) -> String {
    let mut safe = String::new();
    for ch in text.chars() {
        if ch.is_control() && !(multiline && ch == '\n') {
            safe.extend(ch.escape_debug());
        } else {
            safe.push(ch);
        }
    }
    safe
}

fn diagnostic(text: &str) {
    eprintln!("mnemode: {}", escape_controls(text, false));
}

fn index_command() -> Command {
    Command::new("index")
        .about("Inspect and rebuild the disposable index")
        .subcommand_required(true)
        .subcommand(
            Command::new("status")
                .about("Compare the index with source files without writing")
                .arg(json_flag()),
        )
        .subcommand(
            Command::new("rebuild")
                .about("Rebuild the index from source; press Ctrl+C to cancel")
                .arg(json_flag()),
        )
        .subcommand(metadata::filters(
            Command::new("list")
                .about("Refresh and list discoverable notes with source paths")
                .arg(json_flag())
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
        "status" => index_report(&index::status(path)?, args.get_flag("json"), output)?,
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
            index_report(&report, args.get_flag("json"), output)?;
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
            let notes = snapshot
                .notes
                .iter()
                .filter(|note| note.kind == index::NoteKind::Active);
            if args.get_flag("json") {
                let notes: Vec<_> = notes.map(|note| json!({
                    "id": note.data.id, "folder": note.data.folder, "folder_path": note.folder_path,
                    "path": note.path.to_string_lossy(), "title": note.data.title, "digest": note.digest
                })).collect();
                return Ok(metadata::write_json(
                    output,
                    &json!({
                        "notes": notes, "facets": if facets { snapshot.facets.as_slice() } else { &[] },
                        "complete": snapshot.report.complete
                    }),
                )?);
            }
            for note in notes {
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

fn index_report(
    report: &index::Report,
    json_output: bool,
    output: &mut impl Write,
) -> io::Result<()> {
    for issue in &report.issues {
        diagnostic(&format!("{:?}: {}", issue.path, issue.detail));
    }
    if json_output {
        let issues: Vec<_> = report
            .issues
            .iter()
            .map(|issue| json!({"path": issue.path.to_string_lossy(), "detail": issue.detail}))
            .collect();
        return metadata::write_json(
            output,
            &json!({
                "index": report.state.as_str(), "complete": report.complete, "files": report.files,
                "active": report.active, "templates": report.templates, "trash": report.trash,
                "pending_recovery": report.pending_recovery, "conflicted_ids": report.conflicted_ids,
                "issues": issues
            }),
        );
    }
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
        .subcommand(
            Command::new("list")
                .about("List retained groups, newest first")
                .arg(json_flag()),
        )
        .subcommand(
            Command::new("preview")
                .arg(operation())
                .arg(json_flag())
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
        let revisions = library.revisions()?;
        if args.get_flag("json") {
            return Ok(metadata::write_json(output, &revisions)?);
        }
        for revision in revisions {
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
            let json_output = args.get_flag("json");
            let mut rows = Vec::new();
            if !json_output {
                writeln!(output, "{}", preview.expected)?;
                writeln!(output, "note\tbefore\tsaved\tcurrent")?;
            }
            let mut row = |id: &str, before: String, saved: String, current: String| {
                if json_output {
                    rows.push(
                        json!({"note": id, "before": before, "saved": saved, "current": current}),
                    );
                    Ok(())
                } else {
                    writeln!(output, "{id}\t{before}\t{saved}\t{current}")
                }
            };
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
                row(
                    entry.after.id(),
                    entry.original().map_or_else(absent, |n| hash(Some(n))),
                    entry.saved().map_or_else(absent, |n| hash(Some(n))),
                    current,
                )?;
            }
            if let Some(change) = preview.companion {
                let [before, after, current] = change.digests();
                row("library.json", before, after, current)?;
            }
            if json_output {
                metadata::write_json(
                    output,
                    &json!({
                        "expected": preview.expected, "revision": preview.revision, "entries": rows
                    }),
                )?;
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
            Error::Conflict { .. } | Error::TitleCollision(_) => 4,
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
mod collision;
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
