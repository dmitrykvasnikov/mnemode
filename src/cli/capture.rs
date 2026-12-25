use super::Failure;
use clap::{Arg, ArgAction, ArgGroup, ArgMatches, Command};
use mnemode::{CaptureDestination, CaptureRequest, Error, Library, MergeChoices, TemplateChoice};
use std::io::{self, IsTerminal, Read, Write};

pub(super) fn capture_command() -> Command {
    choices(
        Command::new("capture")
            .about("Capture text or instantiate a template")
            .arg(Arg::new("text").help("Quoted Markdown text, or read UTF-8 stdin"))
            .arg(flag("note").help("Create a note using the first meaningful line as its default title"))
            .arg(flag("task").help("Append a marked TODO task to Inbox"))
            .arg(option("append").help("Append to a note by ID, unique title or absolute note path"))
            .arg(option("title").requires("creation").help("Title for a new note"))
            .arg(flag("clipboard").conflicts_with("text").help("Read capture text from the desktop clipboard"))
            .group(ArgGroup::new("destination").args(["note", "task", "append", "template"]))
            .group(ArgGroup::new("creation").args(["note", "template"]))
            .after_help("Examples:\n  capture --note 'A thought'\n  capture --task 'Call the library'\n  capture --template Reading --title 'New reading' --preview"),
    )
}

pub(super) fn choices(command: Command) -> Command {
    command
        .arg(option("folder").help("Destination folder by ID, prefix or virtual path"))
        .arg(option("template").help("Select a template by ID, unique title or absolute note path"))
        .arg(
            flag("blank")
                .conflicts_with("template")
                .help("Create without the folder's default template"),
        )
        .arg(
            flag("template-clipboard")
                .conflicts_with("blank")
                .help("Allow an invoked template to read its clipboard substitution"),
        )
        .arg(
            flag("preview")
                .conflicts_with("expect")
                .help("Print a JSON preview and token"),
        )
        .arg(option("expect").help("Save the reviewed preview using its token"))
        .arg(
            option("merge-into")
                .help("Review merging a new note into the full ID of the note that owns its title"),
        )
        .arg(
            option("choose")
                .num_args(2)
                .action(ArgAction::Append)
                .requires("merge-into")
                .value_names(["FIELD", "SIDE"])
                .help("Choose source or destination for a merge field"),
        )
}

pub(super) fn template_command() -> Command {
    Command::new("template")
        .about("Browse, copy and configure library templates")
        .subcommand_required(true)
        .subcommand(
            Command::new("list")
                .about("List template notes and their configured destinations")
                .arg(flag("json")),
        )
        .subcommand(
            Command::new("save")
                .about("Save a copy of a note as a template")
                .arg(Arg::new("note").required(true))
                .arg(option("title"))
                .arg(option("folder")),
        )
        .subcommand(
            Command::new("default")
                .about("Set a folder's default, or omit TEMPLATE to clear it")
                .arg(Arg::new("folder").required(true))
                .arg(Arg::new("template")),
        )
        .subcommand(
            Command::new("destination")
                .about("Set a template's destination folder, or omit FOLDER to clear it")
                .arg(Arg::new("template").required(true))
                .arg(Arg::new("folder")),
        )
}

fn option(name: &'static str) -> Arg {
    Arg::new(name).long(name)
}

fn flag(name: &'static str) -> Arg {
    option(name).action(ArgAction::SetTrue)
}

pub(super) fn get<'a>(args: &'a ArgMatches, name: &str) -> Option<&'a str> {
    args.get_one::<String>(name).map(String::as_str)
}

pub(super) fn run_capture(
    library: &Library,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let creating = args.get_flag("note") || get(args, "template").is_some();
    if !creating
        && (get(args, "folder").is_some()
            || args.get_flag("blank")
            || args.get_flag("template-clipboard"))
    {
        return Err(Failure::usage(
            "folder, blank and template clipboard apply when creating a note",
        ));
    }
    let destination = if creating {
        new_destination(args)
    } else if args.get_flag("task") {
        CaptureDestination::Task
    } else if let Some(target) = get(args, "append") {
        CaptureDestination::Append(target)
    } else {
        CaptureDestination::Quick
    };
    let clipboard = args
        .get_flag("clipboard")
        .then(crate::clipboard::read)
        .transpose()
        .map_err(Failure::usage)?;
    let optional = get(args, "template").is_some();
    let text = match clipboard.as_deref() {
        Some(text) => text.to_owned(),
        None => input(args, optional)?,
    };
    if !optional && text.trim().is_empty() {
        return Err(Failure::usage("capture text is empty"));
    }
    run_request(
        library,
        args,
        destination,
        &text,
        clipboard.as_deref(),
        output,
    )
}

pub(super) fn run_new(
    library: &Library,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let text = input(args, true)?;
    run_request(library, args, new_destination(args), &text, None, output)
}

fn new_destination(args: &ArgMatches) -> CaptureDestination<'_> {
    let template = if let Some(id) = get(args, "template") {
        TemplateChoice::Use(id)
    } else if args.get_flag("blank") {
        TemplateChoice::Blank
    } else {
        TemplateChoice::Default
    };
    CaptureDestination::NewNote {
        title: get(args, "title"),
        folder: get(args, "folder"),
        template,
    }
}

