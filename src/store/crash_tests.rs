//! Exercise the real writer in a separate test process. Only this test build
//! has barriers. No environment variable can stop a shipped application.
use crate::{BranchEdit, Error, Library, NoteEdit, TagAction, TrashAction, domain::random_hex_id};
use std::{
    fs,
    os::unix::process::ExitStatusExt,
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};

pub(super) fn barrier(point: &str) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static HITS: AtomicUsize = AtomicUsize::new(0);
    let Ok(target) = std::env::var("MN_TEST_BARRIER") else {
        return;
    };
    let (stage, ordinal) = target.split_once(':').unwrap_or((&target, "1"));
    if stage == point
        && HITS.fetch_add(1, Ordering::Relaxed) + 1 == ordinal.parse::<usize>().unwrap()
    {
        fs::write("ready", point).unwrap();
        loop {
            std::thread::park();
        }
    }
}

#[test]
fn writer() {
    if std::env::var_os("MN_TEST_BARRIER").is_none() {
        return;
    }
    let library = Library::open("library").unwrap();
    match std::env::var("MN_TEST_ACTION").unwrap().as_str() {
        "backup" | "restore-backup" => {
            library.save_scratch("", "Приватная запись").unwrap();
            library.backup(std::path::Path::new("archive")).unwrap();
            if std::env::var("MN_TEST_ACTION").unwrap() == "restore-backup" {
                crate::restore_backup(
                    std::path::Path::new("archive"),
                    std::path::Path::new("copy"),
                )
                .unwrap();
            }
        }
        "import-tree" => {
            let source = std::path::Path::new("source");
            let options = crate::ImportOptions {
                assets: ["файл.bin".into()].into(),
                ..Default::default()
            };
            let preview = library.preview_import(source, &options).unwrap();
            library
                .apply_import(source, &options, &preview.expected)
                .unwrap();
        }
        "detach" => {
            library
                .detach_attachment(&library.inbox().unwrap(), 1)
                .unwrap();
        }
        "purge-file" | "restore-file" => {
            let key = &library.attachment_trash().unwrap()[0].sha256;
            if std::env::var("MN_TEST_ACTION").unwrap() == "purge-file" {
                let action = crate::AttachmentAction::Purge(key);
                let preview = library.preview_attachment(action).unwrap();
                library
                    .apply_attachment(action, &preview.expected, None)
                    .unwrap();
            } else {
                library
                    .restore_attachment(&library.inbox().unwrap(), key, Some("Копия"))
                    .unwrap();
            }
        }
        "attach" => {
            library
                .add_attachment(
                    &library.inbox().unwrap(),
                    crate::AttachmentInput::Import(std::path::Path::new("файл.bin")),
                    None,
                    None,
                )
                .unwrap();
        }
        "capture" => {
            library.capture("Предложение").unwrap();
        }
        "create" => {
            library.create_note("Новая", None, "Предложение").unwrap();
        }
        "group" => {
            let notes = library.list_notes().unwrap();
            let edits = notes
                .iter()
                .zip(["Один", "Два", "Три"])
                .map(|(note, body)| {
                    (
                        note,
                        NoteEdit {
                            title: None,
                            body: Some(body),
                        },
                    )
                })
                .collect::<Vec<_>>();
            library.edit_notes(&edits).unwrap();
        }
        "idle" => {
            library.autosave(&library.inbox().unwrap(), "Два").unwrap();
        }
        "refile" => {
            let edit = BranchEdit::Delete {
                refile_to: Some("/Inbox"),
            };
            let preview = library.preview_branch("/Ветка", edit, &[]).unwrap();
            library
                .apply_branch("/Ветка", edit, &[], &preview.expected)
                .unwrap();
        }
        "merge-tags" => {
            let preview = library
                .preview_tag(TagAction::Merge, "Старая", "Новая")
                .unwrap();
            library
                .apply_tag(TagAction::Merge, "Старая", "Новая", &preview.expected)
                .unwrap();
        }
        "trash" => {
            let note = library
                .list_notes()
                .unwrap()
                .into_iter()
                .find(|note| note.title() == "Обзор")
                .unwrap();
            let action = TrashAction::Move(note.id());
            let preview = library.preview_trash(action).unwrap();
            library
                .apply_trash(action, &preview.expected, None)
                .unwrap();
        }
        "restore" => {
            let notes = library.trashed_notes().unwrap();
            library
                .restore_trashed(&notes[0].id, Some("/Inbox"), Some("Восстановлена"))
                .unwrap();
        }
        "purge" => {
            let action = TrashAction::Purge(None);
            let preview = library.preview_trash(action).unwrap();
            library
                .apply_trash(action, &preview.expected, None)
                .unwrap();
        }
        "transfer" => {
            let source = library.inbox().unwrap();
            let dest = library
                .list_notes()
                .unwrap()
                .into_iter()
                .find(|n| n.title() == "Workshop")
                .unwrap();
            let action = crate::Transfer::Refile {
                section: source.body_range().start,
                destination: dest.id().into(),
                under: Some(dest.body_range().start),
                link: true,
            };
            let preview = library.preview_transfer(source.id(), &action).unwrap();
            library
                .apply_transfer(source.id(), &action, &preview.expected)
                .unwrap();
        }
        "withdraw" => {
            library
                .undo_revision(&library.revisions().unwrap()[0].operation)
                .unwrap();
        }
        "merge-notes" => {
            let choices = crate::MergeChoices {
                overview: crate::MergeOverview::Set,
                ..Default::default()
            };
            let preview = library.preview_merge("A", "B", &choices).unwrap();
            library
                .apply_merge("A", "B", &choices, &preview.expected)
                .unwrap();
        }
        "recover" => (),
        _ => unreachable!(),
    }
}

