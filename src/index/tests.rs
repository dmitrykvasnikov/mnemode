use super::*;
use crate::{Library, domain::random_hex_id};
use std::fs;

#[test]
fn an_interrupted_rebuild_keeps_the_published_cache() {
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    let root =
        Temp(std::env::temp_dir().join(format!("mnemode-index-{}", random_hex_id().unwrap())));
    fs::create_dir(&root.0).unwrap();
    let library_path = root.0.join("library");
    let library = Library::create(&library_path).unwrap();
    let cache = Directory::open(&root.0).unwrap().mkdir("cache").unwrap();
    let note = library.capture("Первая запись").unwrap();
    let path = library_path.join(note.relative_path());
    let sources = Sources::open(&library_path, false, || Ok(())).unwrap();

    {
        let staged = Staged::new(&cache).unwrap();
        let db = staged.open(library.id()).unwrap();
        let snapshot = populate(&sources, &db, Some("первая запись"), &mut |_| true)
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
        let result = populate(&sources, &db, None, &mut |progress| {
            if progress.phase == Phase::Verify && progress.files == 0 && !edited {
                fs::write(&path, note.source().replace("Первая", "Вторая")).unwrap();
                edited = true;
            }
            true
        });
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
        let result = populate(&sources, &db, None, &mut |progress| {
            progress.phase != Phase::Verify
        });
        assert!(matches!(result, Err(Error::Cancelled)));
    }
    assert_eq!(fs::read(&published).unwrap(), previous);
    assert_eq!(cache.entries().unwrap().len(), 1);
}
