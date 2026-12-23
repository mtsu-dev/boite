//! The desk of a mochi: the conversations it follows, and what they make it hear.
//!
//! One it started, follows or was given wakes it. One it only wrote to, and those of its projects, tell it only what
//! fails or waits for a person, with its next turn unless its person wants it woken for that.

use super::{
    Mochi, called,
    facts::{self, BATCH, Fact},
    resident,
    words::{cut, text},
};
use crate::{
    Caller, asks,
    error::{Result, refuse},
    messages, pulls,
    store::{Db, Tx},
    timers::{self, Timer},
};
use api::{
    MochiId, ThreadId, Time, TurnId,
    mochis::{
        Checks, EntrustParams, Entrusted, Origin, PullState, Standing, Watch, WatchParams, WatchState, WatchedPull,
        WatchedQuestion,
    },
    permissions::Permission,
    pulls as api_pulls,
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
const MOST: usize = 200;
/// A turn that produces nothing for so long may be stuck.
const SILENT: Duration = Duration::from_secs(20 * 60);
/// An archived one stays a week, and is the last thing its mochi sees of it.
const ARCHIVED: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// A person who is there answers a question before a mochi hears of it.
const GRACE: Duration = Duration::from_secs(2 * 60);
/// How long a conversation whose news was nothing waits before the next, by how often in a row.
const PACE: [Duration; 4] =
    [BATCH, Duration::from_secs(5 * 60), Duration::from_secs(15 * 60), Duration::from_secs(30 * 60)];
/// The characters of an answer that a fact holds.
const TOLD: usize = 2_000;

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
    let sql = "SELECT data, origin, since FROM desk JOIN threads ON id = thread WHERE mochi = ?1
        AND (NOT archived OR coalesce(data ->> 'archivedAt', 0) > ?2) ORDER BY archived, since DESC, desk.rowid DESC";
    let rows = db.all(sql, (mochi.profile.id, Time(now.0 - ARCHIVED.as_millis() as i64)), |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, Word>(1)?.0, row.get(2)?))
    })?;
    rows.into_iter()
        .map(|(thread, origin, since)| Ok(Followed { thread: serde_json::from_str(&thread)?, origin, since }))
        .collect()
}

/// Puts a conversation on a desk. One that was there keeps the stronger reason.
pub fn follow(tx: &mut Tx, mochi: MochiId, thread: ThreadId, origin: Origin) -> Result<()> {
    let known = "SELECT origin FROM desk WHERE mochi = ?1 AND thread = ?2";
    let before = tx.all(known, (mochi, thread), |row| row.get::<_, Word>(0))?.pop();
    let origin = before.map_or(origin, |Word(before)| before.max(origin));
    let pull = pull_word(tx, &tx.get(thread)?)?;
    let sql = "INSERT INTO desk (mochi, thread, origin, since, pull) VALUES (?1, ?2, ?3, ?4, ?5)
        ON CONFLICT (mochi, thread) DO UPDATE SET origin = ?3, since = ?4";
    tx.execute(sql, (mochi, thread, Word(origin), tx.now, pull))?;
    let oldest = "DELETE FROM desk WHERE mochi = ?1 AND thread IN (SELECT thread FROM desk JOIN threads ON id = thread
        WHERE mochi = ?1 AND NOT archived ORDER BY since DESC LIMIT -1 OFFSET ?2)";
    tx.execute(oldest, (mochi, MOST as i64))?;
    began(tx, thread)?;
    tx.mochis_changed();
    Ok(())
}