#[test]
fn interrupted_merge_recovers_the_active_and_trash_paths_together() {
    for (point, committed) in [
        ("published:3", false),
        ("published:4", false),
        ("history", false),
        ("marked", true),
    ] {
        let (fixture, library) = Fixture::three();
        let root = fixture.0.join("library");
        let notes = library.list_notes().unwrap();
        let a = notes.iter().find(|note| note.title() == "A").unwrap();
        let b = notes.iter().find(|note| note.title() == "B").unwrap();
        let incoming = format!("[[{}|ссылка]]", a.id());
        library.capture(&incoming).unwrap();
        let inbox = library.inbox().unwrap();
        let companion = fs::read(root.join("library.json")).unwrap();
        let trash = root.join(format!("trash/notes/{}.md", a.id()));
        fixture.kill("merge-notes", point);
        if point == "published:4" {
            fixture.kill("recover", "selected:3");
        }
        for _ in 0..2 {
            let recovered = Library::open(&root).unwrap();
            if committed {
                assert_eq!(fs::read(&trash).unwrap(), a.source().as_bytes());
                assert!(!root.join(a.relative_path()).exists());
                assert_eq!(
                    recovered.read_note(b.id()).unwrap().body(),
                    "Конец\n\nНачало"
                );
                assert!(
                    recovered
                        .inbox()
                        .unwrap()
                        .body()
                        .contains(&format!("[[{}|ссылка]]", b.id()))
                );
                assert_eq!(
                    recovered.tree(Some("/Inbox")).unwrap()[0]
                        .overview
                        .as_deref(),
                    Some(b.id())
                );
            } else {
                assert!(!trash.exists());
                assert_eq!(recovered.read_note(a.id()).unwrap().source(), a.source());
                assert_eq!(recovered.read_note(b.id()).unwrap().source(), b.source());
                assert_eq!(recovered.inbox().unwrap().source(), inbox.source());
                assert_eq!(fs::read(root.join("library.json")).unwrap(), companion);
            }
        }
        if committed {
            fixture.kill("withdraw", "published:4");
            let recovered = Library::open(&root).unwrap();
            assert!(trash.exists());
            let history = recovered.revisions().unwrap();
            recovered.undo_revision(&history[0].operation).unwrap();
            assert!(!trash.exists());
            assert_eq!(recovered.read_note(a.id()).unwrap().source(), a.source());
            assert_eq!(recovered.read_note(b.id()).unwrap().source(), b.source());
            assert_eq!(recovered.inbox().unwrap().source(), inbox.source());
            assert_eq!(fs::read(root.join("library.json")).unwrap(), companion);
        }
    }
}

#[test]
fn interrupted_tag_merge_recovers_the_group_and_keeps_body_bytes() {
    for (point, committed) in [("published:1", false), ("committed", true)] {
        let (fixture, library) = Fixture::three();
        let notes: Vec<_> = library
            .list_notes()
            .unwrap()
            .into_iter()
            .map(|note| library.add_tag(&note, "Старая").unwrap())
            .collect();
        let mut notes = notes.into_iter();
        let first = library.add_tag(&notes.next().unwrap(), "Новая").unwrap();
        let originals: Vec<_> = std::iter::once(first).chain(notes).collect();
        let before = library.revisions().unwrap().len();
        fixture.kill("merge-tags", point);
        for _ in 0..2 {
            let recovered = Library::open(fixture.0.join("library")).unwrap();
            assert_eq!(
                recovered.revisions().unwrap().len(),
                before + usize::from(committed)
            );
            for original in &originals {
                let note = recovered.read_note(original.id()).unwrap();
                assert_eq!(note.body(), original.body());
                if committed {
                    let metadata = recovered.inspect_metadata(note.id(), 200).unwrap().metadata;
                    assert_eq!(metadata.tags, ["Новая"]);
                } else {
                    assert_eq!(note.source(), original.source());
                }
            }
        }
    }
}

#[test]
fn interrupted_refile_recovers_notes_companion_and_revision_together() {
    for (point, committed) in [
        ("published:1", false),
        ("published:2", false),
        ("committed", true),
    ] {
        let fixture = Fixture::new();
        let root = fixture.0.join("library");
        let library = Library::open(&root).unwrap();
        let branch = library.create_folder("/", "Ветка").unwrap();
        let original = library
            .create_note("Обзор", Some(&branch), "Кириллица")
            .unwrap();
        library.set_overview(&branch, Some(original.id())).unwrap();
        let old_companion = fs::read(root.join("library.json")).unwrap();
        let original_revisions = library.revisions().unwrap().len();
        fixture.kill("refile", point);
        if point == "published:2" {
            fixture.kill("recover", "selected");
        }
        for _ in 0..2 {
            let recovered = Library::open(&root).unwrap();
            let note = recovered.read_note(original.id()).unwrap();
            assert_eq!(note.body(), original.body());
            assert_eq!(note.relative_path(), original.relative_path());
            let actual = fs::read(root.join("library.json")).unwrap();
            assert_eq!(actual == old_companion, !committed);
            assert_eq!(
                recovered.revisions().unwrap().len(),
                original_revisions + usize::from(committed)
            );
            if committed {
                assert!(matches!(
                    recovered.tree(Some("/Ветка")),
                    Err(Error::Missing { .. })
                ));
                assert_eq!(note.folder(), recovered.inbox().unwrap().folder());
            } else {
                assert_eq!(note.source(), original.source());
                assert_eq!(
                    recovered.tree(Some("/Ветка")).unwrap()[0]
                        .overview
                        .as_deref(),
                    Some(note.id())
                );
            }
        }
    }
}

