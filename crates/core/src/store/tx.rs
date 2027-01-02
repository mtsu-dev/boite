//! A change being made.

use super::{Db, Row};
use crate::{
    App, Caller, contacts,
    error::{Result, log},
    hub::{ClientId, Frame, Live, Piece, State, To},
    mochis::{self, afar},
    projects,
    team::{self, far},
    threads, turns,
};
use anyhow::anyhow;
use api::{Event, ProjectId, ThreadId, Time};
use rusqlite::Params;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    mem::take,
    ops::Deref,
    panic::Location,
    thread,
    time::{Duration, Instant},
};

/// Every change waits for the one before it. One that takes longer is named in the log.
const LONG: Duration = Duration::from_millis(10);

/// What clients hear of a change, in the order it was made.
enum Told {
    Frame(To, Frame),
    Piece(Piece),
    Apart(Box<dyn FnOnce(&mut State) + Send>),
}

type Effect = Box<dyn FnOnce(&'static App) + Send>;
type Change = Box<dyn FnOnce(&mut Live) + Send>;

/// A transaction. It commits as a whole when the closure that was given it succeeds, or leaves no trace.
///
/// It opens at the first write. A change that only tells the clients something, such as a few more letters of an
/// answer, costs the journal nothing.
pub struct Tx<'a> {
    pub app: &'static App,
    pub caller: Caller,
    /// The connection that asked for it, if one did.
    pub client: Option<ClientId>,
    /// When the change is made: one moment for all it writes, after what it had to wait for.
    pub now: Time,
    db: &'a Db,
    /// Whether something was written.
    pub wrote: bool,
    told: Vec<Told>,
    live: Vec<Change>,
    effects: Vec<Effect>,
    /// The conversations whose row changed, with its last JSON.
    threads: BTreeMap<ThreadId, String>,
    /// The conversations that may be over, though their row did not change.
    looks: BTreeSet<ThreadId>,
    /// The projects whose row or count of conversations changed.
    projects: BTreeSet<ProjectId>,
    schedule: bool,
    /// Whether what is shown of the mochis changed.
    mochis: bool,
    /// What the caller is told once all of it is true.
    pub(crate) answer: Option<Frame>,
}

impl Deref for Tx<'_> {
    type Target = Db;

    fn deref(&self) -> &Db {
        self.db
    }
}

impl App {
    /// Changes the journal in one transaction. It runs right here, so the closure can borrow, and every other
    /// change waits for it, so it must be quick. A change inside a change would wait for itself.
    #[track_caller]
    pub fn write<T>(&'static self, change: impl FnOnce(&mut Tx) -> Result<T>) -> Result<T> {
        self.write_for(Caller::Core, None, change)
    }

    /// A change that nobody waits for, one of many: after it the journal is left to others for as long as it took.
    /// `None` once the core ends.
    #[track_caller]
    pub fn write_aside<T>(&'static self, change: impl FnOnce(&mut Tx) -> Result<T>) -> Option<Result<T>> {
        if self.ending.borrow().is_some() {
            return None;
        }
        let since = Instant::now();
        let done = self.write(change);
        thread::sleep(since.elapsed());
        Some(done)
    }

    #[track_caller]
    pub(crate) fn write_for<T>(
        &'static self,
        caller: Caller,
        client: Option<ClientId>,
        change: impl FnOnce(&mut Tx) -> Result<T>,
    ) -> Result<T> {
        let (mut change, mut made) = (Some(change), None);
        self.transact(caller, client, Location::caller(), &mut |tx| {
            made = change.take().map(|change| change(tx)).transpose()?;
            Ok(())
        })?;
        Ok(made.expect("a change runs once"))
    }

