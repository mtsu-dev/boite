//! What becomes of a turn that does not end well, and of what a person says too late.

mod after;
mod clock;
mod compact;
mod copies;
#[cfg(unix)]
mod gone;
mod left;
mod live;
pub mod pipes;
mod requests;
mod resume;
mod stopped;
mod warm;

use crate::{
    core::{Core, Folder, shown, words},
    providers::describe,
};
use api::{
    ThreadId, Time, TurnId,
    accounts::{self, AccountStatus},
    code,
    messages::{PartChanged, Role},
    settings,
    threads::{Thread, ThreadParams, ThreadStatus, Updated},
    turns::{
        CancelRetry, Held, HoldReason, Operation, Recover, RecoverParams, RecoveryKind, Resume, ResumeParams,
        RetryKind, Start, Started, Steer, SteerParams, Stop, StopParams, Turn, TurnStatus,
    },
};
use host::Host;
use serde_json::json;
use std::path::Path;

/// Ends what outlived a core, with all its agents.
pub async fn host_ends(folder: &Folder) {
    let (host, _) = Host::connect(&folder.data(), Path::new(env!("CARGO_BIN_EXE_boite"))).await.unwrap();
    host.stop().await;
}

/// Has every timer due at the next start.
fn wind(folder: &Folder) {
    folder.journal().execute("UPDATE timers SET at = 0", []).unwrap();
}

/// As if what is in the journal had happened so many minutes before.
fn minutes_ago(folder: &Folder, minutes: i64) {
    let ago = minutes * 60_000;
    let sql = format!(
        "UPDATE turns SET data = json_set(data, '$.queuedAt', data ->> 'queuedAt' - {ago});
         UPDATE runs SET data = json_set(data, '$.seen', data ->> 'seen' - {ago})"
    );
    folder.journal().execute_batch(&sql).unwrap();
}

/// Waits until the core plans to try again, and tells what it shows.
async fn planned(core: &mut Core) -> Thread {
    shown(&core.hear::<Updated>(|updated| shown(updated).retry.is_some()).await)
}

pub async fn turns(core: &Core, thread: ThreadId) -> Vec<Turn> {
    serde_json::from_value(core.open(thread).await["turns"].clone()).unwrap()
}

/// A turn that may be over already.
async fn over(core: &mut Core, thread: ThreadId, turn: TurnId) -> Turn {
    match turns(core, thread).await.into_iter().find(|known| known.id == turn && known.finished_at.is_some()) {
        Some(turn) => turn,
        None => core.finished(turn).await,
    }
}

/// What was said in a conversation, and by whom.
async fn said(core: &Core, thread: ThreadId) -> Vec<(Role, String)> {
    core.messages(thread).await.iter().map(|message| (message.head.role, words(&message.parts))).collect()
}

fn resume(turn: &Turn) -> ResumeParams {
    let (thread_id, turn_id) = (turn.thread_id, turn.id);
    ResumeParams { thread_id, turn_id, model: None, effort: None, expected_selection_version: None }
}

#[tokio::test]
async fn an_overloaded_agent_is_asked_again() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt(thread.id, "half\n/busy No room.").await;
    let waits = planned(&mut core).await;
    let retry = waits.retry.unwrap();
    assert_eq!((retry.kind, retry.attempt, retry.attempts, retry.turn_id), (RetryKind::Capacity, 1, 3, turn.id));
    assert_eq!(waits.status, ThreadStatus::Running);

    // The wait outlives the core, and what was answered is not asked again.
    core.crash().await;
    wind(&folder);
    let mut core = Core::reopen(&folder, thread.id).await;
    let turn = over(&mut core, thread.id, turn.id).await;
    assert_eq!(turn.status, TurnStatus::Done);
    assert!(turn.usage.unwrap().input_tokens > 0);
    let said = said(&core, thread.id).await;
    assert_eq!(said.iter().filter(|(role, _)| *role == Role::User).count(), 1);
    assert!(said.last().unwrap().1.starts_with("Model capacity interrupted"), "{said:?}");
    assert_eq!(core.row(thread.id).await.retry, None);
    core.stop().await;
}

