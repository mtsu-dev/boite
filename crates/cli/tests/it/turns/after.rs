//! A conversation goes on by itself after what cut it: an error, a compaction with no answer, work that ended in silence.

use super::wind;
use crate::{
    core::{Core, Folder, soon, words},
    group::AsItIs,
    team::alone,
};
use api::{
    ThreadId,
    activity::TasksSet,
    branches::{PointParams, Rewind, RewindParams},
    messages::{PartChanged, Role},
    talk, team,
    threads::ThreadParams,
    turns::{CancelRetry, Finished, Operation, Retry, RetryKind, Started, Turn, TurnStatus},
};
use serde_json::json;

/// What is planned for it, once something is.
async fn plan(core: &Core, thread: ThreadId) -> Retry {
    soon("it plans to go on", async || core.row(thread).await.retry.is_some()).await;
    core.row(thread).await.retry.unwrap()
}

/// Another core, for which every wait is over.
async fn later(core: Core, folder: &Folder, thread: ThreadId) -> Core {
    core.stop().await;
    wind(folder);
    Core::reopen(folder, thread).await
}

/// Its turn of this number once that is over, what its agent was told and what a person reads of it.
pub(super) async fn nth(core: &Core, thread: ThreadId, number: usize) -> (Turn, String, String) {
    let known = async || super::turns(core, thread).await.into_iter().nth(number - 1);
    soon("the turn is over", async || known().await.is_some_and(|turn| turn.finished_at.is_some())).await;
    let turn = known().await.unwrap();
    let messages = core.messages(thread).await;
    let told = messages.iter().find(|said| said.head.turn_id == turn.id && said.head.role == Role::System).unwrap();
    let label = json!(told.parts[0])["displayText"].as_str().unwrap_or_default().to_string();
    (turn, words(&told.parts), label)
}

#[tokio::test]
async fn an_error_is_gone_on_after_twice_in_a_row() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let first = core.turn(thread, "/fail Out of luck").await;
    let retry = plan(&core, thread).await;
    assert_eq!((retry.kind, retry.turn_id), (RetryKind::AutoContinue, first.id));
    assert_eq!((retry.attempt, retry.attempts, retry.at.0 - first.finished_at.unwrap().0), (1, 2, 60_000));

    let core = later(core, &folder, thread).await;
    let (second, told, label) = nth(&core, thread, 2).await;
    assert_eq!((second.execution.operation, &*label), (Some(Operation::Resume), "Resumed after an error"));
    let lead = "Your previous turn ended on an error before it finished: Out of luck\n\nBoite resumed the thread by \
                itself. Continue the current task";
    assert!(told.starts_with(lead) && told.ends_with("/fail Out of luck"), "it never answered: {told}");
    let retry = plan(&core, thread).await;
    assert_eq!((retry.attempt, retry.at.0 - second.finished_at.unwrap().0), (2, 300_000));

    let mut core = later(core, &folder, thread).await;
    assert_eq!(nth(&core, thread, 3).await.0.status, TurnStatus::Error);
    let row = core.row(thread).await;
    assert_eq!(row.retry, None);
    assert_eq!(row.recovery.unwrap().detail.as_deref(), Some("automatic recovery attempts ran out"));

    // What a person writes is counted from the start, and what they give up is over.
    core.turn(thread, "/fail Again").await;
    assert_eq!(plan(&core, thread).await.attempt, 1);
    assert!(core.call::<CancelRetry>(ThreadParams { thread_id: thread }).await.cancelled);
    let row = core.row(thread).await;
    assert!(row.retry.is_none() && row.recovery.is_some());
    core.turn(thread, "/fail Again").await;
    plan(&core, thread).await;
    core.turn(thread, "never mind").await;
    let row = core.row(thread).await;
    assert!(row.retry.is_none() && row.recovery.is_none());
    core.stop().await;
}

