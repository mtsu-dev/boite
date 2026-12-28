//! The desk of a mochi: the conversations it follows, and what they make it hear.
//!
//! One it started, follows or was given wakes it. One it only wrote to tells it with its next turn what became of it. What
//! a mochi follows by its own choice holds for as long as it may work in that project.

mod away;
mod news;
mod pulls;

pub use away::{bring_back, put_away};
pub use news::{GRACE, answered, asked, ended, heard, last_word, pace, silence, stalled, wants_permission};
pub use pulls::{moved as pull_moved, of as pull};

use super::{Mochi, afar, called, resident};
use crate::{
    Caller, asks,
    error::{Result, refuse},
    router::Ctx,
    store::{Db, Tx},
    timers::{self, Timer},
};
use api::{
    MochiId, ThreadId, Time,
    mochis::{Origin, Watch, WatchParams, WatchState, WatchedPull, WatchedQuestion},
    questions::Question,
    threads::{Thread, ThreadStatus},
};
use rusqlite::{
    ToSql,
    types::{Assign, FromSql, FromSqlError, FromSqlResult, ValueRef},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Duration;

/// The conversations that are not archived. The oldest leave the desk.
const MOST: usize = 100;
/// An archived one stays a day, and is the last thing its mochi sees of it.
const ARCHIVED: Duration = Duration::from_secs(24 * 60 * 60);
/// A turn that produces nothing for so long may be stuck.
const SILENT: Duration = Duration::from_secs(20 * 60);
/// What still ties a mochi to a conversation of its desk: its person, or a project where it works.
const HOLDS: &str = "(desk.lasting OR desk.objective IS NOT NULL
    OR desk.origin = 'started' AND mochis.data ->> '$.profile.builtin' IS NOT NULL
    OR EXISTS (SELECT 1 FROM projects WHERE projects.id = threads.project AND NOT coalesce(projects.data ->> 'archived', 0)
               AND coalesce(projects.data ->> 'kind', '') <> 'drafts'))";

/// A column that holds the name of a case.
pub struct Word(pub Origin);

impl ToSql for Word {
    fn to_sql(&self, to: Assign) -> rusqlite::Result<()> {
        json!(self.0).as_str().to_sql(to)
    }
}

impl FromSql for Word {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        api::from_value(&json!(value.as_str()?)).map(Self).map_err(|error| FromSqlError::Other(error.into()))
    }
}

pub struct Followed {
    pub thread: Thread,
    pub origin: Origin,
    pub since: Time,
}

/// The conversations on a desk, those at work first.
pub fn of(db: &Db, mochi: &Mochi, now: Time) -> Result<Vec<Followed>> {
    let sql = format!(
        "SELECT threads.data, origin, since FROM desk JOIN threads ON threads.id = desk.thread JOIN mochis ON mochis.id = mochi
         WHERE mochi = ?1 AND {HOLDS} AND (NOT archived OR coalesce(threads.data ->> 'archivedAt', 0) > ?2)
         ORDER BY archived, since DESC, desk.rowid DESC"
    );
    let rows = db.all(&sql, (mochi.profile.id, Time(now.0 - ARCHIVED.as_millis() as i64)), |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, Word>(1)?.0, row.get(2)?))
    })?;
    rows.into_iter()
        .map(|(thread, origin, since)| Ok(Followed { thread: serde_json::from_str(&thread)?, origin, since }))
        .collect()
}

/// Whether what happens in a conversation still concerns a mochi.
pub fn hears(db: &Db, mochi: MochiId, thread: ThreadId) -> Result<bool> {
    let sql = format!(
        "SELECT 1 FROM desk JOIN threads ON threads.id = desk.thread JOIN mochis ON mochis.id = mochi
         WHERE mochi = ?1 AND desk.thread = ?2 AND {HOLDS}"
    );
    Ok(db.one::<i64>(&sql, (mochi, thread))?.is_some() || afar::hears(db, mochi, thread)?)
}

/// Puts a conversation on a desk. One that was there keeps the stronger reason, and what it was there for before it was
/// given to the mochi.
pub fn follow(tx: &mut Tx, mochi: MochiId, thread: ThreadId, origin: Origin) -> Result<()> {
    let place = places(tx, mochi)?.into_iter().find(|place| place.thread == thread);
    let lasting = origin == Origin::Followed && !matches!(tx.caller, Caller::Agent(_));
    let place = match place {
        None => {
            let pull = Some(pulls::known(tx, thread)?);
            Place { thread, origin, since: tx.now, objective: None, before: None, pull, quiet: 0, lasting }
        }
        Some(place) => {
            let own = Some(place.origin).filter(|own| *own != Origin::Entrusted).or(place.before);
            let own = own.max(Some(origin).filter(|own| *own != Origin::Entrusted));
            let is = place.origin.max(origin);
            let (before, lasting) = (own.filter(|_| is == Origin::Entrusted), place.lasting || lasting);
            Place { origin: is, since: tx.now, before, lasting, ..place }
        }
    };
    put(tx, mochi, &place)?;
    let oldest = "DELETE FROM desk WHERE mochi = ?1 AND thread IN (SELECT thread FROM desk JOIN threads ON id = thread
        WHERE mochi = ?1 AND NOT archived ORDER BY since DESC LIMIT -1 OFFSET ?2)";
    tx.execute(oldest, (mochi, MOST as i64))?;
    began(tx, thread)?;
    tx.mochis_changed();
    Ok(())
}

