use mnemode::{Error, Library, NoteEdit};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const MONAD: &str = "notes/monad--a7f3k9m2.md";
const STUDY: &str = "notes/study-log--t2j7v4p6.md";

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "mnemode-library-{}-{}",
            std::process::id(),
            time::OffsetDateTime::now_utc().unix_timestamp_nanos()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn golden() -> Self {
        let fixture = Self::new();
        copy_tree(Path::new("examples/format-v1/library"), &fixture.0);
        fixture
    }

    fn bytes(&self, path: &str) -> Vec<u8> {
        fs::read(self.0.join(path)).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn copy_tree(from: &Path, to: &Path) {
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            fs::create_dir(&target).unwrap();
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn creates_and_reopens_across_process_exit() {
    let fixture = Fixture::new();
    let path = fixture.0.join("Библиотека");
    let run = |phase: &str| {
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "library_child", "--nocapture"])
            .current_dir(&fixture.0)
            .env_clear()
            .env("MNEMODE_TEST_ROOT", path.file_name().unwrap())
            .env("MNEMODE_TEST_PHASE", phase)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    };
    run("create");
    run("reopen");
}

#[test]
fn library_child() {
    let Some(path) = std::env::var_os("MNEMODE_TEST_ROOT") else {
        return;
    };
    match std::env::var("MNEMODE_TEST_PHASE").unwrap().as_str() {
        "create" => {
            let library = Library::create(&path).unwrap();
            let inbox = library.inbox().unwrap();
            assert_eq!(inbox.title(), "Inbox");
            assert!(inbox.body().is_empty());
            let note = library
                .create_note("  Первый / café  ", None, "\n\tтекст  \r\n\n")
                .unwrap();
            assert_eq!(note.folder(), inbox.folder());
            assert_ne!(inbox.id(), note.id());
            assert!(
                note.relative_path()
                    .file_name()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .starts_with("первый-café--")
            );
            assert!(Library::create(&path).is_err());
            library
                .edit_note(
                    &inbox,
                    NoteEdit {
                        title: None,
                        body: Some(note.id()),
                    },
                )
                .unwrap();
        }
        "reopen" => {
            let library = Library::open(&path).unwrap();
            assert_eq!(library.id().len(), 32);
            let inbox = library.inbox().unwrap();
            let note = library.read_note(inbox.body()).unwrap();
            assert_eq!(note.title(), "  Первый / café  ");
            assert_eq!(note.body(), "\n\tтекст  \r\n\n");
            let id = note.id().as_bytes();
            assert_eq!(id.len(), 8);
            assert!(id[0].is_ascii_lowercase());
            assert!(id.iter().any(u8::is_ascii_digit));
        }
        phase => panic!("unexpected phase {phase}"),
    }
}

#[test]
fn edits_golden_note_without_rewriting_untouched_bytes() {
    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0).unwrap();
    let original = fixture.bytes(MONAD);
    let companion = fixture.bytes("library.json");
    let study = fixture.bytes(STUDY);
    let note = library.read_note("a7f").unwrap();
    assert_eq!(note.source().as_bytes(), original);
    let example = include_str!("../examples/Monad.md");
    let (_, expected_body) = example[4..].split_once("\n---\n").unwrap();
    assert_eq!(note.body(), expected_body);
    assert_eq!(
        library
            .edit_note(&note, NoteEdit::default())
            .unwrap()
            .digest(),
        note.digest()
    );
    assert_eq!(fixture.bytes(MONAD), original);

    let body = format!("{}\nНовая строка  \r\n\tпродолжение", note.body());
    let saved = library
        .edit_note(
            &note,
            NoteEdit {
                title: Some("Монада: \"законы\""),
                body: Some(&body),
            },
        )
        .unwrap();
    let old_header = note.source().strip_suffix(note.body()).unwrap();
    let expected = old_header
        .replacen("title: \"Monad\"", "title: \"Монада: \\\"законы\\\"\"", 1)
        .replacen(note.modified(), saved.modified(), 1)
        + &body;
    assert_eq!(fixture.bytes(MONAD), expected.as_bytes());
    assert_eq!(fixture.bytes(STUDY), study);
    assert_eq!(fixture.bytes("library.json"), companion);
    assert_eq!(saved.created(), note.created());
    assert_ne!(saved.modified(), note.modified());
    assert_eq!(saved.relative_path(), note.relative_path());
    assert_eq!(
        Library::open(&fixture.0)
            .unwrap()
            .read_note(note.id())
            .unwrap()
            .body(),
        body
    );
}

