//! Where `WebKitGTK` keeps the storage of a page: a `SQLite` file for `localStorage`, and one for
//! each `IndexedDB`. They are opened for reading only.

use std::path::{Path, PathBuf};
use std::{fmt, fs};

use rusqlite::{Connection, OpenFlags, OptionalExtension};

use crate::MovingError;
use crate::value::Value;

/// The page's address, `tauri://localhost`, as a name of files.
const ORIGIN: &str = "tauri_localhost_0";
const INDEXED_DB: &str = "IndexedDB.sqlite3";
/// The layout of its tables.
const METADATA: &str = "2";

fn open(file: &Path) -> rusqlite::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    Connection::open_with_flags(file, flags)
}

/// Text there has two bytes for each unit.
fn utf16(bytes: &[u8]) -> Option<String> {
    let units = bytes.chunks_exact(2);
    let is_whole = units.remainder().is_empty();
    let units = units.map(|unit| u16::from_le_bytes([unit[0], unit[1]]));
    is_whole.then(|| String::from_utf16(&units.collect::<Vec<_>>()).ok())?
}

pub struct LocalStorage(Connection);

impl LocalStorage {
    pub fn open(folder: &Path) -> Result<Option<Self>, MovingError> {
        let file = folder.join(format!("localstorage/{ORIGIN}.localstorage"));
        Ok(if file.is_file() {
            Some(Self(open(&file)?))
        } else {
            None
        })
    }

    pub fn all(&self) -> Result<Vec<(String, String)>, MovingError> {
        let mut statement = self.0.prepare("SELECT key, value FROM ItemTable")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let mut all = Vec::new();
        for row in rows {
            let (key, value): (String, Vec<u8>) = row?;
            all.extend(utf16(&value).map(|value| (key, value)));
        }
        Ok(all)
    }
}

/// An `IndexedDB`.
pub struct Database {
    db: Connection,
    pub version: String,
}

impl fmt::Debug for Database {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Database").finish_non_exhaustive()
    }
}

/// Whether the page kept anything.
pub fn is_there(folder: &Path) -> bool {
    let records = folder.join(format!("localstorage/{ORIGIN}.localstorage"));
    let databases = folder.join("databases/indexeddb/v1").join(ORIGIN);
    records.is_file() || databases.is_dir()
}

/// Finds the page's database of this name. Its folder is named after a hash of it.
pub fn find_database(folder: &Path, name: &str) -> Result<Option<Database>, MovingError> {
    let place = folder.join("databases/indexeddb/v1").join(ORIGIN);
    let Ok(folders) = fs::read_dir(place) else {
        return Ok(None);
    };
    let files = folders.flatten().map(|entry| entry.path().join(INDEXED_DB));
    for file in files.filter(|file: &PathBuf| file.is_file()) {
        let db = open(&file)?;
        let about = |key: &str| -> rusqlite::Result<Option<Vec<u8>>> {
            let sql = "SELECT CAST(value AS BLOB) FROM IDBDatabaseInfo WHERE key = ?1";
            db.query_row(sql, [key], |row| row.get(0)).optional()
        };
        if about("DatabaseName")?.as_deref().and_then(utf16).as_deref() != Some(name) {
            continue;
        }
        let text = |bytes: Option<Vec<u8>>| {
            String::from_utf8_lossy(&bytes.unwrap_or_default()).into_owned()
        };
        let metadata = text(about("MetadataVersion")?);
        if metadata != METADATA {
            return Err(MovingError::Layout(format!("of WebKit {metadata}")));
        }
        let version = text(about("DatabaseVersion")?);
        return Ok(Some(Database { db, version }));
    }
    Ok(None)
}

impl Database {
    fn store(&self, name: &str) -> Result<Option<i64>, MovingError> {
        let sql = "SELECT id FROM ObjectStoreInfo WHERE name = ?1";
        Ok(self
            .db
            .query_row(sql, [name], |row| row.get(0))
            .optional()?)
    }

    pub fn count(&self, store: &str) -> Result<u64, MovingError> {
        let Some(store) = self.store(store)? else {
            return Ok(0);
        };
        // The index would need WebKit's own order of keys: `+` goes without it.
        let sql = "SELECT count(*) FROM Records WHERE +objectStoreID = ?1";
        Ok(self.db.query_row(sql, [store], |row| row.get(0))?)
    }

    /// Hands over everything in a store, up to `at_once` together. `None` is a value that is not
    /// understood.
    pub fn each(
        &self,
        store: &str,
        at_once: usize,
        mut take: impl FnMut(Vec<Option<Value>>) -> Result<(), MovingError>,
    ) -> Result<(), MovingError> {
        let Some(store) = self.store(store)? else {
            return Ok(());
        };
        let sql = "SELECT value FROM Records WHERE +objectStoreID = ?1 ORDER BY recordID";
        let mut statement = self.db.prepare(sql)?;
        let mut rows = statement.query([store])?;
        let mut together = Vec::new();
        while let Some(row) = rows.next()? {
            together.push(row.get_ref(0)?.as_blob().ok().and_then(Value::read));
            if together.len() == at_once {
                take(std::mem::take(&mut together))?;
            }
        }
        if together.is_empty() {
            return Ok(());
        }
        take(together)
    }
}