fn input(args: &ArgMatches, optional: bool) -> Result<String, Failure> {
    if let Some(text) = get(args, "text") {
        return Ok(text.into());
    }
    let stdin = io::stdin();
    if stdin.is_terminal() {
        return if optional {
            Ok(String::new())
        } else {
            Err(Failure::usage(
                "pass quoted text, pipe UTF-8 text or use --clipboard",
            ))
        };
    }
    read_stdin(&stdin)
}

pub(super) fn read_stdin(stdin: &io::Stdin) -> Result<String, Failure> {
    let mut text = String::new();
    if let Err(error) = stdin.lock().read_to_string(&mut text) {
        if error.kind() == io::ErrorKind::InvalidData {
            return Err(Failure::usage("input must be UTF-8"));
        }
        return Err(error.into());
    }
    Ok(text)
}

fn run_request(
    library: &Library,
    args: &ArgMatches,
    destination: CaptureDestination<'_>,
    text: &str,
    clipboard: Option<&str>,
    output: &mut impl Write,
) -> Result<(), Failure> {
    if args.get_flag("template-clipboard") {
        // Inspect the template first. The adapter runs outside any library lock.
        let request = CaptureRequest {
            destination,
            text,
            clipboard: None,
        };
        match library.preview_capture(request) {
            Err(Error::ClipboardRequired) => {
                let value = match clipboard {
                    Some(text) => text.to_owned(),
                    None => crate::clipboard::read().map_err(Failure::usage)?,
                };
                return complete_request(
                    library,
                    args,
                    CaptureRequest {
                        clipboard: Some(&value),
                        ..request
                    },
                    output,
                );
            }
            Err(Error::TitleCollision(_)) => {}
            result => {
                result?;
            }
        }
    }
    complete_request(
        library,
        args,
        CaptureRequest {
            destination,
            text,
            clipboard: None,
        },
        output,
    )
}

fn complete_request(
    library: &Library,
    args: &ArgMatches,
    request: CaptureRequest<'_>,
    output: &mut impl Write,
) -> Result<(), Failure> {
    if let Some(id) = get(args, "merge-into") {
        let mut choices = MergeChoices::default();
        super::navigation::choose_merge_fields(args, &mut choices)?;
        if let Some(expected) = get(args, "expect") {
            json_line(
                output,
                &library
                    .apply_capture_merge(request, id, &choices, expected)
                    .map_err(capture_failure)?,
            )?;
        } else if args.get_flag("preview") {
            json_line(
                output,
                &library
                    .preview_capture_merge(request, id, &choices)
                    .map_err(capture_failure)?,
            )?;
        } else {
            return Err(Failure::usage(
                "Use --preview or apply a reviewed merge with --expect TOKEN",
            ));
        }
    } else if args.get_flag("preview") {
        let preview = library.preview_capture(request).map_err(capture_failure)?;
        json_line(output, &preview)?;
    } else {
        let expected = get(args, "expect");
        let id = match library.capture_to(request, expected) {
            Err(Error::TitleCollision(collision))
                if expected.is_none() && super::collision::interactive() =>
            {
                super::collision::resolve(
                    collision,
                    |title| {
                        library
                            .capture_to(request.with_title(title), None)
                            .map(|saved| saved.note.id().into())
                    },
                    |target, choices| library.preview_capture_merge(request, &target.id, choices),
                    |target, choices, expected| {
                        library.apply_capture_merge(request, &target.id, choices, expected)
                    },
                )?
            }
            result => result.map_err(capture_failure)?.note.id().to_owned(),
        };
        writeln!(output, "{id}")?;
    }
    Ok(())
}

fn capture_failure(error: Error) -> Failure {
    match error {
        Error::ClipboardRequired => clipboard_required(),
        error => error.into(),
    }
}

fn clipboard_required() -> Failure {
    Failure::usage("this template requires clipboard text. Reinvoke with --template-clipboard.")
}

pub(super) fn run_template(
    library: &Library,
    args: &ArgMatches,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let (command, args) = args.subcommand().expect("required template command");
    match command {
        "list" => {
            let templates = library.templates()?;
            if args.get_flag("json") {
                json_line(output, &templates)?;
            } else {
                for template in templates {
                    writeln!(
                        output,
                        "{}\t{:?}\t{:?}\t{:?}",
                        template.id,
                        template.folder,
                        template.title,
                        template.destination.unwrap_or_default()
                    )?;
                }
            }
        }
        "save" => {
            let note = library.save_as_template(
                get(args, "note").unwrap(),
                get(args, "title"),
                get(args, "folder"),
            )?;
            writeln!(output, "{}", note.id())?;
        }
        "default" => {
            library.set_default_template(get(args, "folder").unwrap(), get(args, "template"))?
        }
        "destination" => {
            library.set_template_destination(get(args, "template").unwrap(), get(args, "folder"))?
        }
        _ => unreachable!("clap validates template commands"),
    }
    Ok(())
}

fn json_line(output: &mut impl Write, value: &impl serde::Serialize) -> io::Result<()> {
    serde_json::to_writer(&mut *output, value)?;
    writeln!(output)
}
