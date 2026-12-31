//! The conversations that the old Boite has in its trash. What was said in them can be most of its journal, and hardly
//! anybody asks for it again. So first come the row, and the turns: they say what was spent, and which files of an agent
//! are still of use. The words come behind those of all others, in pieces that hold up nobody, or at once when somebody
//! takes the conversation out of the trash, when one that lives needs them, or when it is packed.
//!
//! The old journal is of use until then, and for what was kept beside each of these for as long as it is in the trash. It
//! is opened when there is something to bring in, and closed once that is here: a person may take it away any time, and
//! whoever asks then is told.

use super::{
    JOURNAL, Mode, Old, journal,
    marks::{ASLEEP, OUTLINE, WORDS, came, mark, settle, unread},
    notice,
};
use crate::{
    App,
    error::{Result, log, refuse},
    store::{Db, Tx},
    threads, turns,
};
use api::{ProjectId, ThreadId};
use std::time::Duration;

/// How long it leaves a journal alone that cannot be read, or a disk that is nearly full, unless somebody asks.
const PAUSE: Duration = Duration::from_secs(60 * 60);

impl Old {
    /// Brings in what is of use of a conversation in the trash.
    pub(super) fn lay_down(&self, id: ThreadId) -> Result<()> {
        if self.app.read(|view| came(view, id))? == Some(WORDS) {
            // It was on the list for a moment.
            self.app.coming.arrived(id, true);
            return Ok(());
        }
        let turns = self.thread(id).and_then(|thread| thread.map_or(Ok(vec![]), |thread| self.turns(&thread)));
        let turns = match turns {
            Ok(turns) => turns,
            Err(error) => self.stays(format!("a turn of {id}"), error.into_anyhow()).map(|()| vec![])?,
        };
        self.app.write(|tx| {
            self.turns_in(tx, &turns)?;
            tx.put_document(&mark(id), &ASLEEP)
        })?;
        self.app.coming.sleeps(id);
        Ok(())
    }

    /// The same journal once more, for a core that has the rest of it.
    pub(super) fn again(app: &'static App) -> Result<Self> {
        let path = app.dir.join(JOURNAL);
        if !path.exists() {
            refuse!(
                "What was said in this conversation is in the file {}, which is not there any more. Put it back first.",
                path.display()
            );
        }
        let Some(db) = journal(&path)? else { refuse!("{} is empty.", path.display()) };
        let mut old = Self::of(app, &app.dir, Mode::Next, db);
        (old.accounts, old.projects) = (old.accounts()?, old.projects()?);
        old.gone()?;
        Ok(old)
    }
}

/// Brings in what somebody asks for, and between that all the others, until there is nothing more that anybody can ask
/// for.
pub(super) fn serve(app: &'static App) {
    let coming = &app.coming;
    let goes_on = || app.ending.borrow().is_none();
    while goes_on() && coming.is_asked(app.dir.join(JOURNAL).exists()) {
        let (asleep, mut failed) = (coming.asleep(), None);
        let done = Old::again(app).and_then(|old| {
            while goes_on() {
                let next = coming.next(true);
                let is_aside = next.is_none();
                let sleeper = || coming.sleeper().filter(|_| old.lacks() == 0).map(|id| (id, true));
                let Some((id, is_asked)) = next.or_else(sleeper) else { break };
                old.is_aside.set(is_aside);
                let came = old.comes(id, is_asked);
                old.is_aside.set(false);
                if let Err(error) = came
                    && goes_on()
                {
                    coming.fails(id, &error.problem().message);
                    failed = Some((id, error.into_anyhow()));
                }
            }
            notice::tell(app, None);
            app.write(threads::hasten)
        });
        if !goes_on() {
            return;
        }
        if let Some((id, error)) = failed {
            let count = coming.failed();
            log!("import: {count} conversations do not come in now, such as {id}: {error:?}");
        }
        if let Err(error) = done {
            let why = error.problem().message;
            log!("import: what is still in that journal does not come in: {:?}", error.into_anyhow());
            without(app);
            coming.stop(why);
            coming.rest(PAUSE);
        } else if coming.asleep() > 0 || !coming.is_empty() {
            if coming.sleeper().is_some() {
                log!("import: the disk is nearly full: what is in the trash comes once it has room, or when opened");
            }
            coming.rest(PAUSE);
        } else if asleep > 0 {
            let told = "import: the words of every conversation in the trash are here";
            match app.read(|view| unread(view)) {
                Ok(0) => log!(Info, "{told}"),
                Ok(count) => log!("{told}, but for {count} things of all conversations that could not be read"),
                Err(error) => log!("{told}, but for what could not be read: {error:?}"),
            }
        }
    }
}

/// Those on the list that have their words do not wait for the rest while that journal cannot be read.
fn without(app: &'static App) {
    match app.write(|tx| settle(tx, app.coming.left())) {
        Ok(settled) => settled.into_iter().for_each(|id| {
            app.coming.arrived(id, false);
            turns::came(app, id);
        }),
        Err(error) => log!("import: what waits for that journal goes on waiting: {error:?}"),
    }
}

/// A conversation is on the list again: it was in the trash, or its project was off the list. What is still to come of it
/// does now.
pub fn wake(tx: &mut Tx, id: ThreadId) -> Result<()> {
    match came(tx, id)? {
        // That it was not there is known by this mark.
        Some(OUTLINE) => tx.put_document(&mark(id), &ASLEEP)?,
        Some(ASLEEP) => {}
        Some(WORDS) if tx.app.dir.join(JOURNAL).exists() => {}
        // With its words here, it goes without the rest once that journal is gone.
        Some(WORDS) => return settle(tx, vec![id]).map(drop),
        _ => return Ok(()),
    }
    // Before anybody hears of it: whoever opens it next waits for the rest.
    let app = tx.app;
    tx.live(move |_| app.coming.wake(id));
    Ok(())
}

pub fn is_deleted(db: &Db, id: ThreadId) -> Result<bool> {
    Ok(db.one::<i64>("SELECT 1 FROM trash WHERE id = ?1", [id])?.is_some())
}

/// Where the row of a conversation may be: on the list, in the trash, or on the shelf of a project off the list.
const HERE: &str =
    "(SELECT id, data FROM threads UNION ALL SELECT id, data FROM trash UNION ALL SELECT id, data FROM shelved)";

/// Whether a conversation is here at all, on the list or not. One may be forgotten while its words come in.
pub fn is_known(db: &Db, id: ThreadId) -> Result<bool> {
    Ok(db.one::<i64>(&format!("SELECT 1 FROM {HERE} WHERE id = ?1"), [id])?.is_some())
}

/// The project that a conversation has here.
pub fn project_of(db: &Db, id: ThreadId) -> Result<Option<ProjectId>> {
    Ok(db.one::<Option<_>>(&format!("SELECT data ->> 'projectId' FROM {HERE} WHERE id = ?1"), [id])?.flatten())
}
