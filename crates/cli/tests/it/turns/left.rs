//! A conversation that changes accounts, and comes back to one.

use super::{said, turns};
use crate::core::{Core, Folder, commands, holds};
use api::{
    AccountId, ThreadId,
    accounts::{Add, AddParams},
    branches::{PointParams, Rewind, RewindParams},
    messages::Role,
    questions::Asked,
    threads::{AfterSwitch, Compact, PreviewAccountSwitch, SwitchParams, Update},
    turns::{Given, Steer, Switched, TurnStatus},
};
use serde_json::json;

const SINCE: &str = "It then went on with another agent";
const ALL: &str = "Continue this existing conversation";

/// A conversation, the account it is on, and another of the same agent.
async fn begin(folder: &Folder) -> (Core, ThreadId, AccountId, AccountId) {
    let core = Core::start(folder).await;
    let thread = core.thread(folder).await;
    let new = AddParams {
        provider_id: "echo".into(),
        label: "Second".into(),
        use_default_location: true,
        antigravity_cli: None,
    };
    let second = core.call::<Add>(new).await.id;
    (core, thread.id, thread.account_id, second)
}

async fn would(core: &Core, thread_id: ThreadId, account_id: AccountId) -> AfterSwitch {
    core.call::<PreviewAccountSwitch>(SwitchParams { thread_id, account_id }).await.session
}

#[tokio::test]
async fn an_account_it_comes_back_to_hears_only_what_it_missed() {
    let folder = Folder::new();
    let (mut core, thread, first, second) = begin(&folder).await;
    core.turn(thread, "blue widgets\n/context 1200").await;
    let mine = core.row(thread).await;
    assert_eq!(
        [would(&core, thread, first).await, would(&core, thread, second).await],
        [AfterSwitch::Unchanged, AfterSwitch::Fresh]
    );

    let away = core.change(thread, json!({ "accountId": second })).await;
    assert_eq!((away.account_id, away.session_id, away.context), (second, None, None));
    holds(&core.answer(thread, "red ones").await, &[ALL, "blue widgets"]);
    core.turn(thread, "and green\n/say Noted.").await;

    assert_eq!(would(&core, thread, first).await, AfterSwitch::Resume);
    let back = core.change(thread, json!({ "accountId": first, "requireSavedSession": true })).await;
    assert_eq!((back.session_id, back.session_generation), (mine.session_id, 2));
    assert_eq!(back.context.unwrap().tokens, mine.context.unwrap().tokens);
    let turn = core.turn(thread, "back again").await;
    let told = core.last_words(thread).await;
    holds(&told, &[SINCE, "User: and green", "Assistant: Noted.", "Current user request:\nback again"]);
    assert!(told.starts_with("You worked on this conversation earlier"), "not all of it again: {told}");
    let handover = turn.switched.unwrap().handover.unwrap();
    assert_eq!((handover.session, handover.full, handover.omitted), (Given::Resumed, 4, 0));

    assert_eq!(core.answer(thread, "once more").await, "once more", "it is told once");
    assert_eq!(would(&core, thread, second).await, AfterSwitch::Resume, "that one waits too");
    core.stop().await;
}

#[tokio::test]
async fn what_an_account_missed_is_told_until_it_answers() {
    let folder = Folder::new();
    let (mut core, thread, first, second) = begin(&folder).await;
    core.turn(thread, "blue widgets").await;
    core.change(thread, json!({ "accountId": second })).await;
    core.turn(thread, "red ones\n/say Noted.").await;
    core.change(thread, json!({ "accountId": first })).await;
    let cut = core.prompt(thread, "/ask Which?").await;
    core.hear::<Asked>(|_| true).await;
    core.stop_turn(&cut).await;
    holds(&core.answer(thread, "again").await, &[SINCE, "User: red ones", "User: /ask Which?"]);

    // It is gone, so another one hears all of it in the same turn.
    core.change(thread, json!({ "accountId": second })).await;
    core.turn(thread, "/say Noted too.").await;
    core.change(thread, json!({ "accountId": first })).await;
    let turn = core.prompt(thread, "/lose\nback").await;
    let told = core.hear::<Switched>(|_| true).await;
    assert_eq!((told.turn_id, told.switched.unwrap().handover.unwrap().session), (turn.id, Given::Fresh));
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    holds(&core.last_words(thread).await, &[ALL, "User: blue widgets", "\nback"]);
    core.stop().await;
}

#[tokio::test]
async fn a_summary_is_no_answer_to_what_was_cut_before_it() {
    let folder = Folder::new();
    let (mut core, thread, first, second) = begin(&folder).await;
    core.turn(thread, "blue widgets").await;
    let cut = core.prompt(thread, "/ask Which one?").await;
    core.hear::<Asked>(|_| true).await;
    core.stop_turn(&cut).await;
    let compact = core.ask::<Compact>(json!({ "threadId": thread })).await;
    assert_eq!(core.finished(compact.id).await.status, TurnStatus::Done);
    core.change(thread, json!({ "accountId": second })).await;
    core.change(thread, json!({ "accountId": first })).await;
    let told = core.answer(thread, "back").await;
    holds(&told, &["User: /ask Which one?", "\nback"]);
    assert!(!told.contains("blue widgets"), "it answered that one: {told}");
    core.stop().await;
}

