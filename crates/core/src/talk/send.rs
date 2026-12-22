//! A letter from one conversation to another.

use super::{changed, config, refusal};
use crate::{
    error::{Result, refuse},
    letters, mochis,
    store::Tx,
    team,
    timers::{self, Timer},
    turns,
};
use api::{
    letters::{Address, HERE, Letter, Mode, Origin},
    mochis as api_mochis,
    talk::{LONGEST, MergeBackParams, SendParams},
    threads::Thread,
};
use std::time::Duration;

/// How long a letter waits for its reader.
const FRESH: Duration = Duration::from_secs(15 * 60);

/// Writes a letter and has it read, as soon as its reader can.
pub fn post(tx: &mut Tx, letter: Letter) -> Result<()> {
    let (from, to, expires) = (letter.from.thread_id, letter.to.thread_id, letter.expires_at);
    letters::write(tx, &letter)?;
    timers::set(tx, &Timer::Stale(letter.id), expires)?;
    changed(tx, from);
    changed(tx, to);
    turns::read_letters(tx, to)
}

pub fn send(tx: &mut Tx, asked: SendParams) -> Result<Letter> {
    let SendParams { thread_id, to, text, reply_to, request_id } = asked;
    let (text, key) = (text.trim().to_string(), format!("{thread_id}:{request_id}"));
    if to.core_id != HERE {
        refuse!("destination machine is not trusted for coordination");
    }
    if text.is_empty() || text.chars().count() > LONGEST {
        refuse!("text: expected 1 to {LONGEST} characters");
    }
    if request_id.is_empty() || request_id.len() > 128 {
        refuse!("requestId: expected 1 to 128 characters");
    }
    if let Some(made) = turns::made::<String>(tx, Some(&key))? {
        return match letters::find(tx, &made)? {
            Some(letter) if letter.text == text && letter.to == to && letter.reply_to == reply_to => Ok(letter),
            _ => refuse!("requestId already used for different content"),
        };
    }
    let (from, to) = (tx.get::<Thread>(thread_id)?, tx.get::<Thread>(to.thread_id)?);
    if from.id == to.id {
        refuse!("an agent cannot message itself");
    }
    // Those have rules of their own, and one inbox.
    if from.parent_thread_id == Some(to.id) || to.parent_thread_id == Some(from.id) {
        return team::send(tx, api::team::SendParams { thread_id, to_thread_id: to.id, text, request_id });
    }
    if config(tx, from.id)?.paused {
        refuse!("coordination paused by the owner");
    }
    if let Some(why) = refusal(tx, from.id, &to)? {
        refuse!("{why}");
    }
    if let Some(name) = &reply_to {
        let Some(before) =
            letters::find(tx, name)?.filter(|it| [it.from.thread_id, it.to.thread_id].contains(&from.id))
        else {
            refuse!("replyTo must name a message in this thread");
        };
        if (before.from.thread_id, before.to.thread_id) != (to.id, from.id) {
            refuse!("replyTo must name an incoming message from this recipient");
        }
    }
    let letter = Letter {
        reply_to,
        expires_at: tx.now + FRESH,
        ..letters::new(tx, letters::name(), Origin::Agent, &from, &to, text)
    };
    let id = letter.id.clone();
    turns::remember(tx, Some(&key), &id)?;
    mochis::reached(tx, from.id, &to, api_mochis::Origin::Touched)?;
    post(tx, letter.clone())?;
    Ok(letters::find(tx, &id)?.unwrap_or(letter))
}

pub fn merge_back(tx: &mut Tx, asked: MergeBackParams) -> Result<Letter> {
    let MergeBackParams { thread_id, summary, request_id } = asked;
    let fork = tx.get::<Thread>(thread_id)?;
    let Some(source) = fork.fork_origin.map(|origin| origin.thread_id).filter(|source| *source != thread_id) else {
        refuse!("threadId: expected a fork with a distinct recorded source");
    };
    let Some(source) = tx.find::<Thread>(source)? else { refuse!("fork source no longer exists") };
    if fork.archived {
        refuse!("fork is archived");
    }
    if source.archived {
        refuse!("fork source is archived");
    }
    if summary.trim().is_empty() || summary.trim().chars().count() > LONGEST {
        refuse!("summary: expected 1 to {LONGEST} characters");
    }
    let (own, other) = (config(tx, fork.id)?, config(tx, source.id)?);
    if own.mode == Mode::Off || other.mode == Mode::Off || own.paused {
        refuse!("fork return requires enabled coordination on both threads and an unpaused sender");
    }
    let to = Address { core_id: HERE.into(), thread_id: source.id };
    send(tx, SendParams { thread_id, to, text: summary, reply_to: None, request_id })
}
