//! The desk of a mochi: the conversations it follows, and what they make it hear.
//!
//! One it started, follows or was given wakes it. One it only wrote to tells it with its next turn what became of it. What
//! a mochi follows by its own choice holds for as long as it may work in that project.

mod pulls;

pub use pulls::{moved as pull_moved, of as pull};

use super::{
    Mochi, called,
    facts::{self, BATCH, Fact},
    of_thread, resident,
    words::{cut, line},
};
use crate::{
    Caller, asks,
    error::{Result, refuse},
    goals, letters, messages,
    store::{Db, Tx},
    threads,
    timers::{self, Timer},
};
use api::{
    MochiId, ThreadId, Time, TurnId,
    letters::{Letter, Origin as LetterOrigin},
    mochis::{Origin, Watch, WatchParams, WatchState, WatchedQuestion},
    permissions::Permission,
    questions::Question,
    threads::{Thread, ThreadStatus},
    turns::{Operation, Turn, TurnStatus},
};
use rusqlite::{
    ToSql,
    types::{Assign, FromSql, FromSqlError, FromSqlResult, ValueRef},
};
use serde_json::json;
use std::{collections::BTreeMap, time::Duration};

/// The conversations that are not archived. The oldest leave the desk.
const MOST: usize = 100;
/// A turn that produces nothing for so long may be stuck.
const SILENT: Duration = Duration::from_secs(20 * 60);
/// An archived one stays a day, and is the last thing its mochi sees of it.
const ARCHIVED: Duration = Duration::from_secs(24 * 60 * 60);
/// A person who is there answers a question before a mochi hears of it.
const GRACE: Duration = Duration::from_secs(3 * 60);
/// How long a conversation whose news was nothing waits before the next, by how often in a row.
const PACE: [Duration; 4] =
    [BATCH, Duration::from_secs(5 * 60), Duration::from_secs(15 * 60), Duration::from_secs(30 * 60)];
/// The characters of an answer that a fact holds, and of one that only waits for the next turn.
const TOLD: usize = 2_000;
const WAITING: usize = 300;
/// What still ties a mochi to a conversation of its desk: its person, or a project where it works.
const HOLDS: &str = "(desk.lasting OR desk.objective IS NOT NULL
    OR desk.origin = 'started' AND mochis.data ->> '$.profile.builtin' IS NOT NULL
    OR EXISTS (SELECT 1 FROM projects WHERE projects.id = threads.project AND NOT coalesce(projects.data ->> 'archived', 0)
               AND coalesce(projects.data ->> 'kind', '') <> 'drafts'))";

/// A column that holds the name of a case.
struct Word(Origin);

impl ToSql for Word {
    fn to_sql(&self, to: Assign) -> rusqlite::Result<()> {
        json!(self.0).as_str().to_sql(to)
    }
}

impl FromSql for Word {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        serde_json::from_value(json!(value.as_str()?)).map(Self).map_err(|error| FromSqlError::Other(error.into()))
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
         WHERE mochi = ?1 AND thread = ?2 AND {HOLDS}"
    );
    Ok(db.one::<i64>(&sql, (mochi, thread))?.is_some())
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
#[derive(Clone)]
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

