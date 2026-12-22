//! The prompts that wait for a conversation to be free, and leave by themselves when it is, with no client there.
//!
//! One leaves in the change that makes a turn of it, under its own id: a client that sent it as well, or a core that
//! stopped in between, makes one turn of it. One that cannot leave stays, says why, and holds those behind it.

use super::{find, key_of, save};
use crate::{
    App,
    attachments::{by_id, in_background},
    error::{Error, Result, log, refuse},
    goals, origin, projects,
    router::Ctx,
    store::{Db, Tx},
    threads, turns,
};
use api::{
    ThreadId, Time, TurnId,
    accounts::{Account, AccountStatus},
    activity::{SetActivityParams, Typed},
    composer::{Choice, EnqueueParams, Enqueued, Input, Key, Queued, Record, Request, Standing, Value},
    messages::{Attachment, SentFrom},
    projects::Project,
    threads::{ArchiveParams, CreateParams, NewWorktree, Thread, ThreadStatus},
    turns::{Execution, RecoveryKind, StartParams, Turn, TurnStatus},
};
use std::fmt::Display;

/// In the words of `COMPACTION_FAILED` in `packages/contracts/src/composer.ts`, which the clients look for.
const COMPACTION_FAILED: &str = "The compaction before this message failed; send it as is or compact again.";

/// The prompt a queue would send now.
pub fn head(value: Option<&Value>) -> Option<&Queued> {
    value.filter(|value| !value.input.paused)?.input.queued.first()
}

/// A prompt from a terminal. It is said at once where nothing is in its way, and else waits where the person sees it.
pub fn add(tx: &mut Tx, asked: EnqueueParams) -> Result<Enqueued> {
    let EnqueueParams { thread_id, prompt, client_request_id: request_id } = asked;
    if prompt.trim().is_empty() {
        return Err(Error::Invalid("composer.enqueue: expected a prompt".into()));
    }
    let mut record = find(tx, key_of(thread_id))?;
    let thread = tx.get::<Thread>(thread_id)?;
    let is_private = thread.incognito;
    let own = turns::request_in(thread_id, &request_id);
    let sent = turns::made::<String>(tx, Some(&own))?;
    // A subagent that was done with goes on when its owner speaks to it.
    if thread.archived && thread.parent_thread_id.is_some() && sent.is_none() {
        threads::archive(tx, ArchiveParams { thread_id, archived: Some(false), only_if_idle: false })?;
    }
    let is_empty = record.value.as_ref().is_none_or(|value| value.input.queued.is_empty());
    // Nothing is written down of a private one: its prompt is the next turn from now on.
    if sent.is_some() || is_private || is_empty && turns::is_free(tx, thread_id)? {
        let turn_id = match sent {
            Some(made) => made.parse().ok(),
            None => {
                let said = StartParams {
                    thread_id,
                    prompt,
                    attachments: vec![],
                    attachment_ids: vec![],
                    expected_selection_version: None,
                    client_request_id: Some(request_id.clone()),
                };
                Some(turns::start(tx, said)?.id)
            }
        };
        let turn = turn_id.map(|id| tx.get::<Turn>(id)).transpose()?;
        let waits = turn.is_some_and(|turn| turn.status == TurnStatus::Queued);
        let status = if waits { Standing::Queued } else { Standing::Sent };
        return Ok(Enqueued { request_id, status, turn_id, reason: None });
    }
    let before = record.value.clone();
    let value = record.value.get_or_insert(Value {
        input: Input::default(),
        draft: None,
        choice: None,
        more: Default::default(),
    });
    let is_it = |item: &&Queued| item.request.as_ref().is_some_and(|request| request.id == request_id);
    match value.input.queued.iter().find(is_it) {
        Some(item) if item.text != prompt => refuse!("clientRequestId was already used for different content"),
        Some(_) => {}
        None => {
            let request = Request {
                id: request_id.clone(),
                choice: None,
                queued_at: tx.now,
                failed: None,
                more: Default::default(),
            };
            value.input.queued.push(Queued {
                id: own,
                text: prompt,
                attachments: vec![],
                after_compaction: None,
                choice: None,
                request: Some(request),
                more: Default::default(),
            });
            origin::mark(tx, before.as_ref(), value);
        }
    }
    let status = if value.input.paused { Standing::Held } else { Standing::Queued };
    let first = value.input.queued.first().and_then(|first| first.request.as_ref()?.failed.clone());
    save(tx, &mut record)?;
    Ok(Enqueued { request_id, status, turn_id: None, reason: first })
}

/// Whether a person wrote something here that waits, be it for that person.
pub fn waits(db: &Db, thread: ThreadId) -> Result<bool> {
    Ok(find(db, key_of(thread))?.value.is_some_and(|value| !value.input.queued.is_empty()))
}