#[test]
fn interrupted_note_lifecycle_recovers_files_roles_and_retired_ids() {
    for (action, stage, committed) in [
        ("trash", "staged", false),
        ("trash", "published:2", false),
        ("trash", "committed", true),
        ("restore", "published:2", false),
        ("restore", "committed", true),
        ("purge", "published:2", false),
        ("purge", "reclaimed", true),
    ] {
        let fixture = Fixture::new();
        let root = fixture.0.join("library");
        let library = Library::open(&root).unwrap();
        let home = library.create_folder("/", "Ветка").unwrap();
        let note = library
            .create_note("Обзор", Some(&home), "Первый текст")
            .unwrap();
        library.set_overview(&home, Some(note.id())).unwrap();
        let trash = root.join(format!("trash/notes/{}.md", note.id()));
        if action != "trash" {
            let move_note = TrashAction::Move(note.id());
            let before = library.preview_trash(move_note).unwrap();
            library
                .apply_trash(move_note, &before.expected, None)
                .unwrap();
        }
        fixture.kill(action, stage);
        if stage == "published:2" {
            fixture.kill("recover", "selected");
        }
        for _ in 0..2 {
            let recovered = Library::open(&root).unwrap();
            let active = (action == "trash" && !committed) || (action == "restore" && committed);
            let retired = action == "purge" && committed;
            let companion: serde_json::Value =
                serde_json::from_slice(&fs::read(root.join("library.json")).unwrap()).unwrap();
            assert_eq!(
                companion["retired_notes"]
                    .as_array()
                    .unwrap()
                    .contains(&serde_json::json!(note.id())),
                retired
            );
            let branch = &recovered.tree(Some("/Ветка")).unwrap()[0];
            assert_eq!(
                branch.overview.as_deref(),
                (action == "trash" && !committed).then_some(note.id())
            );
            if active {
                let current = recovered.read_note(note.id()).unwrap();
                assert_eq!(current.body(), note.body());
                if action == "restore" {
                    assert_eq!(current.title(), "Восстановлена");
                    assert_eq!(current.folder(), recovered.inbox().unwrap().folder());
                } else {
                    assert_eq!(current.source(), note.source());
                }
            } else {
                assert!(matches!(
                    recovered.read_note(note.id()),
                    Err(Error::Missing { .. })
                ));
            }
            if active || retired {
                assert!(!trash.exists());
            } else {
                assert_eq!(fs::read(&trash).unwrap(), note.source().as_bytes());
            }
            assert!(
                fs::read_dir(root.join(".mnemode/transactions"))
                    .unwrap()
                    .next()
                    .is_none()
            );
        }
    }
}

