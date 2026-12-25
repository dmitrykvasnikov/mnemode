use mnemode::markdown::{DiagnosticKind, SourceEdit, SourceMap};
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
fn markdown_uses_saved_snapshot_offsets_and_keeps_unsupported_source() {
    let fixture = Fixture::golden();
    let source = String::from_utf8(fixture.bytes(MONAD)).unwrap();
    let source = source
        .replace(
            "    Первая строка\n",
            "    Первая строка\n    ## TODO В метаданных\n    [[yaml]]\n",
        )
        .replace("## Monad laws", "## TODO Законы")
        .replace('\n', "\r\n");
    let source = format!("\u{feff}{source}\r\n:::unknown\r\n<br>\r\n:::");
    fs::write(fixture.0.join(MONAD), &source).unwrap();
    let library = Library::open(&fixture.0).unwrap();
    let note = library.read_note("a7f3k9m2").unwrap();
    assert_eq!(note.source(), source);
    assert_eq!(&source[note.body_range()], note.body());
    let markdown = note.markdown();
    assert!(std::ptr::eq(markdown, note.markdown()));
    assert_eq!(markdown.headings.len(), 1);
    assert_eq!(markdown.tasks.len(), 1);
    assert!(markdown.native_links.is_empty());
    assert!(
        markdown
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::UnsupportedDirective)
    );
    let group = library
        .edit_notes(&[(
            &note,
            NoteEdit {
                body: Some(note.body()),
                title: None,
            },
        )])
        .unwrap();
    assert!(group.operation.is_none());
    assert_eq!(fixture.bytes(MONAD), source.as_bytes());
    let map = SourceMap::new(note.source());
    let new_source = map
        .apply(&[SourceEdit {
            span: markdown.tasks[0].marker.clone(),
            expected: "TODO",
            replacement: "DONE",
        }])
        .unwrap();
    let saved = library
        .edit_note(
            &note,
            NoteEdit {
                body: Some(&new_source[note.body_range().start..]),
                title: None,
            },
        )
        .unwrap();
    assert_eq!(
        saved.body(),
        note.body().replacen("TODO Законы", "DONE Законы", 1)
    );
    assert!(saved.markdown().tasks[0].completed);
    assert!(!note.markdown().tasks[0].completed);
    assert_eq!(
        library.read_note(note.id()).unwrap().source(),
        saved.source()
    );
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
        Err(Error::TitleCollision(_))
    ));
    let note = library.read_note("t2j7v4p6").unwrap();
    let rename = NoteEdit {
        title: Some(alias),
        body: None,
    };
    assert!(matches!(
        library.edit_note(&note, rename),
        Err(Error::TitleCollision(_))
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

#[test]
fn three_edits_share_one_checked_undo_and_a_reversible_restore() {
    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0).unwrap();
    let notes = [
        library.read_note("a7f").unwrap(),
        library.read_note("t2j").unwrap(),
        library.inbox().unwrap(),
    ];
    let edits = [
        (
            &notes[0],
            NoteEdit {
                title: Some("Монада"),
                body: Some("Начало"),
            },
        ),
        (
            &notes[1],
            NoteEdit {
                title: Some("Inbox"),
                body: Some("Середина"),
            },
        ),
        (
            &notes[2],
            NoteEdit {
                title: Some("Study log"),
                body: Some("Конец"),
            },
        ),
    ];
    let changed = library.edit_notes(&edits).unwrap();
    let revisions = library.revisions().unwrap();
    assert_eq!(revisions.len(), 1);
    let op = changed.operation.as_ref().unwrap();
    assert_eq!(op, &revisions[0].operation);
    assert_eq!(revisions[0].notes.len(), 3);
    let preview = library.preview_revision(op).unwrap();
    for ((entry, old), new) in preview.entries.iter().zip(&notes).zip(&changed.notes) {
        assert_eq!(entry.before.as_ref().unwrap().source(), old.source());
        assert_eq!(entry.after.source(), new.source());
    }
    let pins = library.revision_pins().unwrap();
    assert_eq!(pins.len(), 1);
    assert!(pins.contains("e3ac43b23572483155878923a9eb092f3a7c296d622a84b00cfc57ddee183302"));
    assert!(matches!(
        library.edit_notes(&edits),
        Err(Error::Conflict { .. })
    ));
    let undo = library.undo_revision(op).unwrap();
    assert_ne!(&undo, op);
    for note in &notes {
        let saved = library.read_note(note.id()).unwrap();
        assert_eq!(saved.body(), note.body());
        assert_eq!(saved.title(), note.title());
        assert_eq!(saved.created(), note.created());
        assert_ne!(saved.modified(), note.modified());
    }
    assert!(matches!(
        library.restore_revision(op, &preview.expected),
        Err(Error::Conflict { .. })
    ));
    let preview = library.preview_revision(op).unwrap();
    let restored = library.restore_revision(op, &preview.expected).unwrap();
    assert_ne!(&restored, op);
    assert_eq!(library.revisions().unwrap().len(), 3);
    for note in &changed.notes {
        let saved = library.read_note(note.id()).unwrap();
        assert_eq!(saved.body(), note.body());
        assert_eq!(saved.title(), note.title());
        assert_ne!(saved.modified(), note.modified());
    }
    let fresh = library.preview_revision(&undo).unwrap();
    let last = library.inbox().unwrap();
    fs::write(
        fixture.0.join(last.relative_path()),
        format!("{}Чужая правка", last.source()),
    )
    .unwrap();
    let first = fixture.bytes(MONAD);
    let second = fixture.bytes(STUDY);
    assert!(matches!(
        library.undo_revision(&restored),
        Err(Error::Conflict { .. })
    ));
    assert!(matches!(
        library.restore_revision(&undo, &fresh.expected),
        Err(Error::Conflict { .. })
    ));
    assert_eq!(fixture.bytes(MONAD), first);
    assert_eq!(fixture.bytes(STUDY), second);
    assert_eq!(library.revisions().unwrap().len(), 3);
}

#[test]
fn rapid_idle_saves_keep_the_first_base_and_stop_at_an_explicit_edit() {
    let fixture = Fixture::new();
    let library = Library::create(fixture.0.join("lib")).unwrap();
    let base = library.inbox().unwrap();
    let first = library.autosave(&base, "Чер").unwrap();
    let second = library.autosave(&first, "Черновик").unwrap();
    let last = library.autosave(&second, "Черновик 3").unwrap();
    let noop = library.autosave(&last, last.body()).unwrap();
    assert_eq!(noop.digest(), last.digest());
    let groups = library.revisions().unwrap();
    assert_eq!(groups.len(), 1);
    let op = &groups[0].operation;
    assert!(groups[0].autosave);
    let preview = library.preview_revision(op).unwrap();
    let entry = &preview.entries[0];
    assert_eq!(entry.before.as_ref().unwrap().source(), base.source());
    assert_eq!(entry.after.source(), last.source());
    library.undo_revision(op).unwrap();
    let restored = library.inbox().unwrap();
    assert_eq!(restored.body(), base.body());
    library.autosave(&restored, "Снова").unwrap();
    assert_eq!(library.revisions().unwrap().len(), 3);

    let disk = library.inbox().unwrap();
    fs::write(
        fixture.0.join("lib").join(disk.relative_path()),
        format!("{}!", disk.source()),
    )
    .unwrap();
    let external = library.inbox().unwrap();
    library.autosave(&external, "Затем").unwrap();
    let groups = library.revisions().unwrap();
    assert_eq!(groups.len(), 4);
    let preview = library.preview_revision(&groups[0].operation).unwrap();
    assert_eq!(preview.entries[0].before.as_ref().unwrap().body(), "Снова!");
}

#[test]
fn default_limit_keeps_the_last_twenty_distinct_saves() {
    let fixture = Fixture::new();
    let library = Library::create(fixture.0.join("lib")).unwrap();
    for i in 1..=21 {
        library.capture(&format!("Запись {i}")).unwrap();
    }
    let groups = library.revisions().unwrap();
    assert_eq!(groups.len(), 20);
    assert_eq!(
        fs::read_dir(fixture.0.join("lib/history")).unwrap().count(),
        20
    );
    for (group, end) in [(&groups[0], 21), (&groups[19], 2)] {
        let view = library.preview_revision(&group.operation).unwrap();
        assert!(
            view.entries[0]
                .after
                .body()
                .ends_with(&format!("Запись {end}"))
        );
    }
}

#[test]
fn expiry_is_whole_group_and_pins_cover_both_sides_until_expiry() {
    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0)
        .unwrap()
        .with_revision_limit(1.try_into().unwrap());
    let monad = library.read_note("a7f").unwrap();
    let inbox = library.inbox().unwrap();
    let body = |s| NoteEdit {
        title: None,
        body: Some(s),
    };
    let updated = library
        .edit_notes(&[(&monad, body("А")), (&inbox, body("Б"))])
        .unwrap();
    let group = library.revisions().unwrap().remove(0);
    let key = "e3ac43b23572483155878923a9eb092f3a7c296d622a84b00cfc57ddee183302";
    // Simulate removing a reference independently. The older group is the
    // only record still retaining it. Do not modify the managed file.
    let path = fixture.0.join(MONAD);
    let source = updated.notes[0].source();
    let detached = format!(
        "{}{}",
        source.split_once("attachments:").unwrap().0,
        &source[source.find("x-reader:").unwrap()..]
    );
    fs::write(&path, detached).unwrap();
    let external = library.read_note(monad.id()).unwrap();
    library.edit_note(&external, body("В")).unwrap();
    assert_eq!(library.revisions().unwrap().len(), 2);
    assert_eq!(
        library
            .preview_revision(&group.operation)
            .unwrap()
            .entries
            .len(),
        2
    );
    assert!(library.revision_pins().unwrap().contains(key));
    library.edit_note(&updated.notes[1], body("Г")).unwrap();
    assert_eq!(library.revisions().unwrap().len(), 2);
    assert!(matches!(
        library.preview_revision(&group.operation),
        Err(Error::Missing { .. })
    ));
    assert!(library.revision_pins().unwrap().is_empty());
    assert!(fixture.0.join("files").join(key).exists());
}

