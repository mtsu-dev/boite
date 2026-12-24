//! Prompts for an account that their conversation is not on.

use super::{key, put, queue::item, waiting, written};
use crate::core::{Core, Folder, holds, soon};
use api::{
    AccountId, accounts,
    composer::Section,
    threads::{Thread, ThreadParams},
    turns::{self, TurnStatus},
};
use serde_json::{Value, json};

/// A box with one prompt, for an account.
fn on(account: AccountId, thread: &Thread, text: &str) -> Value {
    let mut item = item(&thread.id.to_string(), text);
    item["choice"] = json!({ "providerId": "echo", "accountId": account, "permissionMode": "default",
        "model": thread.model, "effort": thread.effort });
    written("", json!([item]))
}

#[tokio::test]
async fn a_prompt_goes_to_the_account_it_was_written_for() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let other = core.ask::<accounts::Add>(json!({ "providerId": "echo", "label": "Other" })).await.id;
    for thread in [core.thread(&folder).await, core.incognito("echo").await] {
        core.turn(thread.id, "blue widgets").await;
        put(&core.client, &key(Section::Inputs, thread.id), 0, on(other, &thread, "And red ones")).await;
        let turn = core.next_end(thread.id).await;
        assert_eq!((turn.status, turn.execution.account_id), (TurnStatus::Done, other));
        let told = core.last_words(thread.id).await;
        holds(&told, &["Continue this existing conversation", "blue widgets", "And red ones"]);
        // The conversation stays where it is, and hears of it there.
        assert_eq!(core.row(thread.id).await.account_id, thread.account_id);
        holds(&core.answer(thread.id, "back").await, &["User: And red ones", "back"]);
    }
    core.stop().await;
}

#[tokio::test]
async fn a_plan_that_is_used_up_holds_only_what_was_written_for_it() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let other = core.ask::<accounts::Add>(json!({ "providerId": "echo", "label": "Other" })).await.id;
    core.turn(thread.id, "/limit 3600000").await;
    soon("it waits for the plan", async || core.row(thread.id).await.retry.is_some()).await;
    let input = key(Section::Inputs, thread.id);
    let kept = put(&core.client, &input, 0, on(other, &thread, "Go on")).await;
    assert_eq!(waiting(&kept), (vec!["Go on"], None));
    core.call::<turns::CancelRetry>(ThreadParams { thread_id: thread.id }).await;
    core.queue(&input, &[]).await;
    let turn = core.next_end(thread.id).await;
    assert_eq!((turn.status, turn.execution.account_id), (TurnStatus::Done, other));
    core.stop().await;
}