/// Drops what became a turn already, for a client that did not see it leave.
pub fn drop_sent(db: &Db, key: &Key, input: &mut Input) -> Result<()> {
    let mut left = vec![];
    for item in input.queued.drain(..) {
        let sent = |id: &str| turns::made::<String>(db, Some(id)).map(|made| made.is_some());
        if !sent(&item.id)? && !sent(&request_of(&item, &key.id))? {
            left.push(item);
        }
    }
    input.queued = left;
    Ok(())
}

/// A person wants the first prompt to go as it is, if it still is the one they saw.
pub fn insist(value: &mut Value, seen: Option<&str>) -> bool {
    let Some(first) = value.input.queued.first_mut() else { return false };
    if let Some(request) = first.request.as_mut().filter(|_| seen == Some(&first.id))
        && request.failed.as_deref() == Some(COMPACTION_FAILED)
    {
        request.failed = None;
        value.input.paused = false;
    }
    seen.is_none_or(|seen| seen == first.id)
}

/// A conversation is free: its next prompts leave, unless they could only fail one after the other.
pub fn next(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let Some(Thread { account_id, recovery, retry: None, .. }) = tx.find(thread)? else { return Ok(()) };
    if recovery.is_some_and(|recovery| recovery.kind == RecoveryKind::UsageLimit) {
        return hold(tx, key_of(thread), "The usage limit of this account was reached. Send it again once it is back.");
    }
    if tx.find::<Account>(account_id)?.is_some_and(|account| account.status == AccountStatus::Unauthenticated) {
        return hold(tx, key_of(thread), "This account is signed out. Sign in again, then send it.");
    }
    leave(tx, thread)
}

/// Makes a turn of the first prompts of a conversation with nothing to do.
pub fn leave(tx: &mut Tx, id: ThreadId) -> Result<()> {
    // One that was deleted may be back.
    let Some(thread) = tx.find::<Thread>(id)? else { return pause(tx, id) };
    let mut record = find(tx, key_of(id))?;
    if head(record.value.as_ref()).is_none() || thread.retry.is_some() {
        return Ok(());
    }
    let Some(Value { input, .. }) = &mut record.value else { return Ok(()) };
    drop_sent(tx, &record.key, input)?;
    match send(tx, id, &input.queued) {
        Ok(sent) => drop(input.queued.drain(..sent)),
        Err(Error::Internal(error)) => return Err(Error::Internal(error)),
        Err(error) => blame(input, &error.problem().message, tx.now),
    }
    save(tx, &mut record)
}

/// Says the first prompts as one, and how many they were.
fn send(tx: &mut Tx, thread_id: ThreadId, queued: &[Queued]) -> Result<usize> {
    let Some(first) = queued.first() else { return Ok(0) };
    if let (Some(compaction), None) = (first.after_compaction, &first.request)
        && tx.find::<Turn>(compaction)?.is_some_and(|turn| turn.status == TurnStatus::Error)
    {
        refuse!("{COMPACTION_FAILED}");
    }
    let Batch { count, prompt, attachments, from } = batch(tx, first, queued)?;
    let made = match Typed::read(&first.text) {
        Some(Err(lacking)) => refuse!("{lacking}"),
        Some(Ok(typed)) => begin(tx, thread_id, typed, attachments)?.to_string(),
        None => {
            let said = StartParams {
                thread_id,
                prompt,
                attachments,
                attachment_ids: vec![],
                expected_selection_version: None,
                client_request_id: None,
            };
            turns::say_on(tx, said, choice(first), from)?.id.to_string()
        }
    };
    remember(tx, thread_id, &queued[..count], &made)?;
    Ok(count)
}

/// The first prompts of a queue as one.
struct Batch {
    count: usize,
    prompt: String,
    attachments: Vec<Attachment>,
    from: Option<SentFrom>,
}

fn batch(tx: &Tx, first: &Queued, queued: &[Queued]) -> Result<Batch> {
    let (mut count, mut attachments) = (1, by_id(tx.app, tx, &first.attachments)?);
    while let Some(next) = queued.get(count).filter(|next| is_with(first, next)) {
        let files = queued[..count].iter().chain([next]).flat_map(|item| item.attachments.clone()).collect::<Vec<_>>();
        // As many as one turn carries the files of.
        let Ok(more) = by_id(tx.app, tx, &files) else { break };
        (count, attachments) = (count + 1, more);
    }
    let prompt = queued[..count].iter().map(|item| &*item.text).collect::<Vec<_>>().join("\n\n");
    let from = first.more.get("sentFrom").cloned().map(serde_json::from_value).transpose()?.flatten();
    Ok(Batch { count, prompt, attachments, from })
}