#[test]
fn damaged_history_prevents_pruning_restore_and_pin_collection() {
    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0)
        .unwrap()
        .with_revision_limit(1.try_into().unwrap());
    let before = library.read_note("a7f").unwrap();
    let updated = library
        .edit_note(
            &before,
            NoteEdit {
                title: None,
                body: Some("Часть"),
            },
        )
        .unwrap();
    let op = &library.revisions().unwrap()[0].operation;
    let token = library.preview_revision(op).unwrap().expected;
    let dir = fixture.0.join("history").join(op);
    let object = fs::read_dir(dir.join("objects"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::write(&object, "Чужая версия").unwrap();
    assert!(library.revision_pins().is_err());
    assert!(library.undo_revision(op).is_err());
    assert!(library.restore_revision(op, &token).is_err());
    assert!(library.capture("И ещё").is_err());
    assert_eq!(fixture.bytes(MONAD), updated.source().as_bytes());
    assert_eq!(fs::read_to_string(&object).unwrap(), "Чужая версия");
}

#[test]
fn grouped_title_and_snapshot_conflicts_are_detected_before_publication() {
    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0).unwrap();
    let a = library.inbox().unwrap();
    let b = library.read_note("t2j").unwrap();
    let title = |s| NoteEdit {
        title: Some(s),
        body: None,
    };
    for edits in [
        [(&a, title("Одинаково")), (&b, title("одинаково"))],
        [(&a, title("A")), (&a, title("B"))],
    ] {
        assert!(matches!(
            library.edit_notes(&edits),
            Err(Error::Conflict { .. })
        ));
    }
    let edits = [(&a, NoteEdit::default()), (&b, NoteEdit::default())];
    let unchanged = library.edit_notes(&edits).unwrap();
    assert_eq!(unchanged.notes.len(), 2);
    assert_eq!(unchanged.operation, None);
    assert!(library.revisions().unwrap().is_empty());
    assert_eq!(library.inbox().unwrap().digest(), a.digest());
    assert_eq!(library.read_note(b.id()).unwrap().digest(), b.digest());
}

