//! Exercise the real writer in a separate test process. Only this test build
//! has barriers. No environment variable can stop a shipped application.
use crate::{Error, Library, domain::random_hex_id};
use std::{
    fs,
    os::unix::process::ExitStatusExt,
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};

pub(super) fn barrier(point: &str) {
    if std::env::var("MN_TEST_BARRIER").as_deref() == Ok(point) {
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
        "capture" => {
            library.capture("Предложение").unwrap();
        }
        "create" => {
            library.create_note("Новая", None, "Предложение").unwrap();
        }
        "recover" => (),
        _ => unreachable!(),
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

    fn kill(&self, action: &str, point: &str) {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "store::crash_tests::writer"])
            .env_clear()
            .env("MN_TEST_ACTION", action)
            .env("MN_TEST_BARRIER", point)
            .current_dir(&self.0)
            .spawn()
            .unwrap();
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
