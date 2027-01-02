//! The journal at one moment, with the live state of that same moment.

use super::Db;
use crate::{
    App, Caller,
    error::Result,
    hub::{Live, State},
};
use api::ThreadId;
use std::{ops::Deref, sync::Arc};

pub struct View {
    pub app: &'static App,
    pub caller: Caller,
    pub live: Arc<Live>,
    /// Taken only by `drop`.
    db: Option<Db>,
}

impl Deref for View {
    type Target = Db;

    fn deref(&self) -> &Db {
        self.db.as_ref().expect("held until dropped")
    }
}

impl View {
    /// Opens a view, and calls `at` in that moment: what it queues for a client comes before every later event.
    pub(crate) fn open<T>(app: &'static App, caller: Caller, at: impl FnOnce(&mut State) -> T) -> Result<(Self, T)> {
        let db = app.store.reader()?;
        let mut hub = app.hub.lock();
        // A read transaction shows the journal as of its first statement, so there has to be one here.
        db.0.execute_batch("BEGIN; SELECT 1 FROM documents LIMIT 1;")?;
        let at = at(&mut hub);
        let live = hub.live().clone();
        drop(hub);
        Ok((Self { app, caller, live, db: Some(db) }, at))
    }

    /// Whether whoever asks is not to know of a conversation.
    pub fn hides(&self, thread: ThreadId) -> bool {
        self.live.hides(thread, self.caller)
    }
}

impl App {
    /// Reads the journal, on behalf of the core itself. Right here too: a long read belongs in `spawn_blocking`.
    pub fn read<T>(&'static self, read: impl FnOnce(&View) -> Result<T>) -> Result<T> {
        read(&self.view()?)
    }

    /// Apart from [`App::read`], which is compiled for each of the hundreds of closures that are given to it.
    fn view(&'static self) -> Result<View> {
        Ok(View::open(self, Caller::Core, |_| ())?.0)
    }
}

impl Drop for View {
    fn drop(&mut self) {
        if let Some(db) = self.db.take()
            && db.0.execute_batch("COMMIT").is_ok()
        {
            self.app.store.give_back(db);
        }
    }
}