#[test]
fn confirmation_is_bound_to_the_local_copy() {
    let fixture = Fixture::new();
    let original = fixture.0.join("original");
    let duplicate = fixture.0.join("duplicate");
    let library = Library::create(&original).unwrap();
    library.capture("Раз").unwrap();
    let op = &library.revisions().unwrap()[0].operation;
    library.capture("Два").unwrap();
    let preview = library.preview_revision(op).unwrap();
    fs::create_dir(&duplicate).unwrap();
    copy_tree(&original, &duplicate);
    let copy = Library::open(&duplicate).unwrap();
    assert!(matches!(
        copy.restore_revision(op, &preview.expected),
        Err(Error::Conflict { .. })
    ));
    assert_eq!(
        copy.inbox().unwrap().digest(),
        library.inbox().unwrap().digest()
    );
}

#[test]
fn unknown_managed_reference_never_authorizes_collection() {
    let fixture = Fixture::golden();
    let path = fixture.0.join(MONAD);
    let text = fs::read_to_string(&path)
        .unwrap()
        .replace("sha256: \"e3ac", "sha256: \"?");
    fs::write(&path, text).unwrap();
    let library = Library::open(&fixture.0).unwrap();
    library
        .edit_note(
            &library.read_note("a7f").unwrap(),
            NoteEdit {
                title: None,
                body: Some("Текст"),
            },
        )
        .unwrap();
    assert!(matches!(
        library.revision_pins(),
        Err(Error::Conflict { .. })
    ));
}

