use std::fs;
use std::io::Write;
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
        let mut child = Command::new(env!("CARGO_BIN_EXE_mnemode"))
            .args(args)
            .current_dir(&self.0)
            .env_clear()
            .env("HOME", self.0.join("home"))
            .env("XDG_CONFIG_HOME", self.0.join("config"))
            .env("XDG_DATA_HOME", self.0.join("data"))
            .env("XDG_STATE_HOME", self.0.join("state"))
            .env("XDG_CACHE_HOME", self.0.join("cache"))
            .env("CLICOLOR_FORCE", "1")
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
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
}

fn success(output: Output) -> String {
    assert!(output.status.success(), "{:?}", output);
    assert!(output.stderr.is_empty());
    String::from_utf8(output.stdout).unwrap()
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