/// A conversation as a desk has it.
#[derive(Clone, Serialize, Deserialize)]
pub struct Place {
    pub thread: ThreadId,
    pub origin: Origin,
    since: Time,
    /// What its person gave it to the mochi for, and why it was there before that.
    pub objective: Option<String>,
    before: Option<Origin>,
    pull: Option<String>,
    quiet: u32,
    /// Its person put it there.
    lasting: bool,
}

impl Place {
    /// The same place where two have the conversation: for the stronger reason, since the last time.
    pub fn with(self, other: &Self) -> Self {
        let (origin, since) = (self.origin.max(other.origin), self.since.max(other.since));
        // A desk that has it for a reason of its own keeps it when what it was given for is over.
        let own = |place: &Self| Some(place.origin).filter(|origin| *origin != Origin::Entrusted).or(place.before);
        let before = own(&self).max(own(other)).filter(|_| origin == Origin::Entrusted);
        let lasting = self.lasting || other.lasting;
        Self { origin, since, before, lasting, objective: self.objective.or(other.objective.clone()), ..self }
    }
}

pub fn places(db: &Db, mochi: MochiId) -> Result<Vec<Place>> {
    let sql = "SELECT thread, origin, since, objective, pull, quiet, before, lasting FROM desk WHERE mochi = ?1 ORDER BY rowid";
    db.all(sql, [mochi], |row| {
        let Word(origin) = row.get(1)?;
        let before = row.get::<_, Option<Word>>(6)?.map(|Word(before)| before);
        let (thread, since, objective, lasting) = (row.get(0)?, row.get(2)?, row.get(3)?, row.get(7)?);
        Ok(Place { thread, origin, since, objective, before, pull: row.get(4)?, quiet: row.get(5)?, lasting })
    })
}

/// A conversation on a desk of the Boite before this one.
#[derive(Deserialize)]
pub struct Follow {
    pub thread: ThreadId,
    origin: Origin,
    since: Time,
    objective: Option<String>,
    lasting: bool,
    quiet: u32,
    /// The pull requests as it was told of them.
    pulls: Vec<WatchedPull>,
}

/// Says whether the conversation is still there to be followed, and by whom.
pub fn take_over(tx: &mut Tx, mochi: MochiId, former: Follow) -> Result<bool> {
    let Follow { thread, origin: own, since, objective, lasting, quiet, pulls } = former;
    if tx.find::<Thread>(thread)?.is_none() || tx.find::<Mochi>(mochi)?.is_none() {
        return Ok(false);
    }
    let origin = if objective.is_some() { own.max(Origin::Entrusted) } else { own };
    let before = Some(own).filter(|own| *own != origin);
    let pull = Some(pulls::told_of(&pulls)?);
    put(tx, mochi, &Place { thread, origin, since, objective, before, pull, quiet, lasting })?;
    Ok(true)
}

/// What a mochi was told there of the pull requests of a place that it has here too is no news any more.
pub fn told(tx: &mut Tx, mochi: MochiId, former: &Follow) -> Result<()> {
    pulls::told_too(tx, mochi, former.thread, &former.pulls)
}

/// Has a mochi have a conversation like that, whatever it was to it before. No other keeps what it was given for.
pub fn put(tx: &mut Tx, mochi: MochiId, place: &Place) -> Result<()> {
    let Place { thread, origin, since, objective, before, pull, quiet, lasting } = place;
    if objective.is_some() {
        tx.execute("UPDATE desk SET objective = NULL WHERE thread = ?1", [thread])?;
    }
    let sql = "INSERT OR REPLACE INTO desk (mochi, thread, origin, since, objective, before, pull, quiet, lasting)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)";
    tx.execute(sql, (mochi, thread, Word(*origin), since, objective, before.map(Word), pull, quiet, lasting))?;
    tx.mochis_changed();
    Ok(())
}

/// What a mochi was given a conversation for is over: it keeps one that it had before.
pub fn release(tx: &mut Tx, mochi: MochiId, thread: ThreadId) -> Result<()> {
    let own = "UPDATE desk SET origin = coalesce(before, origin), before = NULL, objective = NULL
        WHERE mochi = ?1 AND thread = ?2 AND (before IS NOT NULL OR origin <> 'entrusted')";
    if tx.execute(own, (mochi, thread))? == 0 {
        leave(tx, mochi, thread)?;
    }
    tx.mochis_changed();
    Ok(())
}

