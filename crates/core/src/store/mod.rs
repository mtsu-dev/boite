//! The journal: one SQLite file, one change at a time, any number of readers.
//!
//! [`Tx`] is a change being made and [`View`] is the journal at one moment. Both read through [`Db`]. Everything a
//! change implies happens when it commits and not before: events reach the clients, live state moves, and what
//! [`Tx::then`] was given acts on the world.

mod document;
mod row;
mod tx;
mod view;

pub use document::Document;
pub use row::Row;
pub use tx::Tx;
pub use view::View;

use crate::error::{Error, Result, log};
use anyhow::{Context, ensure};
use api::{Json, Time};
use parking_lot::Mutex;
use rusqlite::{Connection, OptionalExtension, Params, config::DbConfig, types::FromSql};
use serde::de::DeserializeOwned;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{OnceLock, mpsc},
    thread,
    time::Duration,
};

/// What makes a journal, in order: the first step from nothing, each other from the version before it. Once a person
/// lives on this core, none of them changes any more: a new shape is one more file at the end.
const STEPS: &[&str] = &[include_str!("schema.sql"), SHELVED, include_str!("names.sql")];
/// The conversations of a project that was taken off the list, with those deleted from it: they have a `root`.
const SHELVED: &str = "CREATE TABLE shelved (
    id      TEXT PRIMARY KEY,
    data    TEXT NOT NULL,
    project TEXT AS (data ->> 'projectId'),
    root    TEXT,
    at      INTEGER
);
INSERT INTO shelved (id, data) SELECT id, data FROM threads WHERE project NOT IN (SELECT id FROM projects);
DELETE FROM threads WHERE project NOT IN (SELECT id FROM projects);";
/// The version of the journal this program reads and writes.
pub const VERSION: usize = STEPS.len();

pub struct Store {
    path: PathBuf,
    writer: Mutex<Db>,
    readers: Mutex<Vec<Db>>,
    /// Rung after a change, once the journal is [this program's](Store::keep).
    wrote: OnceLock<mpsc::SyncSender<()>>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        // A commit survives a crash of the core without waiting for the disk. A power cut can lose the last ones,
        // never tear the file. After a burst the log gives its room back, as the next start reads all of it.
        let writer = Db::open(
            path,
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA wal_autocheckpoint = 0;
             PRAGMA journal_size_limit = 16777216; PRAGMA foreign_keys = ON; PRAGMA cache_size = -4000;",
        )?;
        migrate(&writer, STEPS)?;
        Ok(Self { path: path.into(), writer: Mutex::new(writer), readers: Mutex::default(), wrote: OnceLock::new() })
    }

    /// This program stays. Until then all it changed is in the log alone, and [`take_back`] undoes it.
    pub fn keep(&self) -> Result<()> {
        let (wrote, written) = mpsc::sync_channel(1);
        let db = Db::open(&self.path, "")?;
        thread::Builder::new().name("checkpoint".into()).spawn(move || checkpoint(&db, &written))?;
        let _ = wrote.try_send(());
        let _ = self.wrote.set(wrote);
        Ok(())
    }

    fn wrote(&self) {
        if let Some(wrote) = self.wrote.get() {
            let _ = wrote.try_send(());
        }
    }

    pub fn reader(&self) -> Result<Db> {
        let idle = self.readers.lock().pop();
        idle.map_or_else(|| Db::open(&self.path, "PRAGMA query_only = ON; PRAGMA cache_size = -2000;"), Ok)
    }

    /// Moves what was committed into the file right now, for whoever writes more in a row than the log should hold.
    pub fn flush(&self) -> Result<()> {
        if self.wrote.get().is_some() { Db::open(&self.path, "")?.checkpoint() } else { Ok(()) }
    }

    /// Keeps a few connections for the next readers, and closes the others.
    fn give_back(&self, db: Db) {
        let mut readers = self.readers.lock();
        if readers.len() < 4 {
            readers.push(db);
        }
    }
}