#[tokio::test]
async fn whoever_goes_on_is_told_the_list_of_tasks() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let task = |id: &str, text: &str, status: &str| json!({ "id": id, "text": text, "status": status });
    let tasks = [task("1", "Build it", "completed"), task("2", "Test it", "in_progress")];
    core.ask::<TasksSet>(json!({ "threadId": thread, "tasks": tasks })).await;
    core.turn(thread, "one\n/fail Out of luck").await;
    plan(&core, thread).await;
    let core = later(core, &folder, thread).await;
    let (_, told, _) = nth(&core, thread, 2).await;
    let list = "\n\nThe thread's task list at resume:\n- [completed] Build it\n- [in_progress] Test it";
    assert!(told.ends_with(list), "{told}");
    core.stop().await;
}

#[tokio::test]
async fn whoever_pauses_a_team_pauses_what_its_parent_does_alone() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "/fail Out of luck").await;
    plan(&core, thread).await;
    let mut config = core.ask::<AsItIs<team::Get>>(json!({ "threadId": thread })).await["config"].take();
    config["paused"] = json!(true);
    core.ask::<AsItIs<team::Configure>>(json!({ "threadId": thread, "config": config })).await;
    let core = later(core, &folder, thread).await;
    soon("it stays", async || core.row(thread).await.retry.is_none()).await;
    let detail = core.row(thread).await.recovery.unwrap().detail;
    assert_eq!(detail.as_deref(), Some("the user paused its subagent team"));
    assert_eq!(super::turns(&core, thread).await.len(), 1);
    core.stop().await;
}

#[tokio::test]
async fn a_compaction_with_no_answer_is_gone_on_after() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "/compact\nand an answer").await;
    assert_eq!(core.row(thread).await.retry, None);
    let cut = core.turn(thread, "Look around\n/compact").await;
    assert_eq!((cut.status, plan(&core, thread).await.turn_id), (TurnStatus::Done, cut.id));
    let core = later(core, &folder, thread).await;
    let (_, told, label) = nth(&core, thread, 3).await;
    assert!(told.starts_with("The context compacted before the previous turn answered. Continue"), "{told}");
    assert_eq!(label, "Resumed after a compaction");
    core.stop().await;
}

#[tokio::test]
async fn work_that_ended_in_silence_is_looked_at() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "/drop 1 the build\nstarted").await;
    soon("the build is over", async || core.row(thread).await.background_work.is_none()).await;
    assert_eq!(core.open(thread).await["backgroundHistory"][0]["state"], "error");
    // Its agent has a moment to go on by itself.
    assert_eq!(core.row(thread).await.retry, None);
    let core = later(core, &folder, thread).await;
    assert_eq!(plan(&core, thread).await.kind, RetryKind::AutoContinue);
    let core = later(core, &folder, thread).await;
    let (_, told, label) = nth(&core, thread, 2).await;
    let lead = "Background work you started (the build) ended without waking you: the task failed. Check its result";
    assert!(told.starts_with(lead), "{told}");
    assert_eq!(label, "Resumed after background work was interrupted");
    core.stop().await;
}

#[tokio::test]
async fn work_that_ended_with_its_agent_is_looked_at_once() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let quits = "/leave 60000 the build\n/quit\nstarted";
    core.turn(thread, quits).await;
    let (turn, told, label) = nth(&core, thread, 2).await;
    assert_eq!((turn.execution.operation, &*label), (Some(Operation::Resume), "Background work recovery"));
    assert_eq!(turn.execution.background_recovery, Some(true));
    assert!(told.starts_with("Review the unfinished background work Boite reports."), "{told}");
    let answer = core.last_words(thread).await;
    let lost = "[Boite: Background work did not finish before the agent process exited: \"the build\". Check the work \
                before rerunning it.]\n\nReview";
    assert!(answer.starts_with(lost), "{answer}");
    core.stop().await;
}

