use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("mnemode-cli-{}-{number}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => panic!("create {}: {err}", path.display()),
            }
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        let output = self.invoke(args, None);
        assert!(
            fs::read_dir(&self.0).unwrap().next().is_none(),
            "{args:?} created files in the sandbox"
        );
        output
    }

    fn invoke(&self, args: &[&str], input: Option<&[u8]>) -> Output {
        let mut child = self
            .command(args)
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .spawn()
            .expect("run mnemode");
        if let Some(input) = input {
            child.stdin.take().unwrap().write_all(input).unwrap();
        }
        let output = child.wait_with_output().unwrap();
        assert!(!output.stdout.contains(&0x1b), "{args:?} styled stdout");
        assert!(!output.stderr.contains(&0x1b), "{args:?} styled stderr");
        output
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_mnemode"));
        command
            .args(args)
            .current_dir(&self.0)
            .env_clear()
            .env("HOME", self.0.join("home"))
            .env("XDG_CONFIG_HOME", self.0.join("config"))
            .env("XDG_DATA_HOME", self.0.join("data"))
            .env("XDG_STATE_HOME", self.0.join("state"))
            .env("XDG_CACHE_HOME", self.0.join("cache"))
            .env("CLICOLOR_FORCE", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }
}

fn success(output: Output) -> String {
    assert!(output.status.success(), "{:?}", output);
    assert!(output.stderr.is_empty());
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn tasks_filter_and_edit_only_the_reviewed_source() {
    use serde_json::Value;

    let sandbox = Sandbox::new();
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "primary"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    success(run(&["library", "create"]));
    let list = |args: &[&str]| {
        let mut command = vec!["tasks", "list", "--json"];
        command.extend_from_slice(args);
        serde_json::from_str::<Vec<Value>>(&success(run(&command))).unwrap()
    };
    assert!(list(&[]).is_empty());
    success(run(&["folder", "create", "Работа"]));
    success(run(&["folder", "create", "Архив", "--parent", "/Работа"]));
    let body = concat!(
        "Начало\r\n\r\n",
        "- [ ] TODO Повтор\r\n",
        "- [ ] локальная галочка\r\n",
        "- [X] TODO Повтор\r\n",
        "- [ ] TODOish образец\r\n\r\n",
        "```markdown\r\n## TODO Образец\r\n- [ ] TODO Образец\r\n```\r\n\r\n",
        "## TODO Повтор {#a123}\r\n\r\n",
        "`- [ ] TODO inline`\r\n",
    );
    let create = |title: &str, folder: &str, text: &str| {
        success(run(&[
            "note",
            "new",
            title,
            "--folder",
            folder,
            &format!("--text={text}"),
        ]))
        .trim()
        .to_owned()
    };
    let note = create("План", "/Работа/Архив", body);
    let other = create("Список", "/Inbox", "- [ ] локальная галочка\n");
    let template = create("Шаблон", "/Templates", "# TODO В шаблоне\n");
    let trashed = create("Удалено", "/Inbox", "# TODO В корзине\n");
    let plan: Value =
        serde_json::from_str(&success(run(&["trash", "preview", "move", &trashed]))).unwrap();
    success(run(&[
        "trash",
        "move",
        &trashed,
        "--expect",
        plan["expected"].as_str().unwrap(),
    ]));
    success(run(&["tag", "add", &note, "Срочно"]));
    let captured = success(run(&["capture", "--task", "Новая мысль"]));
    let inbox = captured.trim();
    let open = list(&[]);
    assert_eq!(open.len(), 3);
    assert!(
        open.iter()
            .any(|row| row["note_id"] == inbox && row["label"] == "Новая мысль")
    );
    let all = list(&["--folder", "/работа", "--tag", "срочно", "--state", "all"]);
    assert_eq!(all.len(), 3);
    assert!(
        all.iter()
            .all(|row| row["note_id"] == note && row["label"] == "Повтор")
    );
    assert_eq!(
        list(&["--note", &note, "--state", "completed"]),
        [all[1].clone()]
    );
    assert_eq!(all[0]["completed"], false);
    assert_eq!(all[2]["section"], true);
    let hits = |query: &str| {
        serde_json::from_str::<Vec<Value>>(&success(run(&["find", "--json", query]))).unwrap()
    };
    assert_eq!(hits("has:tasks").len(), 2);
    assert_eq!(hits("task:done")[0]["id"], note);
    assert_eq!(hits("has:completed-tasks")[0]["id"], note);
    assert_eq!(hits("has:open-tasks #срочно")[0]["id"], note);
    success(run(&[
        "search",
        "save",
        "В работе",
        "folder:Работа has:open-tasks",
    ]));
    let saved = || success(run(&["search", "run", "В работе", "--json"]));
    assert!(saved().contains(&note));

    let edit = |action: &str, row: &Value| {
        run(&[
            "tasks",
            action,
            &note,
            &row["marker"]["start"].to_string(),
            "--expect",
            row["digest"].as_str().unwrap(),
        ])
    };
    let source = only_note_path(&sandbox, &note);
    let original = fs::read_to_string(&source).unwrap();
    fs::write(
        &source,
        original.replace("Начало", "Изменение перед задачами"),
    )
    .unwrap();
    let changed = fs::read(&source).unwrap();
    assert_eq!(edit("complete", &all[0]).status.code(), Some(4));
    assert_eq!(fs::read(&source).unwrap(), changed);
    let fresh = list(&["--note", &note]);
    let local = std::str::from_utf8(&changed)
        .unwrap()
        .find("[ ] локальная")
        .unwrap();
    for byte in [
        fresh[0]["marker"]["start"].as_u64().unwrap() + 1,
        (local + 1) as u64,
    ] {
        let mut wrong = fresh[0].clone();
        wrong["marker"]["start"] = byte.into();
        assert_eq!(edit("complete", &wrong).status.code(), Some(4));
        assert_eq!(fs::read(&source).unwrap(), changed);
    }
    let other_bytes = fs::read(only_note_path(&sandbox, &other)).unwrap();
    let template_bytes = fs::read(only_note_path(&sandbox, &template)).unwrap();
    success(edit("complete", &fresh[0]));
    let one_done = body.replace("Начало", "Изменение перед задачами").replacen(
        "- [ ] TODO Повтор",
        "- [x] TODO Повтор",
        1,
    );
    assert_eq!(success(run(&["show", &note])), one_done);
    assert!(saved().contains(&note));
    let last = list(&["--note", &note]);
    success(edit("complete", &last[0]));
    let closed = one_done.replace("## TODO Повтор", "## DONE Повтор");
    assert_eq!(success(run(&["show", &note])), closed);
    assert_eq!(saved(), "[]\n");
    assert_eq!(hits("has:tasks -has:open-tasks")[0]["id"], note);
    let complete = list(&["--note", &note, "--state", "completed"]);
    let history = success(run(&["history", "list"]));
    let before_noop = fs::read(&source).unwrap();
    success(edit("complete", &complete[1]));
    assert_eq!(fs::read(&source).unwrap(), before_noop);
    assert_eq!(success(run(&["history", "list"])), history);
    success(edit("reopen", &complete[1]));
    assert_eq!(
        success(run(&["show", &note])),
        closed.replace("- [X] TODO", "- [ ] TODO")
    );
    assert!(saved().contains(&note));
    assert_eq!(
        fs::read(only_note_path(&sandbox, &other)).unwrap(),
        other_bytes
    );
    assert_eq!(
        fs::read(only_note_path(&sandbox, &template)).unwrap(),
        template_bytes
    );
    let before_rebuild = list(&["--state", "all"]);
    let rebuild = run(&["index", "rebuild"]);
    assert!(rebuild.status.success(), "{rebuild:?}");
    assert!(String::from_utf8_lossy(&rebuild.stdout).contains("coverage\tcomplete"));
    assert_eq!(list(&["--state", "all"]), before_rebuild);
}

#[test]
fn metadata_rejects_a_wrong_typed_edit_with_its_location() {
    let sandbox = Sandbox::new();
    success(sandbox.invoke(&["--library", "primary", "library", "create"], None));
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "primary"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    let note = success(run(&["note", "new", "Заметка"]));
    success(run(&["property", "define", "оценка", "number"]));
    let id = note.trim();
    success(run(&["property", "set", id, "оценка", "2.5"]));
    let path = only_note_path(&sandbox, id);
    let before = fs::read(&path).unwrap();
    let result = run(&["property", "set", id, "оценка", "\"два\""]);
    assert_eq!(result.status.code(), Some(1));
    let error = String::from_utf8(result.stderr).unwrap();
    assert!(
        error.contains(path.file_name().unwrap().to_str().unwrap()),
        "{error}"
    );
    assert!(
        error.contains("properties.оценка") && error.contains("line "),
        "{error}"
    );
    assert_eq!(fs::read(path).unwrap(), before);
}

fn only_note_path(sandbox: &Sandbox, id: &str) -> PathBuf {
    fs::read_dir(sandbox.0.join("primary/notes"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .ends_with(&format!("--{id}.md"))
        })
        .expect("note file")
}

#[test]
fn folder_tree_lists_a_new_empty_branch() {
    let sandbox = Sandbox::new();
    success(sandbox.invoke(&["--library", "primary", "library", "create"], None));
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "primary"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    let id = success(run(&["folder", "create", "Пустая ветка"]));
    let tree = success(run(&["tree"]));
    assert!(tree.contains(&format!("folder\t{}\t\"/Пустая ветка\"", id.trim())));
    let note = success(run(&[
        "note",
        "new",
        "Обзор",
        "--folder",
        id.trim(),
        "--text",
        "Кириллица",
    ]));
    let note = note.trim();
    success(run(&["folder", "overview", id.trim(), note]));
    assert!(success(run(&["tree", id.trim()])).contains(&format!("overview\t{note}")));
    assert_eq!(
        success(run(&[
            "note",
            "move",
            note,
            "/Inbox",
            "--title",
            "Новое имя"
        ]))
        .trim(),
        note
    );
    assert_eq!(
        success(run(&["note", "rename", note, "Запись"])).trim(),
        note
    );
    assert!(success(run(&["tree", "/Inbox"])).contains(&format!("note\t{note}\t\"Запись\"")));
    assert!(!success(run(&["tree", id.trim()])).contains(note));
    assert_eq!(success(run(&["show", note])), "Кириллица");
}

#[test]
fn captures_and_reopens_the_selected_inbox() {
    let sandbox = Sandbox::new();
    success(sandbox.invoke(&["--library", "primary", "library", "create"], None));
    success(sandbox.invoke(&["--library", "other", "library", "create"], None));
    let first = "Первая строка\r\n  вторая строка  \n";
    let second = "Ещё одна мысль";
    let id = success(sandbox.invoke(&["--library", "primary", "capture"], Some(first.as_bytes())));
    assert_eq!(
        success(sandbox.invoke(&["capture", second, "--library", "primary"], None)),
        id
    );
    let id = id.trim_end();
    assert_eq!(id.len(), 8);
    let body = success(sandbox.invoke(&["--library", "primary", "show", id], None));
    assert_eq!(
        body,
        success(sandbox.invoke(&["--library", "primary", "show", &id[..5]], None))
    );
    assert_eq!(
        body,
        success(sandbox.invoke(&["--library", "primary", "show"], None))
    );
    let headings: Vec<_> = body
        .lines()
        .filter_map(|line| line.strip_prefix("## "))
        .collect();
    assert_eq!(headings.len(), 2);
    for heading in &headings {
        time::OffsetDateTime::parse(heading, &time::format_description::well_known::Rfc3339)
            .unwrap();
        assert!(heading.ends_with('Z'));
    }
    assert_eq!(
        body,
        format!(
            "## {}\n\n{first}\n## {}\n\n{second}",
            headings[0], headings[1]
        )
    );
    let library = mnemode::Library::open(sandbox.0.join("primary")).unwrap();
    let other_note = library.create_note("Заметка", None, "Текст").unwrap();
    let mut expected = [
        format!("{id}\t{}\tInbox", other_note.folder()),
        format!("{}\t{}\tЗаметка", other_note.id(), other_note.folder()),
    ];
    expected.sort();
    let list = success(sandbox.invoke(&["list", "--library", "primary"], None));
    assert_eq!(list, format!("{}\n", expected.join("\n")));
    assert!(success(sandbox.invoke(&["--library", "other", "show"], None)).is_empty());
    for path in ["home", "config", "data", "state", "cache"] {
        assert!(!sandbox.0.join(path).exists());
    }
}

#[test]
fn failed_commands_preserve_library_bytes() {
    let sandbox = Sandbox::new();
    success(sandbox.invoke(&["--library", "lib", "library", "create"], None));
    let inbox =
        success(sandbox.invoke(&["--library", "lib", "capture", "Сохранённый текст"], None));
    let missing_id = if inbox.starts_with('z') { "a" } else { "z" };
    let root = sandbox.0.join("lib");
    let before = library_bytes(&root);
    type Case<'a> = (&'a [&'a str], Option<&'a [u8]>, i32);
    let cases: &[Case<'_>] = &[
        (&["--library", "lib", "capture"], Some(b""), 2),
        (
            &["--library", "lib", "capture"],
            Some(" \n\t ".as_bytes()),
            2,
        ),
        (&["--library", "lib", "capture"], Some(&[0xff]), 2),
        (&["capture", "Привет"], None, 3),
        (&["--library", "missing", "capture", "Привет"], None, 3),
        (
            &["--library", "lib/library.json", "capture", "Привет"],
            None,
            1,
        ),
        (&["--library", "lib", "show", missing_id], None, 3),
        (&["--library", "lib", "library", "create"], None, 4),
    ];
    for (args, input, code) in cases {
        let output = sandbox.invoke(args, *input);
        assert_eq!(output.status.code(), Some(*code), "{args:?}: {output:?}");
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
        assert_eq!(library_bytes(&root), before);
    }
    assert!(!sandbox.0.join("missing").exists());
}

#[test]
fn cooperating_capture_processes_each_append_once() {
    let sandbox = Sandbox::new();
    success(sandbox.invoke(&["--library", "lib", "library", "create"], None));
    let entries = ["Первая запись", "Вторая запись"];
    let start = std::sync::Barrier::new(entries.len());
    std::thread::scope(|scope| {
        let workers = entries.map(|entry| {
            let (start, sandbox) = (&start, &sandbox);
            scope.spawn(move || {
                start.wait();
                success(sandbox.invoke(&["--library", "lib", "capture", entry], None))
            })
        });
        for worker in workers {
            let id = worker.join().unwrap();
            assert_eq!(id.trim_end().len(), 8);
        }
    });
    let body = success(sandbox.invoke(&["--library", "lib", "show"], None));
    for entry in entries {
        assert_eq!(body.matches(entry).count(), 1);
    }
}

fn library_bytes(root: &std::path::Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(library_bytes(&path));
        } else {
            files.push((path.clone(), fs::read(path).unwrap()));
        }
    }
    files.sort();
    files
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn help_succeeds_on_stdout() {
    let sandbox = Sandbox::new();
    for flag in ["--help", "-h"] {
        let output = sandbox.run(&[flag]);
        assert_eq!(output.status.code(), Some(0));
        assert!(output.stderr.is_empty());
        let help = String::from_utf8(output.stdout).unwrap();
        assert!(help.contains("Usage: mnemode"));
        assert!(help.contains("--help"));
        assert!(help.contains("--version"));
    }
}

#[test]
fn version_matches_the_package_on_stdout() {
    let sandbox = Sandbox::new();
    for flag in ["--version", "-V"] {
        let output = sandbox.run(&[flag]);
        assert_eq!(output.status.code(), Some(0));
        assert!(output.stderr.is_empty());
        assert_eq!(
            output.stdout,
            concat!("mnemode ", env!("CARGO_PKG_VERSION"), "\n").as_bytes()
        );
    }
}

#[test]
fn misuse_exits_two_with_a_plain_diagnostic() {
    let sandbox = Sandbox::new();
    for (args, expected) in [
        (&["--unknown"][..], "--unknown"),
        (&["--неизвестно"][..], "--неизвестно"),
        (&[][..], "--help"),
    ] {
        let output = sandbox.run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        let diagnostic = String::from_utf8(output.stderr).unwrap();
        assert!(diagnostic.contains(expected), "{diagnostic}");
    }
}

#[test]
fn pending_capture_requires_known_versions_before_cli_can_resume() {
    use sha2::{Digest, Sha256};
    let sandbox = Sandbox::new();
    success(sandbox.invoke(&["--library", "lib", "library", "create"], None));
    let root = sandbox.0.join("lib");
    let library = mnemode::Library::open(&root).unwrap();
    let inbox = library.inbox().unwrap();
    let op = "0123456789abcdef0123456789abcdef";
    let journal = root.join(".mnemode/transactions").join(op);
    let objects = journal.join("objects");
    fs::create_dir_all(&objects).unwrap();
    let proposed = format!("{}Мой черновик", inbox.source());
    let before = Sha256::digest(inbox.source())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let after = Sha256::digest(&proposed)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    fs::write(objects.join(&before), inbox.source()).unwrap();
    fs::write(objects.join(&after), &proposed).unwrap();
    let plan = serde_json::json!({
        "format": 1, "library_id": library.id(), "operation": op,
        "changes": [{"path": inbox.relative_path(), "before": before, "after": after}]
    });
    fs::write(journal.join("prepared.json"), plan.to_string()).unwrap();
    let stage = root.join(format!("notes/.mn-{op}-0.new"));
    fs::write(&stage, &proposed).unwrap();
    let live = root.join(inbox.relative_path());
    fs::write(&live, format!("{}Внешняя правка", inbox.source())).unwrap();
    let evidence = library_bytes(&root);
    let doctor = sandbox.invoke(&["--library", "lib", "doctor"], None);
    assert!(doctor.status.success());
    assert!(String::from_utf8_lossy(&doctor.stdout).contains("pending_recovery\ttrue"));
    assert_eq!(library_bytes(&root), evidence);
    assert!(!sandbox.0.join("cache").exists());
    let failed = sandbox.invoke(&["--library", "lib", "capture", "Ещё"], None);
    assert_eq!(failed.status.code(), Some(4));
    assert!(failed.stdout.is_empty());
    assert!(!failed.stderr.is_empty());
    assert_eq!(library_bytes(&root), evidence);

    // After the owner sets aside the third version and restores the verified base.
    fs::write(&live, inbox.source()).unwrap();
    for _ in 0..2 {
        assert_eq!(
            success(sandbox.invoke(&["--library", "lib", "show"], None)),
            ""
        );
        assert_eq!(
            fs::read_to_string(stage.with_extension("old")).unwrap(),
            proposed
        );
    }
}