    /// The same for every change, so that the program holds it once and not hundreds of times.
    fn transact(
        &'static self,
        caller: Caller,
        client: Option<ClientId>,
        place: &Location,
        change: &mut dyn FnMut(&mut Tx) -> Result<()>,
    ) -> Result<()> {
        let db = self.store.writer(client.is_some())?;
        let since = Instant::now();
        db.1.begin();
        let mut tx = Tx {
            app: self,
            caller,
            client,
            now: Time::now(),
            db: &db,
            wrote: false,
            told: vec![],
            live: vec![],
            effects: vec![],
            threads: BTreeMap::new(),
            looks: BTreeSet::new(),
            projects: BTreeSet::new(),
            schedule: false,
            mochis: false,
            answer: None,
        };
        let done = change(&mut tx).and_then(|()| tx.commit());
        drop(tx);
        drop(db);
        if since.elapsed() > LONG {
            log!(Debug, "slow: the change at {place} held the journal for {:?}", since.elapsed());
        }
        done?.into_iter().for_each(|effect| effect(self));
        Ok(())
    }
}

/// Writes a row, new or not.
pub(super) fn upsert<R: Row>() -> String {
    format!("INSERT INTO {} (id, data) VALUES (?1, ?2) ON CONFLICT (id) DO UPDATE SET data = ?2", R::TABLE)
}