/// Moves what was committed from the log into the file, on its own thread so that nobody waits for the disk.
fn checkpoint(db: &Db, written: &mpsc::Receiver<()>) {
    while written.recv().is_ok() {
        thread::sleep(Duration::from_secs(2));
        if let Err(error) = db.checkpoint() {
            log!("journal: could not move the log into the file: {error:?}");
        }
    }
}

/// Brings a journal to the version of `steps`, each in one change with its number. One that somebody lives on first has
/// its log moved into the file: what [`take_back`] goes back to.
fn migrate(Db(db): &Db, steps: &[&str]) -> anyhow::Result<()> {
    let version = version(db)?;
    ensure!(version <= steps.len(), "this journal has version {version}, this build reads up to {}", steps.len());
    if version > 0 && version < steps.len() {
        let is_busy: bool = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
        ensure!(!is_busy, "another program has the journal open");
    }
    for (step, version) in steps.iter().zip(1..).skip(version) {
        db.execute_batch(&format!("BEGIN; {step}; PRAGMA user_version = {version}; COMMIT;"))
            .with_context(|| format!("the journal could not be brought to version {version}"))?;
    }
    Ok(())
}

fn version(db: &Connection) -> rusqlite::Result<usize> {
    db.query_row("PRAGMA user_version", [], |row| row.get::<_, u32>(0)).map(|version| version as usize)
}

/// Undoes what a newer program that did not [stay](Store::keep) made of the journal at `path`, unless this one can read
/// it. No core may run.
pub fn take_back(path: &Path) -> Result<()> {
    if version(&Db::open(path, "")?.0)? <= VERSION {
        return Ok(());
    }
    for log in ["-wal", "-shm"] {
        let log = PathBuf::from(format!("{}{log}", path.display()));
        if log.exists() {
            fs::remove_file(log)?;
        }
    }
    Ok(migrate(&Db::open(path, "")?, STEPS)?)
}

/// A connection, for reading.
pub struct Db(Connection);

impl Db {
    fn open(path: &Path, settings: &str) -> Result<Self> {
        let db = Connection::open(path)?;
        db.busy_timeout(Duration::from_secs(5))?;
        // The last to close would move the log into the file, wherever that leads.
        db.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
        db.set_prepared_statement_cache_capacity(128);
        db.execute_batch(settings)?;
        Ok(Self(db))
    }

    /// A journal with nothing in it, for the tests of a query.
    #[cfg(test)]
    pub fn empty() -> Self {
        let db = Self::open(Path::new(":memory:"), "").unwrap();
        migrate(&db, STEPS).unwrap();
        db
    }

