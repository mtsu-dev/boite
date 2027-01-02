//! The sessions a conversation left with its other accounts.
//!
//! An account knows nothing of what another one's agent keeps. When a conversation moves, the session it leaves is still
//! there and knows all that was said until then. Coming back to it costs only what was said since, where a new one has
//! to be told the whole conversation in excerpts.
//!
//! A turn that began before the move, or was asked for, stays with the account it was for. It ends [elsewhere](Its), in
//! the session that was left.

use super::{Turn, resume::forget_session};
use crate::{
    error::Result,
    guide,
    messages::{self, Place, Since},
    store::{Db, Document, Tx},
};
use api::{
    AccountId, MessageId, ThreadId, TurnId,
    accounts::Account,
    threads::{Context, PromptCache, Thread},
    turns::{Operation, TurnStatus},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Default, Serialize, Deserialize)]
pub struct Left {
    /// The number the conversation's session had when it came to its account. A turn with a lower one is elsewhere.
    since: u64,
    saved: BTreeMap<AccountId, Saved>,
    missed: Option<Missed>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Saved {
    provider: String,
    session: Option<String>,
    resume_at: Option<String>,
    /// The number it had.
    generation: u64,
    /// The last turn that was answered in it. One that was stopped or failed may be missing from it.
    after: Option<TurnId>,
    /// An agent finds its session by the folder it ran in.
    cwd: String,
    model: Option<String>,
    context: Option<Context>,
    prompt_cache: Option<PromptCache>,
}

/// The session a conversation came back to has not been told what was said after a turn.
#[derive(Clone, Copy, Serialize, Deserialize)]
struct Missed {
    generation: u64,
    after: TurnId,
    /// Where in that turn, if it was not over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place: Option<Place>,
    /// All that was said until then is a summary now, instead of the session as it was.
    #[serde(default)]
    is_summed: bool,
    /// The number it had when the conversation left it. A turn of that time may still be in it.
    #[serde(default)]
    before: Option<u64>,
}

impl Document for Left {
    const NAME: &'static str = "left";
    type Id = ThreadId;
}

/// The session a turn is said in.
pub struct Its {
    pub session: Option<String>,
    pub resume_at: Option<String>,
    pub generation: u64,
    /// It is to be told what was said from there on.
    pub missed: Option<Since>,
    /// What came before that was summed up meanwhile.
    pub is_summed: bool,
    /// Its conversation has moved to another account since.
    pub elsewhere: bool,
}

/// The session of a turn, or without one that of the conversation.
pub fn session(db: &Db, thread: &Thread, turn: Option<&Turn>) -> Result<Its> {
    let left = Left::of(db, thread.id)?;
    let is_elsewhere = |number| number < left.since && !left.is_back(thread, number);
    if let Some(on) = turn.map(|turn| &turn.execution).filter(|on| is_elsewhere(on.session_generation)) {
        let saved = left.saved.get(&on.account_id).filter(|saved| saved.generation == on.session_generation);
        let (session, resume_at) = saved.map(|saved| (saved.session.clone(), saved.resume_at.clone())).unzip();
        let (session, resume_at) = (session.flatten(), resume_at.flatten());
        let generation = on.session_generation;
        return Ok(Its { session, resume_at, generation, missed: None, is_summed: false, elsewhere: true });
    }
    Ok(Its {
        session: thread.session_id.clone(),
        resume_at: thread.session_resume_at.clone(),
        generation: thread.session_generation,
        missed: left.missed(thread),
        is_summed: left.missed.is_some_and(|missed| missed.is_summed),
        elsewhere: false,
    })
}

/// The number and the name of the session that an account has in a conversation which is on another one. An account it
/// never was on begins one there, as after a person who went there and came back.
pub fn place(tx: &mut Tx, id: ThreadId, account: &Account) -> Result<(u64, Option<String>)> {
    if !Left::of(tx, id)?.saved.contains_key(&account.id) {
        let mut thread = tx.get::<Thread>(id)?;
        let own = tx.get::<Account>(thread.account_id)?;
        for to in [account, &own] {
            let go_on = moves(tx, &thread, to)?;
            (thread.account_id, thread.provider_id) = (to.id, to.provider_id.clone());
            go_on(&mut thread);
        }
        tx.put(&thread)?;
    }
    let saved = Left::of(tx, id)?.saved.remove(&account.id).expect("the conversation has left it");
    Ok((saved.generation, saved.session))
}

impl Left {
    fn missed(&self, thread: &Thread) -> Option<Since> {
        let missed = self.missed.filter(|missed| missed.generation == thread.session_generation)?;
        thread.session_id.as_ref().map(|_| Since { turn: missed.after, place: missed.place })
    }

