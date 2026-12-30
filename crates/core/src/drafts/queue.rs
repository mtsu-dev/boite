//! The prompts that wait for a conversation to be free, and leave by themselves when it is, with no client there.
//!
//! One leaves in the change that makes a turn of it, under its own id: a client that sent it as well, or a core that
//! stopped in between, makes one turn of it. One that cannot leave stays, says why, and holds those behind it.

use super::{
    attached, find,
    given::{self, Given},
    key_of,
    launch::find_folder,
    save,
};
use crate::{
    attachments::place_all,
    error::{Error, Result, refuse},
    files, goals, references,
    store::{Db, Tx},
    turns,
};
use api::{
    ProjectId, ThreadId, Time, TurnId,
    accounts::{Account, AccountStatus},
    activity::{SetActivityParams, Typed},
    composer::{Choice, Input, Key, Queued, Request, Section, Value},
    messages::{Attachment, Kind, SentFrom},
    projects::Project,
    threads::{Thread, ThreadStatus},
    turns::{Execution, RecoveryKind, RetryKind, StartParams, Turn, TurnStatus},
};
use std::{
    fmt::Display,
    path::{Path, PathBuf},
};

/// In the words of `COMPACTION_FAILED` in `packages/contracts/src/composer.ts`, which the clients look for.
const COMPACTION_FAILED: &str = "The compaction before this message failed; send it as is or compact again.";

/// The prompt a queue would send now.
pub fn head(value: Option<&Value>) -> Option<&Queued> {
    value.filter(|value| !value.input.paused)?.input.queued.first()
}

pub(super) fn request(id: String, choice: Option<Choice>, now: Time) -> Request {
    Request { id, choice, queued_at: now, failed: None, more: Default::default() }
}