fn leave(tx: &mut Tx, mochi: MochiId, thread: ThreadId) -> Result<()> {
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

/// A person gives a conversation to a mochi, which brings it to its end, or takes it back.
pub fn entrust(tx: &mut Tx, asked: EntrustParams) -> Result<Option<Entrusted>> {
    let thread_id = asked.thread_id;
    let before = entrusted(tx, Some(thread_id))?.pop();
    let Some(agent_id) = asked.agent_id else {
        if let Some(before) = before {
            let sql = "UPDATE desk SET origin = ?3, objective = NULL WHERE mochi = ?1 AND thread = ?2";
            tx.execute(sql, (before.agent_id, thread_id, Word(Origin::Followed)))?;
            tx.mochis_changed();
        }
        return Ok(None);
    };
    let thread = refuse_unwatchable(tx, thread_id)?;
    let mochi = tx.get::<Mochi>(agent_id)?;
    if mochi.profile.own.status != Standing::Active {
        refuse!("agentId: {} is not active; wake it first", mochi.name());
    }
    if let Some(before) = before.filter(|before| before.agent_id != agent_id) {
        leave(tx, before.agent_id, thread_id)?;
    }
    let objective = text("objective", asked.objective.as_deref().unwrap_or(&thread.title), 2_000, true)?;
    follow(tx, agent_id, thread_id, Origin::Entrusted)?;
    tx.execute("UPDATE desk SET objective = ?3 WHERE mochi = ?1 AND thread = ?2", (agent_id, thread_id, &objective))?;
    let text = format!(
        "The user entrusted thread {thread_id}, titled {}, to you, with this objective: {}. Read it with boite thread show {thread_id}, steer it with boite send {thread_id} until the objective is met and checked, then tell the user the outcome.",
        json!(thread.title),
        json!(objective)
    );
    let key = format!("entrusted:{thread_id}");
    facts::tell(tx, agent_id, Fact { key, text, thread: Some(thread_id), ..Fact::default() })?;
    Ok(entrusted(tx, Some(thread_id))?.pop())
}

pub fn entrusted(db: &Db, only: Option<ThreadId>) -> Result<Vec<Entrusted>> {
    let sql = "SELECT thread, mochi, objective, since FROM desk
        WHERE objective IS NOT NULL AND (?1 IS NULL OR thread = ?1) ORDER BY since";
    db.all(sql, [only], |row| {
        Ok(Entrusted { thread_id: row.get(0)?, agent_id: row.get(1)?, objective: row.get(2)?, at: row.get(3)? })
    })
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

pub fn pull(db: &Db, thread: &Thread) -> Result<Option<WatchedPull>> {
    let Some(link) = pulls::shown(db, thread.id)? else { return Ok(None) };
    let state = match link.state {
        api_pulls::PullState::Merged => PullState::Merged,
        api_pulls::PullState::Closed => PullState::Closed,
        api_pulls::PullState::Open if link.draft => PullState::Draft,
        api_pulls::PullState::Open => PullState::Open,
    };
    let is_over = matches!(state, PullState::Merged | PullState::Closed);
    let watched = thread.pull_request_watches.iter().find(|watch| watch.url == link.url && !is_over);
    let checks =
        watched.and_then(|watch| watch.seen.as_ref()).map(|seen| &seen.checks).filter(|checks| checks.total > 0);
    let checks = checks.map(|checks| match (checks.failed, checks.running) {
        (1.., _) => Checks::Failing,
        (0, 1..) => Checks::Pending,
        (0, 0) => Checks::Passing,
    });
    Ok(Some(WatchedPull { number: link.number, url: link.url, state, checks }))
}

/// What a mochi is told of only once: `merged`, or that its checks fail.
fn pull_word(db: &Db, thread: &Thread) -> Result<Option<String>> {
    Ok(pull(db, thread)?.and_then(|pull| match pull {
        WatchedPull { state: PullState::Merged, url, .. } => Some(format!("merged {url}")),
        WatchedPull { checks: Some(Checks::Failing), url, .. } => Some(format!("failing {url}")),
        _ => None,
    }))
}

/// A pull request of a conversation is no longer what it was.
pub fn pull_moved(tx: &mut Tx, id: ThreadId) -> Result<()> {
    let sql = "SELECT mochi, pull FROM desk WHERE thread = ?1";
    let on = tx.all(sql, [id], |row| Ok((row.get::<_, MochiId>(0)?, row.get::<_, Option<String>>(1)?)))?;
    let Some(thread) = tx.find::<Thread>(id)?.filter(|_| !on.is_empty()) else { return Ok(()) };
    tx.mochis_changed();
    let (word, Some(pull)) = (pull_word(tx, &thread)?, pull(tx, &thread)?) else { return Ok(()) };
    let (title, url, number) = (json!(thread.title), json!(pull.url), pull.number);
    for (mochi, _) in on.into_iter().filter(|(_, before)| *before != word) {
        tx.execute("UPDATE desk SET pull = ?3 WHERE mochi = ?1 AND thread = ?2", (mochi, id, &word))?;
        let (text, needs) = if pull.state == PullState::Merged {
            let done = format!("Mark the thread done (boite thread done {id}) once nothing is left in it.");
            (format!("Pull request #{number} of thread {id}, titled {title}, was merged: {url}. {done}"), false)
        } else if word.is_some() {
            let steer = format!("steer it with boite send {id} if it is not fixing them.");
            (format!("Checks fail on pull request #{number} of thread {id}, titled {title}: {url}. {steer}"), true)
        } else {
            continue;
        };
        let key = format!("pull:{}", pull.url);
        facts::tell(tx, mochi, Fact { key, text, thread: Some(id), needs, after: BATCH, ..Fact::default() })?;
    }
    Ok(())
}

/// Has every mochi that follows a conversation told something about it: at once, or with its next turn if that
/// conversation is not to wake it. What nobody has to act on waits longer, by how often the last news was nothing.
fn tell_all(tx: &mut Tx, thread: &Thread, fact: &Fact) -> Result<()> {
    if thread.archived {
        return Ok(());
    }
    let on = "SELECT mochis.id, origin, quiet FROM desk JOIN mochis ON mochis.id = mochi
        WHERE desk.thread = ?1 AND mochis.data ->> '$.profile.status' = 'active'";
    let on = tx.all(on, [thread.id], |row| Ok((row.get(0)?, row.get::<_, Word>(1)?.0, row.get::<_, i64>(2)?)))?;
    for (mochi, origin, quiet) in on {
        let waits = origin == Origin::Touched;
        let after = if fact.needs { fact.after } else { PACE[(quiet as usize).min(PACE.len() - 1)] };
        facts::tell(tx, mochi, Fact { thread: Some(thread.id), waits, after, ..fact.clone() })?;
    }
    Ok(())
}

/// A turn of some conversation is over, and nothing goes on there by itself.
pub fn ended(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let thread = tx.get::<Thread>(turn.thread_id)?;
    let needs = turn.status == TurnStatus::Error;
    let goes_on = !needs && (thread.retry.is_some() || thread.wake.is_some() || thread.background_work.is_some());
    if goes_on || turn.execution.operation == Some(Operation::Compact) {
        return Ok(());
    }
    let (id, title, status) = (thread.id, json!(thread.title), json!(turn.status));
    let answer = match messages::answer(tx, turn.id)? {
        Some(answer) => format!("Its final answer: {}", json!(cut(&answer, TOLD))),
        None => "No text answer.".into(),
    };
    let text = format!("Turn {} in thread {id}, titled {title}.\n{answer}", status.as_str().unwrap_or_default());
    tell_all(tx, &thread, &Fact { key: format!("turn:{id}"), text, needs, after: BATCH, ..Fact::default() })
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
