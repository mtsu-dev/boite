//! A prompt that a person sends from a terminal, which has no queue of its own to show.

use super::{
    find, key_of,
    queue::{self, is_put_away, leave, request},
    save,
};
use crate::{
    error::{Error, Result, refuse},
    moves, origin,
    store::Tx,
    team, turns,
};
use api::{
    activity::Typed,
    composer::{EnqueueParams, Enqueued, Input, Queued, Record, Standing, Value},
    threads::Thread,
    turns::{StartParams, Turn, TurnStatus},
};
use std::path::Path;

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
    if sent.is_none() && is_put_away(tx, thread.project_id)? {
        refuse!(
            { "says": "archived-project" },
            "The project of this conversation is archived. Bring it back to write in it."
        );
    }
    // A subagent that was done with goes on when its owner speaks to it.
    if thread.archived && sent.is_none() {
        team::back(tx, thread_id)?;
    }
    let is_empty = record.value.as_ref().is_none_or(|value| value.input.queued.is_empty());
    let is_next = is_empty && turns::is_free(tx, thread_id)?;
    // Nothing is written down of a private one: its prompt is the next turn from now on.
    if sent.is_some() || thread.incognito || is_next && Path::new(&thread.cwd).is_dir() {
        return begin(tx, asked, &own, sent);
    }
    let told = wait(tx, asked, own, record)?;
    if is_next {
        // Its folder is looked for first.
        leave(tx, thread_id)?;
    }
    Ok(told)
}

/// Makes a turn of a prompt, unless it is one already. A goal or a loop makes its own.
fn begin(tx: &mut Tx, asked: EnqueueParams, own: &str, sent: Option<String>) -> Result<Enqueued> {
    let EnqueueParams { thread_id, prompt, client_request_id: request_id } = asked;
    let turn_id = match (sent, Typed::read(&prompt)) {
        (Some(made), _) => made.parse().ok(),
        (None, Some(Err(lacking))) => refuse!("{lacking}"),
        (None, Some(Ok(typed))) => {
            let from = origin::here(tx);
            queue::begin(tx, thread_id, typed, vec![], None, from)?;
            turns::remember_saying(tx, Some(own), thread_id, Some(&turns::content(&prompt, &[], &[])))?;
            None
        }
        (None, None) => {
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
            moves::queued(tx, thread_id)?;
        }
    }
    let status = if value.input.paused { Standing::Held } else { Standing::Queued };
    let reason = value.input.queued.first().and_then(|first| first.request.as_ref()?.failed.clone());
    save(tx, &mut record)?;
    Ok(Enqueued { request_id, status, turn_id: None, reason })
}