pub fn leave(tx: &mut Tx, mochi: MochiId, thread: ThreadId) -> Result<()> {
    tx.execute("DELETE FROM desk WHERE mochi = ?1 AND thread = ?2", (mochi, thread))?;
    tx.execute("DELETE FROM facts WHERE mochi = ?1 AND thread = ?2 AND turn IS NULL", (mochi, thread))?;
    tx.mochis_changed();
    Ok(())
}

/// Whether a mochi began a conversation that it still follows.
pub fn started(db: &Db, mochi: MochiId, thread: ThreadId) -> Result<bool> {
    let sql = "SELECT 1 FROM desk WHERE mochi = ?1 AND thread = ?2 AND origin = 'started'";
    Ok(db.one::<i64>(sql, (mochi, thread))?.is_some())
}

pub fn all_started(db: &Db, mochi: MochiId) -> Result<Vec<ThreadId>> {
    db.all("SELECT thread FROM desk WHERE mochi = ?1 AND origin = 'started'", [mochi], |row| row.get(0))
}

/// A conversation that somebody works in by themselves: no mochi, no helper.
fn refuse_unwatchable(tx: &Tx, thread: ThreadId) -> Result<Thread> {
    let thread = tx.get::<Thread>(thread)?;
    if thread.agent_session_id.is_some() {
        refuse!("watch: {} is the conversation of a mochi; write to it instead", thread.id);
    }
    if thread.parent_thread_id.is_some() {
        refuse!("watch: {} works for another conversation; watch that one", thread.id);
    }
    if thread.archived {
        refuse!("watch: {} is archived", thread.id);
    }
    Ok(thread)
}

pub async fn watch(ctx: Ctx, asked: WatchParams) -> Result<Option<Watch>> {
    let Some(machine) = &asked.machine else {
        return ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| watch_here(tx, asked));
    };
    let mochi = ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| called(tx, asked.who))?;
    afar::watch(ctx.app, mochi, machine, asked.watch_thread_id, asked.watched).await
}

fn watch_here(tx: &mut Tx, asked: WatchParams) -> Result<Option<Watch>> {
    let mochi = called(tx, asked.who)?;
    if !asked.watched {
        leave(tx, mochi.profile.id, asked.watch_thread_id)?;
        return Ok(None);
    }
    let thread = refuse_unwatchable(tx, asked.watch_thread_id)?;
    let is_it = |followed: &Followed| followed.thread.id == thread.id;
    let is_there = of(tx, &mochi, tx.now)?.iter().any(is_it);
    if matches!(tx.caller, Caller::Agent(_)) && !is_there && !resident::leads(tx, &mochi, &thread)? {
        refuse!(
            "watch: {} is outside the active projects available to you; the user can put it on your desk",
            thread.id
        );
    }
    follow(tx, mochi.profile.id, thread.id, Origin::Followed)?;
    let followed = of(tx, &mochi, tx.now)?.into_iter().find(is_it);
    followed.map(|followed| shown(tx, mochi.profile.id, followed)).transpose()
}

pub fn shown(db: &Db, agent_id: MochiId, followed: Followed) -> Result<Watch> {
    let Followed { thread, origin, since } = followed;
    let asked = asks::questions(db, Some(thread.id))?.into_iter().next();
    let question =
        asked.map(|Question { id, text, options, multiple, setting, agent_setting, mail_access, .. }| {
            // One that takes more than one of its words, or that lets something change or be read, is answered where all of it is seen.
            let is_card = multiple || setting.is_some() || agent_setting.is_some() || mail_access.is_some();
            let options = options.into_iter().filter(|_| !is_card).map(|option| option.label).collect();
            WatchedQuestion { id, text, options }
        });
    let stalled_since = stalled(db, &thread, Time::now())?;
    Ok(Watch {
        agent_id,
        thread_id: thread.id,
        state: state(&thread),
        pull_request: pull(db, &thread)?,
        title: thread.title,
        project_id: thread.project_id.map(|id| id.to_string()),
        origin,
        since,
        created_at: Some(thread.created_at),
        stalled_since,
        last_activity_at: thread.updated_at,
        question,
        core_id: None,
        machine: None,
        unreachable: None,
    })
}

pub fn state(thread: &Thread) -> WatchState {
    match thread.status {
        _ if thread.archived && thread.done_at.is_some() => WatchState::Done,
        _ if thread.archived => WatchState::Archived,
        _ if thread.open_questions > 0 => WatchState::NeedsYou,
        ThreadStatus::Waiting => WatchState::NeedsYou,
        ThreadStatus::Running => WatchState::Working,
        ThreadStatus::Queued => WatchState::Queued,
        ThreadStatus::Error => WatchState::Failed,
        ThreadStatus::Idle => WatchState::Idle,
    }
}

/// A turn began, or a conversation came on a desk: its mochi hears of a turn that says nothing more.
pub fn began(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let at = tx.now + SILENT;
    let on_desk = "SELECT 1 FROM desk JOIN threads ON id = thread WHERE thread = ?1 AND threads.data ->> 'status' = 'running' LIMIT 1";
    tx.one::<i64>(on_desk, [thread])?.map_or(Ok(()), |_| timers::set(tx, &Timer::Silence(thread), at))
}
