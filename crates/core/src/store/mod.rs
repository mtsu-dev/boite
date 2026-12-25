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
use parking_lot::{Mutex, MutexGuard};
use rusqlite::{Connection, ErrorCode, OptionalExtension, Params, config::DbConfig, types::FromSql};
use serde::de::DeserializeOwned;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use tokio::task::block_in_place;

/// What makes a journal, in order: the first step from nothing, each other from the version before it. Once a person
/// lives on this core, none of them changes any more: a new shape is one more file at the end, an `include_str!` each,
/// as `scripts/ci/core-kind.ts` counts them.
const STEPS: &[&str] = &[
    // One a line, which they also count on.
    include_str!("schema.sql"),
];
/// The version of the journal this program reads and writes.
pub const VERSION: usize = STEPS.len();
/// How many pages of 4 KiB the file keeps for what is written next, when something large was erased. The others go back
/// to the disk, so many at a time, with a pause in which others write.
const SPARE: i64 = 4096;
const PIECE: i64 = 1024;
const PAUSE: Duration = Duration::from_millis(50);
/// How long whoever asks for something waits while another program holds the journal.
const PATIENCE: Duration = Duration::from_secs(5);

pub struct Store {
    path: PathBuf,
    writer: Mutex<Db>,
    is_closed: AtomicBool,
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
            "PRAGMA auto_vacuum = INCREMENTAL; PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA wal_autocheckpoint = 0;
             PRAGMA journal_size_limit = 16777216; PRAGMA foreign_keys = ON; PRAGMA cache_size = -4000;",
        )?;
        migrate(&writer, STEPS)?;
        writer.0.execute_batch(include_str!("private.sql"))?;
        Ok(Self {
            path: path.into(),
            writer: Mutex::new(writer),
            is_closed: AtomicBool::new(false),
            readers: Mutex::default(),
            wrote: OnceLock::new(),
        })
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

    /// The journal, for one change after the other. Whoever asks for one does not wait for ever behind one that waits.
    fn writer(&self, is_asked: bool) -> Result<MutexGuard<'_, Db>> {
        let db = match self.writer.try_lock() {
            Some(db) => db,
            None if is_asked => block_in_place(|| self.writer.try_lock_for(2 * PATIENCE)).ok_or_else(held)?,
            None => block_in_place(|| self.writer.lock()),
        };
        if self.is_closed.load(Ordering::Relaxed) {
            return Err(Error::Unavailable("Boite ended.".into()));
        }
        Ok(db)
    }

    /// The core ended: nothing is written from here on. What still runs is cut short with the program and takes that
    /// for a failure of its own, while the next core has yet to go on with it.
    pub fn close(&self) {
        let _last = self.writer.lock();
        self.is_closed.store(true, Ordering::Relaxed);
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

/// Moves what was committed from the log into the file, on its own thread so that nobody waits for the disk, and gives
/// the disk back what was erased.
fn checkpoint(db: &Db, written: &mpsc::Receiver<()>) {
    while written.recv().is_ok() {
        thread::sleep(Duration::from_secs(2));
        loop {
            match db.checkpoint().and_then(|()| db.shrink()) {
                Ok(true) => thread::sleep(PAUSE),
                Ok(false) => break,
                Err(error) => {
                    log!("journal: could not move the log into the file: {error:?}");
                    break;
                }
            }
        }
    }
}

/// Brings a journal to the version of `steps`, each in one change with its number. One that somebody lives on first has
/// its log moved into the file: what [`take_back`] goes back to.
fn migrate(Db(db): &Db, steps: &[&str]) -> anyhow::Result<()> {
    let version = version(db)?;
    ensure!(
        version <= steps.len(),
        "this journal has version {version}, this build reads up to {}: install the newer Boite again",
        steps.len()
    );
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
    undo(path, STEPS)
}

fn undo(path: &Path, steps: &[&str]) -> Result<()> {
    if version(&Db::open(path, "")?.0)? <= steps.len() {
        return Ok(());
    }
    for log in ["-wal", "-shm"] {
        let log = PathBuf::from(format!("{}{log}", path.display()));
        if log.exists() {
            fs::remove_file(log)?;
        }
    }
    Ok(migrate(&Db::open(path, "")?, steps)?)
}

fn held() -> Error {
    Error::Unavailable("The journal of Boite is busy. Another program may hold it: try again in a moment.".into())
}

/// A connection, for reading.
pub struct Db(Connection);

impl Db {
    fn open(path: &Path, settings: &str) -> Result<Self> {
        let db = Connection::open(path)?;
        db.busy_timeout(PATIENCE)?;
        // The last to close would move the log into the file, wherever that leads.
        db.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
        db.set_prepared_statement_cache_capacity(128);
        // A change of more than 64 KiB would open a file to undo it from, and some disks wait for each one.
        db.execute_batch("PRAGMA temp_store = MEMORY;")?;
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

    /// Begins a change. While another program holds the journal, the other tasks of this thread go on, and what the core
    /// does by itself, such as a turn that runs, waits for as long as that lasts: it has written nothing yet. Says whether
    /// it had to wait.
    fn begin(&self, is_asked: bool) -> Result<bool> {
        let begin = || match self.0.execute_batch("BEGIN IMMEDIATE") {
            Err(error) if error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy) => Ok(false),
            begun => begun.map(|()| true),
        };
        self.0.busy_timeout(Duration::ZERO)?;
        let begun = begin();
        self.0.busy_timeout(PATIENCE)?;
        if begun? {
            return Ok(false);
        }
        if block_in_place(begin)? {
            return Ok(true);
        }
        if is_asked {
            return Err(held());
        }
        log!(Error, "journal: another program holds it, and what this core does waits for that to end");
        block_in_place(|| {
            while !begin()? {}
            Ok(true)
        })
    }

    fn checkpoint(&self) -> Result<()> {
        Ok(self.0.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()))?)
    }

    /// Gives the disk back a piece of what the file does not use. Whether it could.
    fn shrink(&self) -> Result<bool> {
        let unused = || self.one::<i64>("PRAGMA freelist_count", []).map(Option::unwrap_or_default);
        let before = unused()?;
        let more = (before - SPARE).min(PIECE);
        if more > 0 {
            // A page for each row that is asked for.
            self.all(&format!("PRAGMA incremental_vacuum({more})"), [], |_| Ok(()))?;
        }
        Ok(unused()? < before)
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

    /// A moment as such a date.
    pub fn iso(&self, at: Time) -> Result<String> {
        let sql = "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', ?1 / 1000.0, 'unixepoch')";
        Ok(self.one::<String>(sql, [at.0])?.unwrap_or_default())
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
    fn nothing_is_put_aside_on_the_disk() {
        let folder = std::env::temp_dir().join(format!("boite-aside-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let store = Store::open(&folder.join("journal")).unwrap();
        let place = |db: &Db| db.one::<i64>("PRAGMA temp_store", []).unwrap();
        let (writer, reader) = (place(&store.writer.lock()), place(&store.reader().unwrap()));
        assert_eq!((writer, reader), (Some(2), Some(2)));
        drop(store);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_core_that_ended_writes_nothing_more() {
        let folder = std::env::temp_dir().join(format!("boite-ended-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let store = Store::open(&folder.join("journal")).unwrap();
        assert!(store.writer(false).is_ok());
        store.close();
        assert!(store.writer(false).is_err() && store.writer(true).is_err() && store.reader().is_ok());
        drop(store);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_disk_gets_back_what_was_erased() {
        let folder = std::env::temp_dir().join(format!("boite-room-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("journal");
        let store = Store::open(&path).unwrap();
        let writer = store.writer.lock();
        let fill = "WITH RECURSIVE n (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < 12000)
            INSERT INTO documents (id, data) SELECT n, hex(zeroblob(2000)) FROM n";
        writer.0.execute(fill, []).unwrap();
        writer.checkpoint().unwrap();
        let bytes = || fs::metadata(&path).unwrap().len() as i64;
        let whole = bytes();
        writer.0.execute("DELETE FROM documents", []).unwrap();
        while writer.shrink().unwrap() {}
        writer.checkpoint().unwrap();
        assert!(whole > 3 * SPARE * 4096 / 2 && bytes() < SPARE * 4096 * 11 / 10, "from {whole} to {}", bytes());
        drop(writer);
        drop(store);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_journal_goes_through_the_steps_it_lacks_and_back() {
        let folder = std::env::temp_dir().join(format!("boite-steps-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("journal");
        let open = || Db::open(&path, "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;").unwrap();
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
        assert!(
            migrate(&open(), &[first])
                .unwrap_err()
                .to_string()
                .contains("reads up to 1: install the newer Boite again")
        );

        // Here is the program from before the second step.
        say(&open(), "two");
        undo(&path, &[first]).unwrap();
        assert_eq!(told(&open()), (1, vec!["one".into()]));
        // What a newer program said in the same shape is not lost.
        say(&open(), "three");
        undo(&path, &[first]).unwrap();
        assert_eq!(told(&open()), (1, vec!["one".into(), "three".into()]));
        fs::remove_dir_all(folder).unwrap();
    }
}