#[test]
fn branch_moves_preserve_overviews_duplicate_leaf_names_and_one_home() {
    use mnemode::{BranchEdit, NavigationImpact};
    let fixture = Fixture::golden();
    let extension = r#""\u0078-folder": {"example" : 9007199254740993.125, "text" : "\u0410"}"#;
    let companion = String::from_utf8(fixture.bytes("library.json"))
        .unwrap()
        .replace(
            r#""default_template": "d1t2p3l4""#,
            &format!(r#""default_template": "d1t2p3l4", {extension}"#),
        );
    fs::write(fixture.0.join("library.json"), companion).unwrap();
    let library = Library::open(&fixture.0).unwrap();
    let other = library.create_folder("/", "Другая ветка").unwrap();
    let destination = library.create_folder("/", "Новый родитель").unwrap();
    let duplicate = library.create_folder(&other, "Haskell").unwrap();
    let independent = library
        .create_note("Monad", Some(&duplicate), "Другой текст")
        .unwrap();
    let nested = library
        .create_folder("/Programming/Haskell", r"Теория/Алгебра\а")
        .unwrap();
    let bound = library
        .create_note(
            "Пример",
            Some(r"/programming/HASKELL/теория\/алгебра\\А"),
            "Содержимое",
        )
        .unwrap();
    assert_eq!(bound.folder(), nested);
    library
        .create_folder(&duplicate, "  Кеи\u{306}с  ")
        .unwrap();
    assert!(matches!(
        library.create_folder(&duplicate, "КЕЙС"),
        Err(Error::Conflict { .. })
    ));

    let exact = fixture.bytes("library.json");
    let note = fixture.bytes(MONAD);
    let loop_move = BranchEdit::Move {
        parent: &nested,
        name: None,
    };
    assert!(matches!(
        library.preview_branch("f2p3r4g5", loop_move, &[]),
        Err(Error::Conflict { .. })
    ));
    let collision = BranchEdit::Move {
        parent: &other,
        name: None,
    };
    assert!(matches!(
        library.preview_branch("/Programming/Haskell", collision, &[]),
        Err(Error::Conflict { .. })
    ));
    assert_eq!(fixture.bytes("library.json"), exact);
    assert_eq!(fixture.bytes(MONAD), note);

    let edit = BranchEdit::Move {
        parent: &destination,
        name: None,
    };
    let preview = library
        .preview_branch("/Programming/Haskell", edit, &[])
        .unwrap();
    assert!(preview.impacts.iter().any(|impact| matches!(impact,
        NavigationImpact::Overview { folder, note, retained: true }
            if folder == "f3h4s5k6" && note == "a7f3k9m2"
    )));
    assert_eq!(fixture.bytes("library.json"), exact);
    library
        .apply_branch("f3h4s5k6", edit, &[], &preview.expected)
        .unwrap();
    assert_eq!(fixture.bytes(MONAD), note);
    let companion = String::from_utf8(fixture.bytes("library.json")).unwrap();
    assert!(companion.contains(r#""x-example": {"keep": true}"#));
    assert!(companion.contains(extension));

    let tree = Library::open(&fixture.0).unwrap().tree(None).unwrap();
    let all_notes = library.list_notes().unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for folder in &tree {
        for note in &folder.notes {
            assert_eq!(note.folder(), folder.id);
            assert!(seen.insert(note.id()));
        }
    }
    assert_eq!(seen, all_notes.iter().map(|note| note.id()).collect());
    let moved = tree.iter().find(|folder| folder.id == "f3h4s5k6").unwrap();
    assert_eq!(moved.path, "/Новый родитель/Haskell");
    assert!(
        tree.iter()
            .any(|folder| folder.path == "/Другая ветка/Haskell")
    );
    assert_eq!(moved.notes[0].id(), moved.overview.as_deref().unwrap());
    assert_eq!(
        library.read_note(independent.id()).unwrap().folder(),
        duplicate
    );
    assert!(
        tree.iter()
            .any(|folder| folder.path == "/Programming/Empty" && folder.notes.is_empty())
    );
}

#[test]
fn moving_an_overview_checks_title_and_undoes_the_group() {
    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0).unwrap();
    let old = library.read_note("a7f3k9m2").unwrap();
    let other = library
        .create_note("  MONAD  ", Some("/Programming/Empty"), "Отдельно")
        .unwrap();
    let before = fixture.bytes("library.json");
    assert!(matches!(
        library.move_note(&old, "/Programming/Empty", None),
        Err(Error::Conflict { .. })
    ));
    assert_eq!(fixture.bytes("library.json"), before);
    assert_eq!(fixture.bytes(MONAD), old.source().as_bytes());
    assert!(matches!(
        library.set_overview("/Programming/Empty", Some(old.id())),
        Err(Error::Conflict { .. })
    ));
    let moved = library
        .move_note(&old, "/Programming/Empty", Some("Монада"))
        .unwrap();
    assert_eq!(moved.id(), old.id());
    assert_eq!(moved.created(), old.created());
    assert_eq!(moved.relative_path(), old.relative_path());
    assert_eq!(moved.body(), old.body());
    assert_eq!(moved.folder(), other.folder());
    let patched = moved
        .source()
        .replacen("folder: f4e5m6p7", "folder: f3h4s5k6", 1)
        .replacen(moved.modified(), old.modified(), 1)
        .replacen("title: \"Монада\"", "title: \"Monad\"", 1);
    assert_eq!(patched, old.source());
    assert_eq!(
        library.tree(Some("/Programming/Haskell")).unwrap()[0].overview,
        None
    );
    let operation = library.revisions().unwrap().remove(0).operation;
    assert!(
        library
            .preview_revision(&operation)
            .unwrap()
            .companion
            .is_some()
    );
    library.undo_revision(&operation).unwrap();
    assert_eq!(fixture.bytes("library.json"), before);
    let restored = library.read_note(old.id()).unwrap();
    assert_eq!(
        (restored.title(), restored.folder()),
        (old.title(), old.folder())
    );
    assert_eq!(
        library.tree(Some("/Programming/Haskell")).unwrap()[0]
            .overview
            .as_deref(),
        Some(old.id())
    );
}

#[test]
fn deletion_refiles_contents_and_rechecks_previews_and_search_choices() {
    use mnemode::{BranchEdit, NavigationImpact};
    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0).unwrap();
    let removal = BranchEdit::Delete { refile_to: None };
    let empty = library
        .preview_branch("/Programming/Empty", removal, &[])
        .unwrap();
    assert!(empty.blocked.is_none());
    library
        .apply_branch("/Programming/Empty", removal, &[], &empty.expected)
        .unwrap();

    let id = library
        .create_folder("/Programming/Haskell", "Теория")
        .unwrap();
    let child = library
        .create_note("Пример", Some(&id), "Под веткой")
        .unwrap();
    let before = fixture.bytes("library.json");
    let nonempty = library
        .preview_branch("/Programming/Haskell", removal, &[])
        .unwrap();
    assert!(nonempty.blocked.is_some());
    assert!(nonempty.impacts.iter().any(|impact| matches!(impact,
        NavigationImpact::Note { id, .. } if id == child.id()
    )));
    assert!(matches!(
        library.apply_branch("/Programming/Haskell", removal, &[], &nonempty.expected),
        Err(Error::Conflict { .. })
    ));
    assert_eq!(fixture.bytes("library.json"), before);

    let refile = BranchEdit::Delete {
        refile_to: Some("/Inbox"),
    };
    let search = [("s1o2p3n4", "folder:Inbox #reading")];
    let stale = library
        .preview_branch("/Programming/Haskell", refile, &search)
        .unwrap();
    library
        .create_note("Новая", Some("/Programming/Haskell"), "Данные")
        .unwrap();
    assert!(matches!(
        library.apply_branch("/Programming/Haskell", refile, &search, &stale.expected),
        Err(Error::Conflict { .. })
    ));
    assert_eq!(fixture.bytes("library.json"), before);
    let preview = library
        .preview_branch("/Programming/Haskell", refile, &search)
        .unwrap();
    assert!(preview.impacts.iter().any(|impact| matches!(impact,
        NavigationImpact::SavedSearch { query, replacement: Some(text), .. }
            if query == "folder:Inbox #reading has:open-tasks" && text == search[0].1
    )));
    let operation = library
        .apply_branch("/Programming/Haskell", refile, &search, &preview.expected)
        .unwrap()
        .unwrap();
    assert!(matches!(
        library.tree(Some("/Programming/Haskell")),
        Err(Error::Missing { .. })
    ));
    let original = library.read_note("a7f3k9m2").unwrap();
    assert_eq!(original.folder(), "f1n2b3x4");
    assert_eq!(original.relative_path(), Path::new(MONAD));
    assert_eq!(
        library.tree(Some("/Inbox/Теория")).unwrap()[0].notes[0].id(),
        child.id()
    );
    assert!(
        String::from_utf8(fixture.bytes("library.json"))
            .unwrap()
            .contains(r#""query": "folder:Inbox #reading""#)
    );
    library.undo_revision(&operation).unwrap();
    assert_eq!(fixture.bytes("library.json"), before);
    assert_eq!(library.read_note("a7f3k9m2").unwrap().folder(), "f3h4s5k6");
}

#[test]
fn previews_and_snapshots_cannot_cross_copied_libraries() {
    use mnemode::BranchEdit;
    let first = Fixture::golden();
    let second = Fixture::golden();
    let a = Library::open(&first.0).unwrap();
    let b = a.open_for_switch(&second.0).unwrap();
    assert_eq!(a.id(), b.id());
    assert!(!a.same_local_library(&b));
    let edit = BranchEdit::Rename("Языки");
    let preview = a.preview_branch("/Programming", edit, &[]).unwrap();
    assert!(matches!(
        b.apply_branch("/Programming", edit, &[], &preview.expected),
        Err(Error::Conflict { .. })
    ));
    let note = a.read_note("a7f3k9m2").unwrap();
    assert!(matches!(
        b.move_note(&note, "/Inbox", None),
        Err(Error::Conflict { .. })
    ));
    assert_eq!(second.bytes("library.json"), first.bytes("library.json"));
    assert!(matches!(
        a.move_note(&a.inbox().unwrap(), "/Programming", None),
        Err(Error::Conflict { .. })
    ));
    let crossing = BranchEdit::Move {
        parent: "/Templates",
        name: None,
    };
    assert!(matches!(
        a.preview_branch("/Programming", crossing, &[]),
        Err(Error::Conflict { .. })
    ));
    let branch = a.create_folder("/", "Черновые шаблоны").unwrap();
    let candidate = a.create_note("Книга", Some(&branch), "Заготовка").unwrap();
    let preview = a.preview_branch(&branch, crossing, &[]).unwrap();
    assert!(preview.impacts.iter().any(|impact| matches!(
        impact, mnemode::NavigationImpact::Note { id, was_template: false, is_template: true, .. }
            if id == candidate.id()
    )));
    a.apply_branch(&branch, crossing, &[], &preview.expected)
        .unwrap();
    assert_eq!(a.read_note(candidate.id()).unwrap().folder(), branch);
    assert_eq!(
        a.tree(Some("/Templates/Черновые шаблоны")).unwrap()[0].id,
        branch
    );
}

fn link_digest(note: &mnemode::Note) -> String {
    note.digest()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[test]
fn first_section_link_keeps_heading_syntax_and_is_undone_as_one_group() {
    use mnemode::{HeadingSelection, LinkChoice, LinkEdit, LinkSelection};

    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0).unwrap();
    let target = library
        .create_note(
            "Разделы",
            None,
            concat!(
                "## Повтор {#b2d8}\r\n\r\n",
                "## Повтор ###\r\n\r\n",
                "**Исследование**\r\n==============\r\n",
            ),
        )
        .unwrap();
    let source = library
        .create_note(
            "Ссылки",
            None,
            &format!("Связь.\n\n[[{}#d4n6]]\n", target.id()),
        )
        .unwrap();
    let source_byte = source.body_range().start + "Связь.".len();
    let source_digest = link_digest(&source);
    let target_digest = link_digest(&target);
    assert_eq!(
        target
            .markdown()
            .headings
            .iter()
            .filter(|h| h.anchor.is_some())
            .count(),
        1
    );
    let second = &target.markdown().headings[1];
    let choice = || LinkChoice {
        id: target.id(),
        heading: Some(HeadingSelection {
            byte: target.markdown().nodes[second.node].span.start,
            digest: &target_digest,
        }),
    };
    let selection = || LinkSelection {
        source: source.id(),
        digest: &source_digest,
        span: source_byte..source_byte,
    };
    let applied = library
        .edit_link(selection(), LinkEdit::Insert(choice()))
        .unwrap();
    let updated = library.read_note(target.id()).unwrap();
    let anchor = &updated.markdown().headings[1].anchor.as_ref().unwrap().id;
    assert_ne!(anchor, "b2d8");
    assert_ne!(anchor, "d4n6");
    assert_eq!(
        updated.body(),
        target
            .body()
            .replace("Повтор ###", &format!("Повтор {{#{anchor}}} ###"))
    );
    assert!(
        library
            .read_note(source.id())
            .unwrap()
            .body()
            .contains(&format!("[[{}#{anchor}:Повтор]]", target.id()))
    );
    assert!(matches!(
        library.edit_link(selection(), LinkEdit::Insert(choice())),
        Err(Error::Conflict { .. })
    ));
    let operation = applied.operation.unwrap();
    assert_eq!(
        library.preview_revision(&operation).unwrap().entries.len(),
        2
    );
    library.undo_revision(&operation).unwrap();
    assert_eq!(
        library.read_note(target.id()).unwrap().body(),
        target.body()
    );
    assert_eq!(
        library.read_note(source.id()).unwrap().body(),
        source.body()
    );

    let current = library.read_note(target.id()).unwrap();
    let digest = link_digest(&current);
    let position = current.body_range().end;
    let third = &current.markdown().headings[2];
    let applied = library
        .edit_link(
            LinkSelection {
                source: current.id(),
                digest: &digest,
                span: position..position,
            },
            LinkEdit::Insert(LinkChoice {
                id: current.id(),
                heading: Some(HeadingSelection {
                    byte: current.markdown().nodes[third.node].span.start,
                    digest: &digest,
                }),
            }),
        )
        .unwrap();
    let updated = &applied.notes[0];
    let anchor = &updated.markdown().headings[2].anchor.as_ref().unwrap().id;
    assert!(updated.body().contains(&format!(
        "**Исследование** {{#{anchor}}}\r\n==============\r\n"
    )));
    assert!(
        updated
            .body()
            .ends_with(&format!("[[{}#{anchor}:Исследование]]", current.id()))
    );
}

#[test]
fn referring_save_refreshes_only_resolved_automatic_labels() {
    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0).unwrap();
    let monad = library.read_note("a7f").unwrap();
    let study = library.read_note("t2j").unwrap();
    let revised = monad.body().replace("## Monad laws", "## Законы");
    library
        .edit_note(
            &monad,
            NoteEdit {
                title: Some("Контекст | монады"),
                body: Some(&revised),
            },
        )
        .unwrap();
    assert_eq!(fixture.bytes(STUDY), study.source().as_bytes());
    let body = format!(
        "{}\n[[r1e2t3d4:Утраченное]] [[z1o2l3d4:В корзине]] [[a7f3k9m2]]\n",
        study.body()
    );
    let saved = library.autosave(&study, &body).unwrap();
    assert_eq!(
        saved.body(),
        body.replace("a7f3k9m2:Monad", "a7f3k9m2:Контекст \\| монады")
            .replace("#b2d8:Monad laws", "#b2d8:Законы")
    );
    let inbox = library.capture("[[a7f3k9m2:Старое]]").unwrap();
    assert!(inbox.body().contains("[[a7f3k9m2:Контекст \\| монады]]"));
}

#[test]
fn related_edit_rejects_a_changed_or_disappeared_target() {
    use mnemode::RelatedAction;

    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0).unwrap();
    let source_before = fixture.bytes(STUDY);
    let history_before = library.revisions().unwrap().len();
    let preview = library
        .prepare_related("t2j", "a7f", RelatedAction::Add)
        .unwrap();
    assert!(preview.needs_choice());

    let changed = String::from_utf8(fixture.bytes(MONAD))
        .unwrap()
        .replace("## Monad laws", "## Законы");
    fs::write(fixture.0.join(MONAD), &changed).unwrap();
    for reciprocal in [true, false] {
        assert!(matches!(
            library.apply_related(&preview, reciprocal),
            Err(Error::Conflict { .. })
        ));
        assert_eq!(fixture.bytes(STUDY), source_before);
        assert_eq!(fixture.bytes(MONAD), changed.as_bytes());
    }

    let preview = library
        .prepare_related("t2j", "a7f", RelatedAction::Add)
        .unwrap();
    fs::rename(fixture.0.join(MONAD), fixture.0.join("displaced.md")).unwrap();
    let error = library.apply_related(&preview, true).unwrap_err();
    assert!(matches!(error, Error::Conflict { .. }));
    assert!(error.to_string().contains("a7f3k9m2"));
    assert_eq!(fixture.bytes(STUDY), source_before);
    assert_eq!(library.revisions().unwrap().len(), history_before);
}

