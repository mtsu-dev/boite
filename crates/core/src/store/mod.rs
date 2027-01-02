//! The journal: one SQLite file, one change at a time, any number of readers.
//!
//! [`Tx`] is a change being made and [`View`] is the journal at one moment. Both read through [`Db`]. Everything a
//! change implies happens when it commits and not before: events reach the clients, live state moves, and what
//! [`Tx::then`] was given acts on the world.

mod aside;
mod damage;
mod document;
mod kept;
#[cfg(test)]
mod plan;
mod row;
mod steps;
mod tx;
mod view;
#[cfg(debug_assertions)]
mod walks;

pub use aside::forget as forget_aside;
pub use damage::told;
pub use document::Document;
pub use kept::Kept;
pub use row::Row;
pub use steps::{VERSION, take_back};
pub use tx::Tx;
pub use view::View;

use crate::error::{Error, Result, log};
use api::{Json, Time, announcements::Announcement};
use damage::Unread;
use parking_lot::{Mutex, MutexGuard};
use rusqlite::{CachedStatement, Connection, ErrorCode, OptionalExtension, Params, config::DbConfig, types::FromSql};
use serde::de::DeserializeOwned;
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};
use steps::{STEPS, migrate};
use tokio::{sync::SetOnce, task::block_in_place};

/// How many pages of 4 KiB the file keeps for what is written next, when something large was erased. The others go back
/// to the disk, for so long at a time. How many that is depends on how many there are: SQLite looks for each among all.
const SPARE: i64 = 4096;
const PIECE: Duration = Duration::from_millis(10);
/// What the log may cost. A commit survives a crash of the core without waiting for the disk. A power cut can lose the
/// last ones, never tear the file. After a burst the log gives its room back, as the next start reads all of it.
const LOG: &str = "PRAGMA synchronous = NORMAL; PRAGMA journal_size_limit = 16777216;";
/// A power cut takes what was said in the last moments: the log is made sure of this long after a change.
const AT_RISK: Duration = Duration::from_secs(2);
/// It moves into the file after so long, or once it has so many pages, which its limit above has room for. A page that
/// changes all the time is then written there once and not every other second, all over a file of many gigabytes: that
/// was most of what a day of work cost the disk.
const MOVES: Duration = Duration::from_secs(30);
const FULL: i64 = 3500;
/// How long whoever asks for something waits while another program holds the journal.
const PATIENCE: Duration = Duration::from_secs(5);
/// The same for a core that ends, which a person may be waiting for.
const ENDS: Duration = Duration::from_secs(2);

pub struct Store {
    path: PathBuf,
    writer: Mutex<Db>,
    is_closed: AtomicBool,
    readers: Mutex<Vec<Db>>,
    /// Rung after a change, once the journal is [this program's](Store::keep).
    wrote: SetOnce<mpsc::SyncSender<()>>,
}

impl Store {
    /// One that is damaged is left as it is, and the error is [for a person](told).
    pub fn open(path: &Path) -> Result<Self> {
        damage::refuse_lone_log(path)?;
        Self::opened(path).map_err(|error| {
            let error = error.into_anyhow().context(format!("could not open the journal {}", path.display()));
            told(path, error).into()
        })
    }

    fn opened(path: &Path) -> Result<Self> {
        let own = "PRAGMA auto_vacuum = INCREMENTAL; PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;
            PRAGMA foreign_keys = ON; PRAGMA cache_size = -4000;";
        let writer = Db::open(path, &format!("{own} {LOG}"))?;
        migrate(&writer, STEPS)?;
        writer.0.execute_batch(include_str!("private.sql"))?;
        Ok(Self {
            path: path.into(),
            writer: Mutex::new(writer),
            is_closed: AtomicBool::new(false),
            readers: Mutex::default(),
            wrote: SetOnce::new(),
        })
    }

    /// This program stays. Until then all it changed is in the log alone, and [`take_back`] undoes it.
    pub fn keep(&self) -> Result<()> {
        let (wrote, written) = mpsc::sync_channel(1);
        let (db, log) = (Db::open(&self.path, LOG)?, self.log());
        thread::Builder::new().name("checkpoint".into()).spawn(move || checkpoint(&db, &log, &written))?;
        let _ = wrote.try_send(());
        let _ = self.wrote.set(wrote);
        Ok(())
    }

