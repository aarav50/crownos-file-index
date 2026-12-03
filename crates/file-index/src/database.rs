use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

use crate::{
    IndexError,
    meaning::{Passage, from_bytes, to_bytes},
    query::FileHit,
};

/// Bumped when the layout changes; an index with another version is made again.
const SCHEMA_VERSION: i64 = 4;

/// `passages` holds the vector of meaning of each passage of a text file, and `embedded` the
/// files whose passages are done, so that a file changed or new is embedded again.
/// `files` holds what the crawl compares to find a change. `names` and `contents` hold only
/// the words, not a copy of the text (contentless), and their rowid is the rowid of the same
/// path in `files`. The names are a separate, small index with prefix indexes, so that a
/// search for `re` as the person types does not go through every word of every file. A
/// search reads the few files it shows to make their snippets.
const SCHEMA: &str = "
    PRAGMA journal_mode = WAL;
    PRAGMA synchronous = NORMAL;
    CREATE TABLE IF NOT EXISTS files (
        id INTEGER PRIMARY KEY,
        path TEXT NOT NULL UNIQUE,
        modified INTEGER NOT NULL,
        size INTEGER NOT NULL,
        is_dir INTEGER NOT NULL
    );
    CREATE VIRTUAL TABLE IF NOT EXISTS names USING fts5(
        name,
        content = '',
        contentless_delete = 1,
        prefix = '1 2 3',
        tokenize = 'unicode61 remove_diacritics 2'
    );
    CREATE VIRTUAL TABLE IF NOT EXISTS contents USING fts5(
        text,
        content = '',
        contentless_delete = 1,
        tokenize = 'unicode61 remove_diacritics 2'
    );
    CREATE TABLE IF NOT EXISTS passages (
        file INTEGER NOT NULL,
        start INTEGER NOT NULL,
        vector BLOB NOT NULL
    );
    CREATE INDEX IF NOT EXISTS passages_by_file ON passages (file);
    CREATE TABLE IF NOT EXISTS embedded (file INTEGER PRIMARY KEY);
";
/// How long a write waits for another connection's write to end.
const BUSY_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// The stamp the crawl compares to see whether an entry changed since it was indexed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub modified: i64,
    pub size: i64,
    pub is_dir: bool,
}

pub struct Index {
    connection: Connection,
}