/// A client that lost the answer may send these again: in the queue, be it of the draft they came from, or as a turn.
fn remember(tx: &mut Tx, thread: ThreadId, sent: &[Queued], made: &str) -> Result<()> {
    for item in sent {
        turns::remember(tx, Some(&item.id), made)?;
        let request = request_of(item, thread);
        if request != item.id {
            turns::remember(tx, Some(&request), made)?;
        }
    }
    Ok(())
}

/// The request that a prompt is when it is said in a conversation.
fn request_of(item: &Queued, thread: impl Display) -> String {
    turns::request_in(thread, item.request.as_ref().map_or(&item.id, |request| &request.id))
}

/// The first prompts join a turn whose agent takes additions, if they were written for what it runs on. What does not
/// waits for its end, and says there why it cannot leave.
pub fn join(tx: &mut Tx, turn: TurnId) -> Result<()> {
    let turn = tx.get::<Turn>(turn)?;
    let mut record = find(tx, key_of(turn.thread_id))?;
    let Some(first) = head(record.value.as_ref()) else { return Ok(()) };
    let waits = first.request.is_some() || first.after_compaction.is_some() || Typed::read(&first.text).is_some();
    let is_asked = tx.get::<Thread>(turn.thread_id)?.status != ThreadStatus::Running;
    if waits || is_asked || !first.choice.as_ref().is_none_or(|choice| is_for(choice, &turn.execution)) {
        return Ok(());
    }
    let Some(Value { input, .. }) = &mut record.value else { return Ok(()) };
    let Batch { count, prompt, attachments, from } = batch(tx, &input.queued[0], &input.queued)?;
    match turns::say_in(tx, &turn, prompt, attachments, from) {
        Err(Error::Internal(error)) => return Err(Error::Internal(error)),
        Err(_) => return Ok(()),
        Ok(()) => {}
    }
    remember(tx, turn.thread_id, &input.queued[..count], &turn.id.to_string())?;
    input.queued.drain(..count);
    save(tx, &mut record)
}