pub fn watch(tx: &mut Tx, asked: WatchParams) -> Result<Option<Watch>> {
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
    let question = asked.map(|Question { id, text, options, .. }| {
        let options = options.into_iter().map(|option| option.label).collect();
        WatchedQuestion { id, text, options }
    });
    let stalled_since = last_heard(db, &thread)?.filter(|last| *last + SILENT <= Time::now());
    Ok(Watch {
        agent_id,
        thread_id: thread.id,
        state: state(&thread),
        pull_request: pull(db, &thread)?,
        title: thread.title,
        project_id: thread.project_id,
        origin,
        since,
        created_at: thread.created_at,
        stalled_since,
        last_activity_at: thread.updated_at,
        question,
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

/// An active mochi that follows a conversation, whether it only wrote to it, and how often in a row it had nothing to say
/// of it.
struct Follower {
    mochi: MochiId,
    waits: bool,
    quiet: u32,
}

fn followers(db: &Db, thread: ThreadId) -> Result<Vec<Follower>> {
    let sql = format!(
        "SELECT mochis.id, origin = 'touched' AND NOT lasting, quiet FROM desk JOIN mochis ON mochis.id = mochi
         JOIN threads ON threads.id = desk.thread
         WHERE desk.thread = ?1 AND mochis.data ->> '$.profile.status' = 'active' AND {HOLDS}"
    );
    db.all(&sql, [thread], |row| Ok(Follower { mochi: row.get(0)?, waits: row.get(1)?, quiet: row.get(2)? }))
}

/// Has every mochi that follows a conversation told something about it: at once, or with its next turn if that
/// conversation is not to wake it.
fn tell_all(tx: &mut Tx, thread: &Thread, fact: &Fact) -> Result<()> {
    if thread.archived {
        return Ok(());
    }
    for Follower { mochi, waits, .. } in followers(tx, thread.id)? {
        facts::tell(tx, mochi, Fact { thread: Some(thread.id), waits, ..fact.clone() })?;
    }
    Ok(())
}

/// Whether a conversation goes on by itself after a turn, so that what this one said is not its last word.
fn goes_on(db: &Db, thread: &Thread, turn: &Turn, read: &[Letter]) -> Result<bool> {
    // Who wrote reads the answer in a letter, unless it is a mochi, which reads it here.
    let is_mail = |letter: &Letter| letter.origin != LetterOrigin::Resident && !letters::is_family(letter);
    let by_itself = turn.execution.operation == Some(Operation::PullRequest)
        || !read.is_empty() && read.iter().all(is_mail)
        || thread.retry.is_some()
        || thread.wake.is_some()
        || thread.background_work.is_some();
    Ok(by_itself || threads::is_busy(db, thread.id)? || goals::is_at_work(db, thread.id)?)
}

/// A turn of some conversation is over. What nobody has to act on waits longer, by how often the last news was nothing.
pub fn ended(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let thread = tx.get::<Thread>(turn.thread_id)?;
    let followers = followers(tx, thread.id)?;
    let needs = turn.status == TurnStatus::Error;
    let is_upkeep = matches!(turn.execution.operation, Some(Operation::Compact | Operation::Keepalive));
    if thread.archived || is_upkeep || followers.is_empty() {
        return Ok(());
    }
    let read = letters::read_in(tx, turn)?;
    if !needs && goes_on(tx, &thread, turn, &read)? {
        return Ok(());
    }
    let mut asked = vec![];
    for letter in read.iter().filter(|letter| letter.origin == LetterOrigin::Resident) {
        asked.extend(of_thread(tx, letter.from.thread_id)?.map(|mochi| mochi.profile.id));
    }
    let (id, title, status) = (thread.id, json!(thread.title), json!(turn.status));
    let pull = pull(tx, &thread)?.map(|pull| {
        format!(
            "\nPull request #{} {}: {}",
            pull.number,
            json!(pull.state).as_str().unwrap_or_default(),
            json!(pull.url)
        )
    });
    let head = format!(
        "Turn {} in thread {id}, titled {title}.{}\n",
        status.as_str().unwrap_or_default(),
        pull.unwrap_or_default()
    );
    let answer = messages::answer(tx, turn.id)?;
    let said = |answer: &str| format!("{head}Its final answer: {}", json!(answer));
    let whole = answer.as_deref().map_or_else(|| format!("{head}No text answer."), |answer| said(&cut(answer, TOLD)));
    let brief = answer.map(|answer| line(&answer)).filter(|answer| answer.chars().count() > WAITING);
    let brief = brief.map(|answer| said(&format!("{} (the rest: boite threads read {id})", cut(&answer, WAITING - 3))));
    // A failure takes the place of nothing.
    let key = if needs { format!("failed:{id}") } else { facts::turn_key(id) };
    for Follower { mochi, waits, quiet } in followers {
        let is_paced = !needs && !asked.contains(&mochi);
        let after = if is_paced { PACE[(quiet as usize).min(PACE.len() - 1)] } else { BATCH };
        let text = brief.clone().filter(|_| waits).unwrap_or_else(|| whole.clone());
        facts::tell(tx, mochi, Fact { key: key.clone(), text, thread: Some(id), waits, needs, after })?;
    }
    Ok(())
}

/// A conversation waits for a person: its mochi may know the answer.
pub fn asked(tx: &mut Tx, asked: &Question) -> Result<()> {
    let thread = tx.get::<Thread>(asked.thread_id)?;
    let options: BTreeMap<_, _> = asked.options.iter().map(|option| (&option.id, &option.label)).collect();
    let options = if options.is_empty() { String::new() } else { format!("\nOptions, by id: {}", json!(options)) };
    let text = format!(
        "Thread {}, titled {}, asks the user, ask {} (still pending when you read this only if boite thread show lists it).\nQuestion: {}{options}",
        thread.id,
        json!(thread.title),
        asked.id,
        json!(cut(&asked.text, TOLD))
    );
    let fact = Fact { key: format!("ask:{}", asked.id), text, needs: true, after: BATCH, ..Fact::default() };
    tell_all(tx, &thread, &fact)
}

pub fn wants_permission(tx: &mut Tx, asked: &Permission) -> Result<()> {
    let thread = tx.get::<Thread>(asked.thread_id)?;
    let text = format!(
        "Thread {}, titled {}, waits on the user's permission for the tool {}. Only the user can allow it.",
        thread.id,
        json!(thread.title),
        json!(asked.tool_name)
    );
    let fact = Fact { key: format!("permission:{}", asked.id), text, needs: true, after: GRACE, ..Fact::default() };
    tell_all(tx, &thread, &fact)
}

/// A turn began, or a conversation came on a desk: its mochi hears of a turn that says nothing more.
pub fn began(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let at = tx.now + SILENT;
    let on_desk = "SELECT 1 FROM desk JOIN threads ON id = thread WHERE thread = ?1 AND threads.data ->> 'status' = 'running' LIMIT 1";
    tx.one::<i64>(on_desk, [thread])?.map_or(Ok(()), |_| timers::set(tx, &Timer::Silence(thread), at))
}

/// When the agent of a turn that runs and waits for nobody last did something.
fn last_heard(db: &Db, thread: &Thread) -> Result<Option<Time>> {
    if thread.status != ThreadStatus::Running || thread.open_questions > 0 {
        return Ok(None);
    }
    db.one::<Time>("SELECT data ->> 'seen' FROM runs WHERE id = ?1 AND data ->> 'turn' IS NOT NULL", [thread.id])
}

/// Has the mochis of a conversation told, once for each turn, that it says nothing. One that waits for a person is
/// looked at again.
pub fn silence(tx: &mut Tx, id: ThreadId) -> Result<()> {
    let Some(thread) = tx.find::<Thread>(id)? else { return Ok(()) };
    let last = last_heard(tx, &thread)?.unwrap_or(tx.now);
    if last + SILENT > tx.now {
        let is_over = matches!(thread.status, ThreadStatus::Idle | ThreadStatus::Error);
        return if is_over { Ok(()) } else { timers::set(tx, &Timer::Silence(id), last + SILENT) };
    }
    let turn = "SELECT id FROM turns WHERE thread = ?1 AND status = 'running'";
    let Some(turn) = tx.one::<TurnId>(turn, [id])? else { return Ok(()) };
    let text = format!(
        "Thread {id}, titled {}, has a running turn that produced nothing for {} minutes. Read it with boite thread show {id}; steer it with boite send, or stop it with boite thread stop {id}.",
        json!(thread.title),
        (tx.now - last).as_secs() / 60
    );
    let fact = Fact { key: format!("stall:{turn}"), text, needs: true, after: BATCH, ..Fact::default() };
    tell_all(tx, &thread, &fact)?;
    tx.mochis_changed();
    Ok(())
}

/// Somebody answered: what a mochi was not told yet, it need not hear.
pub fn answered(tx: &mut Tx, id: &str) -> Result<()> {
    let sql = "DELETE FROM facts WHERE key IN ('ask:' || ?1, 'permission:' || ?1) AND turn IS NULL";
    tx.execute(sql, [id]).map(drop)
}

/// A mochi heard of some conversations in a turn: one that had nothing to tell it is left alone longer.
pub fn heard(tx: &mut Tx, mochi: MochiId, turn: TurnId, quiet: bool) -> Result<()> {
    let count = if quiet { "quiet + 1" } else { "0" };
    let sql = format!(
        "UPDATE desk SET quiet = {count} WHERE mochi = ?1 AND thread IN (SELECT thread FROM facts WHERE turn = ?2)"
    );
    tx.execute(&sql, (mochi, turn)).map(drop)
}
