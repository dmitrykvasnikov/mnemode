use super::*;
use crate::{Library, domain::random_hex_id};
use std::fs;

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("mnemode-index-{}", random_hex_id().unwrap()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn an_interrupted_rebuild_keeps_the_published_cache() {
    let root = Temp::new();
    let library_path = root.0.join("library");
    let library = Library::create(&library_path).unwrap();
    let cache = Directory::open(&root.0).unwrap().mkdir("cache").unwrap();
    let note = library.capture("Первая запись").unwrap();
    let path = library_path.join(note.relative_path());
    let sources = Sources::open(&library_path, false, || Ok(())).unwrap();

    {
        let staged = Staged::new(&cache).unwrap();
        let db = staged.open(library.id()).unwrap();
        let (snapshot, _) = populate(
            &sources,
            &db,
            &mut |_| true,
            &mut read_snapshot(Query::Phrase("первая запись")),
        )
        .unwrap()
        .unwrap();
        assert_eq!(snapshot.notes.len(), 1);
        drop(db);
        staged.publish().unwrap();
    }
    let published = cache.path.join("current/index.sqlite");
    let previous = fs::read(&published).unwrap();

    {
        let staged = Staged::new(&cache).unwrap();
        let db = staged.open(library.id()).unwrap();
        let mut edited = false;
        let result = populate(
            &sources,
            &db,
            &mut |progress| {
                if progress.phase == Phase::Verify && progress.files == 0 && !edited {
                    fs::write(&path, note.source().replace("Первая", "Вторая")).unwrap();
                    edited = true;
                }
                true
            },
            &mut read_snapshot(Query::All),
        );
        assert!(
            result.unwrap().is_none(),
            "must retry after an external edit"
        );
        assert!(edited);
    }
    assert_eq!(fs::read(&published).unwrap(), previous);

    {
        let staged = Staged::new(&cache).unwrap();
        let db = staged.open(library.id()).unwrap();
        let result = populate(
            &sources,
            &db,
            &mut |progress| progress.phase != Phase::Verify,
            &mut read_snapshot(Query::All),
        );
        assert!(matches!(result, Err(Error::Cancelled)));
    }
    assert_eq!(fs::read(&published).unwrap(), previous);
    assert_eq!(cache.entries().unwrap().len(), 1);
}

#[test]
fn note_property_backlinks_reconcile_after_a_companion_only_edit() {
    let root = Temp::new();
    let library_path = root.0.join("library");
    let library = Library::create(&library_path).unwrap();
    let target = library.inbox().unwrap();
    let ordinary = library.create_note("История", None, "Проза").unwrap();
    let template = library
        .create_note("Шаблон", Some("/Templates"), "Заготовка")
        .unwrap();
    for note in [&ordinary, &template] {
        let source = note.source().replacen(
            "\n---\n",
            &format!(
                "\nproperties:\n  связь: {:?}\n  связи: [{:?}, {:?}, \"m1s2s3g4\"]\n---\n",
                target.id(),
                target.id(),
                target.id()
            ),
            1,
        );
        fs::write(library_path.join(note.relative_path()), source).unwrap();
    }
    let cache = Directory::open(&root.0).unwrap().mkdir("cache").unwrap();
    let staged = Staged::new(&cache).unwrap();
    let db = staged.open(library.id()).unwrap();
    let load = |health| {
        let sources = Sources::open(&library_path, false, || Ok(())).unwrap();
        let (mut snapshot, _) =
            populate(&sources, &db, &mut |_| true, &mut read_snapshot(Query::All))
                .unwrap()
                .unwrap();
        if health {
            diagnostics(&sources, &mut snapshot);
        }
        snapshot
    };
    let initial = load(false);
    assert_eq!(initial.property_backlinks(target.id()).count(), 0);
    assert!(
        initial
            .report
            .issues
            .iter()
            .any(|issue| issue.detail.contains("no library field definition"))
    );
    library
        .define_property("связь", "note".parse().unwrap())
        .unwrap();
    library
        .define_property("связи", "list<note>".parse().unwrap())
        .unwrap();
    let indexed = load(true);
    assert_eq!(
        indexed
            .property_backlinks(target.id())
            .map(|(note, name)| (note.data.id.as_str(), name))
            .collect::<Vec<_>>(),
        [(ordinary.id(), "связи"), (ordinary.id(), "связь")]
    );
    assert!(
        indexed
            .report
            .issues
            .iter()
            .any(|issue| issue.detail.contains("unresolved note reference m1s2s3g4"))
    );
    let old = initial
        .notes
        .iter()
        .find(|note| note.data.id == ordinary.id())
        .unwrap();
    let new = indexed
        .notes
        .iter()
        .find(|note| note.data.id == ordinary.id())
        .unwrap();
    assert_eq!(new.digest, old.digest);
    assert_eq!(new.data.property_references().count(), 4);
}
