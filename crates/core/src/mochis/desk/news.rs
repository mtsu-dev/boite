//! What the conversations on a desk make their mochis hear: how a turn ended, that it waits for a person, that it says
//! nothing.

use super::{HOLDS, SILENT, pull};
use crate::{
    error::Result,
    goals, letters, messages,
    mochis::{
        afar,
        facts::{self, BATCH, Fact},
        of_thread,
        words::{cut, line},
    },
    store::{Db, Tx},
    threads,
    timers::{self, Timer},
};
use api::{
    MochiId, ThreadId, Time, TurnId,
    letters::{Letter, Origin as LetterOrigin},
    permissions::Permission,
    questions::Question,
    threads::{Thread, ThreadStatus},
    turns::{Operation, Turn, TurnStatus},
};
use serde_json::json;
use std::{collections::BTreeMap, time::Duration};

/// A person who is there answers a question before a mochi hears of it.
pub const GRACE: Duration = Duration::from_secs(3 * 60);
/// How long a conversation whose news was nothing waits before the next, by how often in a row.
const PACE: [Duration; 4] =
    [BATCH, Duration::from_secs(5 * 60), Duration::from_secs(15 * 60), Duration::from_secs(30 * 60)];
/// The characters of an answer that a fact holds, and of one that only waits for the next turn.
const TOLD: usize = 2_000;
const WAITING: usize = 300;
/// The same of what a tool is about to do.
const DESCRIBED: usize = 600;

/// An active mochi that follows a conversation, whether it only wrote to it, and how often in a row it had nothing to say
/// of it.
pub(super) struct Follower {
    pub mochi: MochiId,
    pub waits: bool,
    quiet: u32,
}

pub(super) fn followers(db: &Db, thread: ThreadId) -> Result<Vec<Follower>> {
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
    Ok(by_itself || threads::is_busy(db, thread.id)? || goals::goes_on(db, thread.id)?)
}

/// How long the news of a turn waits, by how often the last ones were nothing.
pub fn pace(quiet: u32) -> Duration {
    PACE[(quiet as usize).min(PACE.len() - 1)]
}

/// What a mochi reads of a turn. The answer is cut short for one that is told with its next turn: `at` is how it reads
/// the rest.
pub fn last_word(head: &str, answer: Option<&str>, at: &str, waits: bool) -> String {
    let Some(answer) = answer else { return format!("{head}No text answer.") };
    let brief = Some(line(answer)).filter(|answer| waits && answer.chars().count() > WAITING);
    let answer = match brief {
        Some(answer) => format!("{} (the rest: boite threads read {at})", cut(&answer, WAITING - 3)),
        None => cut(answer, TOLD),
    };
    format!("{head}Its final answer: {}", json!(answer))
}

/// A turn of some conversation is over. What nobody has to act on waits longer, by how often the last news was nothing.
pub fn ended(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let thread = tx.get::<Thread>(turn.thread_id)?;
    let followers = followers(tx, thread.id)?;
    let needs = turn.status == TurnStatus::Error;
    let is_upkeep = matches!(turn.execution.operation, Some(Operation::Compact | Operation::Keepalive));
    let nobody = followers.is_empty() && !afar::is_followed(tx, thread.id)?;
    if thread.archived || is_upkeep || nobody {
        return Ok(());
    }
    let read = letters::read_in(tx, turn)?;
    if !needs && goes_on(tx, &thread, turn, &read)? {
        return Ok(());
    }
    let answer = messages::answer(tx, turn.id)?;
    afar::ended(tx, &thread, turn, &read, answer.as_deref())?;
    let mut asked = vec![];
    for letter in read.iter().filter(|letter| letter.origin == LetterOrigin::Resident) {
        let Some(from) = letter.from.thread_id.thread() else { continue };
        asked.extend(of_thread(tx, from)?.map(|mochi| mochi.profile.id));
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
    // A failure takes the place of nothing.
    let key = if needs { format!("failed:{id}") } else { facts::turn_key(id) };
    for Follower { mochi, waits, quiet } in followers {
        let after = if needs || asked.contains(&mochi) { BATCH } else { pace(quiet) };
        let text = last_word(&head, answer.as_deref(), &id.to_string(), waits);
        facts::tell(tx, mochi, Fact { key: key.clone(), text, thread: Some(id), waits, needs, after })?;
    }
    Ok(())
}

/// A conversation waits for a person: its mochi may know the answer.
pub fn asked(tx: &mut Tx, asked: &Question) -> Result<()> {
    let thread = tx.get::<Thread>(asked.thread_id)?;
    afar::asked(tx, &thread, asked)?;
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
    afar::wants_permission(tx, &thread, asked)?;
    let why = asked.description.as_deref().filter(|why| !why.is_empty());
    let why = why.map(|why| format!(", described as {}", json!(cut(why, DESCRIBED)))).unwrap_or_default();
    let text = format!(
        "Thread {}, titled {}, waits on the user's permission for the tool {}{why}. Only the user can allow it.",
        thread.id,
        json!(thread.title),
        json!(asked.tool_name)
    );
    let fact = Fact { key: format!("permission:{}", asked.id), text, needs: true, after: GRACE, ..Fact::default() };
    tell_all(tx, &thread, &fact)
}

/// When the agent of a turn that runs and waits for nobody last did something.
fn last_heard(db: &Db, thread: &Thread) -> Result<Option<Time>> {
    if thread.status != ThreadStatus::Running || thread.open_questions > 0 {
        return Ok(None);
    }
    db.one::<Time>("SELECT data ->> 'seen' FROM runs WHERE id = ?1 AND data ->> 'turn' IS NOT NULL", [thread.id])
}

/// Since when it says nothing, once that is long.
pub fn stalled(db: &Db, thread: &Thread, now: Time) -> Result<Option<Time>> {
    Ok(last_heard(db, thread)?.filter(|last| *last + SILENT <= now))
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
    afar::answered(tx, id)?;
    let sql = "DELETE FROM facts WHERE key IN ('ask:' || ?1, 'permission:' || ?1) AND turn IS NULL";
    tx.execute(sql, [id]).map(drop)
}

/// A mochi heard of some conversations in a turn: one that had nothing to tell it is left alone longer.
pub fn heard(tx: &mut Tx, mochi: MochiId, turn: TurnId, quiet: bool) -> Result<()> {
    let count = if quiet { "quiet + 1" } else { "0" };
    let sql = format!(
        "UPDATE desk SET quiet = {count} WHERE mochi = ?1 AND thread IN (SELECT thread FROM facts WHERE turn = ?2)"
    );
    tx.execute(&sql, (mochi, turn))?;
    afar::paced(tx, mochi, turn, quiet)
}
