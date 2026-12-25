//! A letter from one conversation to another.

use super::{abroad, changed, check_free, config, directory, mail, refusal};
use crate::{
    contacts,
    error::{Error, Result, refuse},
    group, letters, mochis, projects,
    store::{Db, Tx},
    team,
    timers::{self, Timer},
    turns, words,
};
use api::{
    ThreadId,
    letters::{Address, Correspondent, End, HERE, Letter, Mode, Origin},
    mochis as api_mochis,
    talk::{LONGEST, MergeBackParams, SendParams},
    threads::Thread,
};
use std::time::Duration;

/// How long a letter waits for its reader.
pub const FRESH: Duration = Duration::from_secs(15 * 60);
const FROM_A_MOCHI: Duration = Duration::from_secs(6 * 60 * 60);

/// Writes a letter and has it read, as soon as its reader can or its machine answers.
pub fn post(tx: &mut Tx, letter: Letter) -> Result<()> {
    let (from, Address { core_id, thread_id: to }) = (letter.from.thread_id.thread(), &letter.to);
    letters::write(tx, &letter)?;
    timers::set(tx, &Timer::Stale(letter.id.clone()), letter.expires_at)?;
    from.into_iter().for_each(|from| changed(tx, from));
    if core_id != HERE {
        return if letter.contact.is_some() { contacts::call(tx, core_id) } else { group::call(tx, core_id) };
    }
    let Some(to) = to.thread() else { return Ok(()) };
    changed(tx, to);
    turns::read_letters(tx, to)
}

/// By the agent of a conversation, or by its owner to the agent of somebody else.
pub fn send(tx: &mut Tx, asked: SendParams, origin: Origin) -> Result<Letter> {
    let SendParams { thread_id, to, text, reply_to, request_id } = asked;
    let text = words::text("text", &text, LONGEST, true)?;
    words::text("requestId", &request_id, 128, true)?;
    // Not the name that the letters of a [team](team::send) have, which would take a repeated one for its own.
    let (key, to) = (format!("letter:{thread_id}:{request_id}"), abroad::address(tx.app, to));
    if let Some(made) = turns::made::<String>(tx, Some(&key))? {
        // That of a mochi has an origin of its own, which who sends it does not say.
        let is_by_owner = |origin: Origin| origin == Origin::ContactHuman;
        let is_same = |letter: &Letter| {
            (&letter.text, &letter.to, &letter.reply_to) == (&text, &to, &reply_to)
                && is_by_owner(letter.origin) == is_by_owner(origin)
        };
        return match letters::find(tx, &made)? {
            Some(letter) if is_same(&letter) => letters::sent(tx, letter),
            _ => refuse!("requestId already used for different content"),
        };
    }
    let from = tx.get::<Thread>(thread_id)?;
    let peer = match to.thread_id.thread() {
        Some(id) if to.core_id == HERE => Some(tx.get::<Thread>(id)?),
        None if to.core_id == HERE => return Err(Error::missing("thread", &to.thread_id)),
        _ => None,
    };
    if to.thread_id == from.id {
        refuse!("an agent cannot message itself");
    }
    // Those have rules of their own, and one inbox.
    if let Some(to) = &peer
        && (from.parent_thread_id == Some(to.id) || to.parent_thread_id == Some(from.id))
    {
        return team::send(tx, api::team::SendParams { thread_id, to_thread_id: to.id, text, request_id });
    }
    check_free(tx, from.id)?;
    if tx.caller.is_agent() {
        contacts::refuse_letter(tx, from.id, &to.core_id)?;
    }
    if let Some(name) = &reply_to {
        answers(tx, name, from.id, &to.thread_id)?;
    }
    let letter = match &peer {
        Some(to) => {
            if let Some(why) = refusal(tx, from.id, to)? {
                refuse!("{why}");
            }
            mochis::reached(tx, from.id, to, api_mochis::Origin::Touched)?;
            let origin = if mochis::leads(tx, from.id, to)? { Origin::Resident } else { Origin::Agent };
            named(tx, letters::new(tx, letters::name(), origin, &from, to, text), &from, to)?
        }
        None if contacts::knows(tx, &to.core_id)? => contacts::letter(tx, &from, to, text, origin)?,
        None => mail::letter(tx, &from, to, text)?,
    };
    let expires_at = match letter.origin {
        // A contact that is several machines has longer.
        _ if letter.contact.is_some() => letter.expires_at,
        Origin::Resident => tx.now + FROM_A_MOCHI,
        _ => tx.now + FRESH,
    };
    let letter = Letter { reply_to, expires_at, ..letter };
    turns::remember(tx, Some(&key), &letter.id)?;
    post(tx, letter.clone())?;
    letters::sent(tx, letter)
}

/// A letter with what its ends are now, for whoever reads it once they are gone.
fn named(db: &Db, letter: Letter, from: &Thread, to: &Thread) -> Result<Letter> {
    let own = directory::contact(db, from, config(db, from.id)?)?;
    let from = Correspondent {
        project: own.project,
        agent: Some(own.agent),
        branch: own.branch,
        resources: own.resources,
        mode: own.mode,
        ..letter.from
    };
    Ok(Letter { from, to_project: projects::of(db, to)?.map(|project| project.name), ..letter })
}

/// A letter answers one that came from the same conversation.
fn answers(db: &Db, name: &str, from: ThreadId, to: &End) -> Result<()> {
    let before = letters::find(db, name)?.map(|it| (it.from.thread_id, it.to.thread_id));
    match before.filter(|(writer, reader)| *writer == from || *reader == from) {
        None => refuse!("replyTo must name a message in this thread"),
        Some((writer, reader)) if writer != *to || reader != from => {
            refuse!("replyTo must name an incoming message from this recipient")
        }
        Some(_) => Ok(()),
    }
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
    let text = words::text("summary", &summary, LONGEST, true)?;
    let (own, other) = (config(tx, fork.id)?, config(tx, source.id)?);
    if own.mode == Mode::Off || other.mode == Mode::Off || own.paused {
        refuse!("fork return requires enabled coordination on both threads and an unpaused sender");
    }
    let to = Address { core_id: HERE.into(), thread_id: source.id.into() };
    send(tx, SendParams { thread_id, to, text, reply_to: None, request_id }, Origin::Agent)
}