#[test]
fn refuses_a_stale_snapshot_and_preserves_a_competing_edit() {
    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0).unwrap();
    let note = library.read_note("a7f3k9m2").unwrap();
    let changed = format!("{}\nВнешнее изменение", note.source());
    fs::write(fixture.0.join(MONAD), &changed).unwrap();
    let result = library.edit_note(
        &note,
        NoteEdit {
            title: None,
            body: Some("Моя правка"),
        },
    );
    assert!(matches!(result, Err(Error::Conflict { .. })));
    assert_eq!(fixture.bytes(MONAD), changed.as_bytes());
}

#[test]
fn duplicate_ids_report_both_claimants_and_leave_other_notes_readable() {
    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0).unwrap();
    let note = library.read_note("a7f3k9m2").unwrap();
    fs::create_dir(fixture.0.join("notes/renamed")).unwrap();
    fs::copy(
        fixture.0.join(MONAD),
        fixture.0.join("notes/renamed/копия.md"),
    )
    .unwrap();
    let error = library.read_note(note.id()).unwrap_err().to_string();
    assert!(
        error.contains(MONAD) && error.contains("копия.md"),
        "{error}"
    );
    assert!(matches!(
        library.edit_note(&note, NoteEdit::default()),
        Err(Error::Conflict { .. })
    ));
    assert_eq!(library.read_note("t2j7v4p6").unwrap().title(), "Study log");
    assert_eq!(fixture.bytes(MONAD), note.source().as_bytes());
}

#[test]
fn title_comparison_and_rename_collision_are_folder_local() {
    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0).unwrap();
    library
        .create_note("  Straße Ёж Café\u{a0}", None, "")
        .unwrap();
    let alias = "STRASSE Е\u{308}Ж Cafe\u{301}";
    assert!(matches!(
        library.create_note(alias, None, ""),
        Err(Error::Conflict { .. })
    ));
    let note = library.read_note("t2j7v4p6").unwrap();
    let rename = NoteEdit {
        title: Some(alias),
        body: None,
    };
    assert!(matches!(
        library.edit_note(&note, rename),
        Err(Error::Conflict { .. })
    ));
    assert_eq!(fixture.bytes(STUDY), note.source().as_bytes());
    assert_eq!(
        library
            .create_note(alias, Some("f3h4s5k6"), "")
            .unwrap()
            .title(),
        alias
    );
    assert!(library.create_note("Две\nстроки", None, "").is_err());
}

#[test]
fn saves_a_bom_crlf_header_and_keeps_body_whitespace() {
    let fixture = Fixture::golden();
    let text = format!(
        "\u{feff}{}",
        String::from_utf8(fixture.bytes(MONAD))
            .unwrap()
            .replace("title: \"Monad\"", "title: Monad  # сохранить")
            .replace('\n', "\r\n")
    );
    fs::write(fixture.0.join(MONAD), &text).unwrap();
    let library = Library::open(&fixture.0).unwrap();
    let note = library.read_note("a7f3k9m2").unwrap();
    let saved = library
        .edit_note(
            &note,
            NoteEdit {
                title: Some("Монада"),
                body: Some("\r\n  \tПривет  \n\n"),
            },
        )
        .unwrap();
    let expected = text
        .strip_suffix(note.body())
        .unwrap()
        .replacen("title: Monad", "title: \"Монада\"", 1)
        .replacen(note.modified(), saved.modified(), 1)
        + saved.body();
    assert_eq!(fixture.bytes(MONAD), expected.as_bytes());
}

#[test]
fn rejects_malformed_headers_without_rewriting_them() {
    for field in [
        "title: [сломано\n",
        "'id': a7f3k9m2\n",
        "x-example: {code: '001', 'code': '002'}\n",
        "x-example: !unsafe Команда\n",
        "x-example: \"Неизвестный \\q\"\n",
    ] {
        let fixture = Fixture::golden();
        let library = Library::open(&fixture.0).unwrap();
        let note = library.read_note("a7f3k9m2").unwrap();
        let malformed =
            note.source()
                .replacen("id: a7f3k9m2\n", &format!("id: a7f3k9m2\n{field}"), 1);
        fs::write(fixture.0.join(MONAD), &malformed).unwrap();
        assert!(
            library
                .edit_note(
                    &note,
                    NoteEdit {
                        title: None,
                        body: Some("Новый текст")
                    }
                )
                .is_err(),
            "{field}"
        );
        assert!(
            library.create_note("Новая заметка", None, "").is_err(),
            "{field}"
        );
        assert_eq!(fixture.bytes(MONAD), malformed.as_bytes());
    }
}