#[tokio::test]
async fn an_account_with_too_much_to_catch_up_on_starts_anew() {
    let folder = Folder::new();
    let (mut core, thread, first, second) = begin(&folder).await;
    core.turn(thread, "kept").await;
    core.turn(thread, "taken out").await;
    core.change(thread, json!({ "accountId": second })).await;
    core.turn(thread, "/say Noted.").await;
    assert_eq!(would(&core, thread, first).await, AfterSwitch::Resume);
    for number in 0..6 {
        core.turn(thread, &format!("{number}{}\n/say Noted.", "x".repeat(11_500))).await;
    }
    assert_eq!(would(&core, thread, first).await, AfterSwitch::Fresh);
    let change = json!({ "threadId": thread, "accountId": first, "requireSavedSession": true });
    let no = core.refused::<Update>(change).await;
    assert_eq!(no.data.unwrap()["field"], "accountId");
    assert_eq!(core.row(thread).await.account_id, second, "nothing moved");

    // The turn that the session ended with is no longer in the conversation.
    let message_id = core.messages(thread).await.into_iter().filter(|it| it.head.role == Role::User).nth(1);
    let point = PointParams { thread_id: thread, message_id: message_id.unwrap().head.id };
    core.call::<Rewind>(RewindParams { point, keep: true, images: false }).await;
    let back = core.change(thread, json!({ "accountId": first })).await;
    assert_eq!(back.session_id, None);
    let told = core.answer(thread, "back").await;
    holds(&told, &[ALL, "User: kept"]);
    assert!(!told.contains("taken out"), "{told}");
    core.stop().await;
}

/// It would believe that a call gave nothing, or that nothing was said.
#[tokio::test]
async fn a_new_agent_is_told_what_the_calls_gave_and_how_to_read_the_rest() {
    let folder = Folder::new();
    let (mut core, thread, first, second) = begin(&folder).await;
    let (short, long) = ("ab".repeat(300), format!("{}needle{}", "c".repeat(4000), "d".repeat(4000)));
    for gives in [&short, &long] {
        core.turn(thread, &format!("/tool {gives}")).await;
    }
    core.change(thread, json!({ "accountId": second })).await;
    let told = core.answer(thread, "go on").await;
    holds(&told, &[&format!(": {short}]")]);
    let read = told.split("read it whole with: boite ").nth(1).and_then(|rest| rest.split(']').next()).unwrap();
    holds(&core.answer(thread, &commands([read])).await, &["needle"]);

    for _ in 0..6 {
        core.turn(thread, &format!("{}\n/say Noted.", "x".repeat(11_500))).await;
    }
    core.change(thread, json!({ "accountId": first })).await;
    let told = core.answer(thread, "back").await;
    let left_out = told.split("messages are left out here").nth(1).and_then(|rest| rest.split(']').next()).unwrap();
    let last = left_out.rsplit(' ').next().unwrap();
    holds(left_out, &[&format!("boite threads read {thread} --entry <id>"), &format!("Assistant {last}")]);
    let said = core.answer(thread, &commands([format!("threads read {thread} --entry {last}")])).await;
    holds(&said, &["assistant:", "needle"]);
    core.stop().await;
}

#[tokio::test]
async fn a_turn_stays_with_the_account_it_was_asked_for() {
    let folder = Folder::new();
    let (mut core, thread, first, second) = begin(&folder).await;
    let turn = core.prompt(thread, "/ask Which one?").await;
    let Asked(asked) = core.hear::<Asked>(|_| true).await;
    let row = core.change(thread, json!({ "accountId": second })).await;
    assert_eq!((row.account_id, row.session_id), (second, None));
    let more = json!({ "threadId": thread, "turnId": turn.id, "prompt": "more", "clientRequestId": "more" });
    assert!(!core.ask::<Steer>(more).await.accepted, "it is for the next one");

    core.reply(&asked, "this one").await;
    let done = core.finished(turn.id).await;
    assert_eq!((done.status, done.execution.account_id), (TurnStatus::Done, first));
    let row = core.row(thread).await;
    assert_eq!((row.account_id, row.session_id), (second, None), "what it ran in is not of this account");
    assert_eq!(would(&core, thread, first).await, AfterSwitch::Resume);

    let next = core.turn(thread, "next\n/say Noted.").await;
    assert_eq!(next.execution.account_id, second);
    core.change(thread, json!({ "accountId": first })).await;
    let told = core.answer(thread, "back").await;
    holds(&told, &[SINCE, "User: next"]);
    assert!(!told.contains("Which one?"), "it was there: {told}");
    assert_eq!((turns(&core, thread).await.len(), said(&core, thread).await.len()), (3, 6));
    core.stop().await;
}

/// Somebody who chose another account by mistake, and takes it back, as the agent works.
#[tokio::test]
async fn a_turn_stays_in_the_session_that_its_conversation_comes_back_to() {
    let folder = Folder::new();
    let (mut core, thread, first, second) = begin(&folder).await;
    core.turn(thread, "blue widgets\n/context 1200").await;
    let turn = core.prompt(thread, "/ask Which one?\n/context 2400").await;
    let Asked(asked) = core.hear::<Asked>(|_| true).await;
    core.change(thread, json!({ "accountId": second })).await;
    let back = core.change(thread, json!({ "accountId": first, "requireSavedSession": true })).await;
    assert_eq!(back.context.unwrap().tokens, 1200);
    core.reply(&asked, "this one").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    assert_eq!(core.row(thread).await.context.unwrap().tokens, 2400);
    assert_eq!(core.answer(thread, "go on").await, "go on", "it was there");
    core.stop().await;
}