/// Sets a goal or a loop, which makes its own turns. Gives the conversation that has it.
fn begin(tx: &mut Tx, thread_id: ThreadId, typed: Typed, attachments: Vec<Attachment>) -> Result<ThreadId> {
    let (goal, r#loop) = match typed {
        Typed::Goal(goal) => (Some(Some(goal)), None),
        Typed::Loop(it) => (None, Some(Some(it))),
    };
    goals::set(tx, SetActivityParams { thread_id, goal, r#loop, attachments })?;
    Ok(thread_id)
}

fn choice(item: &Queued) -> Option<&Choice> {
    item.choice.as_ref().or_else(|| item.request.as_ref()?.choice.as_ref())
}

/// Whether a prompt was written for what a turn runs on.
fn is_for(choice: &Choice, turn: &Execution) -> bool {
    let Choice { provider_id, account_id, permission_mode, model, effort, speed } = choice;
    (provider_id, account_id, permission_mode) == (&turn.provider_id, &turn.account_id, &turn.permission_mode)
        && (model, effort) == (&turn.model, &turn.effort)
        && speed.as_ref().and_then(Option::as_ref) == turn.speed.as_ref()
}

/// Whether a prompt can be said with the first one, as `packages/contracts/src/composer-batch.ts` has it.
fn is_with(first: &Queued, next: &Queued) -> bool {
    let alone = |item: &Queued| item.request.is_some() || Typed::read(&item.text).is_some();
    let same = |field| first.more.get(field) == next.more.get(field);
    !alone(first)
        && !alone(next)
        && first.choice == next.choice
        && first.after_compaction == next.after_compaction
        && same("sentFrom")
        && same("afterBoundary")
}

/// The first prompt stays, for a reason the person reads under it.
fn blame(input: &mut Input, why: &str, now: Time) {
    let Some(first) = input.queued.first_mut() else { return };
    let choice = first.choice.clone();
    let new = Request { id: first.id.clone(), choice, queued_at: now, failed: None, more: Default::default() };
    first.request.get_or_insert(new).failed = Some(why.into());
    input.paused = true;
}

fn hold(tx: &mut Tx, key: Key, why: &str) -> Result<()> {
    let now = tx.now;
    keep(tx, key, |input| blame(input, why, now))
}

/// What waits in a conversation stays there until a person says otherwise.
pub fn pause(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    keep(tx, key_of(thread), |input| input.paused = true)
}

/// Changes a queue that would leave, so that it does not.
fn keep(tx: &mut Tx, key: Key, change: impl FnOnce(&mut Input)) -> Result<()> {
    let mut record = find(tx, key)?;
    match &mut record.value {
        Some(value) if head(Some(value)).is_some() => change(&mut value.input),
        _ => return Ok(()),
    }
    save(tx, &mut record)
}

/// Makes a conversation of a draft whose first prompt was sent, once this is true.
pub fn launch(tx: &mut Tx, key: Key, sent: String) {
    tx.then(move |app| launch_now(app, key, sent));
}

fn launch_now(app: &'static App, key: Key, sent: String) {
    tokio::spawn(async move {
        let Err(error) = open(app, &key, &sent).await else { return };
        let why = error.problem().message;
        if let Error::Internal(error) = error {
            log!("draft {}: {error:?}", key.id);
        }
        // Another prompt may be first by now, which is on its own way.
        let held = app.write(|tx| match head(find(tx, key.clone())?.value.as_ref()) {
            Some(first) if first.id == sent => hold(tx, key, &why),
            _ => Ok(()),
        });
        if let Err(error) = held {
            log!("a draft could not be held: {error:?}");
        }
    });
}

async fn open(app: &'static App, key: &Key, sent: &str) -> Result<()> {
    let record = app.read(|view| find(view, key.clone()))?;
    let (Some(first), Some(value)) = (head(record.value.as_ref()), &record.value) else { return Ok(()) };
    let Some(choice) = choice(first).or(value.choice.as_ref().and_then(Option::as_ref)).cloned() else {
        refuse!("Choose an agent for this prompt, then send it again.");
    };
    // Nobody hears the answer: there is no such client.
    let ctx = Ctx { app, caller: crate::Caller::Core, client: 0 };
    let project = match value.draft.as_ref().and_then(|draft| draft.project_id) {
        Some(project) => app.read(|view| view.get::<Project>(project))?,
        None => in_background(move || projects::drafts(ctx)).await?,
    };
    if project.archived == Some(true) {
        refuse!("{} is archived. Bring it back first.", project.name);
    }
    let asked = CreateParams {
        project_id: project.id,
        provider_id: choice.provider_id,
        account_id: choice.account_id,
        title: None,
        cwd: None,
        worktree: value.draft.as_ref().filter(|draft| draft.worktree).map(|_| NewWorktree::default()),
        model: choice.model,
        effort: choice.effort,
        speed: choice.speed.flatten(),
        permission_mode: Some(choice.permission_mode),
        subscribe: false,
        incognito: false,
        context: None,
    };
    threads::create(ctx, asked, |tx, thread| hand_over(tx, key.clone(), sent, thread)).await.map(drop)
}

/// The prompts of a draft go to its conversation, and leave from there. The rest of it stays a draft.
fn hand_over(tx: &mut Tx, draft: Key, sent: &str, thread: ThreadId) -> Result<()> {
    let mut draft = find(tx, draft)?;
    let Some(value) = draft.value.as_mut().filter(|value| head(Some(value)).is_some_and(|first| first.id == sent))
    else {
        refuse!("This draft was sent, or taken back, in the meantime.");
    };
    let queued = std::mem::take(&mut value.input.queued);
    let input = Input { queued, ..Input::default() };
    let moved = Value { input, draft: None, choice: value.choice.clone(), more: Default::default() };
    if value.input.text.is_empty() && value.input.attachments.is_empty() {
        draft.value = None;
    }
    let mut record = find(tx, key_of(thread))?;
    record.value = Some(moved);
    save(tx, &mut record)?;
    save(tx, &mut draft)?;
    leave(tx, thread)
}

/// Goes on with the drafts that were sent just before the last core stopped.
pub fn start(app: &'static App) -> Result<()> {
    let drafts =
        app.read(|view| view.all("SELECT data FROM drafts WHERE id < 'inputs/'", [], |row| row.get::<_, String>(0)))?;
    for draft in drafts {
        let draft = serde_json::from_str::<Record>(&draft)?;
        if let Some(first) = head(draft.value.as_ref()) {
            launch_now(app, draft.key, first.id.clone());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn prompts_are_said_together_when_they_were_written_for_the_same_thing() {
        let item = |more: &serde_json::Value| {
            let mut item = json!({ "id": "a", "text": "Look.", "attachments": [] });
            item.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            serde_json::from_str::<Queued>(&item.to_string()).unwrap()
        };
        let choice = |model: &str| {
            json!({ "choice": { "providerId": "echo", "accountId": api::AccountId::new(), "permissionMode": "default",
                "model": model, "effort": null } })
        };
        let request = json!({ "request": { "id": "r", "choice": null, "queuedAt": 1 } });
        let compaction = json!({ "afterCompaction": TurnId::new() });
        let cases = [
            (json!({}), json!({}), true),
            (compaction.clone(), compaction.clone(), true),
            (json!({}), compaction, false),
            (json!({}), choice("one"), false),
            (request.clone(), json!({}), false),
            (json!({}), request, false),
            (json!({}), json!({ "text": "/goal ship it" }), false),
            (json!({}), json!({ "sentFrom": null }), false),
            (json!({}), json!({ "afterBoundary": "tool" }), false),
        ];
        for (first, next, together) in cases {
            assert_eq!(is_with(&item(&first), &item(&next)), together, "{first} then {next}");
        }
    }
}