#[test]
fn external_references_round_trip_without_touching_other_metadata() {
    use mnemode::ExternalReference;

    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0).unwrap();
    let base = library.read_note("a7f").unwrap();
    let mut entries = library.external_references("a7f").unwrap();
    assert_eq!(entries[0].title, "Hackage");
    entries[0].comment = Some("Прочитать «законы»\nЕщё раз".into());
    entries.push(ExternalReference {
        url: "https://example.test/пример".into(),
        title: "Справочник".into(),
        comment: None,
    });
    let updated = library.set_external_references(&base, &entries).unwrap();
    assert_eq!(library.external_references("a7f").unwrap(), entries);
    assert_eq!(updated.body(), base.body());
    let tail = |note: &mnemode::Note| {
        note.source()
            .split_once("attachments:")
            .unwrap()
            .1
            .to_owned()
    };
    assert_eq!(tail(&updated), tail(&base));
    let repeated = library.set_external_references(&updated, &entries).unwrap();
    assert_eq!(repeated.source(), updated.source());
    assert_eq!(library.revisions().unwrap().len(), 1);
    assert!(matches!(
        library.set_external_references(&base, &[]),
        Err(Error::Conflict { .. })
    ));
    entries[0].url = "https:///missing-host".into();
    assert!(matches!(
        library.set_external_references(&updated, &entries),
        Err(Error::Invalid { .. })
    ));
    assert_eq!(fixture.bytes(MONAD), updated.source().as_bytes());
    library.set_external_references(&updated, &[]).unwrap();
    assert!(library.external_references("a7f").unwrap().is_empty());
}

