//! What a session was told of all that Boite says, by an agent that takes it with a prompt alone. The session keeps it, so
//! each part comes again only once it changed, or when the turn that brought it did not come to its end. One that is told
//! as its process starts hears in a prompt what changed since, as long as that process is kept for what it left running.
//! One whose session keeps the words it began with hears of the others, and of its work with them, when these change.

use super::{Part, instructions, parts};
use crate::{
    brain,
    error::Result,
    store::{Document, Tx},
    token,
    turns::Run,
};
use agents::Protocol;
use api::{
    ThreadId, TurnId,
    threads::Thread,
    turns::{Turn, TurnStatus},
};
use host::ChildId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What the session of a conversation has.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Told {
    generation: u64,
    /// The process that was started with the rest, for an agent that is told as it starts.
    child: Option<ChildId>,
    parts: BTreeMap<Part, Held>,
    /// Until its first prompt here says which of our words it stands for.
    former: Option<Former>,
}

#[derive(Serialize, Deserialize)]
struct Held {
    hash: String,
    /// The turn that brought it, unless the Boite before this one did.
    turn: Option<TurnId>,
}

/// What the Boite before this one told a session. Its words were others, so ours are taken as known, but for those of the
/// person: they may have changed since.
#[derive(Serialize, Deserialize)]
pub struct Former {
    generation: u64,
    /// Those that it told apart from the rest.
    parts: Vec<Part>,
    /// The hash of what it said of the [brain].
    brain: Option<String>,
}

impl Document for Told {
    const NAME: &str = "guide";
    type Id = ThreadId;
}

impl Former {
    /// Whether it told this part, which has these words here.
    fn knows(&self, part: Part, text: &str) -> bool {
        match part {
            // It began every session with these.
            Part::Rules | Part::Boite | Part::Incidents | Part::Skills | Part::Plugins => true,
            Part::Talk | Part::Apps | Part::Team => self.parts.contains(&part),
            Part::Brain => self.brain.as_ref() == Some(&token::hash(brain::former(text))),
        }
    }
}

/// What a turn has to tell its session, if the agent takes it nowhere else.
pub(super) fn given(tx: &mut Tx, thread: &Thread, turn: &Turn) -> Result<String> {
    let Some(protocol) = tx.app.providers.get(&thread.provider_id)?.protocol else { return Ok(String::new()) };
    let keeps = protocol.keeps_instructions();
    let started = if protocol.takes_instructions() { Run::kept(tx, thread.id)? } else { None };
    if protocol.takes_instructions() && !keeps && started.is_none() {
        // The next process is started with all of it.
        return Ok(String::new());
    }
    let ((child, words), generation) = (started.unzip(), thread.session_generation);
    // What its session has does not go with a process.
    let child = child.filter(|_| !keeps);
    let mut told = Told::of(tx, thread.id)?;
    // What one from before this was told is not known.
    let is_new = thread.session_id.is_none() || !told.parts.keys().any(|part| comes_again(*part));
    if thread.session_id.is_none() || told.generation != generation || told.child != child {
        // It may go on from before a turn that brought some. What it began with is there wherever it goes on from.
        told.parts.retain(|_, held| keeps && held.turn.is_none());
        let parts = if thread.session_id.is_some() { told.parts } else { BTreeMap::new() };
        told = Told { generation, child, parts, ..Told::default() };
    }
    let (former, mut given) = (told.former.take(), String::new());
    // It has them all where its session begins.
    let begins = keeps && words.is_none() && is_new;
    let hears_all = !keeps || words.is_some();
    let mut is_learned = false;
    for (part, text) in parts(tx.app, tx, thread)?.into_iter().filter(|(part, _)| hears_all || comes_again(*part)) {
        let hash = token::hash(&text);
        let is_there = match told.parts.get(&part) {
            Some(held) => held.hash == hash && is_kept(tx, held)?,
            None => words.as_ref().is_some_and(|words| words.contains(&text)),
        };
        if text.is_empty() && !begins || is_there {
            // Its next process says nothing of what it has.
            if keeps && is_there && comes_again(part) && !told.parts.contains_key(&part) {
                told.parts.insert(part, Held { hash, turn: None });
                is_learned = true;
            }
            continue;
        }
        let is_known = begins || former.as_ref().is_some_and(|former| former.knows(part, &text));
        if !is_known {
            given += &text;
        }
        told.parts.insert(part, Held { hash, turn: (!is_known).then_some(turn.id) });
    }
    if begins || is_learned || former.is_some() || !given.is_empty() {
        told.put(tx, thread.id)?;
    }
    Ok(if given.is_empty() { given } else { given + "\n" })
}