    /// Waits until it does, for whoever erases what no log brings back.
    pub async fn kept(&self) {
        self.wrote.wait().await;
    }

    /// Makes sure of what was committed right now and not a moment later, for the same.
    pub fn make_sure(&self) -> Result<()> {
        Ok(sync(&self.log())?)
    }

    fn log(&self) -> PathBuf {
        log_of(&self.path)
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

    /// Moves all of the log into the file, which is the whole journal by itself from then on: whoever copies it alone, or
    /// takes the log away, loses nothing. Not for a program that did not [stay](Self::keep), or nothing could undo it.
    pub fn gather(&self) -> Result<()> {
        if self.wrote.get().is_none() {
            return Ok(());
        }
        self.readers.lock().clear();
        let (db, since) = (Db::open(&self.path, LOG)?, Instant::now());
        db.0.busy_timeout(ENDS)?;
        // SQLite does not wait for the thread that may be moving it.
        while db.0.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get::<_, bool>(0))? {
            if since.elapsed() > ENDS {
                return Err(held());
            }
            thread::sleep(PIECE);
        }
        Ok(())
    }

    pub fn reader(&self) -> Result<Db> {
        let idle = self.readers.lock().pop();
        idle.map_or_else(|| Db::open(&self.path, "PRAGMA query_only = ON; PRAGMA cache_size = -2000;"), Ok)
    }

    /// Moves what was committed into the file right now, for whoever writes more in a row than the log should hold.
    pub fn flush(&self) -> Result<()> {
        if self.wrote.get().is_some() { Db::open(&self.path, "")?.checkpoint() } else { Ok(()) }
    }

    /// The same for whoever erases as much, while nobody waits for it: it also gives the disk back what was erased, before
    /// there is so much of it that this takes for ever.
    pub fn tidy(&self) -> Result<()> {
        if self.wrote.get().is_some() { Db::open(&self.path, LOG)?.tidy() } else { Ok(()) }
    }

    /// Keeps a few connections for the next readers, and closes the others.
    fn give_back(&self, db: Db) {
        let mut readers = self.readers.lock();
        if readers.len() < 4 {
            readers.push(db);
        }
    }
}

fn log_of(journal: &Path) -> PathBuf {
    let mut log = journal.to_path_buf().into_os_string();
    log.push("-wal");
    log.into()
}