impl Tx<'_> {
    /// Writes a row, new or not, and tells the clients.
    pub fn put<R: Row>(&mut self, row: &R) -> Result<()> {
        let json = row.json()?;
        self.execute(&upsert::<R>(), (row.id().to_string(), &json))?;
        row.keep(&self.db.1);
        row.written(json, self);
        Ok(())
    }

    /// Changes a row that exists, and gives it back as it is now.
    pub fn edit<R: Row>(&mut self, id: R::Id, change: impl FnOnce(&mut R)) -> Result<R> {
        let mut row = self.get::<R>(id)?;
        change(&mut row);
        self.put(&row)?;
        Ok(row)
    }

    /// Whether there was such a row.
    pub fn remove<R: Row>(&mut self, id: R::Id) -> Result<bool> {
        self.db.1.begin();
        Ok(self.execute(&format!("DELETE FROM {} WHERE id = ?1", R::TABLE), [id.to_string()])? > 0)
    }

    pub fn put_document(&mut self, id: &str, document: &impl Serialize) -> Result<()> {
        let sql = "INSERT INTO documents (id, data) VALUES (?1, ?2) ON CONFLICT (id) DO UPDATE SET data = ?2";
        self.execute(sql, (id, serde_json::to_string(document)?)).map(drop)
    }

    /// Any other new row. Gives the number SQLite gave it.
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn insert(&mut self, sql: &str, params: impl Params) -> Result<i64> {
        self.execute(sql, params)?;
        Ok(self.db.0.last_insert_rowid())
    }

    /// Any other statement. Says how many rows it touched.
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn execute(&mut self, sql: &str, params: impl Params) -> Result<usize> {
        self.open()?;
        Ok(self.db.statement(sql)?.execute(params)?)
    }

    fn open(&mut self) -> Result<()> {
        if !self.wrote {
            if self.db.begin(self.client.is_some())? {
                self.now = Time::now();
            }
            self.wrote = true;
        } else if self.db.0.is_autocommit() {
            // For want of room or of memory SQLite undoes a change by itself. Some who hear of an error go on, and what
            // they write would stay alone.
            self.db.1.begin();
            return Err(anyhow!("the journal undid this change").into());
        }
        Ok(())
    }

    /// Tells the clients, once this is true.
    pub fn emit<E: Event>(&mut self, event: &E) {
        self.told.push(Told::Frame(To::hearers(event), Frame::event(event)));
    }

    /// The same, [without](State::emit_without) the conversations that are hidden from a device.
    pub fn emit_without<E: Event + Send + 'static>(&mut self, event: E, without: fn(&E, &[ThreadId]) -> E) {
        self.told.push(Told::Apart(Box::new(move |hub| hub.emit_without(&event, without))));
    }

    /// The same of a message that is being written.
    pub fn stream(&mut self, piece: Piece) {
        self.told.push(Told::Piece(piece));
    }

    /// The same, for clients that are chosen in another way than by the event.
    pub fn emit_to<E: Event>(&mut self, to: To, event: &E) {
        self.told.push(Told::Frame(to, Frame::event(event)));
    }

    /// What was told last goes ahead of all that this change tells.
    pub fn put_first(&mut self) {
        if !self.told.is_empty() {
            self.told.rotate_right(1);
        }
    }

    /// Changes what is known only while the core runs, at the very moment the rest becomes true.
    pub fn live(&mut self, change: impl FnOnce(&mut Live) + Send + 'static) {
        self.live.push(Box::new(change));
    }

    /// Acts on the world, once this is true. The core can stop in between: an effect starts or wakes something that
    /// reads the journal, and is never the only one to know what has to be done.
    pub fn then(&mut self, effect: impl FnOnce(&'static App) + Send + 'static) {
        self.effects.push(Box::new(effect));
    }

    /// The row of a conversation changed. Clients hear it once, however many times it did.
    pub(crate) fn thread_changed(&mut self, id: ThreadId, json: String) {
        self.threads.insert(id, json);
    }

    /// What a child waited for may be over: it is put away if so.
    pub(crate) fn look_at(&mut self, child: ThreadId) {
        self.looks.insert(child);
    }

    /// What clients would hear of the row, for whoever tells it at another moment, or that it is gone.
    pub(crate) fn take_change(&mut self, id: ThreadId) -> Option<String> {
        self.threads.remove(&id)
    }

    /// What a project shows changed.
    pub(crate) fn project_changed(&mut self, id: ProjectId) {
        self.projects.insert(id);
    }

    /// The clients hear of it another way.
    pub(crate) fn project_told(&mut self, id: ProjectId) {
        self.projects.remove(&id);
    }

    pub(crate) fn schedule_changed(&mut self) {
        self.schedule = true;
    }

    pub(crate) fn mochis_changed(&mut self) {
        self.mochis = true;
    }

    fn commit(&mut self) -> Result<Vec<Effect>> {
        let touched = self.threads.keys().copied().chain(take(&mut self.looks)).collect::<BTreeSet<_>>();
        touched.into_iter().try_for_each(|id| team::look(self, id))?;
        for id in self.threads.keys().copied().collect::<Vec<_>>() {
            far::stir(self, id)?;
            afar::stir(self, id)?;
        }
        for id in self.projects.clone() {
            afar::stir_project(self, id)?;
        }
        if self.mochis {
            afar::changed(self)?;
        }
        if self.mochis {
            contacts::mochi_moved(self)?;
        }
        if !self.threads.is_empty() || !self.projects.is_empty() {
            self.then(|app| app.panel_apps.stir());
        }
        let schedule = if self.schedule { Some(turns::schedule(self)?) } else { None };
        for id in take(&mut self.projects) {
            if let Some(updated) = projects::updated(self, id)? {
                self.emit(&updated);
            }
        }
        // Under the hub's lock: a view sees all of this change or none of it, rows and events alike.
        let mut hub = self.app.hub.lock();
        if self.wrote {
            self.db.0.execute_batch("COMMIT")?;
            self.wrote = false;
            self.app.store.wrote();
        }
        take(&mut self.live).into_iter().for_each(|change| change(hub.live_mut()));
        for told in take(&mut self.told) {
            match told {
                Told::Frame(to, frame) => hub.send(to, frame),
                Told::Piece(piece) => hub.stream(&piece),
                Told::Apart(tell) => tell(&mut hub),
            }
        }
        for (id, json) in take(&mut self.threads) {
            let updated = threads::updated(&json, hub.live().get(id));
            hub.emit(&updated);
        }
        if let Some(schedule) = schedule {
            hub.emit_without(&schedule, turns::without);
        }
        if take(&mut self.mochis) {
            hub.emit(&mochis::changed(self.now));
        }
        if let (Some(client), Some(answer)) = (self.client, self.answer.take()) {
            hub.send(To::Client(client), answer);
        }
        Ok(take(&mut self.effects))
    }
}

impl Drop for Tx<'_> {
    fn drop(&mut self) {
        if self.wrote {
            let _ = self.db.0.execute_batch("ROLLBACK");
        }
        self.db.1.end();
    }
}