#[test]
fn transfer_covers_descendants_self_links_templates_trash_and_dangling_anchors() {
    use mnemode::Transfer;
    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0).unwrap();
    let dest = library
        .create_note("Workshop", None, "## Старое {#b2d8}\r\n\r\n## Конец\r\n")
        .unwrap();
    let src = library
        .edit_body_exact(
            &library.read_note("a7f").unwrap(),
            concat!(
                "See [[a7f3k9m2#c123]].\r\n\r\n",
                "# Monad laws {#b2d8}\r\n\r\n",
                "[[a7f3k9m2#b2d8:Stale]] [[t2j7v4p6]]\r\n",
                "## Дочерняя {#c123}\r\n\r\n",
                "### Последняя {#d234}\r\n\r\n",
                "~~~\r\n[[a7f3k9m2#b2d8]]\r\n# Hidden\r\n~~~\r\n",
                "# Оставить\r\n\r\n[[a7f3k9m2#d234]]"
            ),
            false,
        )
        .unwrap();
    let files = ["notes/reading--d1t2p3l4.md", "trash/notes/z1o2l3d4.md"];
    for path in files {
        let mut bytes = fixture.bytes(path);
        bytes.extend(
            format!(
                "\n[[a7f3k9m2#b2d8|Мои \\| слова]] [[a7f3k9m2#c123]] [[{}#c123]] `[[{}#d234]]`\n",
                dest.id(),
                dest.id()
            )
            .as_bytes(),
        );
        fs::write(fixture.0.join(path), bytes).unwrap();
    }
    let before = files.map(|p| fixture.bytes(p));
    let action = Transfer::Refile {
        section: src.source().find("# Monad laws").unwrap(),
        destination: dest.id().into(),
        under: Some(dest.body_range().start),
        link: true,
    };
    let p = library.preview_transfer(src.id(), &action).unwrap();
    assert_eq!(p.referrers["d1t2p3l4"], 2);
    assert_eq!(p.referrers["z1o2l3d4"], 2);
    assert_eq!(p.referrers[src.id()], 3);
    let root = &p.anchors["b2d8"];
    let child = &p.anchors["c123"];
    assert_ne!(root, "b2d8");
    assert_ne!(child, "c123");
    assert_eq!(p.anchors["d234"], "d234");
    let result = library
        .apply_transfer(src.id(), &action, &p.expected)
        .unwrap();
    let new = library.read_note(dest.id()).unwrap();
    let id = dest.id();
    assert!(new.body().contains(&format!(
        "### Monad laws {{#{root}}}\r\n\r\n[[{id}#{root}:Stale]] [[t2j7v4p6]]"
    )));
    assert!(new.body().contains(&format!(
        "#### Дочерняя {{#{child}}}\r\n\r\n##### Последняя {{#d234}}"
    )));
    assert!(
        new.body()
            .contains("~~~\r\n[[a7f3k9m2#b2d8]]\r\n# Hidden\r\n~~~")
    );
    assert!(new.body().ends_with("## Конец\r\n"));
    assert_eq!(
        library.read_note(src.id()).unwrap().body(),
        format!("See [[{id}#{child}]].\r\n\r\n[[{id}#{root}]]\r\n# Оставить\r\n\r\n[[{id}#d234]]")
    );
    for file in files {
        assert!(
            String::from_utf8(fixture.bytes(file))
                .unwrap()
                .contains(&format!(
                    "[[{id}#{root}|Мои \\| слова]] [[{id}#{child}]] [[{id}#c123]]"
                ))
        );
    }
    let private = Fixture::new();
    let run = |args: &[&str]| {
        let result = Command::new(env!("CARGO_BIN_EXE_mnemode"))
            .env_clear()
            .env("HOME", &private.0)
            .arg("--library")
            .arg(&fixture.0)
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        result.stdout
    };
    run(&["index", "rebuild"]);
    let backlinks: serde_json::Value =
        serde_json::from_slice(&run(&["link", "backlinks", id])).unwrap();
    assert_eq!(backlinks["sources"].as_array().unwrap().len(), 3);
    library.undo_revision(&result.operation).unwrap();
    assert_eq!(files.map(|p| fixture.bytes(p)), before);
    assert_eq!(library.read_note(src.id()).unwrap().source(), src.source());
    assert_eq!(
        library.read_note(dest.id()).unwrap().source(),
        dest.source()
    );
}