/// Makes sure of what was committed, then moves it from the log into the file, on its own thread so that nobody waits
/// for the disk, and gives the disk back what was erased.
fn checkpoint(db: &Db, log: &Path, written: &mpsc::Receiver<()>) {
    // When the first of the changes was heard of that only the log has.
    let mut since = None::<Instant>;
    loop {
        let heard = match since {
            None => written.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(since) => written.recv_timeout(MOVES.saturating_sub(since.elapsed())),
        };
        match heard {
            Ok(()) => {
                let since = *since.get_or_insert_with(Instant::now);
                thread::sleep(AT_RISK);
                let is_sure = sync(log).inspect_err(|error| log!("journal: could not make sure of the log: {error:?}"));
                let is_short = db.logged().is_ok_and(|pages| pages < FULL);
                if is_sure.is_ok() && is_short && since.elapsed() < MOVES {
                    continue;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        since = None;
        if let Err(error) = db.tidy() {
            log!("journal: could not move the log into the file: {error:?}");
        }
    }
}

/// Waits until the disk has all of the log. SQLite does that only as it moves it.
fn sync(log: &Path) -> io::Result<()> {
    File::options().write(true).open(log)?.sync_data()
}

fn held() -> Error {
    Error::Unavailable("The journal of Boite is busy. Another program may hold it: try again in a moment.".into())
}

/// A connection, for reading.
pub struct Db(Connection, Kept);

impl Db {
    fn open(path: &Path, settings: &str) -> Result<Self> {
        let db = Connection::open(path)?;
        db.busy_timeout(PATIENCE)?;
        // The last to close would move the log into the file, wherever that leads.
        db.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
        db.set_prepared_statement_cache_capacity(128);
        // The plan of a statement has those of the triggers and the foreign keys that it sets off.
        #[cfg(debug_assertions)]
        db.set_db_config(DbConfig::SQLITE_DBCONFIG_TRIGGER_EQP, true)?;
        // A change of more than 64 KiB would open a file to undo it from, and some disks wait for each one.
        db.execute_batch("PRAGMA temp_store = MEMORY;")?;
        db.execute_batch(settings)?;
        Ok(Self(db, Kept::default()))
    }

    /// Begins a change. While another program holds the journal, the other tasks of this thread go on, and what the core
    /// does by itself, such as a turn that runs, waits for as long as that lasts: it has written nothing yet. Says whether
    /// it had to wait. What was read before may be of another moment.
    fn begin(&self, is_asked: bool) -> Result<bool> {
        self.1.begin();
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

    /// Moves the log into the file, and gives the disk back what that does not use.
    fn tidy(&self) -> Result<()> {
        self.checkpoint()?;
        if self.shrink()? {
            while self.shrink()? {
                if self.logged()? > FULL {
                    self.checkpoint()?;
                }
            }
            self.checkpoint()?;
        }
        // The first change after that waits for the disk, as it begins the log again. It would be that of a person who
        // comes back to Boite, so here is one, which changes nothing.
        Ok(self.0.execute_batch("PRAGMA application_id = 0")?)
    }

    fn checkpoint(&self) -> Result<()> {
        Ok(self.0.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()))?)
    }

    /// How many pages the log has, moved or not.
    fn logged(&self) -> Result<i64> {
        Ok(self.0.query_row("PRAGMA wal_checkpoint(NOOP)", [], |row| row.get(1))?)
    }

    /// Gives the disk back a piece of what the file does not use, then leaves the journal to others for as long as it
    /// took. Whether it could.
    fn shrink(&self) -> Result<bool> {
        let unused = || self.one::<i64>("PRAGMA freelist_count", []).map(Option::unwrap_or_default);
        let before = unused()?;
        if before <= SPARE {
            return Ok(false);
        }
        let since = Instant::now();
        let mut pages = self.0.prepare(&format!("PRAGMA incremental_vacuum({})", before - SPARE))?;
        let mut page = pages.query([])?;
        // One for each row that is asked for. What went back by then has, whether or not more is.
        while page.next()?.is_some() && since.elapsed() < PIECE {}
        drop(page);
        thread::sleep(since.elapsed());
        Ok(unused()? < before)
    }

    /// A statement that was prepared before, or is now. A debug build names whoever asks for one that walks a large table.
    #[cfg_attr(debug_assertions, track_caller)]
    fn statement(&self, sql: &str) -> Result<CachedStatement<'_>> {
        #[cfg(debug_assertions)]
        self.walks_nothing_large(sql)?;
        Ok(self.0.prepare_cached(sql)?)
    }

    pub fn find<R: Row>(&self, id: R::Id) -> Result<Option<R>> {
        let written = || -> Result<Option<R>> {
            let text = self.one::<String>(&format!("SELECT data FROM {} WHERE id = ?1", R::TABLE), [id.to_string()])?;
            Ok(text.map(|text| serde_json::from_str(&text)).transpose().map_err(Unread::of::<R>)?)
        };
        if let Some(row) = R::kept(&id, &self.1) {
            // Whoever writes one in another way than `put` would be read by nobody.
            #[cfg(debug_assertions)]
            if !self.0.is_autocommit() {
                let written = written()?.map(|row| row.json()).transpose()?;
                assert_eq!(written, Some(row.json()?), "{} {id} was written another way", R::NAME);
            }
            return Ok(Some(row));
        }
        let row = written()?;
        row.iter().for_each(|row| row.keep(&self.1));
        Ok(row)
    }

    /// The row, or the error that says there is no such thing.
    pub fn get<R: Row>(&self, id: R::Id) -> Result<R> {
        self.find(id.clone())?.ok_or_else(|| Error::missing(R::NAME, id))
    }

    /// The rows a condition selects: `db.rows::<Turn>("WHERE thread = ?1 ORDER BY queued", [thread])`.
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn rows<R: Row>(&self, filter: &str, params: impl Params) -> Result<Vec<R>> {
        self.texts::<R>(filter, params)?
            .iter()
            .map(|text| Ok(serde_json::from_str(text).map_err(Unread::of::<R>)?))
            .collect()
    }

    /// The same rows as the JSON they are stored as.
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn json<R: Row>(&self, filter: &str, params: impl Params) -> Result<Json<Vec<R>>> {
        Ok(Json::list(self.texts::<R>(filter, params)?))
    }

    #[cfg_attr(debug_assertions, track_caller)]
    fn texts<R: Row>(&self, filter: &str, params: impl Params) -> Result<Vec<String>> {
        self.all(&format!("SELECT data FROM {} {filter}", R::TABLE), params, |row| row.get(0))
    }

    /// The first column of the first row a statement gives.
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn one<T: FromSql>(&self, sql: &str, params: impl Params) -> Result<Option<T>> {
        Ok(self.statement(sql)?.query_row(params, |row| row.get(0)).optional()?)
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
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn all<T>(
        &self,
        sql: &str,
        params: impl Params,
        mut read: impl FnMut(&rusqlite::Row) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>> {
        let mut all = vec![];
        self.each(sql, params, &mut |row| read(row).map(|one| all.push(one)))?;
        Ok(all)
    }

    /// Its loop, which is the same for all that is read.
    #[cfg_attr(debug_assertions, track_caller)]
    fn each(
        &self,
        sql: &str,
        params: impl Params,
        read: &mut dyn FnMut(&rusqlite::Row) -> rusqlite::Result<()>,
    ) -> Result<()> {
        let mut statement = self.statement(sql)?;
        let mut rows = statement.query(params)?;
        while let Some(row) = rows.next()? {
            read(row)?;
        }
        Ok(())
    }

    /// The document of this name, or its default while nobody has written it, or [nobody can read it](aside). One that
    /// there are many of, each for a conversation or another thing, is a [`Document`].
    pub fn document<D: DeserializeOwned + Default>(&self, id: &str) -> Result<D> {
        // As bytes: one that is torn may not even be text.
        let Some(text) = self.one::<Vec<u8>>("SELECT CAST(data AS BLOB) FROM documents WHERE id = ?1", [id])? else {
            return Ok(D::default());
        };
        // From text, as every row is: read from bytes, each type has a second reader of its own in the program.
        let read = match str::from_utf8(&text) {
            Ok(text) => serde_json::from_str(text),
            Err(_) => serde_json::from_slice::<serde_json::Value>(&text).map(|_| D::default()),
        };
        match read {
            Ok(document) => Ok(document),
            Err(why) => aside::keep(self.dir(), id, &text, &why).map(|()| D::default()),
        }
    }

    fn dir(&self) -> &Path {
        self.0.path().and_then(|path| Path::new(path).parent()).unwrap_or(Path::new(""))
    }

    /// Whether [a default stands in](aside::is_any) for a document that nobody could read. Ask once the settings are
    /// read: that is what finds them torn.
    pub fn has_lost(&self) -> bool {
        aside::is_any(self.dir())
    }

    /// Where a document is that nobody could read, until a person is done with it.
    pub fn lost(&self, id: &str) -> Option<PathBuf> {
        aside::lost(self.dir(), id)
    }

    /// What a person is told of those.
    pub fn notice(&self) -> Option<Announcement> {
        aside::notice(self.dir())
    }
}

#[cfg(test)]
mod tests {
    use super::{tx::upsert, *};
    use crate::turns::Run;
    use agents::Session;
    use api::{ThreadId, threads::Thread};
    use serde_json::{Value, json};
    use std::fs;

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
    fn a_change_reads_a_conversation_as_it_is() {
        let folder = std::env::temp_dir().join(format!("boite-kept-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let store = Store::open(&folder.join("journal")).unwrap();
        let db = store.writer.lock();
        let mut thread = kept::sample();
        let write =
            |thread: &Thread| db.0.execute(&upsert::<Thread>(), (thread.id.to_string(), thread.json().unwrap()));
        let title = || db.find::<Thread>(thread.id).unwrap().unwrap().title;
        write(&thread).unwrap();

        db.1.begin();
        let first = title();
        thread.title = "Another".into();
        write(&thread).unwrap();
        assert_eq!(title(), first, "it is read once");
        db.begin(false).unwrap();
        assert_eq!(title(), "Another", "another program could write until here");
        thread.title = "A third".into();
        write(&thread).unwrap();
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(title));
        assert_eq!(read.is_err(), cfg!(debug_assertions), "whoever writes one another way hears of it");
        drop(db);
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
    fn nobody_who_comes_back_waits_for_the_disk() {
        let folder = std::env::temp_dir().join(format!("boite-rest-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let store = Store::open(&folder.join("journal")).unwrap();
        // How many times the log began: that is when the disk is waited for.
        let begun = || fs::read(folder.join("journal-wal")).unwrap()[12..16].to_vec();
        let write = |id: &str| store.writer.lock().0.execute("INSERT INTO documents VALUES (?1, '{}')", [id]).unwrap();
        write("one");
        let first = begun();
        Db::open(&store.path, LOG).unwrap().tidy().unwrap();
        let rested = begun();
        write("two");
        assert_eq!((rested != first, begun()), (true, rested));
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
        drop(writer);
        // Kept, without the thread that does the same.
        store.wrote.set(mpsc::sync_channel(1).0).unwrap();
        store.flush().unwrap();
        assert_eq!(bytes(), whole, "somebody may wait for a flush");
        store.tidy().unwrap();
        assert!(whole > 3 * SPARE * 4096 / 2 && bytes() < SPARE * 4096 * 11 / 10, "from {whole} to {}", bytes());
        drop(store);
        remove(&folder);
    }

    /// Where the log stands: which one it is, and how far the file followed it.
    fn stands(folder: &Path) -> (Vec<u8>, Vec<u8>) {
        (fs::read(folder.join("journal-wal")).unwrap()[12..16].to_vec(), fs::read(folder.join("journal")).unwrap())
    }

    #[test]
    fn the_file_is_left_alone_while_the_log_is_short() {
        let folder = std::env::temp_dir().join(format!("boite-short-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let store = Store::open(&folder.join("journal")).unwrap();
        store.keep().unwrap();
        let write = |id: &str, data: &str| {
            store.writer.lock().0.execute("INSERT INTO documents (id, data) VALUES (?1, ?2)", [id, data]).unwrap();
            store.wrote();
        };
        write("one", "{}");
        thread::sleep(AT_RISK * 2);
        let first = stands(&folder);
        write("two", "{}");
        thread::sleep(AT_RISK * 2);
        assert!(stands(&folder) == first, "a word was enough to write in the file again");
        // More than the log should hold does not wait.
        write("much", &"x".repeat(FULL as usize * 4096));
        let since = Instant::now();
        while stands(&folder).0 == first.0 {
            assert!(since.elapsed() < MOVES / 2, "a long log stays");
            thread::sleep(PIECE);
        }
        drop(store);
        remove(&folder);
    }

    /// The thread of a journal that was kept may still have it open, which Windows does not remove then.
    fn remove(folder: &Path) {
        let since = Instant::now();
        while let Err(error) = fs::remove_dir_all(folder) {
            assert!(since.elapsed() < MOVES, "{error}");
            thread::sleep(PIECE);
        }
    }

    #[test]
    fn a_step_of_an_agent_writes_what_it_changed() {
        let folder = std::env::temp_dir().join(format!("boite-step-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let store = Store::open(&folder.join("journal")).unwrap();
        let db = store.writer.lock();
        let mut saved = json!({
            "thread": ThreadId::new(), "child": 1, "generation": 0, "protocol": "claude-sdk",
            "session": Session::default(), "codec": { "knows": "x".repeat(15_000) }, "read": 990, "written": 0,
            "unsure": "", "seen": 0, "interrupted": false, "context_shown": 0,
        });
        for name in ["turn", "writing", "usage", "last", "context", "resume_at"] {
            saved[name] = Value::Null;
        }
        let mut run: Run = api::from_value(&saved).unwrap();
        let put = |run: &Run| db.0.execute(&upsert::<Run>(), (run.id().to_string(), run.json().unwrap())).unwrap();
        put(&run);
        let before = db.logged().unwrap();
        for step in 1..=20 {
            run.read += 1;
            run.unsure = "x".repeat(step * 37 % 100);
            put(&run);
        }
        let pages = db.logged().unwrap() - before;
        assert!(pages <= 3 * 20, "{pages} pages for 20 steps");
        drop(db);
        drop(store);
        fs::remove_dir_all(folder).unwrap();
    }
}