    fn checkpoint(&self) -> Result<()> {
        Ok(self.0.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()))?)
    }

    pub fn find<R: Row>(&self, id: R::Id) -> Result<Option<R>> {
        let text = self.one::<String>(&format!("SELECT data FROM {} WHERE id = ?1", R::TABLE), [id.to_string()])?;
        Ok(text.map(|text| serde_json::from_str(&text)).transpose()?)
    }

    /// The row, or the error that says there is no such thing.
    pub fn get<R: Row>(&self, id: R::Id) -> Result<R> {
        self.find(id.clone())?.ok_or_else(|| Error::missing(R::NAME, id))
    }

    /// The rows a condition selects: `db.rows::<Turn>("WHERE thread = ?1 ORDER BY queued", [thread])`.
    pub fn rows<R: Row>(&self, filter: &str, params: impl Params) -> Result<Vec<R>> {
        self.texts::<R>(filter, params)?.iter().map(|text| Ok(serde_json::from_str(text)?)).collect()
    }

    /// The same rows as the JSON they are stored as.
    pub fn json<R: Row>(&self, filter: &str, params: impl Params) -> Result<Json<Vec<R>>> {
        Ok(Json::list(self.texts::<R>(filter, params)?))
    }

    fn texts<R: Row>(&self, filter: &str, params: impl Params) -> Result<Vec<String>> {
        self.all(&format!("SELECT data FROM {} {filter}", R::TABLE), params, |row| row.get(0))
    }

    /// The first column of the first row a statement gives.
    pub fn one<T: FromSql>(&self, sql: &str, params: impl Params) -> Result<Option<T>> {
        Ok(self.0.prepare_cached(sql)?.query_row(params, |row| row.get(0)).optional()?)
    }

    /// The moment that a date in the words of ISO 8601 names, if it does.
    pub fn moment(&self, date: &str) -> Option<Time> {
        let sql = "SELECT CAST(round(unixepoch(?1, 'subsec') * 1000) AS INTEGER)";
        self.one::<Option<Time>>(sql, [date]).ok().flatten().flatten()
    }

    /// Everything a statement gives.
    pub fn all<T>(
        &self,
        sql: &str,
        params: impl Params,
        read: impl FnMut(&rusqlite::Row) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>> {
        Ok(self.0.prepare_cached(sql)?.query_map(params, read)?.collect::<rusqlite::Result<_>>()?)
    }

    /// The document of this name, or its default while nobody has written it. One that there are many of, each for a
    /// conversation or another thing, is a [`Document`].
    pub fn document<D: DeserializeOwned + Default>(&self, id: &str) -> Result<D> {
        let text = self.one::<String>("SELECT data FROM documents WHERE id = ?1", [id])?;
        Ok(text.map(|text| serde_json::from_str(&text)).transpose()?.unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `store` says of itself: its version, and the words in it.
    fn told(db: &Db) -> (usize, Vec<String>) {
        (version(&db.0).unwrap(), db.all("SELECT * FROM said", [], |row| row.get(0)).unwrap())
    }

    #[test]
    fn a_journal_goes_through_the_steps_it_lacks_and_back() {
        let folder = std::env::temp_dir().join(format!("boite-steps-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let journal = |name: &str| {
            let settings = "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;";
            Db::open(&folder.join(name), settings).unwrap()
        };
        let open = || journal("theirs");
        let say = |db: &Db, word: &str| db.0.execute("INSERT INTO said VALUES (?1)", [word]).unwrap();
        let first = "CREATE TABLE said (word TEXT)";
        let second = "UPDATE said SET word = word || '!'";

        let db = open();
        migrate(&db, &[first]).unwrap();
        say(&db, "one");
        drop(db);
        // A step that fails leaves nothing of itself, and those before it stay.
        let db = open();
        let wrong = "INSERT INTO said VALUES ('half'); INSERT INTO nowhere VALUES (1)";
        assert!(format!("{:#}", migrate(&db, &[first, second, wrong]).unwrap_err()).contains("version 3"));
        drop(db);
        assert_eq!(told(&open()), (2, vec!["one!".into()]));
        assert!(migrate(&open(), &[first]).unwrap_err().to_string().contains("version 2, this build reads up to 1"));

        // A program one step ahead of this one did not stay.
        let steps = [vec![first], vec!["SELECT 1"; VERSION - 1], vec![second]].concat();
        let (path, open) = (folder.join("ours"), || journal("ours"));
        migrate(&open(), &steps[..VERSION]).unwrap();
        say(&open(), "one");
        migrate(&open(), &steps).unwrap();
        say(&open(), "two");
        assert_eq!(told(&open()), (VERSION + 1, vec!["one!".into(), "two".into()]));
        take_back(&path).unwrap();
        assert_eq!(told(&open()), (VERSION, vec!["one".into()]));
        // What a newer program said in the same shape is not lost.
        say(&open(), "three");
        take_back(&path).unwrap();
        assert_eq!(told(&open()), (VERSION, vec!["one".into(), "three".into()]));
        fs::remove_dir_all(folder).unwrap();
    }
}