#[test]
fn revision_preview_is_read_only_and_restore_rechecks_the_whole_preview() {
    let sandbox = Sandbox::new();
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "lib"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    success(run(&["library", "create"]));
    assert_eq!(success(run(&["history", "list"])), "");
    let id = success(run(&["capture", "Первый текст"]));
    let first = success(run(&["show"]));
    let list = success(run(&["history", "list"]));
    let op = list.split_whitespace().next().unwrap();
    assert_eq!(op.len(), 32);
    let root = sandbox.0.join("lib");
    let source = fs::read_to_string(
        fs::read_dir(root.join("notes"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.extension().unwrap() == "md")
            .unwrap(),
    )
    .unwrap();
    success(run(&["capture", "Вторая запись"]));
    let preview = || success(run(&["history", "preview", op]));
    let before = library_bytes(&root);
    let stale = preview();
    assert!(stale.contains(id.trim()));
    assert_eq!(success(run(&["history", "show", op, id.trim()])), source);
    assert_eq!(library_bytes(&root), before);
    success(run(&["capture", "Третья запись"]));
    let current = success(run(&["show"]));
    let before = library_bytes(&root);
    let restore = |preview: &str| {
        run(&[
            "history",
            "restore",
            op,
            "--expect",
            preview.split_whitespace().next().unwrap(),
        ])
    };
    for (output, code) in [
        (restore(&stale), 4),
        (run(&["history", "undo", op]), 4),
        (run(&["history", "restore", op]), 2),
        (
            run(&["history", "preview", "00000000000000000000000000000000"]),
            3,
        ),
        (run(&["--revision-limit", "0", "capture", "Ошибка"]), 2),
    ] {
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        assert!(output.stdout.is_empty());
        assert_eq!(library_bytes(&root), before);
    }
    let restored = success(restore(&preview()));
    assert_ne!(restored.trim(), op);
    assert_eq!(success(run(&["show"])), first);
    assert_eq!(success(run(&["history", "list"])).lines().count(), 4);
    success(run(&["history", "undo", restored.trim()]));
    assert_eq!(success(run(&["show"])), current);
    let token = preview();
    let inverse = success(run(&[
        "history",
        "restore",
        op,
        "--before",
        "--expect",
        token.lines().next().unwrap(),
    ]));
    assert_eq!(success(run(&["show"])), "");
    success(run(&["history", "undo", inverse.trim()]));
    assert_eq!(success(run(&["show"])), current);
    success(run(&["capture", "Новое", "--revision-limit", "1"]));
    assert_eq!(success(run(&["history", "list"])).lines().count(), 1);
}

#[test]
fn doctor_is_read_only_before_any_index_exists() {
    let sandbox = Sandbox::new();
    success(sandbox.invoke(&["--library", "lib", "library", "create"], None));
    let root = sandbox.0.join("lib");
    let before = library_bytes(&root);
    let output = success(sandbox.invoke(&["--library", "lib", "doctor"], None));
    assert!(output.contains("index\tmissing\n"), "{output}");
    assert_eq!(library_bytes(&root), before);
    assert!(!sandbox.0.join("state").exists());
    assert!(!sandbox.0.join("cache").exists());
}

fn seed_library(sandbox: &Sandbox, name: &str) -> PathBuf {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/format-v1/library");
    let root = sandbox.0.join(name);
    for (path, bytes) in library_bytes(&source) {
        let path = root.join(path.strip_prefix(&source).unwrap());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    root
}

fn cache_database(sandbox: &Sandbox) -> PathBuf {
    let paths = library_bytes(&sandbox.0.join("cache"));
    let databases: Vec<_> = paths
        .into_iter()
        .filter_map(|(path, _)| (path.file_name().unwrap() == "index.sqlite").then_some(path))
        .collect();
    assert_eq!(databases.len(), 1);
    databases.into_iter().next().unwrap()
}

#[test]
fn find_reports_a_unicode_passage_with_exact_source_coordinates() {
    let sandbox = Sandbox::new();
    let root = seed_library(&sandbox, "lib");
    let query = || {
        success(sandbox.invoke(
            &[
                "--library",
                "lib",
                "find",
                "--json",
                r#""ЗАПИСАТЬ выводы" -windows"#,
            ],
            None,
        ))
    };
    let first = query();
    let rows: Vec<serde_json::Value> = serde_json::from_str(&first).unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row["id"], "t2j7v4p6");
    assert_eq!(row["folder_path"], "/Inbox");
    let source = fs::read_to_string(root.join(row["path"].as_str().unwrap())).unwrap();
    let passage = &row["passages"][0];
    let start = passage["span"]["start"].as_u64().unwrap() as usize;
    let end = passage["span"]["end"].as_u64().unwrap() as usize;
    assert_eq!(&source[start..end], "Записать выводы");
    assert_eq!(passage["line"], source[..start].lines().count() - 1);
    assert_eq!(passage["column"], 9);
    assert!(passage["excerpt"].as_str().unwrap().contains("### TODO"));
    fs::remove_file(cache_database(&sandbox)).unwrap();
    assert_eq!(query(), first);
    fs::write(
        root.join(row["path"].as_str().unwrap()),
        source
            .replace("### TODO Записать", "### TODO До — Записать")
            .replace('\n', "\r\n"),
    )
    .unwrap();
    let updated: Vec<serde_json::Value> = serde_json::from_str(&query()).unwrap();
    assert_eq!(updated[0]["passages"][0]["column"], 14);
    assert_ne!(updated[0]["digest"], row["digest"]);
}

fn rebuild(sandbox: &Sandbox, name: &str) -> String {
    let output = sandbox.invoke(&["--library", name, "index", "rebuild"], None);
    assert!(output.status.success(), "{output:?}");
    let progress = String::from_utf8_lossy(&output.stderr);
    assert!(progress.contains("Scanning") && progress.contains("Verifying"));
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn warm_discovery_rechecks_the_whole_inventory_and_falls_back_on_damage() {
    let sandbox = Sandbox::new();
    let root = seed_library(&sandbox, "lib");
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "lib"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    let rank = || run(&["switch", "list", "Monads", "--json"]);
    let find = || run(&["find", "separate", "--json"]);
    let direct = success(rank());
    let hits = success(find());
    assert!(hits.contains("a7f3k9m2"));
    let database = cache_database(&sandbox);
    let catalog = || {
        rusqlite::Connection::open(&database)
            .unwrap()
            .query_row("SELECT catalog FROM scope", [], |row| {
                row.get::<_, Option<Vec<u8>>>(0)
            })
            .unwrap()
    };
    let payload = catalog().expect("clean index has a catalog");
    assert_eq!(success(rank()), direct);
    assert_eq!(success(find()), hits);

    // A parseable but damaged cached title must never replace the real name.
    let mut damaged: serde_json::Value = serde_json::from_slice(&payload).unwrap();
    damaged["names"][0]["title"] = "Неверно".into();
    rusqlite::Connection::open(&database)
        .unwrap()
        .execute(
            "UPDATE scope SET catalog = ?1",
            [serde_json::to_vec(&damaged).unwrap()],
        )
        .unwrap();
    assert_eq!(success(rank()), direct);
    assert_eq!(success(find()), hits);
    rebuild(&sandbox, "lib");

    let note = root.join("notes/monad--a7f3k9m2.md");
    let duplicate = root.join("trash/notes/a7f3k9m2.md");
    fs::copy(&note, &duplicate).unwrap();
    assert_eq!(rank().status.code(), Some(4));
    let incomplete = find();
    assert!(incomplete.status.success());
    assert_eq!(incomplete.stdout, b"[]\n");
    assert!(String::from_utf8_lossy(&incomplete.stderr).contains("incomplete"));
    assert!(catalog().is_none());
    fs::remove_file(duplicate).unwrap();
    assert_eq!(success(find()), hits);

    let dir = root.join("notes/Вложенные");
    fs::create_dir(&dir).unwrap();
    let moved = dir.join(note.file_name().unwrap());
    fs::rename(&note, &moved).unwrap();
    let updated = success(find());
    assert!(updated.contains("Вложенные"));
    assert_eq!(success(find()), updated);
    assert_eq!(success(rank()), direct);
    fs::hard_link(&moved, root.join("alias")).unwrap();
    assert!(!rank().status.success());
    let unavailable = find();
    assert_eq!(unavailable.stdout, b"[]\n");
    assert!(String::from_utf8_lossy(&unavailable.stderr).contains("incomplete"));
}

#[test]
fn index_rebuild_recovers_the_same_results_and_source_ranges() {
    let sandbox = Sandbox::new();
    let root = seed_library(&sandbox, "lib");
    let before = library_bytes(&root);
    let doctor = success(sandbox.invoke(&["--library", "lib", "doctor"], None));
    assert!(doctor.contains("index\tmissing"));
    assert_eq!(library_bytes(&root), before);
    assert!(!root.join(".mnemode").exists());

    let first = rebuild(&sandbox, "lib");
    for expected in ["index\tcurrent", "active\t3", "templates\t1", "trash\t1"] {
        assert!(first.contains(expected), "{first}");
    }
    let database = cache_database(&sandbox);
    let search = |phrase| {
        success(sandbox.invoke(
            &["--library", "lib", "index", "list", "--phrase", phrase],
            None,
        ))
    };
    let results = search("записать выводы");
    assert!(results.contains("t2j7v4p6"));
    assert_eq!(results.lines().count(), 1);
    assert!(search("monadic computation").contains("t2j7v4p6"));

    let projection = |path: &str| {
        let db = rusqlite::Connection::open_with_flags(
            &database,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let data: String = db
            .query_row(
                "SELECT projection FROM sources WHERE path = ?1",
                [path.as_bytes()],
                |row| row.get(0),
            )
            .unwrap();
        serde_json::from_str::<serde_json::Value>(&data).unwrap()["Note"].clone()
    };
    let study_path = "notes/study-log--t2j7v4p6.md";
    let study = projection(study_path);
    assert_eq!(study["links"].as_array().unwrap().len(), 4);
    assert_eq!(study["tasks"].as_array().unwrap().len(), 2);
    let study_text = fs::read_to_string(root.join(study_path)).unwrap();
    let slice = |span: &serde_json::Value| {
        &study_text
            [span["start"].as_u64().unwrap() as usize..span["end"].as_u64().unwrap() as usize]
    };
    assert_eq!(slice(&study["tasks"][1]["marker"]), "TODO");
    assert_eq!(
        slice(&study["links"][1]["span"]),
        "[[a7f3k9m2|monadic computation]]"
    );
    assert_eq!(study["links"][1]["fixed"], true);
    assert!(
        study["preview"]
            .as_str()
            .unwrap()
            .contains("compare monadic computation")
    );
    let monad = projection("notes/monad--a7f3k9m2.md");
    assert_eq!(monad["sections"][0]["anchor"], "b2d8");
    assert_eq!(monad["metadata"]["aliases"][0], "Monads");
    assert_eq!(monad["metadata"]["tags"][1], "theory");
    assert!(
        monad["metadata"]["properties_yaml"]
            .as_str()
            .unwrap()
            .contains("законы")
    );
    assert!(monad["tasks"].as_array().unwrap().is_empty());

    fs::remove_file(&database).unwrap();
    let status = success(sandbox.invoke(&["--library", "lib", "index", "status"], None));
    assert!(status.contains("index\tmissing") && !database.exists());
    assert_eq!(rebuild(&sandbox, "lib"), first);
    assert_eq!(search("записать выводы"), results);
    assert_eq!(projection(study_path), study);

    for version in 1..=7 {
        let old = rusqlite::Connection::open(&database).unwrap();
        old.pragma_update(None, "user_version", version).unwrap();
        drop(old);
        assert_eq!(search("записать выводы"), results);
        let upgraded = rusqlite::Connection::open(&database).unwrap();
        let current: u32 = upgraded
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(current, 8);
        assert_eq!(projection(study_path), study);
    }
    assert_eq!(
        library_bytes(&root)
            .into_iter()
            .filter(|(p, _)| !p.starts_with(root.join(".mnemode")))
            .collect::<Vec<_>>(),
        before,
    );
}

#[test]
fn index_reconciles_external_changes_and_isolates_bad_files_and_copies() {
    let sandbox = Sandbox::new();
    let root = seed_library(&sandbox, "lib");
    rebuild(&sandbox, "lib");
    let database = cache_database(&sandbox);
    let original_db = fs::read(&database).unwrap();
    let search = |phrase| {
        sandbox.invoke(
            &["--library", "lib", "index", "list", "--phrase", phrase],
            None,
        )
    };
    let original = root.join("notes/monad--a7f3k9m2.md");
    let nested = root.join("notes/подпапка");
    fs::create_dir(&nested).unwrap();
    let renamed = nested.join("заметка.md");
    fs::rename(original, &renamed).unwrap();
    let status = success(sandbox.invoke(&["--library", "lib", "index", "status"], None));
    assert!(status.contains("index\tstale"));
    assert_eq!(fs::read(&database).unwrap(), original_db);
    let monad = success(search("separate note"));
    assert!(monad.contains("a7f3k9m2") && monad.contains("подпапка/заметка.md"));

    let duplicate = nested.join("дубликат.md");
    fs::copy(&renamed, &duplicate).unwrap();
    let malformed = nested.join("сломана.md");
    fs::write(&malformed, "Скрытый текст без заголовка\n").unwrap();
    let unexpected = nested.join("оставить.txt");
    fs::write(&unexpected, "Посторонний файл").unwrap();
    let attachment = fs::read_dir(root.join("files"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let attachment_bytes = fs::read(&attachment).unwrap();
    fs::remove_file(&attachment).unwrap();
    let before = library_bytes(&root);
    let doctor = sandbox.invoke(&["--library", "lib", "doctor"], None);
    assert!(doctor.status.success());
    assert!(String::from_utf8_lossy(&doctor.stdout).contains("coverage\tincomplete"));
    let issues = String::from_utf8_lossy(&doctor.stderr);
    assert_eq!(issues.matches("duplicate note ID a7f3k9m2").count(), 2);
    for expected in [
        "дубликат.md",
        "заметка.md",
        "сломана.md",
        "оставить.txt",
        "conflicted note reference a7f3k9m2",
        "missing or damaged managed attachment",
    ] {
        assert!(issues.contains(expected), "{issues}");
    }
    assert!(!issues.contains("Скрытый текст"));
    let unaffected = search("записать выводы");
    assert!(unaffected.status.success());
    assert!(String::from_utf8_lossy(&unaffected.stdout).contains("t2j7v4p6"));
    assert!(String::from_utf8_lossy(&unaffected.stderr).contains("incomplete"));
    assert!(search("separate note").stdout.is_empty());
    assert_eq!(library_bytes(&root), before);

    fs::remove_file(duplicate).unwrap();
    fs::remove_file(malformed).unwrap();
    fs::remove_file(unexpected).unwrap();
    fs::write(&attachment, attachment_bytes).unwrap();
    assert_eq!(success(search("separate note")), monad);
    let unchanged = fs::read(&database).unwrap();
    assert_eq!(success(search("separate note")), monad);
    assert_eq!(fs::read(&database).unwrap(), unchanged);
    success(sandbox.invoke(&["--library", "lib", "capture", "уникальная запись"], None));
    assert!(success(search("уникальная запись")).contains("i1n2b3x4"));
    let _copy = seed_library(&sandbox, "copy");
    assert!(
        success(sandbox.invoke(
            &[
                "--library",
                "copy",
                "index",
                "list",
                "--phrase",
                "уникальная запись"
            ],
            None
        ))
        .is_empty()
    );
    assert!(
        success(sandbox.invoke(
            &[
                "--library",
                "copy",
                "index",
                "list",
                "--phrase",
                "separate note"
            ],
            None
        ))
        .contains("monad--a7f3k9m2.md")
    );

    let bytes = library_bytes(&root);
    fs::write(&database, "damaged SQLite cache").unwrap();
    let doctor = sandbox.invoke(&["--library", "lib", "doctor"], None);
    assert!(doctor.status.success());
    assert!(String::from_utf8_lossy(&doctor.stdout).contains("index\tunavailable"));
    assert_eq!(
        fs::read_to_string(&database).unwrap(),
        "damaged SQLite cache"
    );
    rebuild(&sandbox, "lib");
    assert!(success(search("уникальная запись")).contains("i1n2b3x4"));
    assert_eq!(library_bytes(&root), bytes);
}

#[test]
fn cancelled_cli_rebuild_preserves_the_previous_cache() {
    let sandbox = Sandbox::new();
    let root = seed_library(&sandbox, "lib");
    rebuild(&sandbox, "lib");
    let database = cache_database(&sandbox);
    let before = library_bytes(&root);
    let cache_bytes = fs::read(&database).unwrap();
    let lock = fs::File::open(
        database
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("index.lock"),
    )
    .unwrap();
    lock.lock().unwrap();
    let mut child = sandbox
        .command(&["--library", "lib", "index", "rebuild"])
        .spawn()
        .unwrap();
    let mut err = BufReader::new(child.stderr.take().unwrap());
    let mut first = String::new();
    err.read_line(&mut first).unwrap();
    assert!(first.starts_with("Scanning"), "{first}");
    assert!(
        Command::new("kill")
            .args(["-INT", &child.id().to_string()])
            .status()
            .unwrap()
            .success()
    );
    let output = child.wait_with_output().unwrap();
    drop(lock);
    assert_eq!(output.status.code(), Some(130));
    assert!(output.stdout.is_empty());
    assert_eq!(fs::read(database).unwrap(), cache_bytes);
    assert_eq!(library_bytes(&root), before);
}

#[test]
fn branch_cli_previews_before_mutating_and_exposes_recovery_history() {
    let sandbox = Sandbox::new();
    let root = seed_library(&sandbox, "primary");
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "primary"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    let before = fs::read(root.join("library.json")).unwrap();
    let preview = success(run(&["folder", "delete", "/Programming/Haskell"]));
    assert!(preview.contains("blocked\t"));
    assert!(preview.contains("a7f3k9m2"));
    assert!(preview.contains("search-review\ts1o2p3n4"));
    let preview = success(run(&[
        "folder",
        "delete",
        "/Programming/Haskell",
        "--refile-to",
        "/Inbox",
        "--rewrite-search",
        "s1o2p3n4",
        "folder:Inbox #книга",
    ]));
    assert!(preview.contains("search-edit\ts1o2p3n4"));
    assert_eq!(fs::read(root.join("library.json")).unwrap(), before);
    let token = preview.lines().next().unwrap();
    let op = success(run(&[
        "folder",
        "delete",
        "/Programming/Haskell",
        "--refile-to",
        "/Inbox",
        "--rewrite-search",
        "s1o2p3n4",
        "folder:Inbox #книга",
        "--expect",
        token,
    ]));
    let op = op.trim();
    let tree = success(run(&["tree", "/Inbox"]));
    assert!(tree.contains("note\ta7f3k9m2"));
    assert!(!tree.contains("overview\ta7f3k9m2"));
    let indexed = success(run(&["index", "list"]));
    assert!(indexed.contains("a7f3k9m2\tf1n2b3x4\t\"notes/monad--a7f3k9m2.md\""));
    rebuild(&sandbox, "primary");
    assert_eq!(success(run(&["index", "list"])), indexed);
    assert_eq!(success(run(&["tree", "/Inbox"])), tree);
    assert_eq!(
        success(run(&["history", "show", op, "library.json", "--before"])).as_bytes(),
        before
    );
    let moved = success(run(&["show", "a7f3k9m2"]));
    assert!(moved.contains("## Monad laws"));
    assert_eq!(run(&["library", "open"]).status.code(), Some(2));
    success(run(&["history", "undo", op]));
    assert_eq!(fs::read(root.join("library.json")).unwrap(), before);
    assert!(success(run(&["tree", "/Programming/Haskell"])).contains("overview\ta7f3k9m2"));
}

#[test]
fn metadata_types_lists_and_previews_round_trip() {
    let sandbox = Sandbox::new();
    let root = seed_library(&sandbox, "primary");
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "primary"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    let id = "a7f3k9m2";
    let path = only_note_path(&sandbox, id);
    let unknown = "  неопределено: {raw: '001', nested: [a, b]} # сохранить\n";
    let original = fs::read_to_string(&path)
        .unwrap()
        .replace("properties:\n", &format!("properties:\n{unknown}"));
    let original = format!("\u{feff}{}", original.replace('\n', "\r\n"));
    fs::write(&path, &original).unwrap();
    let metadata = || {
        let output = run(&["metadata", "show", id]);
        assert!(output.status.success(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("properties.неопределено"));
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    for (kind, valid, invalid) in [
        ("text", "\"Привет\"", "true"),
        ("number", "-2.5", "\"2.5\""),
        ("boolean", "true", "1"),
        ("date", "\"2024-02-29\"", "\"2026-02-29\""),
        (
            "datetime",
            "\"2026-12-16T19:00:00+02:00\"",
            "\"2026-12-16T19:00:00\"",
        ),
        ("url", "\"https://example.org/путь#раздел\"", "\"../путь\""),
        ("note", "\"t2j7v4p6\"", "\"t2j7\""),
    ] {
        success(run(&["property", "define", kind, kind]));
        success(run(&["property", "set", id, kind, valid]));
        let field = format!("{kind} list");
        success(run(&[
            "property",
            "define",
            &field,
            &format!("list<{kind}>"),
        ]));
        success(run(&["property", "set", id, &field, "[]"]));
        success(run(&[
            "property",
            "set",
            id,
            &field,
            &format!("[{valid}, {valid}]"),
        ]));
        let view = metadata();
        let value: serde_json::Value = serde_json::from_str(valid).unwrap();
        assert_eq!(
            view["properties"][kind],
            serde_json::json!({"type": kind, "value": value})
        );
        assert_eq!(
            view["properties"][&field]["value"][1],
            view["properties"][kind]
        );
        let before = fs::read(&path).unwrap();
        for (field, invalid, location) in [
            (
                kind,
                invalid.to_owned(),
                format!("properties.{kind} at line "),
            ),
            (
                &field,
                format!("[{valid}, {invalid}]"),
                format!("properties.{field}[1] at line "),
            ),
        ] {
            let result = run(&["property", "set", id, field, &invalid]);
            assert_eq!(result.status.code(), Some(1), "{result:?}");
            assert!(
                String::from_utf8_lossy(&result.stderr).contains(&location),
                "{result:?}"
            );
        }
        assert_eq!(fs::read(&path).unwrap(), before);
        success(run(&["property", "set", id, kind, valid]));
        assert_eq!(fs::read(&path).unwrap(), before, "no-op property edit");
    }
    let companion = fs::read(root.join("library.json")).unwrap();
    let invalid = run(&["property", "define", "number", "boolean"]);
    assert_eq!(invalid.status.code(), Some(1));
    assert_eq!(fs::read(root.join("library.json")).unwrap(), companion);
    assert!(
        String::from_utf8(companion)
            .unwrap()
            .contains("\"x-example\": {\"keep\": true}")
    );
    success(run(&["property", "unset", id, "note"]));
    assert!(metadata()["properties"].get("note").is_none());

    let updated = fs::read_to_string(&path).unwrap();
    assert!(updated.starts_with('\u{feff}'));
    assert!(
        updated.contains(&unknown.replace('\n', "\r\n")),
        "{updated}"
    );
    let unchanged = |text: &str| text.split_once("\r\nx-reader:").unwrap().1.to_owned();
    assert_eq!(unchanged(&original), unchanged(&updated));
    assert!(!updated.replace("\r\n", "").contains('\n'));

    let body = "# Заголовок\n\n```text\nкод\n```\n\n`служебное` ==Первая== заметка.\n";
    let created = success(run(&["note", "new", "Образец", "--text", body]));
    let created = created.trim();
    let preview = || {
        let json = success(run(&["metadata", "show", created, "--preview-length", "6"]));
        serde_json::from_str::<serde_json::Value>(&json).unwrap()["preview"].clone()
    };
    assert_eq!(preview(), "Первая");
    success(run(&[
        "metadata",
        "description",
        created,
        "Описание автора",
    ]));
    assert_eq!(preview(), "Описание автора");
    success(run(&["metadata", "description", created]));
    assert_eq!(preview(), "Первая");
    let created_before = fs::read(only_note_path(&sandbox, created)).unwrap();
    success(run(&["capture", "Не менять заметку"]));
    assert_eq!(
        fs::read(only_note_path(&sandbox, created)).unwrap(),
        created_before
    );
}

#[test]
fn tags_and_aliases_follow_virtual_paths_and_reviewed_edits() {
    let sandbox = Sandbox::new();
    seed_library(&sandbox, "primary");
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "primary"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    let monad = "a7f3k9m2";
    let study = "t2j7v4p6";
    let template = "d1t2p3l4";
    success(run(&["metadata", "aliases", monad, "Общее", "Monads"]));
    success(run(&["metadata", "aliases", study, "оБЩЕе"]));
    success(run(&["metadata", "aliases", template, "Monads"]));
    let result = run(&["metadata", "resolve", " ОБЩЕЕ "]);
    assert_eq!(result.status.code(), Some(4));
    assert!(result.stdout.is_empty());
    let reason = String::from_utf8(result.stderr).unwrap();
    for value in [
        monad,
        study,
        "/Programming/Haskell",
        "/Inbox",
        "Select a note ID",
    ] {
        assert!(reason.contains(value), "{reason}");
    }
    let chosen = success(run(&["metadata", "show", monad]));
    assert!(chosen.contains("Общее"));
    assert!(success(run(&["metadata", "resolve", "monads"])).contains(monad));
    let by_alias = success(run(&["index", "list", "--phrase", "общее"]));
    assert_eq!(by_alias.lines().count(), 2);
    assert!(by_alias.contains(monad) && by_alias.contains(study));

    let branch = "/Programming";
    let child = "/Programming/Haskell";
    let second = success(run(&[
        "note",
        "new",
        "Вторая",
        "--folder",
        child,
        "--text",
        "Проза #Теория и Идеи\n\n```text\n#Теория #Идеи\n```\n",
    ]));
    let second = second.trim();
    let third = success(run(&["note", "new", "Третья", "--folder", branch]));
    let third = third.trim();
    success(run(&["folder", "create", "Programming Extra"]));
    let other = success(run(&[
        "note",
        "new",
        "Вне ветки",
        "--folder",
        "/Programming Extra",
    ]));
    let other = other.trim();
    for id in [monad, second, third, other, template] {
        success(run(&["tag", "add", id, "Теория"]));
    }
    for id in [monad, second, other] {
        success(run(&["tag", "add", id, "Чтение"]));
    }
    let path = only_note_path(&sandbox, second);
    let source = fs::read_to_string(&path).unwrap();
    let begin = source.find("tags:").unwrap();
    let end = begin + source[begin..].find('\n').unwrap();
    let mut block_source = source.clone();
    block_source.replace_range(
        begin..end,
        "tags: # рубрики\n  - Теория # старое имя\n  - 'Чтение' # сохранить написание",
    );
    fs::write(&path, &block_source).unwrap();
    let body = success(run(&["show", second]));
    let tags = |args: &[&str]| {
        success(run(args))
            .lines()
            .filter(|line| line.starts_with("tag\t"))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        tags(&["index", "list", "--folder", branch, "--facets"]),
        [
            "tag\t\"haskell\"\t1",
            "tag\t\"theory\"\t1",
            "tag\t\"Теория\"\t3",
            "tag\t\"Чтение\"\t2"
        ]
    );
    assert_eq!(
        tags(&[
            "index",
            "list",
            "--folder",
            branch,
            "--tag",
            " ЧТЕНИЕ ",
            "--tag",
            "теория",
            "--facets"
        ]),
        [
            "tag\t\"haskell\"\t1",
            "tag\t\"theory\"\t1",
            "tag\t\"Теория\"\t2",
            "tag\t\"Чтение\"\t2"
        ]
    );
    assert_eq!(
        success(run(&["tag", "complete", "те", "--folder", child])),
        "\"Теория\"\t2\n"
    );

    let preview = success(run(&["tag", "rename", "Теория", "Идеи"]));
    assert!(preview.contains("\"Идеи\"\t5") && preview.contains(template));
    let token = preview.lines().next().unwrap();
    success(run(&[
        "metadata",
        "description",
        second,
        "Изменение после просмотра",
    ]));
    let stale = run(&["tag", "rename", "Теория", "Идеи", "--expect", token]);
    assert_eq!(stale.status.code(), Some(4));
    let preview = success(run(&["tag", "rename", "Теория", "Идеи"]));
    let token = preview.lines().next().unwrap();
    success(run(&["tag", "rename", "Теория", "Идеи", "--expect", token]));
    assert_eq!(success(run(&["show", second])), body);
    let renamed = fs::read_to_string(&path).unwrap();
    assert!(
        renamed.contains(
            "tags: # рубрики\n  - \"Идеи\" # старое имя\n  - 'Чтение' # сохранить написание"
        ),
        "{renamed}"
    );
    assert_eq!(success(run(&["tag", "complete", "те"])), "");
    let collision = run(&["tag", "rename", "Идеи", "Чтение"]);
    assert_eq!(collision.status.code(), Some(4));
    let preview = success(run(&["tag", "merge", "Идеи", "чтение"]));
    let token = preview.lines().next().unwrap();
    let op = success(run(&["tag", "merge", "Идеи", "чтение", "--expect", token]));
    assert_eq!(
        success(run(&["tag", "complete", "чт", "--folder", branch])),
        "\"Чтение\"\t3\n"
    );
    assert_eq!(success(run(&["show", second])), body);
    let merged = fs::read_to_string(&path).unwrap();
    assert!(
        merged.contains("  - 'Чтение' # сохранить написание"),
        "{merged}"
    );
    success(run(&["history", "undo", op.trim()]));
    assert_eq!(
        success(run(&["tag", "complete", "ид", "--folder", branch])),
        "\"Идеи\"\t3\n"
    );
    assert_eq!(
        success(run(&["tag", "complete", "чт", "--folder", branch])),
        "\"Чтение\"\t2\n"
    );
}

#[test]
fn research_views_follow_stable_links_without_binding_topics() {
    let sandbox = Sandbox::new();
    let root = seed_library(&sandbox, "library");
    let study = root.join("notes/study-log--t2j7v4p6.md");
    let before = fs::read(&study).unwrap();
    let links = |command: &[&str]| {
        let mut args = vec!["--library", "library", "link"];
        args.extend_from_slice(command);
        let output = success(sandbox.invoke(&args, None));
        serde_json::from_str::<serde_json::Value>(&output).unwrap()
    };

    let rows = links(&["backlinks", "a7f"]);
    assert_eq!(rows["sources"].as_array().unwrap().len(), 1);
    assert_eq!(
        rows["sources"][0]["occurrences"].as_array().unwrap().len(),
        3
    );
    success(sandbox.invoke(
        &["--library", "library", "note", "rename", "a7f", "Монады"],
        None,
    ));
    assert_eq!(fs::read(&study).unwrap(), before);
    let links_after = links(&["outgoing", "t2j"]);
    assert_eq!(links_after[0]["label"], "Монады");
    assert_eq!(links_after[1]["label"], "monadic computation");
    assert_eq!(links_after[2]["label"], "Monad laws");
    assert_eq!(links_after[3]["status"], "topic");
    assert_eq!(links(&["missing"])[0]["topic"], "Category theory");
    assert_eq!(links(&["broken"]), serde_json::json!([]));
}

fn link_json(sandbox: &Sandbox, command: &[&str]) -> serde_json::Value {
    let mut args = vec!["--library", "library", "link"];
    args.extend_from_slice(command);
    serde_json::from_str(&success(sandbox.invoke(&args, None))).unwrap()
}

fn link_bytes(row: &serde_json::Value) -> (String, String, &str) {
    (
        row["span"]["start"].to_string(),
        row["span"]["end"].to_string(),
        row["source"]["digest"].as_str().unwrap(),
    )
}

#[test]
fn reference_counts_survive_external_heading_rename_trash_restore_and_rebuild() {
    let sandbox = Sandbox::new();
    let root = seed_library(&sandbox, "library");
    let target = root.join("notes/monad--a7f3k9m2.md");
    let study = root.join("notes/study-log--t2j7v4p6.md");
    let study_before = fs::read(&study).unwrap();
    let initial = library_bytes(&root.join("notes"));
    let baseline = link_json(&sandbox, &["backlinks", "a7f"]);
    assert_eq!(
        baseline["sources"][0]["occurrences"]
            .as_array()
            .unwrap()
            .len(),
        3
    );

    success(sandbox.invoke(
        &[
            "--library",
            "library",
            "note",
            "rename",
            "a7f",
            "Монады: контекст",
        ],
        None,
    ));
    let changed: Vec<_> = initial
        .into_iter()
        .filter(|(path, original)| fs::read(path).unwrap() != *original)
        .map(|(path, _)| path)
        .collect();
    assert_eq!(changed.as_slice(), std::slice::from_ref(&target));
    fs::write(
        &target,
        fs::read_to_string(&target)
            .unwrap()
            .replace("## Monad laws {#b2d8}", "## **Законы** монад {#b2d8}"),
    )
    .unwrap();
    let renamed = link_json(&sandbox, &["outgoing", "t2j"]);
    assert_eq!(renamed[0]["label"], "Монады: контекст");
    assert_eq!(renamed[1]["label"], "monadic computation");
    assert_eq!(renamed[2]["label"], "Законы монад");
    let heading_byte = renamed[2]["heading"]["start"].as_u64().unwrap() as usize;
    assert!(fs::read_to_string(&target).unwrap()[heading_byte..].starts_with("## **Законы**"));
    assert_eq!(fs::read(&study).unwrap(), study_before);

    let companion = root.join("library.json");
    let original = fs::read_to_string(&companion).unwrap();
    fs::write(
        &companion,
        original.replace("\"overview\": \"a7f3k9m2\", ", ""),
    )
    .unwrap();
    let trash = root.join("trash/notes/a7f3k9m2.md");
    fs::rename(&target, &trash).unwrap();
    let trashed = link_json(&sandbox, &["trashed"]);
    assert_eq!(trashed.as_array().unwrap().len(), 3);
    assert_eq!(trashed[0]["label"], "Monad");
    assert_eq!(trashed[1]["label"], "monadic computation");
    assert_eq!(trashed[2]["label"], "Monad laws");
    assert_eq!(link_json(&sandbox, &["broken"]), serde_json::json!([]));
    fs::rename(&trash, &target).unwrap();
    fs::write(&companion, &original).unwrap();
    assert_eq!(link_json(&sandbox, &["outgoing", "t2j"]), renamed);

    fs::remove_file(&target).unwrap();
    fs::write(
        &companion,
        original
            .replace("\"overview\": \"a7f3k9m2\", ", "")
            .replace("\"r1e2t3d4\"", "\"r1e2t3d4\", \"a7f3k9m2\""),
    )
    .unwrap();
    success(sandbox.invoke(&["--library", "library", "note", "new", "Monad"], None));
    let broken = link_json(&sandbox, &["broken"]);
    assert_eq!(broken.as_array().unwrap().len(), 3);
    assert!(
        broken
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["status"] == "broken")
    );
    let missing = link_json(&sandbox, &["missing"]);
    assert_eq!(missing.as_array().unwrap().len(), 1);
    assert_eq!(missing[0]["topic"], "Category theory");
    let backlinks = link_json(&sandbox, &["backlinks", "a7f3k9m2"]);
    assert_eq!(backlinks["sources"].as_array().unwrap().len(), 1);
    let authored = library_bytes(&root.join("notes"));
    fs::remove_file(cache_database(&sandbox)).unwrap();
    rebuild(&sandbox, "library");
    assert_eq!(link_json(&sandbox, &["broken"]), broken);
    assert_eq!(link_json(&sandbox, &["backlinks", "a7f3k9m2"]), backlinks);
    assert_eq!(link_json(&sandbox, &["missing"]), missing);
    assert_eq!(library_bytes(&root.join("notes")), authored);
    assert_eq!(fs::read(&study).unwrap(), study_before);
}

#[test]
fn research_edits_use_selected_occurrences_and_refresh_reviewed_fallbacks() {
    let sandbox = Sandbox::new();
    let root = seed_library(&sandbox, "library");
    let study = root.join("notes/study-log--t2j7v4p6.md");
    let initial = fs::read_to_string(&study).unwrap();
    let body = concat!(
        "\n[[category THEORY]] [[?a7f3k9m2]]\n\n",
        "Я изучаю Monads и моНаДы. Маи\u{306}.\n\n",
        "`Monads` [Monads](https://example.org)\n\n",
        "```text\nМонады Monads\n```\n"
    );
    fs::write(&study, format!("{initial}{body}")).unwrap();
    let first = success(sandbox.invoke(
        &[
            "--library",
            "library",
            "note",
            "new",
            "Category theory",
            "--folder",
            "/Programming/Empty",
        ],
        None,
    ));
    let second = success(sandbox.invoke(
        &[
            "--library",
            "library",
            "note",
            "new",
            "Category theory",
            "--folder",
            "/Programming",
        ],
        None,
    ));
    success(sandbox.invoke(
        &[
            "--library",
            "library",
            "metadata",
            "aliases",
            "a7f3k9m2",
            "Monads",
            "Монады",
            "Май",
            "МАЙ",
        ],
        None,
    ));

    let topics = link_json(&sandbox, &["missing"]);
    assert_eq!(topics[0]["topic"], "Category theory");
    assert_eq!(topics[0]["source_count"], 1);
    assert_eq!(topics[0]["occurrences"].as_array().unwrap().len(), 2);
    assert_ne!(
        topics[0]["candidates"][0]["folder_path"],
        topics[0]["candidates"][1]["folder_path"]
    );
    assert_eq!(topics[1]["topic"], "a7f3k9m2");
    let row = &topics[0]["occurrences"][1];
    let (start, end, digest) = link_bytes(row);
    let choice = &[
        "--library",
        "library",
        "link",
        "bind",
        "t2j",
        &start,
        &end,
        first.trim(),
        "--expect",
        digest,
    ];
    success(sandbox.invoke(choice, None));
    let stale = sandbox.invoke(choice, None);
    assert_eq!(stale.status.code(), Some(4));
    let current = fs::read_to_string(&study).unwrap();
    assert!(current.contains("[[Category theory]]"));
    assert!(current.contains(&format!("[[{}:Category theory]]", first.trim())));
    assert!(!current.contains(second.trim()));

    let mentions = link_json(&sandbox, &["mentions", "t2j"]);
    let mentions = mentions.as_array().unwrap();
    assert_eq!(
        mentions
            .iter()
            .map(|row| row["text"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["Monads", "моНаДы", "Маи\u{306}"]
    );
    let (start, end, digest) = link_bytes(&mentions[1]);
    success(sandbox.invoke(
        &[
            "--library",
            "library",
            "link",
            "bind",
            "t2j",
            &start,
            &end,
            "a7f3k9m2",
            "--expect",
            digest,
        ],
        None,
    ));
    assert!(
        fs::read_to_string(&study)
            .unwrap()
            .contains("[[a7f3k9m2|моНаДы]]")
    );

    success(sandbox.invoke(
        &[
            "--library",
            "library",
            "note",
            "rename",
            "a7f",
            "Теория | монады",
        ],
        None,
    ));
    let before_refresh = fs::read_to_string(&study).unwrap();
    let preview = link_json(&sandbox, &["refresh"]);
    assert_eq!(preview["changes"].as_array().unwrap().len(), 1);
    assert_eq!(preview["changes"][0]["before"], "Monad");
    assert_eq!(preview["changes"][0]["after"], "Теория \\| монады");
    assert_eq!(fs::read_to_string(&study).unwrap(), before_refresh);
    success(sandbox.invoke(
        &[
            "--library",
            "library",
            "note",
            "rename",
            "a7f",
            "Новое название",
        ],
        None,
    ));
    let stale = sandbox.invoke(
        &[
            "--library",
            "library",
            "link",
            "refresh",
            "--expect",
            preview["expected"].as_str().unwrap(),
        ],
        None,
    );
    assert_eq!(stale.status.code(), Some(4));
    assert_eq!(fs::read_to_string(&study).unwrap(), before_refresh);
    let preview = link_json(&sandbox, &["refresh"]);
    let applied = link_json(
        &sandbox,
        &["refresh", "--expect", preview["expected"].as_str().unwrap()],
    );
    let refreshed = fs::read_to_string(&study).unwrap();
    assert!(refreshed.contains("[[a7f3k9m2:Новое название]]"));
    assert!(refreshed.contains("[[a7f3k9m2|monadic computation]]"));
    assert!(refreshed.contains("[[a7f3k9m2|моНаДы]]"));
    assert_eq!(
        link_json(&sandbox, &["refresh"])["changes"],
        serde_json::json!([])
    );
    success(sandbox.invoke(
        &[
            "--library",
            "library",
            "history",
            "undo",
            applied["operation"].as_str().unwrap(),
        ],
        None,
    ));
    assert_eq!(
        fs::read_to_string(&study)
            .unwrap()
            .split_once("\n---\n")
            .unwrap()
            .1,
        before_refresh.split_once("\n---\n").unwrap().1
    );
}

#[test]
fn broken_references_can_be_corrected_after_identity_and_anchor_conflicts() {
    let sandbox = Sandbox::new();
    let root = seed_library(&sandbox, "library");
    let target = root.join("notes/monad--a7f3k9m2.md");
    let study = root.join("notes/study-log--t2j7v4p6.md");
    let original = fs::read_to_string(&target).unwrap();
    let study_before = fs::read_to_string(&study).unwrap();
    let copied = root.join("notes/copy--a7f3k9m2.md");
    fs::copy(&target, &copied).unwrap();
    let query = sandbox.invoke(&["--library", "library", "link", "broken"], None);
    assert!(query.status.success());
    assert!(String::from_utf8_lossy(&query.stderr).contains("incomplete"));
    let rows: Vec<serde_json::Value> = serde_json::from_slice(&query.stdout).unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|row| row["status"] == "conflicted"));
    let doctor = sandbox.invoke(&["--library", "library", "doctor"], None);
    let diagnostics = String::from_utf8_lossy(&doctor.stderr);
    assert!(diagnostics.contains("copy--a7f3k9m2.md"));
    assert!(diagnostics.contains("monad--a7f3k9m2.md"));
    assert_eq!(
        sandbox
            .invoke(&["--library", "library", "show", "a7f"], None)
            .status
            .code(),
        Some(4)
    );
    fs::remove_file(copied).unwrap();

    fs::write(&target, "повреждённая заметка").unwrap();
    let unreadable = sandbox.invoke(&["--library", "library", "link", "broken"], None);
    assert!(unreadable.status.success());
    assert_eq!(unreadable.stdout, query.stdout);
    fs::write(&target, format!("{original}\n## Дубликат {{#b2d8}}\n")).unwrap();
    let duplicate_anchor = link_json(&sandbox, &["broken"]);
    assert_eq!(duplicate_anchor.as_array().unwrap().len(), 1);
    assert_eq!(duplicate_anchor[0]["status"], "conflicted");
    let heading = link_json(&sandbox, &["source", "a7f"]);
    let byte = heading["headings"][0]["byte"].to_string();
    let (start, end, digest) = link_bytes(&duplicate_anchor[0]);
    let attempt = |target_digest: &str| {
        sandbox.invoke(
            &[
                "--library",
                "library",
                "link",
                "retarget",
                "t2j",
                &start,
                &end,
                "a7f3k9m2",
                "--expect",
                digest,
                "--heading",
                &byte,
                "--heading-expect",
                target_digest,
            ],
            None,
        )
    };
    assert_eq!(
        attempt(heading["digest"].as_str().unwrap()).status.code(),
        Some(4)
    );
    assert_eq!(fs::read_to_string(&study).unwrap(), study_before);

    fs::write(&target, original.replace("{#b2d8}", "{#b3d9}")).unwrap();
    assert_eq!(link_json(&sandbox, &["broken"])[0]["status"], "broken");
    assert_eq!(
        attempt(heading["digest"].as_str().unwrap()).status.code(),
        Some(4)
    );
    let heading = link_json(&sandbox, &["source", "a7f"]);
    success(attempt(heading["digest"].as_str().unwrap()));
    assert_eq!(link_json(&sandbox, &["broken"]), serde_json::json!([]));
    let rows = link_json(&sandbox, &["outgoing", "t2j"]);
    assert_eq!(rows[2]["status"], "resolved");
    assert_eq!(rows[2]["target"]["Note"]["anchor"], "b3d9");

    let (start, end, digest) = link_bytes(&rows[2]);
    link_json(
        &sandbox,
        &[
            "to-topic",
            "t2j",
            &start,
            &end,
            "Законы | материалы",
            "--expect",
            digest,
        ],
    );
    let rows = link_json(&sandbox, &["outgoing", "t2j"]);
    assert_eq!(rows[2]["status"], "topic");
    assert_eq!(rows[2]["label"], "Законы | материалы");
    let (start, end, digest) = link_bytes(&rows[2]);
    link_json(
        &sandbox,
        &["remove", "t2j", &start, &end, "--expect", digest],
    );
    assert_eq!(
        link_json(&sandbox, &["missing"]).as_array().unwrap().len(),
        1
    );
    assert!(
        fs::read_to_string(study)
            .unwrap()
            .contains("[[a7f3k9m2|monadic computation]]")
    );
}

#[test]
fn curated_relations_keep_inline_and_property_backlinks() {
    let sandbox = Sandbox::new();
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "primary"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    success(run(&["library", "create"]));
    let target = success(run(&["note", "new", "Цель"]));
    let target = target.trim();
    let body = format!("Исследование [[{target}]]");
    let source = success(run(&["note", "new", "Источник", "--text", &body]));
    let source = source.trim();
    let read =
        |args: &[&str]| -> serde_json::Value { serde_json::from_str(&success(run(args))).unwrap() };
    let related = |id| read(&["related", "list", id]);
    let change = |action, choice| success(run(&["related", action, source, target, choice]));

    assert_eq!(related(source), serde_json::json!([]));
    let needs_choice = run(&["related", "add", source, target]);
    assert_eq!(needs_choice.status.code(), Some(2));
    assert!(needs_choice.stdout.is_empty());
    assert_eq!(related(source), serde_json::json!([]));
    change("add", "--one-way");
    assert_eq!(related(source), serde_json::json!([target]));
    assert_eq!(related(target), serde_json::json!([]));
    // No answer is needed when there is no reverse entry.
    success(run(&["related", "remove", source, target]));
    assert_eq!(related(source), serde_json::json!([]));

    let operation = change("add", "--reciprocal");
    assert!(!operation.is_empty());
    assert_eq!(related(target), serde_json::json!([source]));
    assert!(change("add", "--reciprocal").is_empty());
    success(run(&["history", "undo", operation.trim()]));
    assert_eq!(related(source), serde_json::json!([]));
    assert_eq!(related(target), serde_json::json!([]));

    change("add", "--reciprocal");
    change("remove", "--one-way");
    assert_eq!(related(source), serde_json::json!([]));
    assert_eq!(related(target), serde_json::json!([source]));
    change("add", "--one-way");
    success(run(&[
        "related",
        "remove",
        source,
        target,
        "--reciprocal",
        "--remember",
    ]));
    assert_eq!(related(target), serde_json::json!([]));
    change("add", "--reciprocal");
    success(run(&["related", "remove", source, target]));
    assert_eq!(related(target), serde_json::json!([]));
    assert_eq!(success(run(&["show", source])), body);

    success(run(&["property", "define", "источник", "list<note>"]));
    success(run(&[
        "property",
        "set",
        source,
        "источник",
        &format!("[\"{target}\"]"),
    ]));
    let backlinks = read(&["link", "backlinks", target]);
    let group = &backlinks["sources"].as_array().unwrap()[0];
    assert_eq!(group["related"], false);
    assert_eq!(group["properties"], serde_json::json!(["источник"]));
    assert_eq!(group["occurrences"].as_array().unwrap().len(), 1);
}

#[test]
fn external_reference_cli_reads_and_replaces_ordered_entries() {
    let sandbox = Sandbox::new();
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "primary"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    success(run(&["library", "create"]));
    let note = success(run(&["note", "new", "Библиография"]));
    let id = note.trim();
    let entries = serde_json::json!([
        {"url": "https://example.test/статья", "title": "Источник", "comment": "Обзор"},
        {"url": "https://example.test/книга", "title": "Книга"}
    ]);
    success(run(&["reference", "set", id, &entries.to_string()]));
    let output: serde_json::Value =
        serde_json::from_str(&success(run(&["reference", "list", id]))).unwrap();
    assert_eq!(output, entries);
    success(run(&["reference", "set", id, "[]"]));
    assert_eq!(success(run(&["reference", "list", id])).trim(), "[]");
}

#[test]
fn trash_requires_confirmation_and_preserves_note_identity() {
    let sandbox = Sandbox::new();
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "primary"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    success(run(&["library", "create"]));
    let target = success(run(&["note", "new", "Монада"]));
    let id = target.trim();
    let path = only_note_path(&sandbox, id);
    let original = fs::read(&path).unwrap();
    let preview = |action| {
        let output = success(run(&["trash", "preview", action, id]));
        serde_json::from_str::<serde_json::Value>(&output).unwrap()
    };

    let moving = preview("move");
    let token = moving["expected"].as_str().unwrap();
    assert_eq!(run(&["trash", "move", id]).status.code(), Some(2));
    assert_eq!(fs::read(&path).unwrap(), original);
    success(run(&["trash", "move", id, "--expect", token]));
    assert!(!path.exists());
    let trash_path = sandbox.0.join(format!("primary/trash/notes/{id}.md"));
    assert_eq!(fs::read(&trash_path).unwrap(), original);

    let purging = preview("purge");
    let token = purging["expected"].as_str().unwrap();
    assert_eq!(
        run(&["trash", "purge", id, "--expect", token])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(fs::read(&trash_path).unwrap(), original);
    success(run(&["trash", "restore", id]));
    assert_eq!(fs::read(&path).unwrap(), original);
    assert!(!trash_path.exists());
}

#[test]
fn repair_purged_references_by_field_and_occurrence() {
    use serde_json::{Value, json};
    let sandbox = Sandbox::new();
    let root = sandbox.0.join("library");
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "library"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    let read = |args: &[&str]| -> Value { serde_json::from_str(&success(run(args))).unwrap() };
    success(run(&["library", "create"]));
    let new = |name, body| {
        success(run(&["note", "new", name, "--text", body]))
            .trim()
            .to_owned()
    };
    let old = new("Цель", "");
    let related = new("Проба", "$x^2$");
    let scalar = new("Поле", "Текст");
    let list = new("Список", "Текст");
    let prose = format!("См. [[{old}|Пример]] и [[Категории]].");
    let mixed = new("Вместе", &prose);
    success(run(&["property", "define", "автор", "note"]));
    success(run(&["property", "define", "книги", "list<note>"]));
    for id in [&related, &mixed] {
        success(run(&["related", "add", id, &old, "--one-way"]));
    }
    success(run(&[
        "property",
        "set",
        &scalar,
        "автор",
        &json!(old).to_string(),
    ]));
    success(run(&[
        "property",
        "set",
        &list,
        "книги",
        &json!([old, related, old]).to_string(),
    ]));
    let file = root.join(format!("notes/вместе--{mixed}.md"));
    let header = format!(
        "x-extra: 'данные' # оставить\nproperties:\n  автор: {old}\n  книги:\n    - {old}\n    - '{related}' # сохранить\n    - {old}\n"
    );
    fs::write(
        &file,
        fs::read_to_string(&file)
            .unwrap()
            .replacen("---\n", &format!("---\n{header}"), 1),
    )
    .unwrap();
    let links = |what| read(&["link", what]);
    let backlinks = |id| read(&["link", "backlinks", id])["sources"].clone();
    let before = backlinks(&old);
    let missing = links("missing");
    assert_eq!(before.as_array().unwrap().len(), 4);
    let move_note = || {
        let plan = read(&["trash", "preview", "move", &old]);
        assert_eq!(plan["notes"][0]["incoming_count"], 4);
        success(run(&[
            "trash",
            "move",
            &old,
            "--expect",
            plan["expected"].as_str().unwrap(),
        ]));
    };
    move_note();
    let trashed = links("trashed");
    assert_eq!(trashed.as_array().unwrap().len(), 9);
    assert!(
        trashed
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["status"] == "trashed" && r["target"]["Note"]["id"] == old)
    );
    assert_eq!(links("broken"), json!([]));
    success(run(&["trash", "restore", &old]));
    assert_eq!(backlinks(&old), before);
    assert_eq!(links("trashed"), json!([]));
    move_note();
    let plan = read(&["trash", "preview", "purge", &old]);
    success(run(&[
        "trash",
        "purge",
        &old,
        "--expect",
        plan["expected"].as_str().unwrap(),
        "--confirm",
    ]));
    let broken = links("broken");
    let replacement = new("Цель", "# Другое");
    assert_ne!(replacement, old);
    assert_eq!(backlinks(&replacement), json!([]));
    rebuild(&sandbox, "library");
    assert_eq!(links("broken"), broken);
    assert_eq!(links("missing"), missing);
    let rows = broken.as_array().unwrap();
    assert_eq!(rows.len(), 9);
    assert!(
        rows.iter()
            .all(|r| r["status"] == "broken" && r["target"]["Note"]["id"] == old)
    );
    let fields = |id: &str| {
        rows.iter()
            .filter(|r| r["source"]["id"] == id)
            .map(|r| r["field"].clone())
            .collect::<Vec<_>>()
    };
    let rel = json!({"kind":"related","index":0});
    let author = json!({"kind":"property","name":"автор","index":null});
    let books = |i| json!({"kind":"property","name":"книги","index":i});
    assert_eq!(fields(&related), std::slice::from_ref(&rel));
    assert_eq!(fields(&scalar), std::slice::from_ref(&author));
    assert_eq!(fields(&list), [books(0), books(2)]);
    assert_eq!(
        fields(&mixed),
        [Value::Null, rel, author, books(0), books(2)]
    );

    let source = |id| read(&["link", "source", id]);
    let path = |id| root.join(source(id)["path"].as_str().unwrap());
    let repair = |id: &str, digest: &str, args: &[&str]| {
        let mut command = vec!["link", "repair", id, &old, "--expect", digest];
        command.extend_from_slice(args);
        run(&command)
    };
    let snapshot = source(&mixed);
    let digest = snapshot["digest"].as_str().unwrap();
    let unchanged = library_bytes(&root);
    for args in [
        &["--related", "0"][..],
        &["--related", "0", "--to", "Цель"],
        &["--related", "0", "--to", &replacement[..3]],
        &["--related", "0", "--to", &mixed],
        &["--property", "книги", "--index", "1", "--remove"],
        &["--property", "книги", "--remove"],
        &["--property", "автор", "--index", "0", "--remove"],
    ] {
        assert!(!repair(&mixed, digest, args).status.success(), "{args:?}");
        assert_eq!(library_bytes(&root), unchanged);
    }
    assert_eq!(file, path(&mixed));
    let original = fs::read(&file).unwrap();
    let applied: Value = serde_json::from_str(&success(repair(
        &mixed,
        digest,
        &["--property", "книги", "--index", "2", "--to", &replacement],
    )))
    .unwrap();
    let after = library_bytes(&root);
    assert_eq!(
        repair(&mixed, digest, &["--related", "0", "--remove"])
            .status
            .code(),
        Some(4)
    );
    assert_eq!(library_bytes(&root), after);
    assert_eq!(backlinks(&replacement)[0]["properties"], json!(["книги"]));
    assert_eq!(
        read(&["metadata", "show", &mixed])["properties"]["книги"]["value"],
        json!([
            {"type":"note","value":old},{"type":"note","value":related},{"type":"note","value":replacement}
        ])
    );
    assert_eq!(success(run(&["show", &mixed])), prose);
    let saved = fs::read_to_string(&file).unwrap();
    assert!(saved.contains("x-extra: 'данные' # оставить"));
    assert!(saved.contains(&format!("    - '{related}' # сохранить")));
    assert_eq!(links("broken").as_array().unwrap().len(), 8);
    success(run(&[
        "history",
        "undo",
        applied["operation"].as_str().unwrap(),
    ]));
    assert_eq!(fs::read(&file).unwrap(), original);
    assert_eq!(links("broken"), broken);
    // A heading repair may also allocate an anchor. Undo must restore both exact files.
    let inline = rows.iter().find(|row| row.get("span").is_some()).unwrap();
    let (start, end, digest) = link_bytes(inline);
    let target = source(&replacement);
    let target_file = path(&replacement);
    let target_bytes = fs::read(&target_file).unwrap();
    let result = read(&[
        "link",
        "retarget",
        &mixed,
        &start,
        &end,
        &replacement,
        "--expect",
        digest,
        "--heading",
        &target["headings"][0]["byte"].to_string(),
        "--heading-expect",
        target["digest"].as_str().unwrap(),
    ]);
    assert!(success(run(&["show", &mixed])).contains(&format!("[[{replacement}#")));
    assert_eq!(read(&["link", "outgoing", &mixed])[0]["label"], "Пример");
    success(run(&[
        "history",
        "undo",
        result["operation"].as_str().unwrap(),
    ]));
    assert_eq!(fs::read(&file).unwrap(), original);
    assert_eq!(fs::read(target_file).unwrap(), target_bytes);
    for (id, args) in [
        (&related, &["--related", "0", "--remove"][..]),
        (&scalar, &["--property", "автор", "--to", &replacement]),
        (&list, &["--property", "книги", "--index", "0", "--remove"]),
        (&mixed, &["--related", "0", "--to", &replacement]),
        (&mixed, &["--property", "автор", "--remove"]),
    ] {
        success(repair(id, source(id)["digest"].as_str().unwrap(), args));
    }
    assert_eq!(success(run(&["show", &related])), "$x^2$");
    assert_eq!(success(run(&["show", &mixed])), prose);
    assert_eq!(backlinks(&old).as_array().unwrap().len(), 2);
    assert_eq!(backlinks(&replacement).as_array().unwrap().len(), 2);
    assert_eq!(links("broken").as_array().unwrap().len(), 4);
    assert_eq!(links("missing")[0]["topic"], "Категории");
    let doctor = run(&["doctor", "--json"]);
    assert!(doctor.status.success());
    let report: Value = serde_json::from_slice(&doctor.stdout).unwrap();
    assert_eq!(report["issues"].as_array().unwrap().len(), 2);
    for id in [&mixed, &list] {
        assert!(
            report["issues"]
                .as_array()
                .unwrap()
                .iter()
                .any(|issue| issue["path"] == source(id)["path"]
                    && issue["detail"] == format!("unresolved note reference {old}"))
        );
    }
}

#[test]
fn repairs_recheck_types_and_preserve_neighboring_flow_fields() {
    let sandbox = Sandbox::new();
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "library"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    success(run(&["library", "create"]));
    let note = success(run(&["note", "new", "Поля"]));
    let id = note.trim();
    let old = "a1111111";
    success(run(&["property", "define", "one", "note"]));
    success(run(&["property", "define", "many", "list<note>"]));
    success(run(&["property", "set", id, "many", r#"["a1111111"]"#]));
    success(run(&["property", "set", id, "one", r#""a1111111""#]));
    let broken = || link_json(&sandbox, &["broken"]);
    let snapshot = broken();
    let digest = snapshot[0]["source"]["digest"].as_str().unwrap();
    let remove = || {
        run(&[
            "link",
            "repair",
            id,
            old,
            "--property",
            "one",
            "--remove",
            "--expect",
            digest,
        ])
    };
    success(run(&["property", "define", "one", "text"]));
    let root = sandbox.0.join("library");
    let unchanged = library_bytes(&root);
    assert_eq!(remove().status.code(), Some(4));
    assert_eq!(library_bytes(&root), unchanged);
    assert_eq!(broken().as_array().unwrap().len(), 1);
    success(run(&["property", "define", "one", "note"]));
    success(remove());
    let snapshot = broken();
    assert_eq!(snapshot[0]["field"]["name"], "many");
    success(run(&[
        "link",
        "repair",
        id,
        old,
        "--property",
        "many",
        "--index",
        "0",
        "--remove",
        "--expect",
        snapshot[0]["source"]["digest"].as_str().unwrap(),
    ]));
    assert_eq!(broken(), serde_json::json!([]));
    let data: serde_json::Value =
        serde_json::from_str(&success(run(&["metadata", "show", id]))).unwrap();
    assert_eq!(
        data["properties"],
        serde_json::json!({"many":{"type":"list","value":[]}})
    );
    assert_eq!(
        link_json(&sandbox, &["backlinks", old])["sources"],
        serde_json::json!([])
    );
    success(run(&["doctor", "--json"]));
}

#[test]
fn trash_preview_and_purge_keep_stable_links_and_folder_roles_consistent() {
    let sandbox = Sandbox::new();
    let root = seed_library(&sandbox, "library");
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "library"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    let read =
        |args: &[&str]| -> serde_json::Value { serde_json::from_str(&success(run(args))).unwrap() };
    let id = "a7f3k9m2";
    let home = "/Programming/Haskell";
    let moved = || {
        let preview = read(&["trash", "preview", "move", "a7f"]);
        success(run(&[
            "trash",
            "move",
            "a7f",
            "--expect",
            preview["expected"].as_str().unwrap(),
        ]));
        preview
    };
    let original = root.join("notes/monad--a7f3k9m2.md");
    let trashed = root.join("trash/notes/a7f3k9m2.md");
    let study = root.join("notes/study-log--t2j7v4p6.md");
    success(run(&["note", "rename", id, "Монада"]));
    fs::write(
        &original,
        fs::read_to_string(&original)
            .unwrap()
            .replace("## Monad laws {#b2d8}", "## Законы монад {#b2d8}"),
    )
    .unwrap();
    success(run(&["related", "add", "t2j", id, "--one-way"]));
    success(run(&[
        "property",
        "set",
        "t2j",
        "reading_log",
        "\"a7f3k9m2\"",
    ]));
    let study_bytes = fs::read(&study).unwrap();
    let original_bytes = fs::read(&original).unwrap();
    let plan = moved();
    let impact = &plan["notes"][0];
    assert_eq!(impact["note"]["title"], "Монада");
    assert_eq!(impact["incoming_count"], 1);
    assert_eq!(impact["incoming_sources"][0]["inline_occurrences"], 3);
    assert_eq!(impact["incoming_sources"][0]["related"], true);
    assert_eq!(
        impact["incoming_sources"][0]["properties"],
        serde_json::json!(["reading_log"])
    );
    assert_eq!(impact["clear_overviews"], serde_json::json!([home]));
    assert_eq!(plan["managed_files"][0]["active_notes"], 2);
    assert!(!impact["retained_revisions"].as_array().unwrap().is_empty());
    assert_eq!(fs::read(&trashed).unwrap(), original_bytes);
    assert_eq!(read(&["link", "trashed"]).as_array().unwrap().len(), 5);
    assert_eq!(read(&["link", "broken"]), serde_json::json!([]));
    assert!(
        read(&["trash", "list"])
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["id"] == id)
    );
    assert!(!success(run(&["tree", home])).contains(id));

    let duplicate = success(run(&["note", "new", "мОНАДА", "--folder", home]));
    let restore = run(&["trash", "restore", id]);
    assert_eq!(restore.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&restore.stderr).contains("--title, --folder or cancel"));
    assert_eq!(fs::read(&trashed).unwrap(), original_bytes);
    success(run(&[
        "trash",
        "restore",
        id,
        "--title",
        "Монада в контексте",
    ]));
    let links = read(&["link", "outgoing", "t2j"]);
    assert_eq!(links[0]["label"], "Монада в контексте");
    assert_eq!(links[1]["label"], "monadic computation");
    assert_eq!(links[2]["label"], "Законы монад");
    assert_eq!(links[2]["status"], "resolved");
    let tree = success(run(&["tree", home]));
    assert!(tree.contains(id) && tree.contains(duplicate.trim()) && !tree.contains("overview"));

    moved();
    let reviewed = read(&["trash", "preview", "purge", id]);
    let token = reviewed["expected"].as_str().unwrap();
    assert_eq!(reviewed["backup_option"], "--backup NEW_DIRECTORY");
    assert_eq!(reviewed["managed_files"][0]["active_notes"], 1);
    let sibling = sandbox.0.join("existing");
    fs::create_dir(&sibling).unwrap();
    let current = fs::read(&trashed).unwrap();
    assert!(
        !run(&[
            "trash",
            "purge",
            id,
            "--expect",
            token,
            "--confirm",
            "--backup",
            "existing"
        ])
        .status
        .success()
    );
    assert_eq!(fs::read(&trashed).unwrap(), current);
    success(run(&[
        "trash",
        "purge",
        id,
        "--expect",
        token,
        "--confirm",
        "--backup",
        "backup",
    ]));
    assert_eq!(
        fs::read(sandbox.0.join("backup/a7f3k9m2.md")).unwrap(),
        current
    );
    assert!(!trashed.exists());
    assert!(!run(&["trash", "restore", id]).status.success());
    let replacement = success(run(&[
        "note",
        "new",
        "Монада в контексте",
        "--folder",
        home,
    ]));
    assert_ne!(replacement.trim(), id);
    let broken = read(&["link", "broken"]);
    assert_eq!(broken.as_array().unwrap().len(), 5);
    assert!(
        broken
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["status"] == "broken")
    );
    let missing = read(&["link", "missing"]);
    assert_eq!(missing.as_array().unwrap().len(), 1);
    assert_eq!(missing[0]["topic"], "Category theory");
    assert_eq!(
        read(&["link", "backlinks", id])["sources"][0]["related"],
        true
    );
    rebuild(&sandbox, "library");
    assert_eq!(read(&["link", "broken"]), broken);
    assert_eq!(fs::read(&study).unwrap(), study_bytes);

    let companion: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("library.json")).unwrap()).unwrap();
    assert!(
        companion["retired_notes"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!(id))
    );
    assert_eq!(companion["x-example"]["keep"], true);
    let overview_before_trash = reviewed["notes"][0]["retained_revisions"][0]
        .as_str()
        .unwrap();
    assert_eq!(
        run(&["history", "undo", overview_before_trash])
            .status
            .code(),
        Some(4)
    );
}

#[test]
fn trash_handles_missing_homes_stale_plans_and_library_isolation() {
    let sandbox = Sandbox::new();
    let root = seed_library(&sandbox, "library");
    let other = seed_library(&sandbox, "other");
    let invoke = |library: &str, args: &[&str]| {
        let mut command = vec!["--library", library];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    let run = |args: &[&str]| invoke("library", args);
    let preview =
        |args: &[&str]| serde_json::from_str::<serde_json::Value>(&success(run(args))).unwrap();
    let template = "d1t2p3l4";
    let template_path = root.join(format!("trash/notes/{template}.md"));
    let first = preview(&["trash", "preview", "move", template]);
    let token = first["expected"].as_str().unwrap();
    assert_eq!(
        first["notes"][0]["clear_template_defaults"],
        serde_json::json!(["/Programming/Haskell"])
    );
    assert_eq!(
        invoke("other", &["trash", "move", template, "--expect", token])
            .status
            .code(),
        Some(4)
    );
    assert!(!other.join(format!("trash/notes/{template}.md")).exists());
    success(run(&["trash", "move", template, "--expect", token]));
    assert!(template_path.exists());
    let companion: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("library.json")).unwrap()).unwrap();
    assert!(
        companion["folders"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f.get("default_template").is_none())
    );
    assert_eq!(
        run(&["trash", "preview", "move", "i1n2b3x4"]).status.code(),
        Some(4)
    );

    let note = success(run(&[
        "note",
        "new",
        "Переносимая",
        "--folder",
        "/Programming/Empty",
        "--text",
        "Кириллица",
    ]));
    let id = note.trim();
    let plan = preview(&["trash", "preview", "move", id]);
    success(run(&[
        "trash",
        "move",
        id,
        "--expect",
        plan["expected"].as_str().unwrap(),
    ]));
    let folder_plan = success(run(&["folder", "delete", "/Programming/Empty"]));
    success(run(&[
        "folder",
        "delete",
        "/Programming/Empty",
        "--expect",
        folder_plan.lines().next().unwrap(),
    ]));
    let gone = run(&["trash", "restore", id]);
    assert_eq!(gone.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&gone.stderr).contains("original folder is gone"));
    success(run(&["trash", "restore", id, "--folder", "/Inbox"]));
    assert_eq!(success(run(&["show", id])), "Кириллица");
    assert!(success(run(&["tree", "/Inbox"])).contains(id));

    let purge = preview(&["trash", "preview", "purge", "--all"]);
    let old_token = purge["expected"].as_str().unwrap();
    let plan = preview(&["trash", "preview", "move", id]);
    success(run(&[
        "trash",
        "move",
        id,
        "--expect",
        plan["expected"].as_str().unwrap(),
    ]));
    assert_eq!(
        run(&[
            "trash",
            "purge",
            "--all",
            "--expect",
            old_token,
            "--confirm"
        ])
        .status
        .code(),
        Some(4)
    );
    assert!(template_path.exists());
    let purge = preview(&["trash", "preview", "purge", "--all"]);
    let selected = purge["notes"].as_array().unwrap();
    success(run(&[
        "trash",
        "purge",
        "--all",
        "--expect",
        purge["expected"].as_str().unwrap(),
        "--confirm",
    ]));
    assert_eq!(preview(&["trash", "list"]), serde_json::json!([]));
    let companion: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("library.json")).unwrap()).unwrap();
    for row in selected {
        assert!(
            companion["retired_notes"]
                .as_array()
                .unwrap()
                .contains(&row["note"]["id"])
        );
    }
    assert!(
        other
            .join("trash/notes")
            .read_dir()
            .unwrap()
            .next()
            .is_some()
    );
}

#[test]
fn restoring_a_note_discloses_managed_bytes_in_trash() {
    let sandbox = Sandbox::new();
    let root = seed_library(&sandbox, "library");
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "library"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    let id = "a7f3k9m2";
    let plan: serde_json::Value =
        serde_json::from_str(&success(run(&["trash", "preview", "move", id]))).unwrap();
    success(run(&[
        "trash",
        "move",
        id,
        "--expect",
        plan["expected"].as_str().unwrap(),
    ]));
    let digest = plan["managed_files"][0]["sha256"].as_str().unwrap();
    let live = root.join("files").join(digest);
    let trash = root.join("trash/files").join(digest);
    fs::create_dir_all(trash.parent().unwrap()).unwrap();
    let bytes = fs::read(&live).unwrap();
    fs::rename(&live, &trash).unwrap();
    let restore = run(&["trash", "restore", id]);
    assert!(restore.status.success(), "{restore:?}");
    let diagnostic = String::from_utf8(restore.stderr).unwrap();
    assert!(diagnostic.contains(&format!(
        "recoverable individually from trash/files/{digest}"
    )));
    assert_eq!(fs::read(&trash).unwrap(), bytes);
    assert!(!live.exists());
    assert!(success(run(&["show", id])).contains("Monad laws"));
}

#[test]
fn find_combines_roadmap_queries_on_controlled_sources() {
    use serde_json::{Value, json};

    let sandbox = Sandbox::new();
    let root = seed_library(&sandbox, "lib");
    let companion_path = root.join("library.json");
    let mut companion: Value = serde_json::from_slice(&fs::read(&companion_path).unwrap()).unwrap();
    companion["folders"].as_array_mut().unwrap().extend([
        json!({"id":"f1l2n3x4","name":"Linux","parent":null}),
        json!({"id":"f2n3e4t5","name":"Сеть","parent":"f1l2n3x4"}),
        json!({"id":"f3l4t5s6","name":"LinuxTools","parent":null}),
        json!({"id":"f4m5s6c7","name":"Music","parent":null}),
        json!({"id":"f5j6z7z8","name":"Jazz","parent":"f4m5s6c7"}),
        json!({"id":"f6j7z8c9","name":"Jazz Club","parent":"f4m5s6c7"}),
        json!({"id":"f7p8t9h0","name":r"Путь/и\имя","parent":null}),
    ]);
    companion["property_types"]
        .as_object_mut()
        .unwrap()
        .extend([
            ("rating".into(), json!("number")),
            ("released".into(), json!("number")),
            ("title".into(), json!("text")),
            ("день выпуска".into(), json!("date")),
            ("время".into(), json!("datetime")),
            ("код".into(), json!("number")),
            ("источник".into(), json!("list<note>")),
        ]);
    fs::write(
        &companion_path,
        serde_json::to_vec_pretty(&companion).unwrap(),
    )
    .unwrap();
    let write = |id, folder, title, extra, body| {
        let path = root.join(format!("notes/note--{id}.md"));
        let source = format!(
            "---\nid: {id}\ntitle: {title:?}\nfolder: {folder}\n\
            created: \"2026-11-16T00:00:00Z\"\nmodified: \"2026-12-15T23:30:00Z\"\n\
            {extra}---\n\n{body}\n"
        );
        fs::write(path, source).unwrap();
    };
    write(
        "q1l2a3g4",
        "f2n3e4t5",
        "Мониторинг",
        concat!(
            "aliases: [Сбой, Cafe\u{301}]\n",
            "tags: [Troubleshooting]\n",
            "related: [a7f3k9m2]\n",
            "properties:\n  title: 'Другой'\n  день выпуска: '2028-02-29'\n",
            "  время: '2026-12-16T01:30:00+02:00'\n  код: 9007199254740993\n",
            "  источник: [a7f3k9m2]\n",
        ),
        "PostgreSQL backup needs replication **lag** checks. Straße. Café.\n\n\
         Recheck [[a7f3k9m2#b2d8:Monad laws]] and [[m1s2s3g4|missing source]].",
    );
    write(
        "q2l3a4g5",
        "f1l2n3x4",
        "Windows notes",
        "tags: [troubleshooting]\n",
        "Windows has replication lag.",
    );
    write(
        "q3l4a5g6",
        "f3l4t5s6",
        "Другой Linux",
        "tags: [troubleshooting]\n",
        "BACKUP of postgresql. cafe\n\nreplication\n\nlag",
    );
    write(
        "q4j5a6z7",
        "f5j6z7z8",
        "Monad",
        "aliases: [Monads]\nproperties:\n  released: 1960\n  rating: 9\n",
        "Альбом",
    );
    write(
        "q5j6a7z8",
        "f5j6z7z8",
        "Второй альбом",
        "properties:\n  released: 1969\n  rating: 8\n",
        "Джаз",
    );
    write(
        "q6j7a8z9",
        "f6j7z8c9",
        "Третий альбом",
        "properties:\n  released: 1969\n  rating: 10\n",
        "Джаз",
    );
    write(
        "q7e8s9c0",
        "f7p8t9h0",
        "Экранирование",
        "",
        "Неоднозначное имя папки.",
    );

    let run = |args: &[&str]| {
        let mut command = vec!["--library", "lib", "find"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    let find = |query| -> Vec<Value> {
        serde_json::from_str(&success(run(&["--json", "--", query]))).unwrap()
    };
    for (query, expected) in [
        ("postgresql backup", vec!["q1l2a3g4", "q3l4a5g6"]),
        (r#""replication lag" -windows"#, vec!["q1l2a3g4"]),
        (
            r#"PostgreSQL OR "replication lag" -backup"#,
            vec!["q1l2a3g4", "q2l3a4g5", "q3l4a5g6"],
        ),
        ("backup AND NOT replication OR windows", vec!["q2l3a4g5"]),
        ("-windows folder:Linux", vec!["q1l2a3g4"]),
        (
            "folder:/lInUX #TROUBLESHOOTING",
            vec!["q1l2a3g4", "q2l3a4g5"],
        ),
        ("folder:Linux/СЕТЬ", vec!["q1l2a3g4"]),
        (r#"folder:"Путь\/и\\имя""#, vec!["q7e8s9c0"]),
        ("folder:Missing", vec![]),
        (
            "folder:Music/Jazz released:1960..1969 rating:>=9",
            vec!["q4j5a6z7"],
        ),
        (
            "folder:Music/Jazz released:1960..1969 rating:<9",
            vec!["q5j6a7z8"],
        ),
        ("rating:!=9 rating:8..10", vec!["q5j6a7z8", "q6j7a8z9"]),
        ("код:>9007199254740992", vec!["q1l2a3g4"]),
        ("код:>9007199254740992.0", vec!["q1l2a3g4"]),
        ("код:9007199254740993", vec!["q1l2a3g4"]),
        ("title:monad alias:monads", vec!["a7f3k9m2", "q4j5a6z7"]),
        (
            r#"title:"  мониторинг  " alias:café prop.title:другой"#,
            vec!["q1l2a3g4"],
        ),
        (r#"prop."день выпуска":2028-02-29"#, vec!["q1l2a3g4"]),
        ("время:2026-12-15", vec!["q1l2a3g4"]),
        ("reviewed:false topics:ЗАКОНЫ", vec!["a7f3k9m2"]),
        (
            "folder:Linux created:2026-11-16..2026-11-16 modified:2026-12-15",
            vec!["q1l2a3g4", "q2l3a4g5"],
        ),
        ("STRASSE", vec!["q1l2a3g4"]),
        ("CAFE\u{301}", vec!["q1l2a3g4", "t2j7v4p6"]),
        ("cafe", vec!["q3l4a5g6"]),
        ("postgre", vec![]),
        ("related:a7f3k9m2 источник:a7f3k9m2", vec!["q1l2a3g4"]),
        ("links-to:a7f", vec!["q1l2a3g4", "t2j7v4p6"]),
        ("linked-from:СБОЙ", vec!["a7f3k9m2"]),
        ("references:m1s2s3g4 has:broken-links", vec!["q1l2a3g4"]),
        ("status:trash OR status:template OR status:scratch", vec![]),
        ("is:bookmarked", vec!["t2j7v4p6"]),
        ("is:overview", vec!["a7f3k9m2"]),
        ("id:q1l2", vec!["q1l2a3g4"]),
        (r#"title:"Old exercise" OR title:Reading"#, vec![]),
    ] {
        let rows = find(query);
        let ids = rows
            .iter()
            .map(|row| row["id"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(ids, expected, "{query}");
    }

    let across_markup = find(r#""replication lag" -windows"#).remove(0);
    let source = fs::read_to_string(root.join(across_markup["path"].as_str().unwrap())).unwrap();
    let span = &across_markup["passages"][0]["span"];
    let start = span["start"].as_u64().unwrap() as usize;
    let end = span["end"].as_u64().unwrap() as usize;
    assert_eq!(&source[start..end], "replication **lag");
    let alias = find("сбой").remove(0);
    assert_eq!(alias["metadata_matches"], json!(["Сбой"]));
    assert_eq!(alias["passages"], json!([]));
    let local = success(run(&[
        "--json",
        "--time-zone",
        "Europe/Kaliningrad",
        "folder:Linux modified:2026-12-16",
    ]));
    assert_eq!(serde_json::from_str::<Vec<Value>>(&local).unwrap().len(), 2);
    let unknown_zone = run(&["--time-zone", "No/Such_Zone", "backup"]);
    assert_eq!(unknown_zone.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&unknown_zone.stderr).contains("unknown IANA time zone"));

    for (query, clue) in [
        ("текст rating:=>9", "characters 13..15"),
        ("rating>=9", "rating:>=9"),
        ("rating:>=", "provide a nonempty value"),
        ("postgresql || backup", "use AND, OR or NOT"),
        ("(postgresql OR backup)", "remove parentheses"),
        ("backup OR", "after the operator"),
        ("OR backup", "on each side"),
        ("NOT NOT backup", "one NOT"),
        ("backup AND OR windows", "on each side"),
        ("backup -", "immediately before"),
        ("--windows", "immediately before"),
        (r#""replication lag"#, "close the double quote"),
        ("modified:2026-02-29", "valid calendar date"),
        ("created:2026-12-16..2026-12-15", "earlier date first"),
        ("modified:0d", "positive duration"),
        ("modified:999999999d", "duration is too large"),
        ("task:waiting", "choose open, completed or all"),
        ("attachment:>pdf", "remove the comparison operator"),
        ("typo:value", "unknown field"),
        ("", "enter a word"),
    ] {
        let output = run(&["--json", "--", query]);
        assert_eq!(output.status.code(), Some(2), "{query}: {output:?}");
        assert!(output.stdout.is_empty(), "{query}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("query characters") && stderr.contains(clue),
            "{query}: {stderr}"
        );
    }
    let ambiguous = run(&["links-to:Monads"]);
    assert_eq!(ambiguous.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&ambiguous.stderr).contains("/Music/Jazz"));
    assert_eq!(success(run(&["no-such-word"])), "");
    assert_eq!(success(run(&["--json", "no-such-word"])), "[]\n");

    let edited = root.join("notes/note--q1l2a3g4.md");
    let before = fs::read_to_string(&edited).unwrap();
    fs::write(
        &edited,
        before.replace("replication **lag**", "network delays"),
    )
    .unwrap();
    assert!(find(r#""replication lag" -windows"#).is_empty());
    assert_eq!(find(r#""network delays""#)[0]["id"], "q1l2a3g4");
}

#[test]
fn switcher_ranks_exact_matches_and_keeps_history_in_each_root() {
    let sandbox = Sandbox::new();
    for root in ["one", "two"] {
        seed_library(&sandbox, root);
    }
    let run = |root, args: &[&str]| {
        let mut command = vec!["--library", root];
        command.extend_from_slice(args);
        success(sandbox.invoke(&command, None))
    };
    let rank = |root, query| run(root, &["switch", "list", query]);
    let first = |rows: String| rows.split_whitespace().next().unwrap().to_owned();
    assert_eq!(first(rank("one", "mnd")), "a7f3k9m2");
    assert_eq!(first(rank("one", "a7f3k9m2")), "a7f3k9m2");
    let alpha = run("one", &["note", "new", "Баш Альфа"]);
    let beta = run("one", &["note", "new", "Баш Бета"]);
    let exact = run("one", &["note", "new", "Баш"]);
    for _ in 0..24 {
        run("one", &["switch", "open", beta.trim(), "--query", "Баш"]);
    }
    assert_eq!(first(rank("one", "")), beta.trim());
    assert_eq!(rank("two", ""), "");
    assert_eq!(first(rank("one", "БАШ")), exact.trim());
    let ranked = rank("one", "Баш");
    assert!(ranked.find(beta.trim()).unwrap() < ranked.find(alpha.trim()).unwrap());

    // The same-query selection bonus can outrank the more frequent note.
    run("one", &["switch", "open", alpha.trim(), "--query", "Баш"]);
    let ranked = rank("one", "Баш");
    assert!(ranked.find(alpha.trim()).unwrap() < ranked.find(beta.trim()).unwrap());

    let mut opens: Vec<_> = ["i1n2b3x4", "a7f3k9m2"]
        .into_iter()
        .map(|id| {
            sandbox
                .command(&["--library", "two", "switch", "open", id])
                .spawn()
                .unwrap()
        })
        .collect();
    for child in opens.drain(..) {
        success(child.wait_with_output().unwrap());
    }
    let recents = rank("two", "");
    assert_eq!(recents.lines().count(), 2);
    assert!(recents.contains("i1n2b3x4") && recents.contains("a7f3k9m2"));
}

#[test]
fn named_searches_re_evaluate_after_source_and_cache_changes() {
    let sandbox = Sandbox::new();
    let root = seed_library(&sandbox, "one");
    seed_library(&sandbox, "two");
    let invoke = |root, args: &[&str]| {
        let mut command = vec!["--library", root];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    let run = |args: &[&str]| success(invoke("one", args));
    let inbox = run(&["capture", "уникальная фраза"]);
    let search = run(&["search", "save", "Проверка", "  \"уникальная фраза\"  "]);
    let id = search.trim();
    assert!(run(&["search", "list"]).contains(id));
    let companion = root.join("library.json");
    let source = fs::read_to_string(&companion).unwrap();
    let stored: serde_json::Value = serde_json::from_str(&source).unwrap();
    assert_eq!(stored["searches"][1]["query"], "  \"уникальная фраза\"  ");
    let field = format!(r#""id":"{id}""#);
    let extension = r#""x-search": {"raw": 0.50}"#;
    fs::write(
        &companion,
        source.replace(&field, &format!("{field}, {extension}")),
    )
    .unwrap();
    assert!(run(&["search", "run", "проверка"]).contains(inbox.trim()));
    assert_eq!(invoke("two", &["search", "run", id]).status.code(), Some(3));
    fs::remove_file(cache_database(&sandbox)).unwrap();
    assert!(run(&["search", "run", id]).contains(inbox.trim()));
    let (path, old) = library_bytes(&root.join("notes"))
        .into_iter()
        .find(|(path, _)| path.to_string_lossy().contains(inbox.trim()))
        .unwrap();
    let edited = String::from_utf8(old)
        .unwrap()
        .replace("уникальная фраза", "новый текст");
    fs::write(path, edited).unwrap();
    assert_eq!(run(&["search", "run", id, "--json"]), "[]\n");
    run(&["search", "edit", id, "новый"]);
    run(&["search", "rename", id, "Новый поиск"]);
    assert!(fs::read_to_string(companion).unwrap().contains(extension));
    assert!(run(&["search", "run", "новый ПОИСК"]).contains(inbox.trim()));
    assert_eq!(
        invoke("one", &["search", "edit", id, "AND"]).status.code(),
        Some(2)
    );
    assert_eq!(
        invoke("one", &["search", "save", "НОВЫЙ ПОИСК", "новый"])
            .status
            .code(),
        Some(4)
    );
    assert!(run(&["search", "history"]).contains("новый"));
    assert_eq!(success(invoke("two", &["search", "history"])), "");
    run(&["search", "delete", id]);
    assert_eq!(invoke("one", &["search", "run", id]).status.code(), Some(3));
}

#[test]
fn switcher_matches_aliases_and_folders_and_bookmarks_are_portable() {
    let sandbox = Sandbox::new();
    let root = seed_library(&sandbox, "lib");
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "lib"];
        command.extend_from_slice(args);
        success(sandbox.invoke(&command, None))
    };
    run(&["metadata", "aliases", "a7f3k9m2", "Теория категорий"]);
    assert!(run(&["switch", "list", "тркг"]).starts_with("a7f3k9m2\t"));
    let folder_rows = run(&["switch", "list", "/Programming/Haskell"]);
    assert!(folder_rows.contains("a7f3k9m2\t\"/Programming/Haskell\""));
    assert_eq!(run(&["switch", "list", "d1t2p3l4"]), "");
    assert_eq!(run(&["switch", "list", "r1e2t3d4"]), "");
    run(&["bookmark", "add", "a7f"]);
    run(&["bookmark", "add", "a7f3k9m2"]);
    let bookmarks = run(&["bookmark", "list"]);
    assert_eq!(
        bookmarks
            .lines()
            .map(|line| line.split('\t').next().unwrap())
            .collect::<Vec<_>>(),
        ["t2j7v4p6", "a7f3k9m2"]
    );
    let filtered = run(&["find", "is:bookmarked"]);
    assert!(filtered.contains("a7f3k9m2") && filtered.contains("t2j7v4p6"));
    let companion = root.join("library.json");
    let source = fs::read_to_string(&companion).unwrap();
    assert!(source.contains(r#""x-example": {"keep": true}"#));
    fs::write(
        &companion,
        source.replace(r#""t2j7v4p6","#, r#""r1e2t3d4","#),
    )
    .unwrap();
    assert!(run(&["bookmark", "list"]).starts_with("r1e2t3d4\tunavailable\n"));
    run(&["bookmark", "remove", "r1e2t3d4"]);
    assert!(run(&["bookmark", "list"]).starts_with("a7f3k9m2\t"));
}

#[test]
fn w5_transfer_then_extract_promote_and_undo_after_rebuild() {
    let sandbox = Sandbox::new();
    let root = seed_library(&sandbox, "library");
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/format-v1/refile");
    let workshop = "workshop--w1r2k3p4.md";
    fs::copy(
        fixtures.join("before").join(workshop),
        root.join("notes").join(workshop),
    )
    .unwrap();
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "library"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    let transfer = |args: &[&str]| {
        let before = library_bytes(&root);
        let preview: serde_json::Value = serde_json::from_str(&success(run(args))).unwrap();
        assert_eq!(
            library_bytes(&root),
            before,
            "preview alone must cancel cleanly"
        );
        let mut apply = args.to_vec();
        apply.extend(["--expect", preview["expected"].as_str().unwrap()]);
        let saved: serde_json::Value = serde_json::from_str(&success(run(&apply))).unwrap();
        assert_eq!(saved["destination"], preview["destination"]);
        saved
    };
    let check = |id: &str| {
        let rebuild = run(&["index", "rebuild"]);
        assert!(rebuild.status.success(), "{rebuild:?}");
        let study = link_json(&sandbox, &["outgoing", "t2j"]);
        let work = link_json(&sandbox, &["outgoing", "w1r"]);
        assert_eq!(study[0]["destination"]["id"], "a7f3k9m2");
        assert_eq!(study[1]["label"], "monadic computation");
        assert_eq!(study[2]["label"], "Monad laws");
        assert_eq!(work[0]["label"], "Notes");
        assert_eq!(work[2]["label"], "законы | laws");
        assert_eq!(work[2]["fixed"], true);
        let backlinks = link_json(&sandbox, &["backlinks", id]);
        for occurrence in [&study[2], &work[2]] {
            assert_eq!(occurrence["status"], "resolved");
            assert_eq!(occurrence["destination"]["id"], id);
            assert!(occurrence["heading"].is_object());
            assert!(
                backlinks["sources"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|source| source["occurrences"]
                        .as_array()
                        .unwrap()
                        .contains(occurrence))
            );
        }
        assert_eq!(study[2]["heading"], work[2]["heading"]);
    };
    let start = link_json(&sandbox, &["source", "a7f"])["headings"][0]["byte"].to_string();
    let authored = || {
        library_bytes(&root)
            .into_iter()
            .filter(|(p, _)| {
                p.ends_with("library.json") || p.extension().is_some_and(|s| s == "md")
            })
            .collect::<Vec<_>>()
    };
    let original = authored();
    let moved = transfer(&["note", "refile", "a7f", &start, "w1r"]);
    check("w1r2k3p4");
    let dest = link_json(&sandbox, &["source", "w1r"]);
    let heading = dest["headings"].as_array().unwrap().last().unwrap();
    let anchor = heading["anchor"].as_str().unwrap();
    assert_ne!(anchor, "b2d8");
    // Only the fresh anchor and modification clock are variable in the golden overlay.
    for file in fs::read_dir(fixtures.join("after")).unwrap() {
        let file = file.unwrap();
        let actual = fs::read_to_string(root.join("notes").join(file.file_name())).unwrap();
        let modified = actual
            .lines()
            .find(|line| line.starts_with("modified:"))
            .unwrap();
        let expected = fs::read_to_string(file.path())
            .unwrap()
            .replace("c3e9", anchor)
            .replace("modified: \"2026-12-15T09:00:00Z\"", modified);
        assert_eq!(actual, expected);
    }
    let refiled = authored();
    let extracted = transfer(&[
        "note",
        "extract",
        "w1r",
        "Законы",
        "--section",
        &heading["byte"].to_string(),
        "--link",
    ]);
    let id = extracted["destination"].as_str().unwrap();
    check(id);
    let separate = authored();
    let promoted = transfer(&["note", "promote", id]);
    assert_eq!(promoted["destination"], id);
    check(id);
    assert!(success(run(&["tree", "/Programming/Законы"])).contains(&format!("overview\t{id}")));
    for (op, expected, target) in [
        (promoted, separate, id),
        (extracted.clone(), refiled, "w1r2k3p4"),
        (moved, original, "a7f3k9m2"),
    ] {
        success(run(&["history", "undo", op["operation"].as_str().unwrap()]));
        assert_eq!(authored(), expected);
        check(target);
    }
}

#[test]
fn transfer_cli_requires_explicit_review_of_the_selected_range_and_destination() {
    let sandbox = Sandbox::new();
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "library"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    success(run(&["library", "create"]));
    let source = success(run(&[
        "note",
        "new",
        "Мысли",
        "--text",
        "Мысль\n\n## Заголовок\n\nтекст",
    ]));
    let dest = success(run(&[
        "note",
        "new",
        "Работа",
        "--text",
        "## Цель\n\n## Далее",
    ]));
    let src = source.trim();
    let to = dest.trim();
    let s = link_json(&sandbox, &["source", src]);
    let d = link_json(&sandbox, &["source", to]);
    let at = s["headings"][0]["byte"].to_string();
    let parent = d["headings"][0]["byte"].to_string();
    let start = s["body"]["start"].as_u64().unwrap() as usize;
    let left = start.to_string();
    let right = (start + "Мысль".len()).to_string();
    let mut args = vec![
        "note",
        "extract",
        src,
        "Тема",
        "--range",
        &left,
        &right,
        "--overview",
        "--link",
    ];
    let mut ambiguous = args.clone();
    ambiguous.extend(["--section", &at]);
    assert_eq!(run(&ambiguous).status.code(), Some(2));
    let p: serde_json::Value = serde_json::from_str(&success(run(&args))).unwrap();
    assert_eq!(p["markdown"], "Мысль");
    let token = p["expected"].as_str().unwrap();
    args.extend(["--expect", token]);
    let saved: serde_json::Value = serde_json::from_str(&success(run(&args))).unwrap();
    assert_eq!(run(&args).status.code(), Some(4));
    assert_eq!(
        success(run(&["show", saved["destination"].as_str().unwrap()])),
        "Мысль"
    );
    success(run(&[
        "history",
        "undo",
        saved["operation"].as_str().unwrap(),
    ]));
    let mut args = vec!["note", "refile", src, &at, to, "--under", &parent];
    let p: serde_json::Value = serde_json::from_str(&success(run(&args))).unwrap();
    assert_eq!(p["parent"], "Цель");
    args.extend(["--expect", p["expected"].as_str().unwrap()]);
    let mut changed = args.clone();
    changed.push("--link");
    assert_eq!(run(&changed).status.code(), Some(4));
    success(run(&args));
    assert_eq!(
        success(run(&["show", to])),
        "## Цель\n\n### Заголовок\n\nтекст\n\n## Далее"
    );
}

#[test]
fn merge_reviews_ambiguous_titles_and_redirects_overlapping_references() {
    let sandbox = Sandbox::new();
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "primary"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    success(run(&["library", "create"]));
    for folder in ["A", "B"] {
        success(run(&["folder", "create", folder]));
    }
    let source = success(run(&[
        "note",
        "new",
        "Тема",
        "--folder",
        "/A",
        "--blank",
        "--text",
        "## Законы {#b2d8}\n\nТекст А",
    ]));
    let destination = success(run(&[
        "note",
        "new",
        "Тема",
        "--folder",
        "/B",
        "--blank",
        "--text",
        "## Правила {#b2d8}\n\nТекст Б\n\n## Независимый {#n0p3}",
    ]));
    let (source, destination) = (source.trim(), destination.trim());
    assert_eq!(
        run(&["note", "merge", "Тема", destination]).status.code(),
        Some(4)
    );
    let ok = |args: &[&str]| success(run(args));
    let root = sandbox.0.join("primary");
    let a = only_note_path(&sandbox, source);
    let b = only_note_path(&sandbox, destination);
    let add_fields = |path: &std::path::Path, fields: &str| {
        let data = fs::read_to_string(path).unwrap();
        fs::write(
            path,
            data.replacen("\n---\n", &format!("\n{fields}\n---\n"), 1),
        )
        .unwrap();
    };
    ok(&["property", "define", "этап", "text"]);
    ok(&["property", "define", "links", "list<note>"]);
    add_fields(
        &a,
        &format!(
            r#"description: "Исходное описание"
tags: [Чтение]
related: [{destination}]
properties: {{этап: черновик, локальное: "сырой текст"}}
references: [{{url: "https://example.com", title: Источник}}]
x-reader: {{code: "а", keep: true}}
x-extra: |
  текст с новой строки
attachments: [{{kind: external, uri: "file:///tmp/source.pdf"}}]"#
        ),
    );
    add_fields(
        &b,
        &format!(
            r#"description: "Описание назначения"
tags: [База]
related: [{source}]
properties: {{этап: готово}}
references: [{{url: "https://example.com", title: Назначение}}]
x-reader: {{code: "б", keep: true}}
attachments: [{{kind: external, uri: "file:///tmp/target.pdf"}}]"#
        ),
    );
    let links = format!(
        "См. [[{source}|фиксированный текст]], [[{source}#b2d8:старое]] и [[{destination}#b2d8|своя]]. \n\n`[[{source}#b2d8]]` \n\n[[{source}#n0p3]]"
    );
    let referrer = ok(&["note", "new", "Ссылки", "--text", &links]);
    let referrer = referrer.trim();
    add_fields(
        &only_note_path(&sandbox, referrer),
        &format!(
            "related: [{destination}, {source}]\nproperties: {{links: [{source}, {destination}, {source}]}}"
        ),
    );
    let archived = ok(&[
        "note",
        "new",
        "Архив",
        "--text",
        &format!("[[{source}#b2d8|архив]]"),
    ]);
    let archived = archived.trim();
    let trash_plan = ok(&["trash", "preview", "move", archived]);
    ok(&[
        "trash",
        "move",
        archived,
        "--expect",
        serde_json::from_str::<serde_json::Value>(&trash_plan).unwrap()["expected"]
            .as_str()
            .unwrap(),
    ]);
    let archived_path = root.join(format!("trash/notes/{archived}.md"));
    ok(&["folder", "overview", "/A", source]);
    let other = ok(&[
        "note",
        "new",
        "Другой обзор",
        "--folder",
        "/B",
        "--text",
        "Введение",
    ]);
    ok(&["folder", "overview", "/B", other.trim()]);
    ok(&["bookmark", "add", source]);
    ok(&["library", "capture-target", source]);

    let authored = || {
        library_bytes(&root)
            .into_iter()
            .filter(|(p, _)| {
                p.ends_with("library.json") || p.extension().is_some_and(|s| s == "md")
            })
            .collect::<Vec<_>>()
    };
    let original = authored();
    let before = ok(&["tree"]);
    let mut args = vec!["note", "merge", "/A/Тема", "/B/Тема"];
    let preview: serde_json::Value = serde_json::from_str(&ok(&args)).unwrap();
    assert_eq!(preview["source"]["id"], source);
    assert_eq!(preview["destination"]["id"], destination);
    assert_ne!(preview["anchors"]["b2d8"], "b2d8");
    assert_eq!(preview["inline_referrers"][referrer], 3);
    assert_eq!(
        preview["metadata_referrers"][referrer],
        serde_json::json!(["related", "property:links"])
    );
    assert_eq!(preview["conflicts"].as_array().unwrap().len(), 3);
    let mut blocked = args.clone();
    blocked.extend(["--expect", preview["expected"].as_str().unwrap()]);
    assert_eq!(run(&blocked).status.code(), Some(4));
    assert_eq!(authored(), original);

    args.extend([
        "--choose",
        "property:этап",
        "source",
        "--choose",
        "description",
        "destination",
        "--choose",
        "metadata:x-reader",
        "source",
        "--overview",
        "set",
    ]);
    let preview: serde_json::Value = serde_json::from_str(&ok(&args)).unwrap();
    assert_eq!(authored(), original);
    let anchor = preview["anchors"]["b2d8"].as_str().unwrap();
    let missing = preview["anchors"]["n0p3"].as_str().unwrap();
    assert_ne!(missing, "n0p3");
    args.extend(["--expect", preview["expected"].as_str().unwrap()]);
    let mut stale = args.clone();
    stale[14] = "clear";
    assert_eq!(run(&stale).status.code(), Some(4));
    assert_eq!(authored(), original);
    let saved: serde_json::Value = serde_json::from_str(&ok(&args)).unwrap();
    let operation = saved["operation"].as_str().unwrap();
    let history = ok(&["history", "preview", operation]);
    let relocation = history
        .lines()
        .find(|line| line.starts_with(source))
        .unwrap();
    assert_eq!(relocation.matches("trash:").count(), 2);
    assert_eq!(run(&args).status.code(), Some(4));
    let combined = ok(&["show", destination]);
    assert!(combined.contains("## Правила {#b2d8}\n\nТекст Б"));
    assert!(combined.contains(&format!("## Законы {{#{anchor}}}\n\nТекст А")));
    assert!(!a.exists());
    let trash_source = root.join(format!("trash/notes/{source}.md"));
    assert_eq!(
        fs::read(&trash_source).unwrap(),
        original.iter().find(|(p, _)| p == &a).unwrap().1
    );
    let target = fs::read_to_string(&b).unwrap();
    for text in [
        "черновик",
        "сырой текст",
        "текст с новой строки",
        "Описание назначения",
        "Чтение",
        "База",
        r#""title": "Источник""#,
        "file:///tmp/target.pdf",
        "file:///tmp/source.pdf",
        r#"x-reader: {code: "а", keep: true}"#,
    ] {
        assert!(target.contains(text), "{text} missing from {target}");
    }
    assert!(
        fs::read_to_string(&archived_path)
            .unwrap()
            .contains(&format!("[[{destination}#{anchor}|архив]]"))
    );
    let updated = ok(&["show", referrer]);
    for target in [
        format!("[[{destination}|фиксированный текст]]"),
        format!("[[{destination}#{anchor}:старое]]"),
        format!("[[{destination}#b2d8|своя]]"),
        format!("`[[{source}#b2d8]]`"),
        format!("[[{destination}#{missing}]]"),
    ] {
        assert!(updated.contains(&target));
    }
    assert!(ok(&["tree", "/B"]).contains(&format!("overview\t{destination}")));
    assert!(ok(&["bookmark", "list"]).contains(destination));
    assert!(
        fs::read_to_string(root.join("library.json"))
            .unwrap()
            .contains(&format!(r#""capture_note": "{destination}""#))
    );
    let rebuilt = run(&["index", "rebuild"]);
    assert!(rebuilt.status.success(), "{rebuilt:?}");
    let outgoing: serde_json::Value =
        serde_json::from_str(&ok(&["link", "outgoing", referrer])).unwrap();
    assert_eq!(outgoing[0]["label"], "фиксированный текст");
    assert_eq!(outgoing[1]["label"], "Законы");
    assert_eq!(outgoing[2]["label"], "своя");
    assert_ne!(outgoing[3]["status"], "resolved");
    let related: serde_json::Value =
        serde_json::from_str(&ok(&["related", "list", referrer])).unwrap();
    assert_eq!(related, serde_json::json!([destination]));
    let metadata: serde_json::Value =
        serde_json::from_str(&ok(&["metadata", "show", referrer])).unwrap();
    let targets = metadata["properties"]["links"]["value"].as_array().unwrap();
    assert_eq!(targets.len(), 3);
    assert!(targets.iter().all(|target| target["value"] == destination));

    let inverse = ok(&["history", "undo", operation]);
    assert_eq!(ok(&["tree"]), before);
    assert_eq!(authored(), original);
    let rebuilt = run(&["index", "rebuild"]);
    assert!(rebuilt.status.success(), "{rebuilt:?}");
    let redo = ok(&["history", "undo", inverse.trim()]);
    let late = ok(&[
        "note",
        "new",
        "Новая ссылка",
        "--text",
        &format!("[[{source}]]"),
    ]);
    assert_eq!(
        run(&["history", "undo", redo.trim()]).status.code(),
        Some(4)
    );
    assert_eq!(ok(&["show", late.trim()]), format!("[[{source}]]"));
}

#[test]
fn demotion_previews_all_children_and_undo_restores_the_original_tree() {
    let sandbox = Sandbox::new();
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "primary"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    let ok = |args: &[&str]| success(run(args));
    ok(&["library", "create"]);
    ok(&["folder", "create", "Ветка"]);
    ok(&["folder", "create", "Приёмник"]);
    ok(&["folder", "create", "Дети", "--parent", "/Ветка"]);
    ok(&["folder", "create", "Пустая", "--parent", "/Ветка/Дети"]);
    let overview = ok(&[
        "note",
        "new",
        "Обзор",
        "--folder",
        "/Ветка",
        "--text",
        "Текст",
    ]);
    let member = ok(&[
        "note",
        "new",
        "Участник",
        "--folder",
        "/Ветка",
        "--text",
        &format!("[[{}|содержание]]", overview.trim()),
    ]);
    let nested = ok(&[
        "note",
        "new",
        "Внук",
        "--folder",
        "/Ветка/Дети",
        "--text",
        "Вложено",
    ]);
    let unrelated = ok(&[
        "note",
        "new",
        "Другой",
        "--folder",
        "/Приёмник",
        "--text",
        "Другое",
    ]);
    ok(&["folder", "overview", "/Приёмник", unrelated.trim()]);
    assert!(
        ok(&["folder", "demote", "/Ветка", "--into", "/Приёмник"]).contains("assign an overview")
    );
    ok(&["folder", "overview", "/Ветка", overview.trim()]);
    assert_eq!(
        run(&["folder", "demote", "/Ветка", "--into", "/Ветка/Дети"])
            .status
            .code(),
        Some(4)
    );
    assert_eq!(
        run(&["folder", "demote", "/Ветка", "--into", "/Templates"])
            .status
            .code(),
        Some(4)
    );
    assert!(
        ok(&["folder", "demote", "/Inbox", "--into", "/Приёмник"]).contains("required folders")
    );
    ok(&["folder", "create", "Дети", "--parent", "/Приёмник"]);
    assert_eq!(
        run(&["folder", "demote", "/Ветка", "--into", "/Приёмник"])
            .status
            .code(),
        Some(4)
    );
    let deletion = ok(&["folder", "delete", "/Приёмник/Дети"]);
    ok(&[
        "folder",
        "delete",
        "/Приёмник/Дети",
        "--expect",
        deletion.lines().next().unwrap(),
    ]);

    let template = ok(&["note", "new", "Шаблон", "--folder", "/Templates"]);
    ok(&["template", "destination", template.trim(), "/Ветка"]);
    let query = ok(&["search", "save", "Проверка", "folder:/Ветка"]);

    let root = sandbox.0.join("primary");
    let authored = || {
        library_bytes(&root)
            .into_iter()
            .filter(|(p, _)| {
                p.ends_with("library.json") || p.extension().is_some_and(|s| s == "md")
            })
            .collect::<Vec<_>>()
    };
    let before = ok(&["tree"]);
    let original = authored();
    let mut args = vec!["folder", "demote", "/Ветка", "--into", "/Приёмник"];
    args.extend(["--rewrite-search", query.trim(), "folder:/Приёмник"]);
    let preview = ok(&args);
    assert!(preview.contains("template-destination") && preview.contains("search-edit"));
    assert!(preview.contains("/Приёмник/Дети/Пустая"));
    assert!(
        preview.contains(overview.trim())
            && preview.contains(member.trim())
            && preview.contains(nested.trim())
    );
    assert_eq!(authored(), original);
    args.extend(["--expect", preview.lines().next().unwrap()]);
    let saved = ok(&args);
    assert!(ok(&["template", "list"]).contains("/Приёмник"));
    assert!(ok(&["search", "list"]).contains("folder:/Приёмник"));
    let tree = ok(&["tree"]);
    assert!(!tree.contains("/Ветка"));
    assert!(tree.contains("/Приёмник/Дети/Пустая"));
    assert!(tree.contains(&format!("note\t{}\t", overview.trim())));
    assert!(tree.contains(&format!("overview\t{}\t", unrelated.trim())));
    assert_eq!(ok(&["show", nested.trim()]), "Вложено");
    assert_eq!(
        ok(&["show", member.trim()]),
        format!("[[{}|содержание]]", overview.trim())
    );
    ok(&["history", "undo", saved.trim()]);
    assert_eq!(ok(&["tree"]), before);
    assert_eq!(authored(), original);
}

#[test]
fn w6_tasks_require_an_explicit_cli_choice_for_early_completion() {
    use serde_json::Value;

    let sandbox = Sandbox::new();
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "primary"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    success(run(&["library", "create"]));
    let body = "## TODO Родитель\n\n- [x] Первый\n- [ ] Второй\n\n### TODO Выводы\n";
    let created = success(run(&["note", "new", "Примеры", "--text", body]));
    let note = created.trim();
    let list = || {
        serde_json::from_str::<Vec<Value>>(&success(run(&[
            "tasks", "list", "--note", note, "--state", "all", "--json",
        ])))
        .unwrap()
    };
    let edit = |action: &str, row: &Value, extra: &[&str]| {
        let byte = row["marker"]["start"].to_string();
        let mut args = vec![
            "tasks",
            action,
            note,
            &byte,
            "--expect",
            row["digest"].as_str().unwrap(),
        ];
        args.extend_from_slice(extra);
        run(&args)
    };
    let rows = list();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0]["progress"]["checklist"],
        serde_json::json!({"done":1,"total":2})
    );
    assert_eq!(
        rows[0]["progress"]["subtasks"],
        serde_json::json!({"done":0,"total":1})
    );
    let path = only_note_path(&sandbox, note);
    let initial = fs::read(&path).unwrap();
    let refused = edit("complete", &rows[0], &[]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("--allow-early"));
    assert!(refused.stdout.is_empty());
    assert_eq!(fs::read(&path).unwrap(), initial);
    success(edit("complete", &rows[0], &["--allow-early"]));
    assert_eq!(
        success(run(&["show", note])),
        body.replacen("TODO", "DONE", 1)
    );
    success(edit("reopen", &list()[0], &[]));
    assert_eq!(success(run(&["show", note])), body);

    let checked = body.replace("[ ] Второй", "[x] Второй");
    let source = fs::read_to_string(&path).unwrap();
    fs::write(&path, source.replace(body, &checked)).unwrap();
    assert_eq!(
        edit("complete", &rows[0], &["--allow-early"]).status.code(),
        Some(4)
    );
    let child = edit("complete", &list()[1], &[]);
    assert!(child.status.success());
    assert_eq!(child.stdout, format!("{note}\n").as_bytes());
    assert!(String::from_utf8_lossy(&child.stderr).contains("ready to complete"));
    let ready = checked.replace("### TODO", "### DONE");
    assert_eq!(success(run(&["show", note])), ready);
    success(edit("complete", &list()[0], &[]));
    success(edit("reopen", &list()[0], &[]));
    assert_eq!(success(run(&["show", note])), ready);
    assert!(!fs::read_to_string(path).unwrap().contains('%'));
}

#[test]
fn attachment_import_links_and_search_are_source_backed() {
    use serde_json::{Value, json};

    let sandbox = Sandbox::new();
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "primary"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    success(run(&["library", "create"]));
    let make = |title: &str| {
        success(run(&["note", "new", title, "--text=Тело\n"]))
            .trim()
            .to_owned()
    };
    let first = make("Первая");
    let second = make("Вторая");
    let root = sandbox.0.join("primary");
    let one = "Отчёт.part";
    let two = "Копия.bin";
    let original = b"\x00\xffidentical bytes\n";
    fs::write(sandbox.0.join(one), original).unwrap();
    fs::write(sandbox.0.join(two), original).unwrap();
    success(run(&[
        "attachment",
        "import",
        &first,
        one,
        "--title",
        "Снимок",
        "--description",
        "Данные опыта",
    ]));
    success(run(&["attachment", "import", &second, two]));
    success(run(&[
        "attachment",
        "link",
        &first,
        two,
        "--title",
        "Живой путь",
    ]));
    let list = |id: &str| -> Vec<Value> {
        serde_json::from_str(&success(run(&["attachment", "list", id, "--json"]))).unwrap()
    };
    let rows = list(&first);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["attachment"]["name"], one);
    assert_eq!(rows[0]["attachment"]["title"], "Снимок");
    assert_eq!(rows[0]["attachment"]["description"], "Данные опыта");
    assert_eq!(list(&second)[0]["attachment"]["name"], two);
    let digest = rows[0]["attachment"]["sha256"].as_str().unwrap();
    assert_eq!(
        rows[0]["attachment"]["sha256"],
        list(&second)[0]["attachment"]["sha256"]
    );
    assert_eq!(fs::read_dir(root.join("files")).unwrap().count(), 1);
    fs::write(sandbox.0.join(one), b"new data").unwrap();
    assert_eq!(fs::read(root.join("files").join(digest)).unwrap(), original);
    assert_eq!(fs::read(sandbox.0.join(two)).unwrap(), original);
    fs::rename(sandbox.0.join(two), sandbox.0.join("moved.bin")).unwrap();
    assert_eq!(list(&first)[1]["status"], "missing");
    let missing = run(&["attachment", "open", &first, "2"]);
    assert_eq!(missing.status.code(), Some(3), "{missing:?}");
    assert!(!sandbox.0.join(two).exists());
    let clipboard = run(&["attachment", "paste-image", &first]);
    assert!(!clipboard.status.success());
    assert!(String::from_utf8_lossy(&clipboard.stderr).contains("clipboard"));
    assert_eq!(list(&first).len(), 2);
    let find = |query: &str| -> Value {
        let data: Vec<Value> =
            serde_json::from_str(&success(run(&["find", "--json", query]))).unwrap();
        json!(
            data.iter()
                .map(|row| row["id"].as_str().unwrap())
                .collect::<Vec<_>>()
        )
    };
    assert_eq!(
        find("has:attachments has:external-attachments"),
        json!([first])
    );
    assert_eq!(
        find("has:managed-attachments -has:external-attachments"),
        json!([second])
    );
    assert_eq!(find("attachment:СНИМОК"), json!([first]));
    assert_eq!(find("attachment:\"данные опыта\""), json!([first]));
    assert_eq!(find("attachment:bin"), find("has:attachments"));
    let rebuilt = run(&["index", "rebuild"]);
    assert!(rebuilt.status.success(), "{rebuilt:?}");
    assert!(String::from_utf8_lossy(&rebuilt.stdout).contains("index\tcurrent"));
    assert_eq!(find("attachment:отчёт"), json!([first]));
}

#[test]
fn attachment_append_preserves_old_yaml_and_refuses_damaged_copies() {
    let sandbox = Sandbox::new();
    let root = seed_library(&sandbox, "lib");
    let note = root.join("notes/monad--a7f3k9m2.md");
    let original = fs::read_to_string(&note)
        .unwrap()
        .replace(
            "    title: \"Three laws\"\n",
            "    title: \"Three laws\" # keep title comment\n    x-label: 'особый' # extension\n",
        )
        .replace('\n', "\r\n");
    fs::write(&note, &original).unwrap();
    let file = fs::read_dir(root.join("files"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let bytes = fs::read(&file).unwrap();
    fs::write(sandbox.0.join("новый.txt"), &bytes).unwrap();
    let import = || {
        sandbox.invoke(
            &[
                "--library",
                "lib",
                "attachment",
                "import",
                "a7f3k9m2",
                "новый.txt",
            ],
            None,
        )
    };

    fs::write(&file, b"damaged bytes").unwrap();
    let rejected = import();
    assert_eq!(rejected.status.code(), Some(4), "{rejected:?}");
    assert_eq!(fs::read_to_string(&note).unwrap(), original);
    assert_eq!(fs::read(&file).unwrap(), b"damaged bytes");
    assert_eq!(fs::read_dir(root.join("files")).unwrap().count(), 1);

    fs::write(&file, &bytes).unwrap();
    success(import());
    let published = fs::read_to_string(&note).unwrap();
    let old_range =
        &original[original.find("attachments:").unwrap()..original.find("x-reader:").unwrap()];
    assert!(published.contains(old_range), "{published}");
    assert!(published.ends_with(&original[original.find("x-reader:").unwrap()..]));
    assert_eq!(published.lines().count(), published.matches("\r\n").count());
    success(import());
    assert_eq!(fs::read_to_string(&note).unwrap(), published);
    assert_eq!(fs::read_dir(root.join("files")).unwrap().count(), 1);
}

#[test]
fn attachment_desktop_helpers_use_literal_paths_and_keep_managed_bytes() {
    use serde_json::Value;
    use std::os::unix::fs::PermissionsExt;

    let sandbox = Sandbox::new();
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "lib"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    success(run(&["library", "create"]));
    let note = success(run(&["capture", "тест"]));
    let note = note.trim();
    let helpers = sandbox.0.join("helpers");
    fs::create_dir(&helpers).unwrap();
    let script = |name: &str, body: &str| {
        let path = helpers.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    };
    let marker = sandbox.0.join("opened");
    let filename = "файл $(literal).dat";
    let input = sandbox.0.join(filename);
    fs::write(&input, b"user file").unwrap();
    script(
        "xdg-open",
        r#"[ "$#" = 1 ] || exit 4
printf '%s' "$1" > "$OPENED"
case "$1" in */attachment-opens/*) printf 'changed copy' > "$1" ;; esac"#,
    );
    script(
        "wl-paste",
        r#"[ "$*" = '--no-newline --type image/png' ] || exit 4
/bin/cat "$PNG""#,
    );
    script(
        "xclip",
        r#"[ "$*" = '-selection clipboard -out -target image/png' ] || exit 4
/bin/cat "$PNG""#,
    );
    let png = sandbox.0.join("image");
    let image = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR\
                  \x00\x00\x00\x01\x00\x00\x00\x01\x08\x02\x00\x00\x00\x90\x77\x53\
                  \xde\x00\x00\x00\x0cIDAT\x78\x9c\x63\x10\x34\x0e\x05\
                  \x00\x00\xf2\x00\x9a\x8a\x08\xe5\x19\x00\x00\x00\x00IEND\xae\x42\x60\x82";
    fs::write(&png, image).unwrap();
    let desktop = |args: &[&str], wayland| {
        let mut command = vec!["--library", "lib", "attachment"];
        command.extend_from_slice(args);
        sandbox
            .command(&command)
            .env(
                if wayland {
                    "WAYLAND_DISPLAY"
                } else {
                    "DISPLAY"
                },
                "fixture",
            )
            .env("PATH", &helpers)
            .env("PNG", &png)
            .env("OPENED", &marker)
            .output()
            .unwrap()
    };
    success(desktop(&["import", note, filename], true));
    success(desktop(&["link", note, filename], true));
    success(desktop(&["paste-image", note], true));
    success(desktop(&["paste-image", note, "--title", "X11"], false));
    assert!(!marker.exists());
    let rows: Vec<Value> =
        serde_json::from_str(&success(run(&["attachment", "list", note, "--json"]))).unwrap();
    assert_eq!(rows.len(), 4);
    let files = sandbox.0.join("lib/files");
    assert_eq!(fs::read_dir(&files).unwrap().count(), 2);
    let stored = |row: usize| {
        fs::read(files.join(rows[row]["attachment"]["sha256"].as_str().unwrap())).unwrap()
    };
    assert_eq!(stored(2), image);
    assert_eq!(stored(3), image);
    success(desktop(&["open", note, "2"], true));
    assert_eq!(
        fs::read_to_string(&marker).unwrap(),
        input.to_str().unwrap()
    );
    success(desktop(&["open", note, "1"], true));
    let passed = PathBuf::from(fs::read_to_string(&marker).unwrap());
    assert_eq!(passed.file_name().unwrap(), filename);
    assert!(passed.starts_with(sandbox.0.join("state")));
    assert_eq!(fs::read(passed).unwrap(), b"changed copy");
    assert_eq!(stored(0), b"user file");
    assert_eq!(fs::read(input).unwrap(), b"user file");
    fs::write(&png, "текст").unwrap();
    let bad_image = desktop(&["paste-image", note], true);
    assert!(!bad_image.status.success());
    assert_eq!(fs::read_dir(&files).unwrap().count(), 2);
}

#[test]
fn attachment_w7_shared_bytes_survive_detach_restore_history_and_rebuild() {
    use serde_json::Value;
    let sandbox = Sandbox::new();
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "primary"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    let ok = |args: &[&str]| success(run(args)).trim().to_owned();
    let read = |args: &[&str]| serde_json::from_str::<Value>(&ok(args)).unwrap();
    ok(&["library", "create"]);
    let a = ok(&["note", "new", "Один", "--text=Раз"]);
    let b = ok(&["note", "new", "Два", "--text=Два"]);
    let original = b"\0\xffshared\n";
    for (id, name) in [(&a, "Книга.pdf"), (&b, "Другой.pdf")] {
        fs::write(sandbox.0.join(name), original).unwrap();
        ok(&["attachment", "import", id, name]);
    }
    ok(&["attachment", "link", &a, "Книга.pdf"]);
    let list = |id: &str| read(&["attachment", "list", id, "--json"]);
    let rows = list(&a);
    let key = rows[0]["attachment"]["sha256"].as_str().unwrap();
    let root = sandbox.0.join("primary");
    let live = root.join("files").join(key);
    let trash = root.join("trash/files").join(key);
    assert_eq!(fs::read_dir(root.join("files")).unwrap().count(), 1);
    let shared = read(&["trash", "preview", "move", &a]);
    assert_eq!(shared["managed_files"][0]["active_notes"], 2);
    assert_eq!(shared["move_to_trash"], serde_json::json!([]));
    assert!(run(&["index", "rebuild"]).status.success());
    assert_eq!(read(&["trash", "preview", "move", &a]), shared);
    assert_eq!(
        read(&["find", "--json", "has:managed-attachments"])
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let first_detach = ok(&["attachment", "detach", &a, "1"]);
    fs::write(&live, b"corrupt").unwrap();
    assert_eq!(
        run(&["history", "undo", &first_detach]).status.code(),
        Some(4)
    );
    assert_eq!(fs::read(&live).unwrap(), b"corrupt");
    fs::write(&live, original).unwrap();

    assert_eq!(list(&a)[0]["attachment"]["kind"], "external");
    assert_eq!(list(&b)[0]["status"], "available");
    assert_eq!(fs::read(&live).unwrap(), original);
    assert!(!trash.exists());
    ok(&["attachment", "detach", &a, "1"]);
    let op = ok(&["attachment", "detach", &b, "1"]);
    assert!(list(&b).as_array().unwrap().is_empty());
    assert!(!live.exists());
    assert_eq!(fs::read(&trash).unwrap(), original);
    let usage = || read(&["attachment", "trash"]);
    let counts = usage();
    assert_eq!(counts[0]["sha256"], key);
    assert_eq!(counts[0]["active_notes"], 0);
    assert_eq!(counts[0]["retained_revisions"], 5);
    fs::write(&trash, b"corrupt").unwrap();
    let report = run(&["doctor"]);
    assert!(
        String::from_utf8_lossy(&report.stderr)
            .contains(&format!("missing or damaged managed attachment {key}"))
    );
    assert_eq!(
        run(&["attachment", "import", &b, "Книга.pdf"])
            .status
            .code(),
        Some(4)
    );
    assert_eq!(fs::read(&trash).unwrap(), b"corrupt");
    assert!(!live.exists());
    fs::write(&trash, original).unwrap();
    let rebuilt = run(&["index", "rebuild"]);
    assert!(rebuilt.status.success(), "{rebuilt:?}");
    assert!(String::from_utf8_lossy(&rebuilt.stdout).contains("index\tcurrent"));
    assert_eq!(usage(), counts);
    assert_eq!(
        read(&["find", "--json", "has:attachments"]),
        serde_json::json!([])
    );
    let undo = ok(&["history", "undo", &op]);
    assert_eq!(list(&b)[0]["status"], "available");
    assert_eq!(fs::read(&live).unwrap(), original);
    assert!(!trash.exists());
    ok(&["history", "undo", &undo]);
    assert!(!live.exists());
    ok(&[
        "attachment",
        "restore",
        &a,
        key,
        "--name",
        "Восстановлено.pdf",
    ]);
    assert_eq!(list(&a)[0]["attachment"]["name"], "Восстановлено.pdf");
    assert!(!trash.exists());
    ok(&["attachment", "detach", &a, "1"]);
    ok(&["attachment", "import", &b, "Книга.pdf"]);
    assert_eq!(fs::read(&live).unwrap(), original);
    assert!(!trash.exists());
    assert_eq!(list(&b)[0]["status"], "available");
    for name in ["Книга.pdf", "Другой.pdf"] {
        assert_eq!(fs::read(sandbox.0.join(name)).unwrap(), original);
    }
}

#[test]
fn attachment_note_trash_restores_one_verified_file_at_a_time() {
    use serde_json::Value;
    let sandbox = Sandbox::new();
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "lib"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    let ok = |args: &[&str]| success(run(args)).trim().to_owned();
    let read = |args: &[&str]| serde_json::from_str::<Value>(&ok(args)).unwrap();
    ok(&["library", "create"]);
    let id = ok(&["note", "new", "Заметка", "--text=Тело"]);
    for name in ["А", "Б"] {
        fs::write(sandbox.0.join(name), name).unwrap();
        ok(&["attachment", "import", &id, name]);
    }
    let list = || read(&["attachment", "list", &id, "--json"]);
    let rows = list();
    let key = rows[0]["attachment"]["sha256"].as_str().unwrap();
    let plan = read(&["trash", "preview", "move", &id]);
    ok(&[
        "trash",
        "move",
        &id,
        "--expect",
        plan["expected"].as_str().unwrap(),
    ]);
    let trash = sandbox.0.join("lib/trash/files").join(key);
    assert!(trash.exists());
    let restored = run(&["trash", "restore", &id]);
    assert!(restored.status.success());
    assert!(
        String::from_utf8_lossy(&restored.stderr)
            .contains(&format!("attachment restore {id} {key}"))
    );
    assert_eq!(list()[0]["status"], "trashed");
    let doctor = run(&["doctor"]);
    assert!(
        String::from_utf8_lossy(&doctor.stderr).contains(&format!("attachment restore {id} {key}"))
    );
    fs::write(&trash, "изменено").unwrap();
    assert_eq!(list()[0]["status"], "unavailable");
    assert_eq!(
        run(&["attachment", "restore", &id, key]).status.code(),
        Some(4)
    );
    assert_eq!(fs::read_to_string(&trash).unwrap(), "изменено");
    fs::write(&trash, "А").unwrap();
    ok(&["attachment", "restore", &id, key]);
    assert_eq!(list()[0], rows[0]);
    assert_eq!(list()[1]["status"], "trashed");
    assert!(!trash.exists());
    let second_key = rows[1]["attachment"]["sha256"].as_str().unwrap();
    // An identical import can repair the existing reference without adding a row.
    ok(&["attachment", "import", &id, "Б"]);
    assert_eq!(list(), rows);
    assert!(!sandbox.0.join("lib/trash/files").join(second_key).exists());
    for action in ["move", "purge"] {
        let plan = read(&["trash", "preview", action, &id]);
        let mut args = vec![
            "trash",
            action,
            &id,
            "--expect",
            plan["expected"].as_str().unwrap(),
        ];
        if action == "purge" {
            args.push("--confirm");
        }
        ok(&args);
    }
    let protected = read(&["attachment", "preview", "purge", key]);
    assert_eq!(protected["trashed_notes"], serde_json::json!([]));
    assert!(protected["blocked"].is_string());
    assert_eq!(fs::read_to_string(&trash).unwrap(), "А");
}

#[test]
fn attachment_purge_requires_explicit_history_expiry_and_fresh_review() {
    use serde_json::Value;
    let sandbox = Sandbox::new();
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "lib"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    let ok = |args: &[&str]| success(run(args)).trim().to_owned();
    let preview = |action: &str, id: &str| {
        serde_json::from_str::<Value>(&ok(&["attachment", "preview", action, id])).unwrap()
    };
    ok(&["library", "create"]);
    let id = ok(&["note", "new", "История", "--text=Тело"]);
    fs::write(sandbox.0.join("тест"), "Содержимое").unwrap();
    ok(&["attachment", "import", &id, "тест"]);
    let key = fs::read_dir(sandbox.0.join("lib/files"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name()
        .into_string()
        .unwrap();
    let move_plan: Value = serde_json::from_str(&ok(&["trash", "preview", "move", &id])).unwrap();
    ok(&[
        "trash",
        "move",
        &id,
        "--expect",
        move_plan["expected"].as_str().unwrap(),
    ]);
    let trash = sandbox.0.join("lib/trash/files").join(&key);
    let pinned = preview("purge", &key);
    assert_eq!(pinned["trashed_notes"][0], id);
    let op = pinned["revisions"][0].as_str().unwrap();
    let token = pinned["expected"].as_str().unwrap();
    let purge = |token, backup| {
        run(&[
            "attachment",
            "purge",
            &key,
            "--expect",
            token,
            "--confirm",
            "--backup",
            backup,
        ])
    };
    assert_eq!(purge(token, "blocked").status.code(), Some(4));
    assert!(!sandbox.0.join("blocked").exists());
    let expiry = preview("expire", op);
    assert_eq!(expiry["revision_notes"][0], id);
    assert_eq!(expiry["managed_files"][0]["sha256"], key);
    assert!(expiry["warning"].as_str().unwrap().contains("undo"));
    let expiry_token = expiry["expected"].as_str().unwrap();
    assert_eq!(
        run(&["attachment", "expire", op, "--expect", expiry_token])
            .status
            .code(),
        Some(2)
    );
    ok(&[
        "attachment",
        "expire",
        op,
        "--expect",
        expiry_token,
        "--confirm",
        "--backup",
        "revision-copy",
    ]);
    assert!(
        sandbox
            .0
            .join("revision-copy/revision/revision.json")
            .exists()
    );
    assert_eq!(run(&["history", "preview", op]).status.code(), Some(3));
    assert!(trash.exists());
    assert_eq!(purge(token, "stale").status.code(), Some(4));
    let plan = preview("purge", &key);
    let token = plan["expected"].as_str().unwrap();
    assert_eq!(
        run(&["attachment", "purge", &key, "--expect", token])
            .status
            .code(),
        Some(2)
    );
    assert!(!purge(token, "lib/invalid").status.success());
    assert!(trash.exists());
    let restored = run(&["trash", "restore", &id]);
    assert!(restored.status.success());
    let active = preview("purge", &key);
    assert_eq!(active["active_notes"][0], id);
    assert_eq!(
        purge(active["expected"].as_str().unwrap(), "blocked")
            .status
            .code(),
        Some(4)
    );
    let plan = serde_json::from_str::<Value>(&ok(&["trash", "preview", "move", &id])).unwrap();
    ok(&[
        "trash",
        "move",
        &id,
        "--expect",
        plan["expected"].as_str().unwrap(),
    ]);
    let plan = preview("purge", &key);
    success(purge(plan["expected"].as_str().unwrap(), "copy"));
    assert!(!trash.exists());
    assert_eq!(
        fs::read_to_string(sandbox.0.join("copy").join(&key)).unwrap(),
        "Содержимое"
    );
    assert_eq!(
        fs::read_to_string(sandbox.0.join("тест")).unwrap(),
        "Содержимое"
    );
    assert!(String::from_utf8_lossy(&run(&["trash", "restore", &id]).stderr).contains("missing"));
}

#[test]
fn attachment_detach_preserves_other_entries_and_counts_templates_and_same_note_aliases() {
    let sandbox = Sandbox::new();
    let root = seed_library(&sandbox, "primary");
    let run = |args: &[&str]| {
        let mut command = vec!["--library", "primary"];
        command.extend_from_slice(args);
        sandbox.invoke(&command, None)
    };
    let ok = |args: &[&str]| success(run(args)).trim().to_owned();
    let template = "d1t2p3l4";
    let key = "e3ac43b23572483155878923a9eb092f3a7c296d622a84b00cfc57ddee183302";
    let live = root.join("files").join(key);
    let bytes = fs::read(&live).unwrap();
    for name in ["новый.txt", "старый.txt"] {
        fs::write(sandbox.0.join(name), &bytes).unwrap();
        ok(&["attachment", "import", template, name]);
    }
    let path = root.join("notes/study-log--t2j7v4p6.md");
    let original = fs::read_to_string(&path)
        .unwrap()
        .replace(
            "  - kind: external",
            "  - kind: external\n    x-note: 'Пример' # keep",
        )
        .replace('\n', "\r\n");
    fs::write(&path, &original).unwrap();
    let rows: serde_json::Value =
        serde_json::from_str(&ok(&["attachment", "list", "t2j", "--json"])).unwrap();
    let token = rows[0]["note_sha256"].as_str().unwrap();
    ok(&["attachment", "detach", "t2j", "1", "--expect", token]);
    assert_eq!(
        run(&["attachment", "detach", "t2j", "1", "--expect", token])
            .status
            .code(),
        Some(4)
    );
    let after = fs::read_to_string(&path).unwrap();
    assert!(
        after.ends_with(&original[original.find("  - kind: external").unwrap()..]),
        "{after}"
    );
    ok(&["attachment", "detach", "a7f", "1"]);
    ok(&["attachment", "detach", template, "1"]);
    assert_eq!(fs::read(&live).unwrap(), bytes);
    let malformed = after.replace("kind: external", "kind: unknown");
    fs::write(&path, malformed).unwrap();
    assert_eq!(
        run(&["attachment", "detach", template, "1"]).status.code(),
        Some(4)
    );
    assert_eq!(fs::read(&live).unwrap(), bytes);
    fs::write(&path, after).unwrap();
    let last = ok(&["attachment", "detach", template, "1"]);
    let trash = root.join("trash/files").join(key);
    assert_eq!(fs::read(&trash).unwrap(), bytes);
    assert!(!live.exists());
    let preview = ok(&["history", "preview", &last]);
    ok(&[
        "history",
        "restore",
        &last,
        "--before",
        "--expect",
        preview.lines().next().unwrap(),
    ]);
    assert_eq!(fs::read(&live).unwrap(), bytes);
    assert!(!trash.exists());
    assert!(ok(&["attachment", "list", template]).contains("старый.txt"));
}

#[test]
fn w9_restore_preserves_usable_history_without_rewinding_the_source() {
    let sandbox = Sandbox::new();
    let run = |args: &[&str]| sandbox.invoke(args, None);
    success(run(&["--library", "original", "library", "create"]));
    let inbox = success(run(&["--library", "original", "capture", "Первый текст"]));
    let first = success(run(&["--library", "original", "show"]));
    success(run(&["--library", "original", "capture", "Вторая запись"]));
    let history = success(run(&["--library", "original", "history", "list"]));
    let latest = history.split_whitespace().next().unwrap();
    let created = run(&[
        "--library",
        "original",
        "backup",
        "create",
        "archive",
        "--json",
    ]);
    assert!(created.status.success(), "{created:?}");
    assert!(String::from_utf8_lossy(&created.stderr).contains("Scratch"));
    let archive = sandbox.0.join("archive");
    let bytes = library_bytes(&archive);
    let verify = || run(&["backup", "verify", "archive", "--json"]);
    assert_eq!(success(verify()).as_bytes(), created.stdout);
    assert!(!sandbox.0.join("cache").exists());
    let restore = || run(&["restore", "archive", "copy", "--json"]);
    assert_eq!(success(restore()).as_bytes(), created.stdout);
    assert_eq!(library_bytes(&archive), bytes);
    assert_eq!(
        success(run(&["--library", "copy", "history", "list"])),
        history
    );
    success(run(&["--library", "copy", "history", "undo", latest]));
    assert_eq!(
        success(run(&["--library", "copy", "show", inbox.trim()])),
        first
    );
    assert!(success(run(&["--library", "original", "show"])).contains("Вторая запись"));
    let copy = sandbox.0.join("copy");
    let changed = library_bytes(&copy);
    assert_eq!(restore().status.code(), Some(4));
    assert_eq!(library_bytes(&copy), changed);
    fs::write(archive.join("library/library.json"), b"{}").unwrap();
    assert_eq!(verify().status.code(), Some(1));
    let failed = run(&["restore", "archive", "corrupt"]);
    assert_eq!(failed.status.code(), Some(1));
    assert!(failed.stdout.is_empty());
    assert!(!sandbox.0.join("corrupt").exists());
}