    /// Whether the conversation left the session of a turn, and is in it again.
    fn is_back(&self, thread: &Thread, number: u64) -> bool {
        self.missed.is_some_and(|it| it.before == Some(number) && it.generation == thread.session_generation)
    }

    /// The session an account can go on with: what came since is told whole, or it would know less than a new one.
    fn found(&self, db: &Db, thread: &Thread, account: &Account) -> Result<Option<(&Saved, TurnId)>> {
        let Some(saved) = self.saved.get(&account.id) else { return Ok(None) };
        let is_there = saved.session.is_some() && saved.provider == account.provider_id && saved.cwd == thread.cwd;
        let Some(after) = saved.after.filter(|_| is_there) else { return Ok(None) };
        Ok(messages::fits(db, thread.id, after.into())?.then_some((saved, after)))
    }
}

/// How far a session was told of its conversation, in the Boite before this one.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Until {
    generation: u64,
    turn_id: TurnId,
    /// Of that turn, only what came before a part of a message.
    after_part: Option<UntilPart>,
    /// It knows all that as a summary.
    is_summed: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UntilPart {
    message_id: MessageId,
    part_index: usize,
}

/// The sessions of a conversation in the Boite before this one, and how far those with a number were told of it, once
/// that is here. The last of them that has the number of the conversation's own counts.
pub fn take_over(tx: &mut Tx, id: ThreadId, saved: Vec<(AccountId, Saved)>, told: Vec<Until>) -> Result<()> {
    let last = told.into_iter().max_by_key(|until| until.generation);
    if saved.is_empty() && last.is_none() {
        return Ok(());
    }
    let since = saved.iter().map(|(_, saved)| saved.generation + 1).max().unwrap_or_default();
    let mut missed = None;
    if let Some(Until { generation, turn_id: after, after_part, is_summed }) = last {
        let mut place = None;
        if let Some(UntilPart { message_id, part_index: index }) = after_part {
            let seq = "SELECT seq FROM messages WHERE id = ?1 AND thread = ?2";
            place = tx.one::<i64>(seq, (message_id, id))?.map(|message| Place { message, index });
        }
        missed = Some(Missed { generation, after, place, is_summed, before: None });
    }
    Left { since, saved: saved.into_iter().collect(), missed }.put(tx, id)
}

/// Whether an account still has a session that this conversation can go on in.
pub fn can_come_back(db: &Db, thread: &Thread, account: &Account) -> Result<bool> {
    Ok(Left::of(db, thread.id)?.found(db, thread, account)?.is_some())
}

/// A conversation moves to another account, before it is said so in its row. Gives what makes `thread` go on there.
pub fn moves(tx: &mut Tx, thread: &Thread, to: &Account) -> Result<impl FnOnce(&mut Thread) + use<>> {
    let mut left = Left::of(tx, thread.id)?;
    // Upkeep answers nothing, and what was stopped before it is still to be told.
    let answered =
        "SELECT id FROM turns WHERE thread = ?1 AND status = 'done' AND data ->> '$.execution.accountId' = ?2
                    AND data ->> '$.execution.sessionGeneration' >= ?3
                    AND ifnull(data ->> '$.execution.operation', '') NOT IN ('compact', 'keepalive')
                    AND (?4 IS NULL OR (queued, rowid) < (SELECT queued, rowid FROM turns WHERE id = ?4))
                    ORDER BY queued DESC, rowid DESC LIMIT 1";
    let after = match left.missed(thread) {
        Some(Since { turn, place: None }) => Some(turn),
        // It knows a part of a turn, and is told all of that again.
        missed => {
            let inside = missed.map(|since| since.turn);
            tx.one::<TurnId>(answered, (thread.id, thread.account_id, left.since as i64, inside))?
        }
    };
    // An agent keeps nothing of a private conversation once it left.
    let kept = |name: &Option<String>| name.clone().filter(|_| !thread.is_private());
    let saved = Saved {
        provider: thread.provider_id.clone(),
        session: kept(&thread.session_id),
        resume_at: kept(&thread.session_resume_at),
        generation: thread.session_generation,
        after,
        cwd: thread.cwd.clone(),
        model: thread.model.clone(),
        context: thread.context.clone(),
        prompt_cache: thread.prompt_cache.clone(),
    };
    left.saved.insert(thread.account_id, saved);
    let found = left.found(tx, thread, to)?.map(|(saved, after)| (saved.clone(), after));
    let generation = thread.session_generation + 1;
    left.saved.remove(&to.id);
    left.since = generation;
    left.missed = found.as_ref().map(|(saved, after)| {
        let before = Some(saved.generation);
        Missed { generation, after: *after, place: None, is_summed: false, before }
    });
    left.put(tx, thread.id)?;
    if found.is_some() {
        guide::moved(tx, thread.id)?;
    }
    Ok(move |thread: &mut Thread| {
        forget_session(thread);
        if let Some((saved, _)) = found {
            (thread.session_id, thread.session_resume_at) = (saved.session, saved.resume_at);
            (thread.context, thread.prompt_cache) = (saved.context, saved.prompt_cache);
            // Another model has another window.
            if let Some(context) = thread.context.as_mut().filter(|_| saved.model != thread.model) {
                context.window = None;
            }
        }
    })
}

/// The conversation goes on in a shorter copy of its session, which has yet to be told what was said since, if that is
/// not in it. No other account has one that could be told all of it.
pub fn shortened(tx: &mut Tx, thread: ThreadId, generation: u64, after: Option<Since>) -> Result<()> {
    let left = Left::of(tx, thread)?;
    let missed =
        after.map(|Since { turn, place }| Missed { generation, after: turn, place, is_summed: true, before: None });
    Left { missed, saved: BTreeMap::new(), ..left }.put(tx, thread)
}

/// The conversation begins anew: none of its accounts goes on with what was said in it before.
pub fn begin_anew(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    super::lose_session(tx, thread)?;
    let left = Left::of(tx, thread)?;
    Left { saved: BTreeMap::new(), missed: None, ..left }.put(tx, thread)
}

/// An agent says what its session is called, after its conversation moved away from it.
pub fn named(tx: &mut Tx, thread: ThreadId, generation: u64, session: String) -> Result<()> {
    if tx.get::<Thread>(thread)?.is_private() {
        return Ok(());
    }
    change(tx, thread, generation, |saved| (saved.session, saved.resume_at) = (Some(session), None))
}

/// How full a session is that its conversation has left. It may be back there.
pub fn holds(tx: &mut Tx, thread: ThreadId, generation: u64, mut context: Context) -> Result<()> {
    if !Left::of(tx, thread)?.is_back(&tx.get(thread)?, generation) {
        return change(tx, thread, generation, |saved| saved.context = Some(context));
    }
    tx.edit(thread, |thread: &mut Thread| {
        if thread.context.as_ref().is_some_and(|known| known.window.is_none()) {
            // That one is of the model it had.
            context.window = None;
        }
        thread.context = Some(context);
    })
    .map(drop)
}

fn change(tx: &mut Tx, thread: ThreadId, generation: u64, change: impl FnOnce(&mut Saved)) -> Result<()> {
    let mut left = Left::of(tx, thread)?;
    let Some(saved) = left.saved.values_mut().find(|saved| saved.generation == generation) else { return Ok(()) };
    change(saved);
    left.put(tx, thread)
}

/// A turn is over. Once it was answered, its session knows what it was told.
pub fn answered(tx: &mut Tx, turn: &Turn, how: TurnStatus) -> Result<()> {
    let on = &turn.execution;
    if how != TurnStatus::Done || matches!(on.operation, Some(Operation::Compact | Operation::Keepalive)) {
        return Ok(());
    }
    let mut left = Left::of(tx, turn.thread_id)?;
    if on.session_generation < left.since {
        if let Some(missed) = left.missed.as_mut().filter(|it| it.before == Some(on.session_generation)) {
            missed.after = turn.id;
            return left.put(tx, turn.thread_id);
        }
        return change(tx, turn.thread_id, on.session_generation, |saved| saved.after = Some(turn.id));
    }
    // A command is told alone. The turn may have begun in the session before.
    let generation = tx.get::<Thread>(turn.thread_id)?.session_generation;
    let told = left.missed.is_some_and(|missed| missed.generation == generation);
    if told && !messages::is_command(&messages::prompt_of(tx, turn.id)?.0) {
        left.missed = None;
        left.put(tx, turn.thread_id)?;
    }
    Ok(())
}
