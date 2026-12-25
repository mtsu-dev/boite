//! The conversations that the old Boite has in its trash. What was said in them can be most of its journal, and hardly
//! anybody asks for it again, so it stays there. Here are the row, and the turns: they say what was spent, and which
//! files of an agent are still of use. The words come when somebody takes the conversation out of the trash, when one
//! that lives needs them, or when it is packed.
//!
//! So the old journal is of use for as long as one of these is in the trash. It is opened when somebody asks, and closed
//! once that is here: a person may take it away any time, and whoever asks then is told.

use super::{
    JOURNAL, Mode, Old, journal,
    marks::{ASLEEP, OUTLINE, WORDS, came, mark},
    notice,
};
use crate::{
    App,
    error::{Result, log, refuse},
    store::{Db, Tx},
    threads,
};
use api::{ProjectId, ThreadId};
use std::time::Duration;

/// How long it leaves a journal alone that cannot be read, unless somebody asks.
const PAUSE: Duration = Duration::from_secs(60 * 60);

impl Old {
    /// Brings in what is of use of a conversation in the trash.
    pub(super) fn lay_down(&self, id: ThreadId) -> Result<()> {
        if !self.app.coming.begin(id) {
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

/// Brings in what somebody asks for, until there is nothing more that anybody can ask for.
pub(super) fn serve(app: &'static App) {
    let coming = &app.coming;
    while coming.is_asked() {
        let done = Old::again(app).and_then(|old| {
            while let Some((id, is_asked)) = coming.next(true) {
                old.take(id, is_asked);
            }
            notice::tell(app, None);
            app.write(threads::tidy)
        });
        if let Err(error) = done {
            let why = error.problem().message;
            log!("import: what is still in that journal does not come in: {:?}", error.into_anyhow());
            coming.stop(None, why);
            coming.rest(PAUSE);
        }
    }
}

/// A conversation is on the list again: it was in the trash, or its project was off the list. What is still to come of it
/// does now.
pub fn wake(tx: &mut Tx, id: ThreadId) -> Result<()> {
    match came(tx, id)? {
        // That it was not there is known by this mark.
        Some(OUTLINE) => tx.put_document(&mark(id), &ASLEEP)?,
        Some(ASLEEP) => {}
        // With its words here, it goes without the rest once that journal is gone.
        Some(WORDS) if tx.app.dir.join(JOURNAL).exists() => {}
        _ => return Ok(()),
    }
    // Before anybody hears of it: whoever opens it next waits for the rest.
    let app = tx.app;
    tx.live(move |_| app.coming.wake(id));
    Ok(())
}

/// Has what was said in a conversation come before that is packed. Once its journal is gone, it goes without.
pub fn complete(app: &App, id: ThreadId) -> Result<()> {
    if app.dir.join(JOURNAL).exists() { app.coming.wait(&id.to_string()) } else { Ok(()) }
}

/// How many are in the trash.
pub fn in_trash(db: &Db) -> Result<i64> {
    Ok(db.one("SELECT count(*) FROM trash", [])?.unwrap_or_default())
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