#[test]
fn transfer_selection_and_promotion_retain_identity_and_check_inverse_bases() {
    use mnemode::{Transfer, TransferRange};
    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0).unwrap();
    let companion = fixture.bytes("library.json");
    let original = library.read_note("a7f").unwrap();
    let promote = Transfer::Promote { name: None };
    let p = library.preview_transfer(original.id(), &promote).unwrap();
    assert!(p.clear_overview);
    let op = library
        .apply_transfer(original.id(), &promote, &p.expected)
        .unwrap();
    let tree = library.tree(Some("/Programming/Haskell")).unwrap();
    assert!(tree[0].overview.is_none());
    assert_eq!(tree[1].overview.as_deref(), Some(original.id()));
    let updated = &tree[1].notes[0];
    assert_eq!(updated.created(), original.created());
    assert_eq!(updated.relative_path(), original.relative_path());
    assert_eq!(updated.body(), original.body());
    assert_eq!(
        updated.source().split_once("properties:").unwrap().1,
        original.source().split_once("properties:").unwrap().1
    );
    assert!(updated.source().contains("tags: [haskell, theory]"));
    library.undo_revision(&op.operation).unwrap();
    assert_eq!(fixture.bytes("library.json"), companion);
    assert_eq!(fixture.bytes(MONAD), original.source().as_bytes());

    let source = library
        .edit_body_exact(&library.inbox().unwrap(), "Начало и конец\r\n中", false)
        .unwrap();
    let start = source.body_range().start;
    let extract = |range| Transfer::Extract {
        range: TransferRange::Selection(range),
        title: "Мысль".into(),
        folder: Some("/Programming".into()),
        overview: true,
        link: true,
    };
    for bad in [
        0..1,
        start..start,
        start + 1..start + 8,
        start..source.source().find('\n').unwrap(),
    ] {
        assert!(
            library
                .preview_transfer(source.id(), &extract(bad))
                .is_err()
        );
    }
    let action = extract(start..start + "Начало".len());
    let p = library.preview_transfer(source.id(), &action).unwrap();
    let op = library
        .apply_transfer(source.id(), &action, &p.expected)
        .unwrap();
    let created = library.read_note(&op.destination).unwrap();
    assert_eq!(created.body(), "Начало");
    assert_eq!(
        library.inbox().unwrap().body(),
        format!("[[{}]] и конец\r\n中", created.id())
    );
    let inverse = library.undo_revision(&op.operation).unwrap();
    assert_eq!(library.inbox().unwrap().source(), source.source());
    assert_eq!(fixture.bytes("library.json"), companion);
    assert!(!fixture.0.join(created.relative_path()).exists());
    let revision = library.preview_revision(&inverse).unwrap();
    assert!(revision.entries[0].saved().is_none());
    assert_eq!(
        revision.entries[0].original().unwrap().source(),
        created.source()
    );
    library.undo_revision(&inverse).unwrap();
    assert_eq!(
        library.read_note(created.id()).unwrap().source(),
        created.source()
    );
    library
        .edit_body_exact(&created, "Внешнее изменение", false)
        .unwrap();
    assert!(matches!(
        library.undo_revision(&op.operation),
        Err(Error::Conflict { .. })
    ));
    assert_eq!(
        library.read_note(created.id()).unwrap().body(),
        "Внешнее изменение"
    );
}