/// Whether the turn that brought it came to its end.
fn is_kept(tx: &Tx, held: &Held) -> Result<bool> {
    let Some(turn) = held.turn else { return Ok(true) };
    Ok(tx.find::<Turn>(turn)?.is_some_and(|turn| turn.status == TurnStatus::Done))
}

/// Its session was made shorter, and may have lost them. One that keeps them has those of its process from here on.
pub fn compacted(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let words = Run::words(tx, thread)?;
    begun(tx, thread, words.as_deref())
}

/// A session starts over with these words, or with those of now when nobody says which.
pub fn begun(tx: &mut Tx, thread: ThreadId, words: Option<&str>) -> Result<()> {
    let row = tx.get::<Thread>(thread)?;
    let keeps = tx.app.providers.get(&row.provider_id)?.protocol.is_some_and(Protocol::keeps_instructions);
    let Some(words) = words.filter(|_| keeps) else { return Told::forget(tx, thread) };
    let held = |text: &String| if words.contains(text) { token::hash(text) } else { String::new() };
    let parts = parts(tx.app, tx, &row)?.into_iter().filter(|(part, _)| comes_again(*part));
    let parts = parts.map(|(part, text)| (part, Held { hash: held(&text), turn: None })).collect();
    Told { generation: row.session_generation, parts, ..Told::default() }.put(tx, thread)
}

/// A session may begin with a command, which takes nothing along: what its process is started with is all it has.
pub fn unsaid(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let row = tx.get::<Thread>(thread)?;
    if row.session_id.is_some() {
        return Ok(());
    }
    let words = instructions(tx.app, tx, &row)?;
    begun(tx, thread, Some(&words))
}

/// It goes on in another session, which may have begun with others: all of it is told again, once.
pub fn moved(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let mut told = Told::of(tx, thread)?;
    if told.parts.is_empty() {
        return Ok(());
    }
    told.parts.values_mut().for_each(|held| *held = Held { hash: String::new(), turn: None });
    told.put(tx, thread)
}

/// A conversation goes on from a point of this one, in a copy of its session.
pub fn copied(tx: &mut Tx, from: ThreadId, copy: &Thread) -> Result<()> {
    let keeps = tx.app.providers.get(&copy.provider_id)?.protocol.is_some_and(Protocol::keeps_instructions);
    let mut told = Told::of(tx, from)?;
    if !keeps || told.parts.is_empty() {
        return Ok(());
    }
    // That point may be before the turn that brought it.
    told.parts.values_mut().filter(|held| held.turn.is_some()).for_each(|held| held.hash.clear());
    Told { generation: copy.session_generation, parts: told.parts, ..Told::default() }.put(tx, copy.id)
}

/// The rest waits for the next session, or until this one is made shorter: a new version of Boite has other words, and
/// they are long.
fn comes_again(part: Part) -> bool {
    matches!(part, Part::Talk | Part::Team)
}

/// Its session goes on here, with what it was told of there.
pub fn take_over(tx: &mut Tx, thread: ThreadId, former: Option<Former>) -> Result<()> {
    let Some(former) = former else { return Told::forget(tx, thread) };
    Told { generation: former.generation, former: Some(former), ..Told::default() }.put(tx, thread)
}
