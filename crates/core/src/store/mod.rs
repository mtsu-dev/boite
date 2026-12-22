//! The journal: one SQLite file, one change at a time, any number of readers.
//!
//! [`Tx`] is a change being made and [`View`] is the journal at one moment. Both read through [`Db`]. Everything a
//! change implies happens when it commits and not before: events reach the clients, live state moves, and what
//! [`Tx::then`] was given acts on the world.

mod row;
mod tx;
mod view;

pub use row::Row;
pub use tx::Tx;
pub use view::View;

use crate::error::{Error, Result, log};
use api::{Json, Time};
use parking_lot::Mutex;
use rusqlite::{Connection, OptionalExtension, Params, types::FromSql};
use serde::de::DeserializeOwned;
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::Duration,
};

const SCHEMA: &str = include_str!("schema.sql");
/// The version of `schema.sql`. A step from each older one goes in [`migrate`].
const VERSION: i64 = 1;

pub struct Store {
    path: PathBuf,
    writer: Mutex<Db>,
    readers: Mutex<Vec<Db>>,
    wrote: mpsc::SyncSender<()>,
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
        migrate(&writer)?;
        let (wrote, written) = mpsc::sync_channel(1);
        let db = Db::open(path, "")?;
        thread::Builder::new().name("checkpoint".into()).spawn(move || checkpoint(&db, &written))?;
        Ok(Self { path: path.into(), writer: Mutex::new(writer), readers: Mutex::default(), wrote })
    }

    pub fn reader(&self) -> Result<Db> {
        let idle = self.readers.lock().pop();
        idle.map_or_else(|| Db::open(&self.path, "PRAGMA query_only = ON; PRAGMA cache_size = -2000;"), Ok)
    }

    /// Moves what was committed into the file right now, for whoever writes more in a row than the log should hold.
    pub fn flush(&self) -> Result<()> {
        Db::open(&self.path, "")?.checkpoint()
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

fn migrate(db: &Db) -> Result<()> {
    match db.one("PRAGMA user_version", [])?.unwrap_or(0) {
        0 => Ok(db.0.execute_batch(&format!("BEGIN; {SCHEMA} PRAGMA user_version = {VERSION}; COMMIT;"))?),
        VERSION => Ok(()),
        newer => {
            Err(Error::Internal(anyhow::anyhow!("this journal has version {newer}, this build reads up to {VERSION}")))
        }
    }
}

/// A connection, for reading.
pub struct Db(Connection);

impl Db {
    fn open(path: &Path, settings: &str) -> Result<Self> {
        let db = Connection::open(path)?;
        db.busy_timeout(Duration::from_secs(5))?;
        db.set_prepared_statement_cache_capacity(128);
        db.execute_batch(settings)?;
        Ok(Self(db))
    }

    /// A journal with nothing in it, for the tests of a query.
    #[cfg(test)]
    pub fn empty() -> Self {
        Self::open(Path::new(":memory:"), SCHEMA).unwrap()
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
        self.find(id)?.ok_or_else(|| Error::missing(R::NAME, id))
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

    /// A document there is only one of, or its default while nobody has written it.
    pub fn document<D: DeserializeOwned + Default>(&self, id: &str) -> Result<D> {
        let text = self.one::<String>("SELECT data FROM documents WHERE id = ?1", [id])?;
        Ok(text.map(|text| serde_json::from_str(&text)).transpose()?.unwrap_or_default())
    }
}