/// Its connection was cut in the middle of an answer, which comes again from its beginning.
#[tokio::test]
async fn half_an_answer_is_taken_back_and_the_turn_goes_on() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.turn(thread.id, "before\n/cut Half of an ans\nafter").await;
    assert_eq!((turn.status, turn.error.as_deref()), (TurnStatus::Done, None));
    assert_eq!(said(&core, thread.id).await.pop().unwrap(), (Role::Assistant, "before\nafter".into()));
    core.stop().await;
}

#[tokio::test]
async fn an_agent_refused_in_a_turn_of_its_own_goes_on_with_it() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    core.keep_agents().await;
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "/leave 100 /busy No room.\nstarted").await;
    let own = planned(&mut core).await.retry.unwrap().turn_id;
    core.crash().await;
    wind(&folder);
    let mut core = Core::reopen(&folder, thread).await;
    assert_eq!(over(&mut core, thread, own).await.status, TurnStatus::Done);
    // Its session holds what it was answering, and the title of its turn asks for nothing.
    let said = said(&core, thread).await;
    assert!(said.last().unwrap().1.starts_with("Model capacity interrupted"), "{said:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_person_gives_up_a_wait() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let first = core.prompt(thread.id, "/busy No room.").await;
    planned(&mut core).await;
    assert!(core.call::<CancelRetry>(ThreadParams { thread_id: thread.id }).await.cancelled);
    let first = core.finished(first.id).await;
    assert_eq!((first.status, first.error.as_deref()), (TurnStatus::Error, Some("No room.")));
    let row = core.row(thread.id).await;
    assert_eq!((row.retry, row.recovery.unwrap().turn_id), (None, first.id), "it goes on only if its person says so");

    let second = core.prompt(thread.id, "/busy No room.").await;
    planned(&mut core).await;
    let stop = StopParams { thread_id: thread.id, expected_turn_id: None };
    assert!(core.call::<Stop>(stop).await.stopped);
    assert_eq!(core.finished(second.id).await.status, TurnStatus::Stopped);
    assert_eq!(core.turn(thread.id, "next").await.status, TurnStatus::Done);
    let idle = core.row(thread.id).await;
    assert_eq!((idle.status, idle.retry), (ThreadStatus::Idle, None));
    core.stop().await;
}

#[tokio::test]
async fn an_agent_that_lost_the_conversation_is_told_it_again() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.turn(thread.id, "before").await;
    let turn = core.prompt(thread.id, "/lose\n/alone\nafter").await;
    let more = SteerParams {
        thread_id: thread.id,
        turn_id: turn.id,
        prompt: "and more".into(),
        attachments: vec![],
        preview_references: vec![],
        client_request_id: "more".into(),
        expected_selection_version: None,
    };
    assert!(core.call::<Steer>(more).await.accepted);
    let turn = core.finished(turn.id).await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    let next = core.hear::<Started>(|Started(started)| started.id != turn.id).await.0;
    core.finished(next.id).await;
    let said = said(&core, thread.id).await;
    let answers = said.iter().filter(|(role, _)| *role == Role::Assistant).map(|(_, text)| text.as_str());
    let [_, answer, last] = answers.collect::<Vec<_>>()[..] else { panic!("{said:?}") };
    assert!(answer.contains("User: before") && answer.ends_with("after"), "{answer}");
    assert_eq!(last, "and more", "it takes nothing while it speaks, so this is the next turn");

    // There is nothing to tell here, so the next one has lost it too.
    let thread = core.thread(&folder).await;
    let turn = core.turn(thread.id, "/lose").await;
    let why = "The agent no longer has this conversation.";
    assert_eq!((turn.status, turn.error.as_deref()), (TurnStatus::Error, Some(why)));
    core.stop().await;
}