#[test]
fn lifecycle_recovery_stops_when_a_displaced_file_changes() {
    let fixture = Fixture::new();
    let root = fixture.0.join("library");
    let library = Library::open(&root).unwrap();
    let note = library
        .create_note("Обзор", None, "Исходный текст")
        .unwrap();
    fixture.kill("trash", "published:1");
    let journal = fixture.journal();
    let operation = journal.file_name().unwrap().to_str().unwrap();
    let retained = root.join(format!("notes/.mn-{operation}-0.old"));
    fs::write(&retained, "Независимая запись").unwrap();
    for _ in 0..2 {
        assert!(matches!(Library::open(&root), Err(Error::Conflict { .. })));
        assert_eq!(fs::read_to_string(&retained).unwrap(), "Независимая запись");
        assert!(!root.join(note.relative_path()).exists());
        assert!(journal.exists());
    }
}

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("mn-crash-{}", random_hex_id().unwrap()));
        fs::create_dir(&root).unwrap();
        Library::create(root.join("library")).unwrap();
        Self(root)
    }

    fn three() -> (Self, Library) {
        let fixture = Self::new();
        let library = Library::open(fixture.0.join("library")).unwrap();
        library.create_note("A", None, "Начало").unwrap();
        library.create_note("B", None, "Конец").unwrap();
        (fixture, library)
    }

    fn process(&self, action: &str, point: &str) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", "store::crash_tests::writer"])
            .env_clear()
            .env("HOME", &self.0)
            .env("MN_TEST_ACTION", action)
            .env("MN_TEST_BARRIER", point)
            .current_dir(&self.0);
        command
    }

    fn kill(&self, action: &str, point: &str) {
        let mut child = self.process(action, point).spawn().unwrap();
        let ready = self.0.join("ready");
        let deadline = Instant::now() + Duration::from_secs(8);
        while !ready.exists() {
            if let Some(result) = child.try_wait().unwrap() {
                panic!("writer exited {result} without stopping at {point}");
            }
            if Instant::now() >= deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("timed out waiting for {point}");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        child.kill().unwrap();
        assert_eq!(child.wait().unwrap().signal(), Some(9));
        fs::remove_file(ready).unwrap();
    }

    fn journal(&self) -> PathBuf {
        fs::read_dir(self.0.join("library/.mnemode/transactions"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn interrupted_attachment_publishes_bytes_before_its_reference_and_retries_once() {
    use crate::{AttachmentInput, AttachmentTarget, domain::checksum};

    for (point, committed) in [
        ("attachment-ready", false),
        ("published", false),
        ("committed", true),
    ] {
        let fixture = Fixture::new();
        let root = fixture.0.join("library");
        let source = fixture.0.join("файл.bin");
        let bytes = b"attachment\x00\xff";
        fs::write(&source, bytes).unwrap();
        fixture.kill("attach", point);
        for _ in 0..2 {
            let recovered = Library::open(&root).unwrap();
            assert_eq!(
                recovered.inbox().unwrap().attachments().len(),
                usize::from(committed)
            );
            assert_eq!(
                fs::read(root.join("files").join(checksum(bytes))).unwrap(),
                bytes
            );
        }
        let library = Library::open(&root).unwrap();
        for _ in 0..2 {
            let note = library
                .add_attachment(
                    &library.inbox().unwrap(),
                    AttachmentInput::Import(&source),
                    None,
                    None,
                )
                .unwrap();
            let [Ok(attachment)] = note.attachments() else {
                panic!("expected one reference")
            };
            assert!(
                matches!(&attachment.target, AttachmentTarget::Managed { sha256, .. } if sha256 == &checksum(bytes))
            );
        }
        assert_eq!(fs::read_dir(root.join("files")).unwrap().count(), 1);
        assert_eq!(fs::read(&source).unwrap(), bytes);
    }
}

#[test]
fn killed_capture_recovers_both_exact_images_without_replay() {
    for point in ["staged", "prepared", "exchanged", "published", "committed"] {
        let fixture = Fixture::new();
        let root = fixture.0.join("library");
        let library = Library::open(&root).unwrap();
        let original = library.inbox().unwrap();
        fixture.kill("capture", point);
        let objects = fixture.journal().join("objects");
        let proposed = fs::read_dir(objects)
            .unwrap()
            .map(|e| fs::read(e.unwrap().path()).unwrap())
            .find(|bytes| bytes.ends_with("Предложение".as_bytes()))
            .unwrap();
        let before = original.source().as_bytes();
        let (live, other) = if point == "committed" {
            (proposed.as_slice(), before)
        } else {
            (before, proposed.as_slice())
        };
        if point == "published" {
            fixture.kill("recover", "restored");
        }
        // A running reader also has to recover before returning a snapshot.
        assert_eq!(library.inbox().unwrap().source().as_bytes(), live);
        for _ in 0..2 {
            let reopened = Library::open(&root).unwrap();
            assert_eq!(reopened.inbox().unwrap().source().as_bytes(), live);
            let retained: Vec<_> = fs::read_dir(root.join("notes"))
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| p.extension().unwrap() == "old")
                .collect();
            assert_eq!(retained.len(), 1);
            assert_eq!(fs::read(&retained[0]).unwrap(), other);
            assert!(
                fs::read_dir(root.join(".mnemode/transactions"))
                    .unwrap()
                    .next()
                    .is_none()
            );
        }
    }
}

#[test]
fn killed_creation_restores_absence_or_keeps_committed_note() {
    for point in ["prepared", "published", "committed"] {
        let fixture = Fixture::new();
        fixture.kill("create", point);
        for _ in 0..2 {
            let library = Library::open(fixture.0.join("library")).unwrap();
            let notes = library.list_notes().unwrap();
            assert_eq!(notes.len(), if point == "committed" { 2 } else { 1 });
            assert!(
                fs::read_dir(fixture.0.join("library/notes"))
                    .unwrap()
                    .any(|e| fs::read(e.unwrap().path())
                        .unwrap()
                        .ends_with("Предложение".as_bytes()))
            );
        }
    }
}

#[test]
fn uncertain_recovery_preserves_live_and_displaced_bytes() {
    for damage in ["external", "slot", "marker", "object", "path", "missing"] {
        let fixture = Fixture::new();
        let root = fixture.0.join("library");
        let library = Library::open(&root).unwrap();
        let note = root.join(library.inbox().unwrap().relative_path());
        fixture.kill("capture", "published");
        let journal = fixture.journal();
        let slot = fs::read_dir(root.join("notes"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p != &note)
            .unwrap();
        match damage {
            "external" => fs::write(&note, "Третья версия").unwrap(),
            "slot" => fs::write(&slot, "Поздняя запись").unwrap(),
            "marker" => fs::write(journal.join("committed"), "bad").unwrap(),
            "object" => fs::write(
                fs::read_dir(journal.join("objects"))
                    .unwrap()
                    .next()
                    .unwrap()
                    .unwrap()
                    .path(),
                "bad",
            )
            .unwrap(),
            "path" => {
                let plan = journal.join("prepared.json");
                let text = fs::read_to_string(&plan).unwrap();
                fs::write(plan, text.replace("notes/", "notes/../notes/")).unwrap();
            }
            "missing" => fs::remove_file(&slot).unwrap(),
            _ => unreachable!(),
        }
        let bytes = (fs::read(&note).unwrap(), fs::read(&slot).ok());
        for _ in 0..2 {
            assert!(
                matches!(library.capture("Ещё"), Err(Error::Conflict { .. })),
                "{damage}"
            );
            assert!(journal.exists());
            assert_eq!((fs::read(&note).unwrap(), fs::read(&slot).ok()), bytes);
        }
    }
}

fn check_group(stage: &str, recovery: Option<&str>, forward: bool) {
    let (fixture, reader) = Fixture::three();
    let root = fixture.0.join("library");
    let original = reader.list_notes().unwrap();
    let previous: Vec<_> = reader
        .revisions()
        .unwrap()
        .into_iter()
        .map(|g| g.operation)
        .collect();
    fixture.kill("group", stage);
    let committed = matches!(stage, "marked" | "committed" | "retired");
    if forward {
        // Model a committed plan with known opposite pairs still on disk.
        // Recreate both legal slot permutations, including history.
        let journal = fixture.journal();
        let operation = journal.file_name().unwrap().to_str().unwrap();
        let notes = super::Directory::open(&root.join("notes")).unwrap();
        for (i, note) in original.iter().enumerate() {
            notes
                .swap(
                    note.relative_path().file_name().unwrap(),
                    format!(".mn-{operation}-{i}.old").as_ref(),
                )
                .unwrap();
        }
        fs::rename(
            root.join("history").join(operation),
            journal.join("revision"),
        )
        .unwrap();
    }
    if let Some(point) = recovery {
        fixture.kill("recover", point);
    }
    // A long-lived reader must recover too. Compare exact sources, the
    // complete previous history and the membership of the one new group.
    let mut snapshot = None;
    for attempt in 0..3 {
        let reopened;
        let library = if attempt == 0 {
            &reader
        } else {
            reopened = Library::open(&root).unwrap();
            &reopened
        };
        let live = library.list_notes().unwrap();
        let mut groups = library.revisions().unwrap();
        assert_eq!(
            groups.len(),
            previous.len() + usize::from(committed),
            "{stage}"
        );
        let mut expected = original
            .iter()
            .map(|n| n.source().to_owned())
            .collect::<Vec<_>>();
        if committed {
            let group = groups.remove(0);
            let preview = library.preview_revision(&group.operation).unwrap();
            assert_eq!(preview.entries.len(), 3);
            for (i, entry) in preview.entries.iter().enumerate() {
                assert_eq!(
                    entry.before.as_ref().unwrap().source(),
                    original[i].source()
                );
                assert_eq!(entry.after.body(), ["Один", "Два", "Три"][i]);
                expected[i] = entry.after.source().to_owned();
            }
        }
        assert_eq!(
            groups.into_iter().map(|g| g.operation).collect::<Vec<_>>(),
            previous
        );
        let sources = live
            .iter()
            .map(|n| n.source().to_owned())
            .collect::<Vec<_>>();
        assert_eq!(sources, expected, "{stage}/{recovery:?}");
        assert_eq!(&sources, snapshot.get_or_insert(sources.clone()));
        assert!(
            fs::read_dir(root.join(".mnemode/transactions"))
                .unwrap()
                .next()
                .is_none()
        );
    }
}

#[test]
fn three_documents_and_revision_survive_each_publication_boundary() {
    for point in [
        "building",
        "staged",
        "history",
        "marker",
        "marked",
        "committed",
        "retired",
    ] {
        check_group(point, None, false);
    }
    for stage in [
        "staging",
        "prepared",
        "swapped",
        "exchanged",
        "retaining",
        "published",
    ] {
        for ordinal in 1..=3 {
            check_group(&format!("{stage}:{ordinal}"), None, false);
        }
    }
}

#[test]
fn interrupted_group_recovery_resumes_in_both_directions() {
    for (stage, forward) in [("history", false), ("committed", true)] {
        for point in [
            "classified",
            "restored:1",
            "restored:2",
            "restored:3",
            "selected:1",
            "selected:2",
            "selected:3",
            "recovered-history",
            "retired",
        ] {
            check_group(stage, Some(point), forward);
        }
    }
}

#[test]
fn damaged_last_member_or_history_blocks_every_recovery_write() {
    for damage in ["third", "slot", "history", "duplicate", "omitted", "link"] {
        let (fixture, library) = Fixture::three();
        let root = fixture.0.join("library");
        let notes = library.list_notes().unwrap();
        fixture.kill("group", "history");
        let journal = fixture.journal();
        let operation = journal.file_name().unwrap().to_str().unwrap();
        let plan = journal.join("prepared.json");
        let manifest = root.join("history").join(operation).join("revision.json");
        let slot = root.join(format!("notes/.mn-{operation}-2.old"));
        let last = root.join(notes[2].relative_path());
        match damage {
            "third" => fs::write(&last, "Другая версия").unwrap(),
            "slot" => fs::write(&slot, "Запоздавшая правка").unwrap(),
            "link" => {
                fs::remove_file(&slot).unwrap();
                std::os::unix::fs::symlink(&last, &slot).unwrap();
            }
            "history" => fs::write(&manifest, "{}").unwrap(),
            "duplicate" | "omitted" => {
                let mut value: serde_json::Value =
                    serde_json::from_slice(&fs::read(&plan).unwrap()).unwrap();
                if damage == "duplicate" {
                    value["changes"][2]["path"] = value["changes"][1]["path"].clone();
                } else {
                    value["changes"].as_array_mut().unwrap().remove(2);
                }
                fs::write(&plan, value.to_string()).unwrap();
            }
            _ => unreachable!(),
        }
        let evidence = || {
            let mut paths = notes
                .iter()
                .map(|n| root.join(n.relative_path()))
                .collect::<Vec<_>>();
            paths.extend((0..3).map(|i| root.join(format!("notes/.mn-{operation}-{i}.old"))));
            paths.extend([manifest.clone(), plan.clone()]);
            paths
                .into_iter()
                .map(|p| fs::read(p).unwrap())
                .collect::<Vec<_>>()
        };
        let before = evidence();
        for _ in 0..2 {
            assert!(
                matches!(library.revision_pins(), Err(Error::Conflict { .. })),
                "{damage}"
            );
            assert_eq!(before, evidence(), "{damage}");
        }
    }
}

#[test]
fn interrupted_coalescing_preserves_immediate_and_original_bases() {
    for (stage, expected) in [
        ("history", "Один"),
        ("committed", "Два"),
        ("retired", "Два"),
    ] {
        let fixture = Fixture::new();
        let library = Library::open(fixture.0.join("library")).unwrap();
        let base = library.inbox().unwrap();
        library.autosave(&base, "Один").unwrap();
        fixture.kill("idle", stage);
        for _ in 0..2 {
            assert_eq!(library.inbox().unwrap().body(), expected);
            assert_eq!(library.revisions().unwrap().len(), 1, "{stage}");
            let op = &library.revisions().unwrap()[0].operation;
            let group = library.preview_revision(op).unwrap();
            assert_eq!(
                group.entries[0].before.as_ref().unwrap().source(),
                base.source()
            );
            assert_eq!(group.entries[0].after.body(), expected);
        }
    }
}

#[test]
fn linked_section_transfer_survives_kills_on_both_sides_of_commit() {
    for point in [
        "published:1",
        "published:2",
        "published:3",
        "history",
        "marker",
        "committed",
    ] {
        let fixture = Fixture::new();
        let root = fixture.0.join("library");
        let library = Library::open(&root).unwrap();
        let src = library
            .edit_body_exact(
                &library.inbox().unwrap(),
                "# Monad laws {#b2d8}\nЗаконы\n## Detail {#c123}\n",
                false,
            )
            .unwrap();
        let dest = library
            .create_note("Workshop", None, "## Notes {#b2d8}\n")
            .unwrap();
        let other = library
            .create_note(
                "Study",
                None,
                &format!("[[{}#b2d8|законы]] [[{}#c123]]", src.id(), src.id()),
            )
            .unwrap();
        let count = library.revisions().unwrap().len();
        fixture.kill("transfer", point);
        if point == "published:2" {
            // Destination and source are live but Study is not. Interrupt
            // rollback too, after it has already put one file back.
            assert_ne!(
                fs::read_to_string(root.join(src.relative_path())).unwrap(),
                src.source()
            );
            assert_ne!(
                fs::read_to_string(root.join(dest.relative_path())).unwrap(),
                dest.source()
            );
            assert_eq!(
                fs::read_to_string(root.join(other.relative_path())).unwrap(),
                other.source()
            );
            fixture.kill("recover", "restored");
        }
        let committed = point == "committed";
        for _ in 0..2 {
            // Restart in a fresh process without a stop point. Verify journal
            // retirement before the parent's ordinary reads can recover it.
            let restart = fixture.process("recover", "").output().unwrap();
            assert!(restart.status.success(), "{restart:?}");
            assert!(
                fs::read_dir(root.join(".mnemode/transactions"))
                    .unwrap()
                    .next()
                    .is_none()
            );
            let reopened = Library::open(&root).unwrap();
            assert_eq!(
                reopened.revisions().unwrap().len(),
                count + usize::from(committed)
            );
            if committed {
                let note = reopened.read_note(dest.id()).unwrap();
                let anchor = &note.markdown().headings[1].anchor.as_ref().unwrap().id;
                assert_ne!(anchor, "b2d8");
                assert!(note.body().contains(&format!(
                    "### Monad laws {{#{anchor}}}\nЗаконы\n#### Detail {{#c123}}"
                )));
                assert_eq!(
                    reopened.inbox().unwrap().body(),
                    format!("[[{}#{anchor}]]\n", dest.id())
                );
                assert_eq!(
                    reopened.read_note(other.id()).unwrap().body(),
                    format!("[[{}#{anchor}|законы]] [[{}#c123]]", dest.id(), dest.id())
                );
            } else {
                for original in [&src, &dest, &other] {
                    assert_eq!(
                        reopened.read_note(original.id()).unwrap().source(),
                        original.source()
                    );
                }
            }
        }
        if committed {
            library
                .undo_revision(&library.revisions().unwrap()[0].operation)
                .unwrap();
            for original in [&src, &dest, &other] {
                assert_eq!(
                    library.read_note(original.id()).unwrap().source(),
                    original.source()
                );
            }
        }
    }
}

#[test]
fn interrupted_withdrawal_restores_the_extraction_or_its_exact_inverse() {
    for point in ["published:1", "published:3", "committed", "reclaimed"] {
        let fixture = Fixture::new();
        let root = fixture.0.join("library");
        let library = Library::open(&root).unwrap();
        let src = library
            .edit_body_exact(&library.inbox().unwrap(), "# Выводы\nтекст", false)
            .unwrap();
        let before = fs::read(root.join("library.json")).unwrap();
        let action = crate::Transfer::Extract {
            range: crate::TransferRange::Section(src.body_range().start),
            title: "Выводы".into(),
            folder: None,
            overview: true,
            link: true,
        };
        let p = library.preview_transfer(src.id(), &action).unwrap();
        library
            .apply_transfer(src.id(), &action, &p.expected)
            .unwrap();
        let after = fs::read(root.join("library.json")).unwrap();
        let count = library.revisions().unwrap().len();
        fixture.kill("withdraw", point);
        let committed = matches!(point, "committed" | "reclaimed");
        for _ in 0..2 {
            let reopened = Library::open(&root).unwrap();
            assert_eq!(
                reopened.revisions().unwrap().len(),
                count + usize::from(committed)
            );
            assert_eq!(
                &fs::read(root.join("library.json")).unwrap(),
                if committed { &before } else { &after }
            );
            if committed {
                assert_eq!(reopened.inbox().unwrap().source(), src.source());
                assert!(matches!(
                    reopened.read_note(&p.destination),
                    Err(Error::Missing { .. })
                ));
            } else {
                assert_eq!(
                    reopened.inbox().unwrap().body(),
                    p.source_link.as_deref().unwrap()
                );
                assert_eq!(
                    reopened.read_note(&p.destination).unwrap().body(),
                    src.body()
                );
            }
        }
    }
}

#[test]
fn interrupted_attachment_moves_recover_one_verified_copy_with_the_note_and_history() {
    use crate::{AttachmentInput, domain::checksum};
    for (action, point, committed) in [
        ("detach", "published", false),
        ("detach", "managed-moved", false),
        ("detach", "history", false),
        ("detach", "committed", true),
        ("attach", "managed-moved", false),
        ("attach", "marked", true),
        ("restore-file", "managed-moved", false),
        ("restore-file", "committed", true),
        ("purge-file", "managed-moved", false),
        ("purge-file", "marked", true),
        ("purge-file", "reclaimed", true),
        ("trash", "managed-moved", false),
        ("trash", "committed", true),
    ] {
        let fixture = Fixture::new();
        let root = fixture.0.join("library");
        let source = fixture.0.join("файл.bin");
        let bytes = b"\0\xfforiginal";
        fs::write(&source, bytes).unwrap();
        let key = checksum(bytes);
        let live = root.join("files").join(&key);
        let trash = root.join("trash/files").join(&key);
        let library = Library::open(&root)
            .unwrap()
            .with_revision_limit(1.try_into().unwrap());
        let target = if action == "trash" {
            library.create_note("Обзор", None, "Тело").unwrap()
        } else {
            library.inbox().unwrap()
        };
        let attached = library
            .add_attachment(&target, AttachmentInput::Import(&source), None, None)
            .unwrap();
        let starts_live = matches!(action, "detach" | "trash");
        if !starts_live {
            library.detach_attachment(&attached, 1).unwrap();
            if action == "purge-file" {
                library.capture("Другой текст").unwrap();
                assert!(library.revision_pins().unwrap().is_empty());
                assert_eq!(fs::read(&trash).unwrap(), bytes);
            }
        }
        let count = library.revisions().unwrap().len();
        fixture.kill(action, point);
        if point == "managed-moved" {
            fixture.kill("recover", "managed-moved");
        }
        let gone = action == "purge-file" && committed;
        let active = !gone && (starts_live != committed);
        for _ in 0..2 {
            let reopened = Library::open(&root).unwrap();
            assert_eq!(live.exists(), active, "{action} {point}");
            assert_eq!(trash.exists(), !active && !gone);
            if !gone {
                assert_eq!(
                    fs::read(if active { &live } else { &trash }).unwrap(),
                    bytes
                );
            }
            if action == "trash" && committed {
                assert_eq!(reopened.trashed_notes().unwrap()[0].id, target.id());
            } else {
                assert_eq!(
                    reopened.read_note(target.id()).unwrap().attachments().len(),
                    usize::from(active)
                );
            }
            let new_revision = committed && !matches!(action, "purge-file" | "trash");
            assert_eq!(
                reopened.revisions().unwrap().len(),
                count + usize::from(new_revision)
            );
            assert_eq!(fs::read(&source).unwrap(), bytes);
        }
    }
}

#[test]
fn damaged_attachment_stops_recovery_before_replacing_any_note() {
    let fixture = Fixture::new();
    let root = fixture.0.join("library");
    let library = Library::open(&root).unwrap();
    let source = fixture.0.join("файл.bin");
    fs::write(&source, b"original").unwrap();
    let note = library
        .add_attachment(
            &library.inbox().unwrap(),
            crate::AttachmentInput::Import(&source),
            None,
            None,
        )
        .unwrap();
    fixture.kill("detach", "managed-moved");
    let path = root.join(note.relative_path());
    let partial = fs::read(&path).unwrap();
    let key = crate::domain::checksum(b"original");
    let trash = root.join("trash/files").join(&key);
    fs::write(&trash, b"changed").unwrap();
    assert!(matches!(Library::open(&root), Err(Error::Conflict { .. })));
    assert_eq!(fs::read(&path).unwrap(), partial);
    assert_eq!(fs::read(&trash).unwrap(), b"changed");
    fs::write(&trash, b"original").unwrap();
    for _ in 0..2 {
        assert_eq!(
            Library::open(&root).unwrap().inbox().unwrap().source(),
            note.source()
        );
        assert_eq!(
            fs::read(root.join("files").join(&key)).unwrap(),
            b"original"
        );
    }
}

#[test]
fn incomplete_managed_plan_cannot_separate_file_and_note_recovery() {
    let fixture = Fixture::new();
    let root = fixture.0.join("library");
    let library = Library::open(&root).unwrap();
    let note = library
        .add_attachment(
            &library.inbox().unwrap(),
            crate::AttachmentInput::Bytes {
                name: "данные",
                bytes: b"original",
            },
            None,
            None,
        )
        .unwrap();
    fixture.kill("detach", "managed-moved");
    let journal = fixture.journal().join("prepared.json");
    let complete = fs::read(&journal).unwrap();
    let mut plan: serde_json::Value = serde_json::from_slice(&complete).unwrap();
    let changes = plan["changes"].as_array_mut().unwrap();
    changes.truncate(changes.len() - 2);
    fs::write(&journal, plan.to_string()).unwrap();
    let partial = fs::read(root.join(note.relative_path())).unwrap();
    assert!(matches!(Library::open(&root), Err(Error::Conflict { .. })));
    assert_eq!(fs::read(root.join(note.relative_path())).unwrap(), partial);
    fs::write(journal, complete).unwrap();
    assert_eq!(
        Library::open(&root).unwrap().inbox().unwrap().source(),
        note.source()
    );
    assert_eq!(
        fs::read(
            root.join("files")
                .join(crate::domain::checksum(b"original"))
        )
        .unwrap(),
        b"original"
    );
}

#[test]
fn interrupted_markdown_import_recovers_notes_folders_assets_and_history_as_one_group() {
    for (point, committed) in [
        ("building", false),
        ("published:1", false),
        ("managed-moved", false),
        ("history", false),
        ("marker", false),
        ("marked", true),
        ("committed", true),
    ] {
        let fixture = Fixture::new();
        let root = fixture.0.join("library");
        let source = fixture.0.join("source");
        fs::create_dir_all(source.join("Подборка")).unwrap();
        let source_note = source.join("Подборка/Начало.md");
        let original = "[[Подборка/Цель#Раздел|ссылка]]\n![файл](../файл.bin)\n";
        fs::write(&source_note, original).unwrap();
        fs::write(source.join("Подборка/Цель.md"), "# Раздел\nПодробности\n").unwrap();
        let bytes = b"\0\xfforiginal";
        fs::write(source.join("файл.bin"), bytes).unwrap();
        let file = root.join("files").join(crate::domain::checksum(bytes));
        let initial_companion = fs::read(root.join("library.json")).unwrap();
        fixture.kill("import-tree", point);
        if point == "managed-moved" {
            fs::write(&file, b"damaged").unwrap();
            let companion_before = fs::read(root.join("library.json")).unwrap();
            assert!(Library::open(&root).is_err());
            assert_eq!(
                fs::read(root.join("library.json")).unwrap(),
                companion_before
            );
            assert_eq!(fs::read(&file).unwrap(), b"damaged");
            fs::write(&file, bytes).unwrap();
            fixture.kill("recover", "managed-moved");
        }
        for _ in 0..2 {
            let library = Library::open(&root).unwrap();
            assert_eq!(
                library.list_notes().unwrap().len(),
                if committed { 3 } else { 1 },
                "{point}"
            );
            assert_eq!(library.revisions().unwrap().len(), usize::from(committed));
            assert_eq!(file.exists(), committed);
            assert_eq!(
                fs::read(root.join("library.json")).unwrap() != initial_companion,
                committed
            );
            assert!(
                fs::read_dir(root.join(".mnemode/transactions"))
                    .unwrap()
                    .next()
                    .is_none()
            );
            assert_eq!(fs::read(&source_note).unwrap(), original.as_bytes());
            assert_eq!(fs::read(source.join("файл.bin")).unwrap(), bytes);
            if committed {
                assert_eq!(fs::read(&file).unwrap(), bytes);
                let notes = library.list_notes().unwrap();
                let start = notes.iter().find(|n| n.title() == "Начало").unwrap();
                let target = notes.iter().find(|n| n.title() == "Цель").unwrap();
                assert!(
                    start
                        .body()
                        .contains(&format!("[[{}#i000|ссылка]]", target.id()))
                );
                assert!(target.body().contains("{#i000}"));
            }
        }
        if point == "building" {
            let report = crate::index::doctor(&root).unwrap();
            assert!(
                report
                    .issues
                    .iter()
                    .any(|issue| issue.path.to_string_lossy().ends_with(".building"))
            );
        }
        if !committed {
            let library = Library::open(&root).unwrap();
            let options = crate::ImportOptions {
                assets: ["файл.bin".into()].into(),
                ..Default::default()
            };
            let preview = library.preview_import(&source, &options).unwrap();
            let result = library
                .apply_import(&source, &options, &preview.expected)
                .unwrap();
            assert_eq!((result.notes, result.installed_assets), (2, 1));
        }
    }
}

#[test]
fn interrupted_backup_and_restore_never_expose_an_incomplete_copy() {
    for point in [
        "backup-payload",
        "restore-staged",
        "restore-published",
        "restore-bound",
    ] {
        let fixture = Fixture::new();
        let original = Library::open(fixture.0.join("library")).unwrap();
        let expected = original.capture("Запись").unwrap();
        let archive = fixture.0.join("archive");
        let copy = fixture.0.join("copy");
        if point == "backup-payload" {
            fixture.kill("backup", point);
            assert!(!archive.exists());
            let stage = fs::read_dir(&fixture.0)
                .unwrap()
                .map(|e| e.unwrap().path())
                .find(|p| {
                    p.file_name()
                        .unwrap()
                        .to_string_lossy()
                        .starts_with(".mn-backup-")
                })
                .unwrap();
            assert!(crate::verify_backup(&stage).is_err());
        } else {
            fixture.kill("restore-backup", point);
            crate::verify_backup(&archive).unwrap();
            match point {
                "restore-staged" => assert!(!copy.exists()),
                "restore-published" => {
                    for _ in 0..2 {
                        assert!(matches!(Library::open(&copy), Err(Error::Conflict { .. })));
                    }
                }
                _ => {
                    for _ in 0..2 {
                        let library = Library::open(&copy).unwrap();
                        assert_eq!(library.inbox().unwrap().source(), expected.source());
                        let state = fixture.0.join(".local/state/mnemode");
                        let mut keys = fs::read_dir(state.join("registry"))
                            .unwrap()
                            .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap())
                            .collect::<Vec<_>>();
                        keys.sort();
                        keys.dedup();
                        assert_eq!(keys.len(), 2);
                        for key in keys {
                            assert_eq!(
                                fs::read_to_string(state.join(key).join("scratch.md")).unwrap(),
                                "Приватная запись"
                            );
                        }
                    }
                }
            }
        }
        assert_eq!(original.inbox().unwrap().source(), expected.source());
    }
}

thread_local! {
    pub(super) static DISK_FULL_AT: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

#[test]
fn disk_full_during_preparation_and_after_group_publication() {
    for fail_at in ["prepared.json", "marker.tmp"] {
        let (fixture, library) = Fixture::three();
        let root = fixture.0.join("library");
        let originals = library.list_notes().unwrap();
        let history = || {
            library
                .revisions()
                .unwrap()
                .into_iter()
                .map(|g| g.operation)
                .collect::<Vec<_>>()
        };
        let previous = history();
        let edits = originals
            .iter()
            .map(|note| {
                (
                    note,
                    NoteEdit {
                        title: None,
                        body: Some("Новый текст"),
                    },
                )
            })
            .collect::<Vec<_>>();
        DISK_FULL_AT.set(Some(fail_at));
        let result = library.edit_notes(&edits);
        DISK_FULL_AT.set(None);
        let error = result.unwrap_err();
        assert!(error.is_io(std::io::ErrorKind::StorageFull));
        assert!(error.to_string().contains(fail_at));
        // Inspect before any ordinary open can start recovery.
        for note in &originals {
            let bytes = fs::read_to_string(root.join(note.relative_path())).unwrap();
            assert_eq!(bytes == note.source(), fail_at == "prepared.json");
        }
        if fail_at == "marker.tmp" {
            let journal = fixture.journal();
            assert!(!journal.join("committed").exists());
            assert_eq!(fs::read(journal.join(fail_at)).unwrap().len(), 32);
        }
        for _ in 0..2 {
            let reopened = Library::open(&root).unwrap();
            for note in &originals {
                assert_eq!(
                    reopened.read_note(note.id()).unwrap().source(),
                    note.source()
                );
            }
            assert_eq!(history(), previous);
        }
        library.edit_notes(&edits).unwrap();
        assert_eq!(history().len(), previous.len() + 1);
        assert!(
            library
                .list_notes()
                .unwrap()
                .iter()
                .all(|note| note.body() == "Новый текст")
        );
        assert!(error.to_string().contains("Free space"), "{error}");
    }
}

#[test]
fn late_external_write_through_open_handle_survives_two_restarts() {
    use std::io::Write;
    let fixture = Fixture::new();
    let root = fixture.0.join("library");
    let library = Library::open(&root).unwrap();
    let original = library.inbox().unwrap();
    let mut held = fs::OpenOptions::new()
        .append(true)
        .open(root.join(original.relative_path()))
        .unwrap();
    let saved = library.capture("Запись CLI").unwrap();
    held.write_all("Внешняя запись".as_bytes()).unwrap();
    held.sync_all().unwrap();
    drop(held);
    for _ in 0..2 {
        let reopened = Library::open(&root).unwrap();
        assert_eq!(reopened.inbox().unwrap().source(), saved.source());
        let retained = fs::read_dir(root.join("notes"))
            .unwrap()
            .map(|f| f.unwrap().path())
            .find(|path| path.extension().is_some_and(|ext| ext == "old"))
            .unwrap();
        assert_eq!(
            fs::read_to_string(retained).unwrap(),
            format!("{}Внешняя запись", original.source())
        );
        assert_eq!(reopened.revisions().unwrap().len(), 1);
    }
}