#[test]
fn transfer_rejects_stale_incomplete_ambiguous_or_unrepresentable_edits() {
    use mnemode::Transfer;
    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0).unwrap();
    let src = library.read_note("a7f").unwrap();
    let dest = library.inbox().unwrap();
    let move_to = |under| Transfer::Refile {
        section: src.source().find("## Monad laws").unwrap(),
        destination: dest.id().into(),
        under,
        link: false,
    };
    let action = move_to(None);
    let p = library.preview_transfer(src.id(), &action).unwrap();
    let late = library
        .create_note("Поздняя ссылка", None, "[[a7f3k9m2#b2d8]]")
        .unwrap();
    assert!(matches!(
        library.apply_transfer(src.id(), &action, &p.expected),
        Err(Error::Conflict { .. })
    ));
    let p = library.preview_transfer(src.id(), &action).unwrap();
    assert!(p.referrers.contains_key(late.id()));
    let bad = fixture.0.join("trash/notes/bad.md");
    fs::write(&bad, "unreadable metadata").unwrap();
    assert!(
        library
            .apply_transfer(src.id(), &action, &p.expected)
            .is_err()
    );
    fs::remove_file(bad).unwrap();
    for body in ["# One {#b2d8}\n# Two {#b2d8}", "~~~\nunclosed"] {
        library
            .edit_body_exact(&library.inbox().unwrap(), body, false)
            .unwrap();
        assert!(library.preview_transfer(src.id(), &action).is_err());
    }
    let deep = library
        .edit_body_exact(&library.inbox().unwrap(), "###### Предел", false)
        .unwrap();
    assert!(
        library
            .preview_transfer(src.id(), &move_to(Some(deep.body_range().start)))
            .is_err()
    );
    assert_eq!(library.read_note(src.id()).unwrap().source(), src.source());
    assert_eq!(
        library.read_note(late.id()).unwrap().source(),
        late.source()
    );
    let action = Transfer::Refile {
        section: deep.body_range().start,
        destination: src.id().into(),
        under: None,
        link: true,
    };
    let p = library.preview_transfer(deep.id(), &action).unwrap();
    let link = p.source_link.unwrap();
    let op = library
        .apply_transfer(deep.id(), &action, &p.expected)
        .unwrap();
    let target = library.read_note(&op.destination).unwrap();
    let anchor = &target
        .markdown()
        .headings
        .last()
        .unwrap()
        .anchor
        .as_ref()
        .unwrap()
        .id;
    assert_eq!(link, format!("[[{}#{anchor}]]", target.id()));
    assert_eq!(library.inbox().unwrap().body(), link);
}

#[test]
fn transfer_undo_allows_unrelated_edits_but_protects_new_incoming_links() {
    use mnemode::{Transfer, TransferRange};
    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0).unwrap();
    let source = library.read_note("a7f").unwrap();
    let action = Transfer::Extract {
        range: TransferRange::Section(source.source().find("## Monad laws").unwrap()),
        title: "Законы".into(),
        folder: None,
        overview: false,
        link: false,
    };
    let p = library.preview_transfer(source.id(), &action).unwrap();
    let op = library
        .apply_transfer(source.id(), &action, &p.expected)
        .unwrap();
    let late = library
        .create_note("Новое", None, &format!("[[{}#b2d8]]", op.destination))
        .unwrap();
    assert!(matches!(
        library.undo_revision(&op.operation),
        Err(Error::Conflict { .. })
    ));
    assert!(library.read_note(&op.destination).is_ok());
    let other = library
        .edit_body_exact(&late, "Здесь нет ссылки", false)
        .unwrap();
    library.undo_revision(&op.operation).unwrap();
    assert_eq!(
        library.read_note(other.id()).unwrap().source(),
        other.source()
    );
    assert_eq!(
        library.read_note(source.id()).unwrap().source(),
        source.source()
    );
}

#[test]
fn transfer_does_not_split_links_footnotes_or_markdown_reference_definitions() {
    use mnemode::{Transfer, TransferRange};
    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0).unwrap();
    let extract = |range| Transfer::Extract {
        range,
        title: "Extracted".into(),
        folder: None,
        overview: false,
        link: false,
    };
    for body in [
        "[doc]: https://example.test\n\n## Вывод\n\nRead [article][doc].",
        "[^fn]: source\n\n## Вывод\n\nRead[^fn].",
    ] {
        let src = library
            .edit_body_exact(&library.inbox().unwrap(), body, false)
            .unwrap();
        let action = extract(TransferRange::Section(
            src.source().find("## Вывод").unwrap(),
        ));
        assert!(library.preview_transfer(src.id(), &action).is_err());
    }
    let src = library.read_note("t2j").unwrap();
    let start = src.source().find("monadic computation").unwrap();
    assert!(
        library
            .preview_transfer(
                src.id(),
                &extract(TransferRange::Selection(start..start + 7))
            )
            .is_err()
    );
    assert_eq!(library.read_note(src.id()).unwrap().source(), src.source());
}

#[test]
fn polling_tracks_one_source_and_falls_back_to_checked_id_lookup() {
    let fixture = Fixture::golden();
    let library = Library::open(&fixture.0).unwrap();
    let original = library.read_note("a7f3k9m2").unwrap();
    // An unchanged editor poll shouldn't need to parse any unrelated file.
    let other = fixture.0.join("notes/other.md");
    fs::write(&other, "незавершённая запись").unwrap();
    assert!(library.poll_note(&original).unwrap().is_none());
    assert!(
        library
            .edit_body_exact(&original, "не сохранять", false)
            .is_err()
    );
    fs::remove_file(other).unwrap();

    let nested = fixture.0.join("notes/новая");
    fs::create_dir(&nested).unwrap();
    let moved = nested.join("note.md");
    fs::rename(fixture.0.join(MONAD), &moved).unwrap();
    let current = library.poll_note(&original).unwrap().unwrap();
    assert_eq!(current.source(), original.source());
    assert!(library.poll_note(&current).unwrap().is_none());
    fs::write(&moved, current.source().replace("Monad laws", "Monad Laws")).unwrap();
    let changed = library.poll_note(&current).unwrap().unwrap();
    assert!(changed.body().contains("Monad Laws"));
    fs::copy(&moved, fixture.0.join(MONAD)).unwrap();
    assert!(matches!(
        library.poll_note(&current),
        Err(Error::Conflict { .. })
    ));
    assert!(
        library
            .edit_body_exact(&changed, "не сохранять", false)
            .is_err()
    );
    let copy = Fixture::golden();
    let copy = Library::open(&copy.0).unwrap();
    assert!(matches!(
        copy.poll_note(&original),
        Err(Error::Conflict { .. })
    ));
}