#[tokio::test]
async fn a_used_up_plan_is_waited_for() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    assert_eq!(core.turn(thread.id, "half\n/limit 3600000").await.status, TurnStatus::Error);
    let limited = core.row(thread.id).await;
    let (retry, recovery) = (limited.retry.unwrap(), limited.recovery.unwrap());
    assert_eq!((retry.kind, recovery.kind), (RetryKind::UsageLimit, RecoveryKind::UsageLimit));
    assert_eq!(Some(retry.resets_at), recovery.resets_at);

    core.stop().await;
    wind(&folder);
    let core = Core::start(&folder).await;
    let resumed = turns(&core, thread.id).await.pop().unwrap();
    assert_eq!(resumed.execution.operation, Some(Operation::Resume));
    let said = said(&core, thread.id).await;
    let lead = "The subscription limit reset. Continue the current task from where it stopped.";
    assert!(said.contains(&(Role::System, lead.into())), "{said:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_person_does_not_wait_for_the_plan() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.turn(thread.id, "/limit 3600000").await;
    let off = json!({ "autoResumeLimitedThreads": false }).as_object().unwrap().clone();
    core.call::<settings::Set>(off).await;
    let limited = core.row(thread.id).await;
    assert!(limited.retry.is_none() && limited.recovery.is_some());

    // The agent may never have heard the prompt, so it is said again: here, that is another limit.
    let resumed = core.call::<Resume>(resume(&turn)).await;
    assert_eq!(core.call::<Resume>(resume(&turn)).await.id, resumed.id);
    assert_eq!(core.finished(resumed.id).await.status, TurnStatus::Error);
    let limited = core.row(thread.id).await;
    assert_eq!((limited.retry, limited.recovery.unwrap().turn_id), (None, resumed.id));
    core.stop().await;
}

#[tokio::test]
async fn a_signed_out_account_says_so() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let error = core.turn(thread.id, "/signout").await.error.unwrap();
    assert!(error.ends_with("is signed out. Sign in again, then resume this conversation."), "{error}");
    let status = async |core: &Core| {
        let accounts = core.call::<accounts::List>(Default::default()).await;
        accounts.into_iter().find(|account| account.id == thread.account_id).unwrap().status
    };
    assert_eq!(status(&core).await, AccountStatus::Unauthenticated);
    // What a client says in its own words.
    let error = core.refused::<Start>(json!({ "threadId": thread.id, "prompt": "back" })).await;
    assert!(error.code == code::UNAVAILABLE && error.message.ends_with(" is not logged in"), "{error:?}");
    assert_eq!(error.data.unwrap()["providerName"], "Echo");
    core.ask::<accounts::Check>(json!({ "accountId": thread.account_id, "refresh": true })).await;
    core.turn(thread.id, "back").await;
    assert_eq!(status(&core).await, AccountStatus::Ok);
    core.stop().await;
}

/// An agent of several services, each with a key of its own: one that refuses leaves the others at work.
#[tokio::test]
async fn an_agent_of_several_services_is_not_signed_out_by_one() {
    let folder = Folder::new();
    let boite = json!([{ "kind": "file", "value": env!("CARGO_BIN_EXE_boite") }]);
    let auth = json!({ "kind": "oauth-cli", "session": ["login.json"], "optional": true });
    describe(&folder, "painter", boite, json!({ "auth": auth }));
    let mut core = Core::start(&folder).await;
    let thread = core.thread_with(&folder, "painter").await;
    let turn = core.turn(thread.id, "/signout").await;
    assert_eq!((turn.status, turn.error.as_deref()), (TurnStatus::Error, Some("401")), "in the words of its agent");
    let turn = core.turn(thread.id, "with another model").await;
    assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
    core.stop().await;
}

#[tokio::test]
async fn an_account_signed_out_during_a_wait_is_not_tried_again() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (thread, other) = (core.thread(&folder).await, core.thread(&folder).await);
    let turn = core.prompt(thread.id, "/busy No room.").await;
    planned(&mut core).await;
    core.turn(other.id, "/signout").await;
    core.stop().await;
    wind(&folder);

    let mut core = Core::reopen(&folder, thread.id).await;
    let ended = over(&mut core, thread.id, turn.id).await;
    assert!(ended.error.as_deref().is_some_and(|why| why.ends_with(" is not logged in")), "{ended:?}");
    core.stop().await;
}