impl Index {
    /// Opens the index to write it, and makes the database when it is not there.
    pub fn open(path: &Path) -> Result<Self, IndexError> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|source| IndexError::CreateFolder {
                path: folder.to_path_buf(),
                source,
            })?;
        }
        let connection = Connection::open(path)?;
        connection.busy_timeout(BUSY_WAIT)?;
        let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version != SCHEMA_VERSION {
            connection.execute_batch("DROP TABLE IF EXISTS search;
                 DROP TABLE IF EXISTS names;
                 DROP TABLE IF EXISTS contents;
                 DROP TABLE IF EXISTS passages;
                 DROP TABLE IF EXISTS embedded;
                 DROP TABLE IF EXISTS files;")?;
        }
        connection.execute_batch(SCHEMA)?;
        connection.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        Ok(Self { connection })
    }

    /// Opens the index to search it while the daemon writes it.
    pub fn open_read_only(path: &Path) -> Result<Self, IndexError> {
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        connection.busy_timeout(BUSY_WAIT)?;
        Ok(Self { connection })
    }

    pub fn stamp(&self, path: &str) -> Result<Option<Stamp>, IndexError> {
        Ok(self
            .connection
            .query_row(
                "SELECT modified, size, is_dir FROM files WHERE path = ?1",
                [path],
                |row| {
                    Ok(Stamp {
                        modified: row.get(0)?,
                        size: row.get(1)?,
                        is_dir: row.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn put(
        &self,
        path: &str,
        stamp: Stamp,
        name: &str,
        contents: Option<&str>,
    ) -> Result<(), IndexError> {
        self.remove_one(path)?;
        self.connection.execute(
            "INSERT INTO files (path, modified, size, is_dir) VALUES (?1, ?2, ?3, ?4)",
            params![path, stamp.modified, stamp.size, stamp.is_dir],
        )?;
        let id = self.connection.last_insert_rowid();
        self.connection.execute(
            "INSERT INTO names (rowid, name) VALUES (?1, ?2)",
            params![id, name],
        )?;
        if let Some(contents) = contents.filter(|contents| !contents.is_empty()) {
            self.connection.execute(
                "INSERT INTO contents (rowid, text) VALUES (?1, ?2)",
                params![id, contents],
            )?;
        }
        Ok(())
    }

    /// Removes the entry at `path` and, for a folder, everything below it.
    pub fn remove(&self, path: &str) -> Result<usize, IndexError> {
        let below_start = format!("{path}/");
        let below_end = format!("{path}0");
        let ids: Vec<i64> = self
            .connection
            .prepare("SELECT id FROM files WHERE path = ?1 OR (path >= ?2 AND path < ?3)")?
            .query_map([path, &below_start, &below_end], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        for id in &ids {
            self.remove_id(*id)?;
        }
        Ok(ids.len())
    }

    fn remove_one(&self, path: &str) -> Result<(), IndexError> {
        let id: Option<i64> = self
            .connection
            .query_row("SELECT id FROM files WHERE path = ?1", [path], |row| {
                row.get(0)
            })
            .optional()?;
        if let Some(id) = id {
            self.remove_id(id)?;
        }
        Ok(())
    }

    fn remove_id(&self, id: i64) -> Result<(), IndexError> {
        self.connection
            .execute("DELETE FROM names WHERE rowid = ?1", [id])?;
        self.connection
            .execute("DELETE FROM contents WHERE rowid = ?1", [id])?;
        self.connection
            .execute("DELETE FROM passages WHERE file = ?1", [id])?;
        self.connection
            .execute("DELETE FROM embedded WHERE file = ?1", [id])?;
        self.connection
            .execute("DELETE FROM files WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn all_paths(&self) -> Result<Vec<String>, IndexError> {
        Ok(self
            .connection
            .prepare("SELECT path FROM files")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?)
    }

    /// Starts a write at once, so that it waits for another connection's write rather than
    /// failing when it upgrades from a read.
    pub fn begin(&self) -> Result<(), IndexError> {
        Ok(self.connection.execute_batch("BEGIN IMMEDIATE")?)
    }

    pub fn commit(&self) -> Result<(), IndexError> {
        Ok(self.connection.execute_batch("COMMIT")?)
    }

    /// Text files not embedded yet, with an id above `after`, in id order: their id, path and
    /// size, at most `limit`. Going on from the last id seen reads each row once, where a new
    /// search from the start would read the done rows again for every batch.
    pub fn unembedded(&self, after: i64, limit: usize) -> Result<Vec<(i64, String, u64)>, IndexError> {
        Ok(self
            .connection
            .prepare_cached(
                "SELECT f.id, f.path, f.size FROM files f
                 JOIN contents ON contents.rowid = f.id
                 LEFT JOIN embedded e ON e.file = f.id
                 WHERE f.id > ?1 AND e.file IS NULL
                 ORDER BY f.id LIMIT ?2",
            )?
            .query_map(
                params![after, i64::try_from(limit).unwrap_or(i64::MAX)],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?
            .collect::<Result<_, _>>()?)
    }

    /// Keeps the passages of file `file`, which may be none (a file left out), and marks it done.
    pub fn put_passages(&self, file: i64, passages: &[(u32, Vec<f32>)]) -> Result<(), IndexError> {
        let mut insert = self
            .connection
            .prepare_cached("INSERT INTO passages (file, start, vector) VALUES (?1, ?2, ?3)")?;
        for (start, vector) in passages {
            insert.execute(params![file, start, to_bytes(vector)])?;
        }
        self.connection
            .execute("INSERT OR IGNORE INTO embedded (file) VALUES (?1)", [file])?;
        Ok(())
    }

    /// Every passage and its vector, to search in memory.
    pub fn all_passages(&self) -> Result<Vec<(Passage, Vec<f32>)>, IndexError> {
        Ok(self
            .connection
            .prepare("SELECT file, start, vector FROM passages")?
            .query_map([], |row| {
                let bytes: Vec<u8> = row.get(2)?;
                Ok((
                    Passage {
                        file: row.get(0)?,
                        start: row.get(1)?,
                    },
                    from_bytes(&bytes),
                ))
            })?
            .collect::<Result<_, _>>()?)
    }

    /// The path of the entry with id `id`, while it is in the index.
    pub fn path_of(&self, id: i64) -> Result<Option<String>, IndexError> {
        Ok(self
            .connection
            .query_row("SELECT path FROM files WHERE id = ?1", [id], |row| row.get(0))
            .optional()?)
    }

    /// The entries that best match `query`, a matching name ranked above matching contents.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<FileHit>, IndexError> {
        crate::query::search(&self.connection, query, limit)
    }
}
