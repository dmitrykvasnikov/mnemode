use super::{IndexedNote, NoteData, NoteKind, Projection, Record, projection::SearchText};
use crate::{
    Error,
    domain::random_hex_id,
    format::companion::Companion,
    store::{Directory, io_error},
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use rustix::fs::OFlags;
use std::{
    collections::{BTreeMap, HashSet},
    ffi::OsString,
    fs::File,
    io::{self, Read},
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};

const FILE: &str = "index.sqlite";
const CURRENT: &str = "current";
const SCHEMA: u32 = 8;

pub(super) fn lease(
    dir: &Directory,
    write: bool,
    mut check: impl FnMut() -> Result<(), Error>,
) -> Result<Option<File>, Error> {
    let flags = if write {
        OFlags::CREATE | OFlags::RDWR
    } else {
        OFlags::RDONLY
    };
    let (file, _) = match dir.open_regular("index.lock".as_ref(), flags) {
        Ok(pair) => pair,
        Err(error) if !write && error.is_io(io::ErrorKind::NotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    // Keep diagnostic connections out of the way of cache publication and
    // serialize the file header check with SQLite access in this process.
    super::wait_lock(&file, &dir.path.join("index.lock"), true, &mut check)?;
    Ok(Some(file))
}

pub(super) struct Db {
    path: PathBuf,
    pub conn: Connection,
}

impl Db {
    fn open(dir: &Directory, name: &str, write: bool) -> Result<Self, Error> {
        let (mut file, _) = dir.open_regular(name.as_ref(), OFlags::RDONLY)?;
        let path = dir.path.join(name);
        if !write {
            let mut header = [0; 20];
            file.read_exact(&mut header)
                .map_err(|error| io_error("read index header", &path, error))?;
            // A read-only WAL connection can still need to create shared state.
            if &header[..16] != b"SQLite format 3\0"
                || header[18..] != [1, 1]
                || dir.exists("index.sqlite-journal".as_ref())?
                || dir.exists("index.sqlite-wal".as_ref())?
                || dir.exists("index.sqlite-shm".as_ref())?
            {
                return Err(Error::invalid(
                    Some(&path),
                    "index needs recovery or rebuild",
                ));
            }
        }
        drop(file);
        let mode = if write {
            OpenFlags::SQLITE_OPEN_READ_WRITE
        } else {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        };
        let conn = Connection::open_with_flags(&path, mode | OpenFlags::SQLITE_OPEN_NOFOLLOW)
            .map_err(|error| database_error(&path, error))?;
        Ok(Self { path, conn })
    }

    pub fn existing(dir: &Directory, id: &str, write: bool) -> Result<Option<Self>, Error> {
        let Some(current) = dir.optional_child(CURRENT)? else {
            return Ok(None);
        };
        let current = current.check_private()?;
        let db = match Self::open(&current, FILE, write) {
            Ok(db) => db,
            Err(error) if error.is_io(io::ErrorKind::NotFound) => return Ok(None),
            Err(error) => return Err(error),
        };
        let version: u32 = db.result(
            db.conn
                .query_row("PRAGMA user_version", [], |row| row.get(0)),
        )?;
        if !(1..=SCHEMA).contains(&version) {
            return Err(Error::invalid(
                Some(&db.path),
                "incompatible index schema; run index rebuild",
            ));
        }
        let library: String = db.result(db.conn.query_row(
            "SELECT library FROM scope WHERE singleton = 1",
            [],
            |row| row.get(0),
        ))?;
        if library != id {
            return Err(Error::invalid(
                Some(&db.path),
                "index belongs to another library; run index rebuild",
            ));
        }
        // The format-v1 library is unchanged. Replace the old derived cache
        // through the normal staging and verification path on the next read.
        if version < SCHEMA {
            if write {
                return Ok(None);
            }
            return Err(Error::invalid(
                Some(&db.path),
                "index projection changed; refresh or rebuild",
            ));
        }
        // Check the virtual table even when there are no rows or no search query.
        db.result(db.conn.prepare("SELECT rowid FROM passages LIMIT 1"))?;
        Ok(Some(db))
    }

    pub fn result<T>(&self, result: rusqlite::Result<T>) -> Result<T, Error> {
        result.map_err(|error| database_error(&self.path, error))
    }

    pub fn check(&self) -> Result<(), Error> {
        let result: String = self.result(self.conn.query_row(
            "PRAGMA quick_check(1)",
            [],
            |row| row.get(0),
        ))?;
        if result == "ok" {
            Ok(())
        } else {
            Err(Error::invalid(
                Some(&self.path),
                "index integrity check failed; run index rebuild",
            ))
        }
    }

    pub fn initialize(&self, id: &str) -> Result<(), Error> {
        self.result(self.conn.execute_batch(
            "PRAGMA journal_mode = DELETE;
             CREATE TABLE scope (
                 singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
                 library TEXT NOT NULL,
                 companion TEXT NOT NULL,
                 catalog BLOB,
                 catalog_digest TEXT
             );
             CREATE TABLE sources (
                 path BLOB NOT NULL UNIQUE,
                 fingerprint TEXT NOT NULL,
                 projection TEXT NOT NULL
             );
             CREATE VIRTUAL TABLE passages USING fts5(title, body, words, tokenize='unicode61');",
        ))?;
        self.result(self.conn.pragma_update(None, "user_version", SCHEMA))?;
        self.result(self.conn.execute(
            "INSERT INTO scope (singleton, library, companion) VALUES (1, ?1, '')",
            [id],
        ))?;
        Ok(())
    }

    pub fn inventory(&self) -> Result<(String, BTreeMap<PathBuf, Record>), Error> {
        let companion = self.result(self.conn.query_row(
            "SELECT companion FROM scope WHERE singleton = 1",
            [],
            |row| row.get(0),
        ))?;
        let mut stmt = self.result(
            self.conn
                .prepare("SELECT path, fingerprint, projection FROM sources"),
        )?;
        let mut cache = BTreeMap::new();
        let mut rows = self.result(stmt.query([]))?;
        while let Some(row) = self.result(rows.next())? {
            let path = PathBuf::from(OsString::from_vec(self.result(row.get(0))?));
            let fingerprint = self.result(row.get(1))?;
            let payload: String = self.result(row.get(2))?;
            let projection = self.decode(&payload)?;
            cache.insert(
                path,
                Record {
                    fingerprint,
                    projection,
                },
            );
        }
        Ok((companion, cache))
    }

    fn decode(&self, payload: &str) -> Result<Projection, Error> {
        serde_json::from_str(payload).map_err(|_| {
            Error::invalid(
                Some(&self.path),
                "damaged index projection; run index rebuild",
            )
        })
    }

    /// Only for a complete, verified catalog. FTS indexes templates and Trash too.
    pub fn candidates(
        &self,
        companion: &Companion,
        paths: HashSet<&PathBuf>,
    ) -> Result<Vec<IndexedNote>, Error> {
        let mut stmt = self.result(
            self.conn
                .prepare("SELECT fingerprint, projection FROM sources WHERE path = ?1"),
        )?;
        let mut notes = Vec::with_capacity(paths.len());
        for path in paths {
            if !path.starts_with("notes") {
                continue;
            }
            let (digest, payload): (String, String) =
                self.result(stmt.query_row([path.as_os_str().as_bytes()], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                }))?;
            let data = match self.decode(&payload)? {
                Projection::Note(data) if companion.folders.contains_key(&data.folder) => data,
                _ => {
                    return Err(Error::invalid(
                        Some(&self.path),
                        "invalid index candidate; run index rebuild",
                    ));
                }
            };
            if !companion.template_folders.contains(&data.folder) {
                notes.push(IndexedNote {
                    path: path.clone(),
                    digest,
                    kind: NoteKind::Active,
                    folder_path: Some(companion.folder_path(&data.folder)),
                    data: *data,
                });
            }
        }
        notes.sort_unstable_by(|a, b| a.data.id.cmp(&b.data.id));
        Ok(notes)
    }

    pub fn matches(&self, phrase: &str) -> Result<HashSet<PathBuf>, Error> {
        self.match_expression(&format!(
            "{{title body}} : \"{}\"",
            phrase.replace('"', "\"\"")
        ))
    }

    pub fn matching_words(&self, words: &str) -> Result<HashSet<PathBuf>, Error> {
        self.match_expression(&format!("words : \"{words}\""))
    }

    fn match_expression(&self, expression: &str) -> Result<HashSet<PathBuf>, Error> {
        let mut stmt = self.result(self.conn.prepare(
            "SELECT sources.path FROM passages JOIN sources ON passages.rowid = sources.rowid
             WHERE passages MATCH ?1",
        ))?;
        let rows = self.result(stmt.query_map([expression], |row| {
            row.get::<_, Vec<u8>>(0)
                .map(|path| PathBuf::from(OsString::from_vec(path)))
        }))?;
        self.result(rows.collect())
    }
}

pub(super) fn present(dir: &Directory) -> Result<bool, Error> {
    match dir.optional_child(CURRENT)? {
        Some(dir) => dir.exists(FILE.as_ref()),
        None => Ok(false),
    }
}

pub(super) fn upsert(
    tx: &Connection,
    path: &Path,
    record: &Record,
    searchable: Option<(&NoteData, &SearchText)>,
) -> rusqlite::Result<()> {
    let path = path.as_os_str().as_bytes();
    let projection = serde_json::to_string(&record.projection).expect("projection uses JSON data");
    let row: i64 = tx.query_row(
        "INSERT INTO sources (path, fingerprint, projection) VALUES (?1, ?2, ?3)
         ON CONFLICT (path) DO UPDATE SET fingerprint = excluded.fingerprint, projection = excluded.projection
         RETURNING rowid",
        params![path, record.fingerprint, projection],
        |row| row.get(0),
    )?;
    tx.execute("DELETE FROM passages WHERE rowid = ?1", [row])?;
    if let Some((note, text)) = searchable {
        tx.execute(
            "INSERT INTO passages(rowid, title, body, words) VALUES (?1, ?2, ?3, ?4)",
            params![row, note.title, text.legacy, text.words],
        )?;
    }
    Ok(())
}

pub(super) fn remove(tx: &Connection, path: &Path) -> rusqlite::Result<()> {
    let row: Option<i64> = tx
        .query_row(
            "DELETE FROM sources WHERE path = ?1 RETURNING rowid",
            [path.as_os_str().as_bytes()],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(row) = row {
        tx.execute("DELETE FROM passages WHERE rowid = ?1", [row])?;
    }
    Ok(())
}

pub(super) struct Staged<'a> {
    dir: &'a Directory,
    name: String,
    staging: Directory,
}

impl<'a> Staged<'a> {
    pub fn new(dir: &'a Directory) -> Result<Self, Error> {
        let name = format!(".index-{}", random_hex_id()?);
        let staging = dir.mkdir(&name)?;
        Ok(Self { dir, name, staging })
    }

    pub fn open(&self, id: &str) -> Result<Db, Error> {
        self.staging.write_new(FILE.as_ref(), b"", None)?;
        let db = Db::open(&self.staging, FILE, true)?;
        db.initialize(id)?;
        Ok(db)
    }

    pub fn publish(&self) -> Result<(), Error> {
        self.staging.sync()?;
        // The previous database takes its own sidecars with it.
        if self.dir.exists(CURRENT.as_ref())? {
            self.dir.swap(self.name.as_ref(), CURRENT.as_ref())?;
        } else {
            self.dir
                .rename_absent(self.name.as_ref(), CURRENT.as_ref())?;
        }
        self.dir.sync()
    }
}

impl Drop for Staged<'_> {
    fn drop(&mut self) {
        if let Ok(retired) = self.dir.child(&self.name) {
            for suffix in ["", "-journal", "-wal", "-shm"] {
                let _ = retired.remove(&format!("{FILE}{suffix}"), false);
            }
            let _ = self.dir.remove(&self.name, true);
        }
    }
}

pub(super) fn database_error(path: &Path, error: rusqlite::Error) -> Error {
    Error::invalid(
        Some(path),
        format!("index database error: {error}; run index rebuild if the cache is damaged"),
    )
}
