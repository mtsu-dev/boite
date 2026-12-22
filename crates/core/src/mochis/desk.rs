//! The desk of a mochi: the conversations it follows, and what they make it hear.
//!
//! One it started, follows or was given wakes it. One it only wrote to, and those of its projects, tell it only what
//! fails or waits for a person, with its next turn unless its person wants it woken for that.

use super::{
    Mochi, all, called,
    profile::text,
    wakes::{self, BATCH, Fact},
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
    projects::Project,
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
use std::time::Duration;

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
    let is_there = of(tx, &mochi, tx.now)?.iter().any(|followed| followed.thread.id == thread.id);
    if matches!(tx.caller, Caller::Agent(_)) && !is_there && !leads(tx, &thread)? {
        refuse!(
            "watch: {} is outside the active projects available to you; the user can put it on your desk",
            thread.id
        );
    }
    follow(tx, mochi.profile.id, thread.id, Origin::Followed)?;
    let now = tx.now;
    let followed = of(tx, &mochi, now)?.into_iter().find(|followed| followed.thread.id == thread.id);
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
    let fact = Fact { key, text, thread: Some(thread_id), wakes: true, needs: false, at: tx.now };
    wakes::tell(tx, agent_id, fact)?;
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
        let fact = Fact { key, text, thread: Some(id), wakes: true, needs, at: tx.now + BATCH };
        wakes::tell(tx, mochi, fact)?;
    }
    Ok(())
}

/// The mochis that have a conversation on their desk, and whether what happens there wakes them.
fn listeners(tx: &Tx, thread: &Thread) -> Result<Vec<(MochiId, bool)>> {
    if thread.archived {
        return Ok(vec![]);
    }
    let on = "SELECT mochi, origin FROM desk WHERE thread = ?1";
    let mut on = tx.all(on, [thread.id], |row| Ok((row.get(0)?, row.get::<_, Word>(1)?.0 > Origin::Touched)))?;
    let active: Vec<_> = all(tx)?.into_iter().map(|mochi| mochi.profile).collect();
    on.retain(|(id, _)| active.iter().any(|mochi| mochi.id == *id && mochi.own.status == Standing::Active));
    Ok(on)
}

/// A turn of some conversation is over, and nothing goes on there by itself.
pub fn ended(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let thread = tx.get::<Thread>(turn.thread_id)?;
    let failed = turn.status == TurnStatus::Error;
    let goes_on = !failed && (thread.retry.is_some() || thread.wake.is_some() || thread.background_work.is_some());
    if goes_on || turn.execution.operation == Some(Operation::Compact) {
        return Ok(());
    }
    for (id, wakes) in listeners(tx, &thread)? {
        let status = json!(turn.status);
        let title = json!(thread.title);
        let head = format!("Turn {} in thread {}, titled {title}.", status.as_str().unwrap_or_default(), thread.id);
        let answer = messages::answer(tx, turn.id)?.map(|answer| cut(&answer, TOLD));
        let answer = answer.map_or("No text answer.".into(), |answer| format!("Its final answer: {}", json!(answer)));
        let quiet = "SELECT quiet FROM desk WHERE mochi = ?1 AND thread = ?2";
        let quiet = tx.one::<i64>(quiet, (id, thread.id))?.unwrap_or_default() as usize;
        let at = tx.now + if failed { BATCH } else { PACE[quiet.min(PACE.len() - 1)] };
        let (key, text) = (format!("turn:{}", thread.id), format!("{head}\n{answer}"));
        let fact = Fact { key, text, thread: Some(thread.id), wakes, needs: failed, at };
        wakes::tell(tx, id, fact)?;
    }
    Ok(())
}

pub fn cut(answer: &str, most: usize) -> String {
    let mut cut: String = answer.chars().take(most).collect();
    if cut.len() < answer.len() {
        cut += "...";
    }
    cut
}

/// A conversation waits for a person: its mochi may know the answer.
pub fn asked(tx: &mut Tx, asked: &Question) -> Result<()> {
    let thread = tx.get::<Thread>(asked.thread_id)?;
    let options: serde_json::Map<_, _> =
        asked.options.iter().map(|option| (option.id.clone(), json!(option.label))).collect();
    let options = if options.is_empty() { String::new() } else { format!("\nOptions, by id: {}", json!(options)) };
    for (mochi, wakes) in listeners(tx, &thread)? {
        let (id, title, question) = (thread.id, json!(thread.title), json!(cut(&asked.text, TOLD)));
        let text = format!(
            "Thread {id}, titled {title}, asks the user, ask {} (still pending when you read this only if boite thread show lists it).\nQuestion: {question}{options}",
            asked.id
        );
        let (key, at) = (format!("ask:{}", asked.id), tx.now + BATCH);
        let fact = Fact { key, text, thread: Some(id), wakes, needs: true, at };
        wakes::tell(tx, mochi, fact)?;
    }
    Ok(())
}

pub fn wants_permission(tx: &mut Tx, asked: &Permission) -> Result<()> {
    let thread = tx.get::<Thread>(asked.thread_id)?;
    for (mochi, wakes) in listeners(tx, &thread)? {
        let (id, title, tool) = (thread.id, json!(thread.title), json!(asked.tool_name));
        let text = format!(
            "Thread {id}, titled {title}, waits on the user's permission for the tool {tool}. Only the user can allow it."
        );
        let key = format!("permission:{}", asked.id);
        let fact = Fact { key, text, thread: Some(id), wakes, needs: true, at: tx.now + GRACE };
        wakes::tell(tx, mochi, fact)?;
    }
    Ok(())
}

/// A turn began, or a conversation came on a desk: its mochi hears of a turn that says nothing more.
pub fn began(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let at = tx.now + SILENT;
    let on_desk = "SELECT 1 FROM desk JOIN threads ON id = thread WHERE thread = ?1 AND threads.data ->> 'status' = 'running' LIMIT 1";
    let is_on = tx.one::<i64>(on_desk, [thread])?.is_some();
    if is_on { timers::set(tx, &Timer::Silence(thread), at) } else { Ok(()) }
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
    for (mochi, wakes) in listeners(tx, &thread)? {
        let text = format!(
            "Thread {id}, titled {}, has a running turn that produced nothing for {} minutes. Read it with boite thread show {id}; steer it with boite send, or stop it with boite thread stop {id}.",
            json!(thread.title),
            (tx.now.0 - last.0) / 60_000
        );
        let key = format!("stall:{turn}");
        let at = tx.now + BATCH;
        let fact = Fact { key, text, thread: Some(id), wakes, needs: true, at };
        wakes::tell(tx, mochi, fact)?;
    }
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

/// The projects where the mochis work: those that are there, but for the drafts of their person.
pub fn projects(db: &Db) -> Result<Vec<Project>> {
    db.rows(
        "WHERE NOT coalesce(data ->> 'archived', 0) AND coalesce(data ->> 'kind', '') <> 'drafts' ORDER BY rowid",
        [],
    )
}

/// Whether a mochi does in a conversation what its person would.
pub fn leads(db: &Db, thread: &Thread) -> Result<bool> {
    let is_other = thread.agent_session_id.is_some() || thread.parent_thread_id.is_some();
    Ok(!is_other && projects(db)?.iter().any(|project| Some(project.id) == thread.project_id))
}
