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

fn rebuild(sandbox: &Sandbox, name: &str) -> String {
    let output = sandbox.invoke(&["--library", name, "index", "rebuild"], None);
    assert!(output.status.success(), "{output:?}");
    let progress = String::from_utf8_lossy(&output.stderr);
    assert!(progress.contains("Scanning") && progress.contains("Verifying"));
    String::from_utf8(output.stdout).unwrap()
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