#[test]
fn renamed_file_is_found_by_header_and_late_external_writes_are_retained() {
    use std::{fs::OpenOptions, io::Write};

    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0).unwrap();
    let base = library.read_note("a7f3k9m2").unwrap();
    let renamed = fixture.0.join("notes/архив/переименовано.md");
    fs::create_dir(renamed.parent().unwrap()).unwrap();
    fs::rename(fixture.0.join(MONAD), &renamed).unwrap();
    let mut external = OpenOptions::new().append(true).open(&renamed).unwrap();
    let edited = library
        .edit_note(
            &base,
            NoteEdit {
                title: None,
                body: Some("Сохранённый текст"),
            },
        )
        .unwrap();
    external
        .write_all("\nЗапоздалая правка".as_bytes())
        .unwrap();

    let files: Vec<_> = fs::read_dir(renamed.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().unwrap() == "old")
        .collect();
    assert_eq!(files.len(), 1);
    assert_eq!(
        fs::read_to_string(&files[0]).unwrap(),
        format!("{}\nЗапоздалая правка", base.source())
    );
    assert_eq!(fs::read_to_string(renamed).unwrap(), edited.source());
    assert_eq!(
        edited.relative_path(),
        Path::new("notes/архив/переименовано.md")
    );
}

#[test]
fn invalid_companion_and_aliased_notes_leave_authored_bytes_alone() {
    let invalid = Fixture::golden();
    let path = invalid.0.join("library.json");
    let raw = fs::read_to_string(&path).unwrap();
    for (malformed, unsupported) in [
        (raw.replacen("\"format\": 1", "\"format\": 2", 1), true),
        (
            raw.replacen("\"keep\": true", "\"keep\": true, \"keep\": false", 1),
            false,
        ),
    ] {
        fs::write(&path, &malformed).unwrap();
        let opened = Library::open(&invalid.0);
        assert!(opened.is_err());
        assert_eq!(
            matches!(opened, Err(Error::UnsupportedFormat { .. })),
            unsupported
        );
        assert!(!invalid.0.join(".mnemode").exists());
        assert_eq!(fs::read_to_string(&path).unwrap(), malformed);
    }

    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0).unwrap();
    let base = library.read_note("a7f3k9m2").unwrap();
    let alias = fixture.0.join("notes/alias.md");
    fs::hard_link(fixture.0.join(MONAD), &alias).unwrap();
    assert!(
        library
            .edit_note(
                &base,
                NoteEdit {
                    title: None,
                    body: Some("Новый текст")
                }
            )
            .is_err()
    );
    fs::remove_file(&alias).unwrap();
    std::os::unix::fs::symlink(fixture.0.join(MONAD), &alias).unwrap();
    assert!(library.read_note(base.id()).is_err());
    assert_eq!(fixture.bytes(MONAD), base.source().as_bytes());
}

#[test]
fn duplicate_library_ids_do_not_share_write_snapshots() {
    let first = Fixture::golden();
    let second = Fixture::golden();
    let first = Library::open(&first.0).unwrap();
    let other = Library::open(&second.0).unwrap();
    let base = first.read_note("a7f3k9m2").unwrap();
    assert_eq!(first.id(), other.id());
    assert!(matches!(
        other.edit_note(
            &base,
            NoteEdit {
                title: None,
                body: Some("Нельзя смешивать")
            }
        ),
        Err(Error::Conflict { .. })
    ));
    assert_eq!(second.bytes(MONAD), base.source().as_bytes());
}

#[test]
fn pending_stage_blocks_reopen_and_preserves_every_version() {
    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0).unwrap();
    let base = library.read_note("a7f3k9m2").unwrap();
    let stage = "notes/.mn-00000000000000000000000000000001-a7f3k9m2.new";
    let retained = "Частично записанный текст";
    fs::write(fixture.0.join(stage), retained).unwrap();
    for _ in 0..2 {
        assert!(matches!(
            Library::open(&fixture.0),
            Err(Error::Conflict { .. })
        ));
        assert!(matches!(
            library.edit_note(&base, NoteEdit::default()),
            Err(Error::Conflict { .. })
        ));
    }
    assert_eq!(fixture.bytes(MONAD), base.source().as_bytes());
    assert_eq!(fixture.bytes(stage), retained.as_bytes());
}