#[tokio::test]
async fn what_an_accident_cut_goes_on_alone() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt(thread.id, "/slow 60000\nfar away").await;
    core.hear::<PartChanged>(|_| true).await;
    core.crash().await;
    folder.goes_down();
    // Nobody was there to bring the machine back before.
    minutes_ago(&folder, 50);
    let mut core = Core::reopen(&folder, thread.id).await;
    // It goes on before anybody can look, and nobody reads that it failed.
    let [cut, next] = &turns(&core, thread.id).await[..] else { panic!("one turn takes up the other") };
    assert_eq!((cut.id, cut.status, &cut.error), (turn.id, TurnStatus::Stopped, &None));
    assert_eq!(next.execution.operation, Some(Operation::Resume));
    let row = core.row(thread.id).await;
    assert_eq!((row.retry, row.recovery), (None, None));
    core.finished_since(next).await;
    assert!(core.last_words(thread.id).await.starts_with("Boite stopped unexpectedly"));
    core.stop().await;
}

#[tokio::test]
async fn what_was_closed_on_purpose_waits_for_a_person() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt(thread.id, "/slow 60000\nfar away").await;
    core.hear::<PartChanged>(|_| true).await;
    core.stop().await;
    let before = Time::now();
    let mut core = Core::reopen(&folder, thread.id).await;
    let cut = core.row(thread.id).await;
    assert!(cut.retry.is_none() && cut.recovery.is_some());
    assert_eq!((cut.status, cut.unread), (ThreadStatus::Idle, false), "nothing failed");
    let ended = over(&mut core, thread.id, turn.id).await;
    assert_eq!((ended.status, ended.error), (TurnStatus::Stopped, None));
    assert!(ended.finished_at.unwrap() <= before, "it ended as Boite did");
    let resumed = core.call::<Resume>(resume(&turn)).await;
    assert_eq!(core.finished(resumed.id).await.status, TurnStatus::Done);
    assert_eq!(core.row(thread.id).await.recovery, None);
    core.stop().await;
}

#[tokio::test]
async fn an_old_prompt_asks_before_it_goes() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let kept = core.turn(thread.id, "still wanted").await;
    let dropped = core.turn(thread.id, "no longer").await;
    core.stop().await;
    // As if the agent had been held for an update when the core left, over an hour ago.
    let waits =
        "UPDATE turns SET data = json_remove(json_set(data, '$.status', 'queued'), '$.startedAt', '$.finishedAt');
        DELETE FROM runs";
    folder.journal().execute_batch(waits).unwrap();
    minutes_ago(&folder, 70);

    let mut core = Core::reopen(&folder, thread.id).await;
    let waiting = core.call::<api::scheduler::Get>(Default::default()).await.queued;
    assert_eq!(
        waiting.iter().map(|queued| (queued.turn_id, queued.position)).collect::<Vec<_>>(),
        [(kept.id, 0), (dropped.id, 1)]
    );
    assert!(matches!(waiting[0].queue_hold.unwrap().reason, HoldReason::CoreRestarted));
    let recover = |turn_id, action| RecoverParams { thread_id: thread.id, turn_id, action };
    assert_eq!(core.call::<Recover>(recover(dropped.id, Held::Discard)).await.status, TurnStatus::Stopped);
    core.call::<Recover>(recover(kept.id, Held::Resume)).await;
    assert_eq!(core.finished(kept.id).await.status, TurnStatus::Done);
    core.stop().await;
}

#[tokio::test]
async fn what_is_added_too_late_is_the_next_turn() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt(thread.id, "/alone\n/slow 200\none two three").await;
    core.hear::<PartChanged>(|_| true).await;
    let steer = SteerParams {
        thread_id: thread.id,
        turn_id: turn.id,
        prompt: "and four".into(),
        attachments: vec![],
        preview_references: vec![],
        client_request_id: "late".into(),
        expected_selection_version: None,
    };
    assert!(core.call::<Steer>(steer).await.accepted);
    core.finished(turn.id).await;
    let next = core.hear::<Started>(|Started(started)| started.id != turn.id).await.0;
    core.finished(next.id).await;
    assert_eq!(core.last_words(thread.id).await.trim(), "and four");
    let messages = core.messages(thread.id).await;
    assert_eq!(messages.iter().filter(|message| message.head.role == Role::User).count(), 2);
    assert_eq!(messages.last().unwrap().head.turn_id, next.id);
    core.stop().await;
}
