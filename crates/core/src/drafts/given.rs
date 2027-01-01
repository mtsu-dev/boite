//! What waits and was told to an agent at work that has yet to take it. Until it does, it waits for everybody: it is a
//! message of the conversation, below what was said before, from the moment that its agent reads it.

use super::{find, key_of, queue::remember, save};
use crate::{
    error::{Result, refuse},
    references,
    store::{Document, Tx},
    turns,
};
use api::{
    ThreadId, TurnId,
    composer::Queued,
    messages::{Attachment, SentFrom},
    turns::Turn,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Prompts that were told as one.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Given {
    /// What the agent names them by when it takes them. It is below zero: no message has it.
    pub mark: i64,
    pub turn: TurnId,
    pub items: Vec<Queued>,
    pub prompt: String,
    pub attachments: Vec<Attachment>,
    pub references: Vec<Value>,
    pub from: Option<SentFrom>,
}

impl Document for Vec<Given> {
    const NAME: &'static str = "given";
    type Id = ThreadId;
}

/// Those of these that no agent was told.
pub(super) fn untold(tx: &Tx, thread: ThreadId, queued: &[Queued]) -> Result<Vec<Queued>> {
    let given = Vec::<Given>::of(tx, thread)?;
    let is_told = |item: &&Queued| given.iter().any(|one| one.items.iter().any(|told| told.id == item.id));
    Ok(queued.iter().filter(|item| !is_told(item)).cloned().collect())
}

/// Refuses what is to wait now where it changes or drops a prompt that its agent was told: the agent would read the old
/// words, and the new ones would go with them. Where the word has not left yet, it never does.
pub(super) fn may_be(tx: &mut Tx, thread: ThreadId, queued: &[Queued]) -> Result<()> {
    let given = Vec::<Given>::of(tx, thread)?;
    let stays = |told: &Queued| queued.iter().any(|item| item.id == told.id && says(item) == says(told));
    let others = given.iter().filter(|one| !one.items.iter().all(stays)).map(|one| one.mark).collect::<Vec<_>>();
    let word = "FROM commands WHERE thread = ?1 AND data ->> '$.Steer.added' = ?2";
    for mark in &others {
        if tx.one::<i64>(&format!("SELECT 1 {word}"), (thread, *mark))?.is_none() {
            refuse!("The agent already has this prompt, so it can no longer be changed or taken back.");
        }
    }
    for mark in others {
        tx.execute(&format!("DELETE {word}"), (thread, mark))?;
        let_go_of(tx, thread, mark)?;
    }
    Ok(())
}

/// What an agent is told of it.
fn says(item: &Queued) -> (&str, Vec<&str>, &[Value]) {
    let files = item.attachments.iter().map(|file| &*file.asset_id).collect();
    (&item.text, files, references::kept(&item.more))
}

/// Tells these to the agent of a turn.
pub(super) fn give(tx: &mut Tx, thread: ThreadId, mut new: Given) -> Result<()> {
    let mut given = Vec::<Given>::of(tx, thread)?;
    new.mark = -(tx.now.0 * 1000 + given.len() as i64);
    let turn = tx.get::<Turn>(new.turn)?;
    let (prompt, files) = (new.prompt.clone(), new.attachments.clone());
    turns::add_unsaid(tx, &turn, prompt, files, &new.references, new.from.as_ref(), new.mark)?;
    given.push(new);
    given.put(tx, thread)
}

/// The agent has read them: they are said in its turn, here and now.
pub fn taken(tx: &mut Tx, thread: ThreadId, mark: i64) -> Result<()> {
    let Some(Given { turn, items, prompt, attachments, references, from, .. }) = let_go(tx, thread, mark)? else {
        return Ok(());
    };
    let turn = tx.get::<Turn>(turn)?;
    turns::say_added(tx, &turn, prompt.clone(), &prompt, attachments, &references, from)?;
    remember(tx, thread, &items, &turn.id.to_string())?;
    let mut record = find(tx, key_of(thread))?;
    let Some(value) = &mut record.value else { return Ok(()) };
    let before = value.input.queued.len();
    value.input.queued.retain(|item| items.iter().all(|said| said.id != item.id));
    if value.input.queued.len() < before { save(tx, &mut record) } else { Ok(()) }
}

/// The agent gave them back. They wait as they did.
pub fn let_go_of(tx: &mut Tx, thread: ThreadId, mark: i64) -> Result<()> {
    let_go(tx, thread, mark).map(drop)
}

fn let_go(tx: &mut Tx, thread: ThreadId, mark: i64) -> Result<Option<Given>> {
    let mut given = Vec::<Given>::of(tx, thread)?;
    let Some(at) = given.iter().position(|one| one.mark == mark) else { return Ok(None) };
    let one = given.remove(at);
    if given.is_empty() {
        Vec::<Given>::forget(tx, thread)?
    } else {
        given.put(tx, thread)?
    }
    Ok(Some(one))
}

/// Its turn is over, or another process has the rest of it: what it did not take, it never will.
pub fn untell(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    tx.execute("DELETE FROM commands WHERE thread = ?1 AND data ->> '$.Steer.added' < 0", [thread])?;
    Vec::<Given>::forget(tx, thread)
}