/// Whether a person wrote something here that waits, be it for that person.
pub fn waits(tx: &Tx, thread: ThreadId) -> Result<bool> {
    Ok(find(tx, key_of(thread))?.value.is_some_and(|value| !value.input.queued.is_empty()))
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

/// What a prompt is remembered by that was taken out of its queue.
fn taken_out(id: &str) -> String {
    format!("out/{id}")
}

fn has(value: Option<&Value>, id: &str) -> bool {
    value.is_some_and(|value| value.input.queued.iter().any(|item| item.id == id))
}

/// Remembers the prompts that a person takes out of a queue, for a client that is away and may put them again.
pub fn take_out(tx: &mut Tx, was: Option<&Value>, now: Option<&Value>) -> Result<()> {
    for item in was.map_or(&[][..], |was| &was.input.queued).iter().filter(|item| !has(now, &item.id)) {
        remember_once(tx, &taken_out(&item.id), &item.id)?;
    }
    Ok(())
}

fn remember_once(tx: &mut Tx, name: &str, made: impl ToString) -> Result<()> {
    match turns::made::<String>(tx, Some(name))? {
        Some(_) => Ok(()),
        None => turns::remember(tx, Some(name), made.to_string()),
    }
}

/// Drops what was taken out since its client sent it, which has yet to hear that it was here at all. One that a person
/// puts back they have heard of.
pub fn drop_taken_out(db: &Db, was: Option<&Value>, unheard: &[String], input: &mut Input) -> Result<()> {
    let mut gone = vec![];
    for id in unheard.iter().filter(|id| !has(was, id)) {
        gone.extend(turns::made::<String>(db, Some(&taken_out(id)))?);
    }
    input.queued.retain(|item| !gone.contains(&item.id));
    Ok(())
}

/// Remembers what goes from a draft to its conversation: a client that did not hear of it puts it in the draft again.
pub(super) fn hand_on(tx: &mut Tx, draft: &Key, thread: ThreadId, queued: &[Queued]) -> Result<()> {
    for item in queued {
        remember_once(tx, &request_of(item, &draft.id), thread)?;
    }
    Ok(())
}

/// Says on each prompt what it is for, if its client did not: the person may choose something else before it leaves.
/// One of a terminal, which chose nothing, runs on what its conversation is on by then.
pub fn choose(tx: &Tx, key: &Key, value: &mut Value) -> Result<()> {
    for item in &mut value.input.queued {
        let from_terminal = item.id.starts_with("cli_")
            || item.request.as_ref().is_some_and(|request| item.id == turns::request_in(&key.id, &request.id));
        if item.choice.is_none() && !from_terminal {
            let written = choice(item).or(value.choice.as_ref().and_then(Option::as_ref)).cloned();
            item.choice = match (written, key.section, key.id.parse()) {
                (None, Section::Inputs, Ok(thread)) => tx.find::<Thread>(thread)?.map(chosen),
                (written, ..) => written,
            };
        }
    }
    Ok(())
}

fn chosen(thread: Thread) -> Choice {
    let Thread { provider_id, account_id, permission_mode, model, effort, speed, .. } = thread;
    Choice { provider_id, account_id, permission_mode, model, effort, speed: Some(speed) }
}

/// A person wants the first prompt to go as it is, if it still is the one they saw.
pub fn insist(value: &mut Value, seen: Option<&str>) -> bool {
    let Some(first) = value.input.queued.first_mut() else { return false };
    if seen.is_none_or(|seen| seen == first.id) {
        // Whatever became of the compaction it was written behind.
        first.after_compaction = None;
    }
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
    let Some(row) = tx.find::<Thread>(thread)?.filter(|row| !is_held(row)) else { return Ok(()) };
    let record = find(tx, key_of(thread))?;
    let account = head(record.value.as_ref()).and_then(choice).map_or(row.account_id, |choice| choice.account_id);
    let limit = row.recovery.filter(|recovery| recovery.kind == RecoveryKind::UsageLimit);
    let used_up = limit.map(|limit| tx.get::<Turn>(limit.turn_id)).transpose()?;
    if used_up.is_some_and(|turn| turn.execution.account_id == account) {
        return hold(tx, key_of(thread), "The usage limit of this account was reached. Send it again once it is back.");
    }
    if tx.find::<Account>(account)?.is_some_and(|account| account.status == AccountStatus::Unauthenticated) {
        return hold(tx, key_of(thread), "This account is signed out. Sign in again, then send it.");
    }
    leave(tx, thread)
}

/// Whether another try comes before anything new. A turn that Boite would go on with by itself gives way to a person.
fn is_held(thread: &Thread) -> bool {
    thread.retry.as_ref().is_some_and(|retry| retry.kind != RetryKind::AutoContinue)
}

/// Makes a turn of the first prompts of a conversation with nothing to do.
pub fn leave(tx: &mut Tx, id: ThreadId) -> Result<()> {
    // One that was deleted may be back.
    let Some(thread) = tx.find::<Thread>(id)? else { return pause(tx, id) };
    let mut record = find(tx, key_of(id))?;
    if head(record.value.as_ref()).is_none() || is_held(&thread) || is_put_away(tx, thread.project_id)? {
        return Ok(());
    }
    if !Path::new(&thread.cwd).is_dir() {
        find_folder(tx, id);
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

/// Nothing begins in an archived project. What waits there goes once it is [back](super::back).
pub fn is_put_away(tx: &Tx, project: Option<ProjectId>) -> Result<bool> {
    let project = project.map(|project| tx.find::<Project>(project)).transpose()?.flatten();
    Ok(project.is_some_and(|project| project.archived == Some(true)))
}

/// Says the first prompts as one, and how many they were.
fn send(tx: &mut Tx, thread_id: ThreadId, queued: &[Queued]) -> Result<usize> {
    let Some(first) = queued.first() else { return Ok(0) };
    if let (Some(compaction), None) = (first.after_compaction, &first.request)
        && tx.find::<Turn>(compaction)?.is_some_and(|turn| turn.status == TurnStatus::Error)
    {
        refuse!("{COMPACTION_FAILED}");
    }
    let Batch { count, prompt, mut attachments, references, from } = batch(tx, first, queued)?;
    place_all(tx, &mut attachments)?;
    let made = match Typed::read(&first.text) {
        Some(Err(lacking)) => refuse!("{lacking}"),
        Some(Ok(_)) if !references.is_empty() => refuse!(
            { "says": "activity-references" },
            "Activity commands do not accept page references."
        ),
        Some(Ok(typed)) => begin(tx, thread_id, typed, attachments, choice(first))?.to_string(),
        None => {
            let said = StartParams {
                thread_id,
                prompt,
                attachments,
                attachment_ids: vec![],
                preview_references: references,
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
    references: Vec<serde_json::Value>,
    from: Option<SentFrom>,
}

fn batch(tx: &Tx, first: &Queued, queued: &[Queued]) -> Result<Batch> {
    let (mut count, mut attachments) = (1, attached(tx, &first.attachments)?);
    while let Some(next) = queued.get(count).filter(|next| is_with(first, next)) {
        let files = queued[..count].iter().chain([next]).flat_map(|item| item.attachments.clone()).collect::<Vec<_>>();
        // As many as one turn carries the files of.
        let Ok(more) = attached(tx, &files) else { break };
        if !references::fit(queued[..=count].iter().map(|item| references::kept(&item.more).len()).sum()) {
            break;
        }
        (count, attachments) = (count + 1, more);
    }
    let (mut prompt, mut references) = (String::new(), vec![]);
    for (at, item) in queued[..count].iter().enumerate() {
        prompt += if at > 0 { "\n\n" } else { "" };
        references::join(&mut references, references::kept(&item.more), prompt.encode_utf16().count());
        prompt += &item.text;
    }
    let from = first.more.get("sentFrom").map(api::from_value).transpose()?.flatten();
    Ok(Batch { count, prompt, attachments, references, from })
}

/// A client that lost the answer may send these again: in the queue, be it of the draft they came from, or as a turn.
pub(super) fn remember(tx: &mut Tx, thread: ThreadId, sent: &[Queued], made: &str) -> Result<()> {
    // One that left with others, or with files, was not said as it is.
    let said = |item: &Queued| {
        (sent.len() == 1 && item.attachments.is_empty())
            .then(|| turns::content(&item.text, &[], references::kept(&item.more)))
    };
    for item in sent {
        let said = said(item);
        turns::remember_saying(tx, Some(&item.id), made, said.as_deref())?;
        let request = request_of(item, thread);
        if request != item.id {
            turns::remember_saying(tx, Some(&request), made, said.as_deref())?;
        }
    }
    Ok(())
}

/// The request that a prompt is when it is said in a conversation.
fn request_of(item: &Queued, thread: impl Display) -> String {
    turns::request_in(thread, item.request.as_ref().map_or(&item.id, |request| &request.id))
}

/// The prompts that can join a running turn right now.
fn ready_to_join(tx: &Tx, turn: &Turn) -> Result<Option<(api::composer::Record, Vec<Queued>)>> {
    let record = find(tx, key_of(turn.thread_id))?;
    if head(record.value.as_ref()).is_none() {
        return Ok(None);
    }
    let queued = record.value.as_ref().map_or(&[][..], |value| &value.input.queued);
    let queued = given::untold(tx, turn.thread_id, queued)?;
    let Some(first) = queued.first() else { return Ok(None) };
    let waits = first.request.is_some() || first.after_compaction.is_some() || Typed::read(&first.text).is_some();
    let thread = tx.get::<Thread>(turn.thread_id)?;
    // What a person chose since is for the next one, be it the same again.
    let is_other = turn.execution.selection_version != thread.selection_version;
    let is_away = thread.status != ThreadStatus::Running || is_put_away(tx, thread.project_id)?;
    if waits || is_other || is_away || !first.choice.as_ref().is_none_or(|choice| is_for(choice, &turn.execution)) {
        return Ok(None);
    }
    Ok(Some((record, queued)))
}

/// Whether a queued prompt is ready to join a running turn once its agent listens.
pub fn may_join(tx: &Tx, turn: TurnId) -> Result<bool> {
    let turn = tx.get::<Turn>(turn)?;
    let Some((_, queued)) = ready_to_join(tx, &turn)? else { return Ok(false) };
    let Some(first) = queued.first() else { return Ok(false) };
    let batch = match batch(tx, first, &queued) {
        Ok(batch) => batch,
        Err(Error::Internal(error)) => return Err(Error::Internal(error)),
        Err(_) => return Ok(false),
    };
    if batch.attachments.iter().any(|file| file.kind == Kind::Image) && !turns::sees(tx, &turn)? {
        return Ok(false);
    }
    Ok(true)
}

/// The first prompts join a turn whose agent takes additions, if they were written for what it runs on. What does not
/// waits for its end, and says there why it cannot leave. With an agent that `says` when it takes them, they wait here
/// [until then](given).
pub fn join(tx: &mut Tx, turn: TurnId, says: bool) -> Result<()> {
    let turn = tx.get::<Turn>(turn)?;
    let Some((mut record, queued)) = ready_to_join(tx, &turn)? else { return Ok(()) };
    let Some(first) = queued.first() else { return Ok(()) };
    let Batch { count, prompt, mut attachments, references, from } = batch(tx, first, &queued)?;
    place_all(tx, &mut attachments)?;
    let said = if says {
        let items = queued[..count].to_vec();
        given::give(tx, turn.thread_id, Given { mark: 0, turn: turn.id, items, prompt, attachments, references, from })
    } else {
        turns::say_in(tx, &turn, prompt, attachments, &references, from)
    };
    match said {
        Err(Error::Internal(error)) => return Err(Error::Internal(error)),
        Ok(()) if !says => {}
        _ => return Ok(()),
    }
    remember(tx, turn.thread_id, &queued[..count], &turn.id.to_string())?;
    let Some(Value { input, .. }) = &mut record.value else { return Ok(()) };
    input.queued.retain(|item| queued[..count].iter().all(|said| said.id != item.id));
    save(tx, &mut record)
}

/// Whether the first prompts wait for the end of a turn, and could be told once it is over. One that could not says so
/// at once, and the turn goes on. `sees`: the agent of the turn takes pictures.
pub fn is_due(tx: &mut Tx, turn: TurnId, sees: bool) -> Result<bool> {
    let turn = tx.get::<Turn>(turn)?;
    let mut record = find(tx, key_of(turn.thread_id))?;
    let is_asked = tx.get::<Thread>(turn.thread_id)?.status != ThreadStatus::Running;
    let Some(first) = head(record.value.as_ref()).filter(|_| !is_asked) else { return Ok(false) };
    let files = attached(tx, &first.attachments)?;
    let mut why = turns::refusal(tx, turn.thread_id, choice(first), &files)?;
    let on = &turn.execution;
    let is_same = choice(first).is_none_or(|choice| choice.account_id == on.account_id);
    if why.is_none() && !sees && is_same && files.iter().any(|file| file.kind == Kind::Image) {
        why = Some(format!("{} takes no images", tx.app.providers.get(&on.provider_id)?.name));
    }
    let cwd = PathBuf::from(tx.get::<Thread>(turn.thread_id)?.cwd);
    if why.is_none() && !cwd.is_dir() {
        why = Some(files::gone(turn.thread_id, &cwd).problem().message);
    }
    let (Some(why), Some(value)) = (why, &mut record.value) else { return Ok(true) };
    blame(&mut value.input, &why, tx.now);
    save(tx, &mut record)?;
    Ok(false)
}

/// A prompt that was written before the last call of a turn ended, and comes after, joins it all the same.
pub fn catch_up(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let Some((turn, call)) = turns::last_call(tx, thread)? else { return Ok(()) };
    let record = find(tx, key_of(thread))?;
    let seen = head(record.value.as_ref()).and_then(|first| first.more.get("afterBoundary"));
    if seen.is_some_and(|seen| *seen == call) { Ok(()) } else { join(tx, turn, false) }
}

/// Sets a goal or a loop, which makes its own turns. Gives the conversation that has it.
pub fn begin(
    tx: &mut Tx,
    thread_id: ThreadId,
    typed: Typed,
    attachments: Vec<Attachment>,
    choice: Option<&Choice>,
) -> Result<ThreadId> {
    let (goal, r#loop) = match typed {
        Typed::Goal(goal) => (Some(Some(goal)), None),
        Typed::Loop(it) => (None, Some(Some(it))),
    };
    goals::set_on(tx, SetActivityParams { thread_id, goal, r#loop, attachments }, choice)?;
    Ok(thread_id)
}

pub(super) fn choice(item: &Queued) -> Option<&Choice> {
    item.choice.as_ref().or_else(|| item.request.as_ref()?.choice.as_ref())
}

/// Whether a prompt was written for what a turn runs on. The permissions follow the person.
fn is_for(choice: &Choice, turn: &Execution) -> bool {
    let Choice { provider_id, account_id, model, effort, speed, .. } = choice;
    (provider_id, account_id) == (&turn.provider_id, &turn.account_id)
        && (model, effort) == (&turn.model, &turn.effort)
        && speed.as_ref().and_then(Option::as_ref) == turn.speed.as_ref()
}

/// Whether a prompt can be said with the first one, as `packages/contracts/src/composer-batch.ts` has it.
fn is_with(first: &Queued, next: &Queued) -> bool {
    let alone = |item: &Queued| item.request.is_some() || Typed::read(&item.text).is_some();
    let same = |field| first.more.get(field) == next.more.get(field);
    // A speed that is not said is the ordinary one.
    let choice = |item: &Queued| item.choice.clone().map(|it| Choice { speed: it.speed.flatten().map(Some), ..it });
    !alone(first)
        && !alone(next)
        && choice(first) == choice(next)
        && first.after_compaction == next.after_compaction
        && same("sentFrom")
        && same("afterBoundary")
}

/// The first prompt stays, for a reason the person reads under it.
fn blame(input: &mut Input, why: &str, now: Time) {
    let Some(first) = input.queued.first_mut() else { return };
    let new = request(first.id.clone(), first.choice.clone(), now);
    first.request.get_or_insert(new).failed = Some(why.into());
    input.paused = true;
}

pub(super) fn hold(tx: &mut Tx, key: Key, why: &str) -> Result<()> {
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
        let account = api::AccountId::new();
        let choice = |model: &str| {
            json!({ "choice": { "providerId": "echo", "accountId": account, "permissionMode": "default",
                "model": model, "effort": null } })
        };
        let quick = |speed: serde_json::Value| {
            let mut quick = choice("one");
            quick["choice"]["speed"] = speed;
            quick
        };
        let request = json!({ "request": { "id": "r", "choice": null, "queuedAt": 1 } });
        let compaction = json!({ "afterCompaction": TurnId::new() });
        let cases = [
            (json!({}), json!({}), true),
            (compaction.clone(), compaction.clone(), true),
            (json!({}), compaction, false),
            (json!({}), choice("one"), false),
            (choice("one"), choice("one"), true),
            (choice("one"), quick(json!(null)), true),
            (choice("one"), quick(json!("fast")), false),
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