/// It hears of what was lost with the next prompt.
#[tokio::test]
async fn lost_work_does_not_wake_a_conversation_that_is_paused() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let config = json!({ "mode": "brief", "resources": "", "remote": false, "paused": true });
    core.ask::<talk::Configure>(json!({ "threadId": thread, "config": config })).await;
    core.turn(thread, "/leave 60000 the build\n/quit\nstarted").await;
    soon("its agent is gone", async || core.row(thread).await.background_work.is_none()).await;
    assert_eq!(super::turns(&core, thread).await.len(), 1);
    core.turn(thread, "go on").await;
    let told = core.last_words(thread).await;
    assert!(told.starts_with("[Boite: Background work did not finish"), "{told}");
    core.stop().await;
}

#[tokio::test]
async fn work_that_a_crash_cut_is_looked_at() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "/leave 60000 the build\nstarted").await;
    core.crash().await;
    folder.goes_down();
    let core = Core::reopen(&folder, thread).await;
    let (_, told, label) = nth(&core, thread, 2).await;
    let lead = "Background work you started (the build) ended without waking you: Boite or the PC restarted. Check";
    assert!(told.starts_with(lead), "{told}");
    assert_eq!(label, "Resumed after background work was interrupted");
    assert!(!core.last_words(thread).await.contains("[Boite:"), "it is told of it once");
    core.stop().await;
}

#[tokio::test]
async fn a_letter_that_a_crash_cut_is_not_lost() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let [one, other] = [core.thread(&folder).await.id, core.thread(&folder).await.id];
    // One that fails over it is not asked again: nobody waits for that.
    core.prompt(one, &format!("/run boite send {other} [error]")).await;
    let failed = core.hear::<Finished>(|event| event.0.thread_id == other).await.0;
    assert_eq!((failed.execution.operation, failed.status), (Some(Operation::Coordination), TurnStatus::Error));
    assert_eq!(core.row(other).await.retry, None);

    let sends = core.prompt(one, &format!("/run boite send {other} The door is open [sleep:60000]")).await;
    let cut = core.hear::<Started>(|event| event.0.thread_id == other).await.0;
    core.hear::<PartChanged>(|event| event.thread_id == other).await;
    core.finished_since(&sends).await;
    core.crash().await;
    folder.goes_down();
    let mut core = Core::reopen(&folder, other).await;
    let next = core.hear::<Started>(|event| event.0.thread_id == other && event.0.id != cut.id).await.0;
    assert_eq!(next.execution.operation, Some(Operation::Resume));
    let said = core.messages(other).await.into_iter().rfind(|said| said.head.role == Role::System).unwrap();
    assert!(words(&said.parts).starts_with("Boite stopped unexpectedly"), "its agent has read the letter: {said:?}");
    core.stop().await;
}

#[tokio::test]
async fn lost_work_follows_the_prompt_that_is_tried_again() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let lost = "Background work did not finish before the agent process exited: \"the build\".";
    let prompt = "Build it.\n/leave 60000 the build\n/quit\n/fail No.";
    // What the conversation and its agent say of a prompt that is new in it.
    let said = async |core: &mut Core, prompt: &str| {
        core.turn(thread, prompt).await;
        core.messages(thread).await.into_iter().map(|said| (said.head.role, words(&said.parts))).collect::<Vec<_>>()
    };
    let is_shown = async |core: &Core| soon("it says so", async || core.last_words(thread).await == lost).await;
    let take_out = async |core: &Core| {
        let message_id = core.messages(thread).await[0].head.id;
        let point = PointParams { thread_id: thread, message_id };
        core.call::<Rewind>(RewindParams { point, keep: false, images: false }).await;
    };

    core.turn(thread, prompt).await;
    is_shown(&core).await;
    take_out(&core).await;
    let again = said(&mut core, prompt).await;
    assert_eq!(again[1], (Role::System, lost.into()), "it is shown again: {again:?}");
    assert!(again[2].1.starts_with(&format!("[Boite: {lost}")), "and told: {again:?}");

    is_shown(&core).await;
    take_out(&core).await;
    let other = said(&mut core, "something else").await;
    assert_eq!(other[1..], [(Role::Assistant, "something else".into())], "{other:?}");
    core.stop().await;
}
