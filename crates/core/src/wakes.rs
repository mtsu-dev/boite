//! Wakes from outside: a job of BoiteOS that an agent started has ended, and nobody waited for it. BoiteOS runs
//! `boite threads job-wake`, and reads what became of it: `docs/internals/job-wakes.md` is what both hold to.
//!
//! A wake is a [letter](letters) of a conversation to itself, named after the job, so one that is told again is there
//! already. The agent reads all of them in one turn, once it is free.

use crate::{
    error::{Error, Result, log},
    letters, mochis,
    router::Routes,
    store::{Db, Tx},
    talk, team, turns,
};
use api::{
    ThreadId,
    letters::{Letter, Origin},
    moves::MachineMove,
    threads::Thread,
    turns::{Operation, Turn, TurnStatus},
    wakes::{JobWake, JobWakeParams, Outcome},
};
use serde::Deserialize;

/// The longest name of a job, and the most that is kept of what it says, in bytes.
const NAME: usize = 128;
const TEXT: usize = 8 * 1024;
/// How many jobs one turn has the words of. The others are only named.
const TOLD: usize = 20;

pub fn routes(routes: &mut Routes) {
    routes.write::<JobWake>(|tx, asked| {
        let (thread, job) = (asked.thread_id.clone(), asked.job.clone());
        let outcome = take(tx, asked)?;
        log!(Info, "job {job} of {}: {outcome:?}", thread.parse::<ThreadId>().map_or("?".into(), |id| id.to_string()));
        Ok(outcome)
    });
}

fn take(tx: &mut Tx, JobWakeParams { thread_id, job, text }: JobWakeParams) -> Result<Outcome> {
    if job.is_empty() || job.len() > NAME || !job.chars().all(|c| c.is_ascii_alphanumeric() || "._:-".contains(c)) {
        let expected = "a BoiteOS job id such as j123 (letters, digits and ._:-, at most";
        return Err(Error::Invalid(format!("job: expected {expected} {NAME})")));
    }
    let ignored = |reason: &str| Ok(Outcome::Ignored { reason: reason.into() });
    let Some(thread) = thread_id.parse().ok().map(|id| tx.find::<Thread>(id)).transpose()?.flatten() else {
        return ignored("unknown or deleted thread");
    };
    if thread.archived {
        return ignored("archived thread");
    }
    if team::step(tx, thread.id)?.is_some() || team::council(tx, thread.id)?.is_some() {
        return ignored("a workflow step or a reviewer answers its run once");
    }
    if matches!(thread.machine_move, Some(MachineMove::Moved { .. })) {
        return ignored("the thread moved to another machine");
    }
    if talk::is_held(tx, thread.id)? || thread.parent_thread_id.is_some() && team::is_held(tx, &thread)? {
        return ignored("the thread is paused");
    }
    let id = format!("job:{}:{job}", thread.id);
    if letters::find(tx, &id)?.is_some() {
        return Ok(Outcome::Duplicate);
    }
    let text = text.trim();
    if text.is_empty() {
        return ignored("empty text");
    }
    let end = text.floor_char_boundary(TEXT);
    let cut = if end < text.len() { format!("\n[cut: {} more bytes]", text.len() - TEXT) } else { String::new() };
    let text = format!("{}{cut}", &text[..end]);
    letters::write(tx, &letters::new(tx, id, Origin::Result, &thread, &thread, text))?;
    Ok(match read(tx, thread.id)? {
        Some(turn) if turn.status == TurnStatus::Running => Outcome::Started { turn_id: turn.id },
        _ => Outcome::Queued,
    })
}

/// A job that ended in the time of the core before this one, whose agent had no moment to hear of it.
#[derive(Deserialize)]
pub struct Ended {
    job: String,
    text: String,
}

pub fn take_over(tx: &mut Tx, id: ThreadId, ended: Vec<Ended>) -> Result<()> {
    let thread = tx.get::<Thread>(id)?;
    let ended = ended.into_iter().filter(|_| !thread.archived);
    for Ended { job, text } in ended {
        letters::write(tx, &letters::new(tx, format!("job:{id}:{job}"), Origin::Result, &thread, &thread, text))?;
    }
    Ok(())
}

fn waiting(db: &Db, thread: ThreadId) -> Result<Vec<Letter>> {
    letters::all(db, "WHERE reader = ?1 AND sender = reader AND status = 'received' ORDER BY seq", [thread])
}

/// Has an agent that is free read of every job that ended, in a turn of its own.
pub fn read(tx: &mut Tx, id: ThreadId) -> Result<Option<Turn>> {
    let ended = waiting(tx, id)?;
    let thread = tx.get::<Thread>(id)?;
    if ended.is_empty() || thread.retry.is_some() || !turns::is_free(tx, id)? {
        return Ok(None);
    }
    if mochis::holds(tx, id, mochis::Source::Background)? {
        return Ok(None);
    }
    letters::deliver(tx, &thread, &ended)?;
    let turn = turns::add_alone(tx, id, Operation::Background, prompt(&thread, &ended), "Job ended")?;
    turns::pump(tx, id)?;
    tx.find(turn.id)
}

/// A person stopped or paused its agent: it is not told later either. Says whether there was something to tell.
pub fn forget(tx: &mut Tx, thread: ThreadId) -> Result<bool> {
    let sql = "UPDATE letters SET data = json_set(data, '$.status', 'expired')
                WHERE reader = ?1 AND sender = reader AND status = 'received'";
    Ok(tx.execute(sql, [thread])? > 0)
}

fn prompt(thread: &Thread, ended: &[Letter]) -> String {
    let mut said = match ended.len() {
        1 => {
            "A BoiteOS job this thread started ended; BoiteOS has marked it read. Act on its result, or end your turn \
              if you already have it."
                .to_string()
        }
        count => format!(
            "{count} BoiteOS jobs this thread started ended; BoiteOS has marked them read. Act on their results, or \
             end your turn if you already have them."
        ),
    };
    for (index, letter) in ended.iter().enumerate() {
        let job = letter.id.splitn(3, ':').last().unwrap_or_default();
        said += &if index < TOLD {
            format!("\n\nJob {job}:\n{}", letter.text)
        } else {
            let why = format!("(its text is left out: more than {TOLD} jobs ended while this thread was busy)");
            format!("\n\nJob {job}:\n{why}")
        };
    }
    if thread.parent_thread_id.is_some() {
        said += "\n\nYour answer to this turn goes to your parent's conversation, as your answers to its tasks do.";
    }
    said
}
