//! A prompt that a person sends from a terminal, which has no queue of its own to show.

use super::{find, key_of, queue::request, save};
use crate::{
    error::{Error, Result},
    moves, origin,
    store::Tx,
    threads, turns,
};
use api::{
    composer::{EnqueueParams, Enqueued, Input, Queued, Record, Standing, Value},
    threads::{ArchiveParams, Thread},
    turns::{StartParams, Turn, TurnStatus},
};

/// It is said at once where nothing is in its way, and else waits where the person sees it.
pub fn say(tx: &mut Tx, asked: EnqueueParams) -> Result<Enqueued> {
    let thread_id = asked.thread_id;
    if asked.prompt.trim().is_empty() {
        return Err(Error::Invalid("composer.enqueue: expected a prompt".into()));
    }
    let record = find(tx, key_of(thread_id))?;
    let thread = tx.get::<Thread>(thread_id)?;
    let own = turns::request_in(thread_id, &asked.client_request_id);
    let sent = turns::made_saying::<String>(tx, Some(&own), &turns::content(&asked.prompt, &[], &[]))?;
    // A subagent that was done with goes on when its owner speaks to it.
    if thread.archived && thread.parent_thread_id.is_some() && sent.is_none() {
        threads::archive(tx, ArchiveParams { thread_id, archived: Some(false), only_if_idle: false })?;
    }
    let is_empty = record.value.as_ref().is_none_or(|value| value.input.queued.is_empty());
    // Nothing is written down of a private one: its prompt is the next turn from now on.
    if sent.is_some() || thread.incognito || is_empty && turns::is_free(tx, thread_id)? {
        begin(tx, asked, sent)
    } else {
        wait(tx, asked, own, record)
    }
}

/// Makes a turn of a prompt, unless it is one already.
fn begin(tx: &mut Tx, asked: EnqueueParams, sent: Option<String>) -> Result<Enqueued> {
    let EnqueueParams { thread_id, prompt, client_request_id: request_id } = asked;
    let turn_id = match sent {
        Some(made) => made.parse().ok(),
        None => {
            let said = StartParams {
                thread_id,
                prompt,
                attachments: vec![],
                attachment_ids: vec![],
                preview_references: vec![],
                expected_selection_version: None,
                client_request_id: Some(request_id.clone()),
            };
            Some(turns::start(tx, said)?.id)
        }
    };
    let turn = turn_id.map(|id| tx.get::<Turn>(id)).transpose()?;
    let waits = turn.is_some_and(|turn| turn.status == TurnStatus::Queued);
    let status = if waits { Standing::Queued } else { Standing::Sent };
    Ok(Enqueued { request_id, status, turn_id, reason: None })
}

/// Puts a prompt last in the queue, unless it is there already.
fn wait(tx: &mut Tx, asked: EnqueueParams, id: String, mut record: Record) -> Result<Enqueued> {
    let EnqueueParams { thread_id, prompt, client_request_id: request_id } = asked;
    let before = record.value.clone();
    let value = record.value.get_or_insert(Value {
        input: Input::default(),
        draft: None,
        choice: None,
        more: Default::default(),
    });
    let is_it = |item: &&Queued| item.request.as_ref().is_some_and(|request| request.id == request_id);
    match value.input.queued.iter().find(is_it) {
        Some(item) if item.text != prompt => {
            return Err(turns::reused("clientRequestId was already used for different content"));
        }
        Some(_) => {}
        None => {
            value.input.queued.push(Queued {
                id,
                text: prompt,
                attachments: vec![],
                after_compaction: None,
                choice: None,
                request: Some(request(request_id.clone(), None, tx.now)),
                more: Default::default(),
            });
            origin::mark(tx, before.as_ref(), value);
            let thread = tx.get::<Thread>(thread_id)?;
            moves::said(tx, &thread)?;
        }
    }
    let status = if value.input.paused { Standing::Held } else { Standing::Queued };
    let reason = value.input.queued.first().and_then(|first| first.request.as_ref()?.failed.clone());
    save(tx, &mut record)?;
    Ok(Enqueued { request_id, status, turn_id: None, reason })
}
