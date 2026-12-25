//! An agent that is there or not by the version of its program, which a core that starts may have to ask for first.

use super::fakes::AGENT;
use crate::{
    core::{Core, Folder, script, soon},
    mochis::born_beside,
    providers::describe,
    turns::{host_ends, turns},
};
use api::{messages::Delta, threads::ThreadStatus, turns::TurnStatus};
use serde_json::json;

/// Its program is written anew each time: what a core before this one knew of it is of another file.
async fn start(folder: &Folder) -> Core {
    let version = "[ \"$1\" = --version ] && { sleep 0.5; echo 1.19.6; exit; }";
    script(&folder.path().join("bin/old"), &format!("{version}\n{AGENT}"));
    let place = json!([{ "kind": "path", "value": "old", "major": 1 }]);
    describe(folder, "old", place, json!({ "protocol": "acp" }));
    Core::start(folder).await
}

#[tokio::test]
async fn it_is_asked_before_the_first_prompt() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread_with(&folder, "old").await.id;
    let turn = core.prompt(thread, "hello").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    core.stop().await;
}

/// An update cuts a turn, and the next core goes on with it at once.
#[tokio::test]
async fn it_is_asked_before_a_turn_goes_on() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let thread = core.thread_with(&folder, "old").await.id;
    core.prompt(thread, "slow").await;
    core.hear::<Delta>(|_| true).await;
    core.hand_over().await;
    host_ends(&folder).await;

    let core = start(&folder).await;
    let is_over = async || core.row(thread).await.status == ThreadStatus::Idle;
    soon("it has gone on", async || turns(&core, thread).await.len() > 1 && is_over().await).await;
    let after: Vec<_> = turns(&core, thread).await.into_iter().map(|turn| (turn.status, turn.error)).collect();
    assert_eq!(after[1..], [(TurnStatus::Done, None)], "{after:?}");
    core.stop().await;
}

/// What a mochi has to be told when a core starts does not wait for longer than that.
#[tokio::test]
async fn it_is_asked_before_a_mochi_wakes() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let other = core.thread_with(&folder, "old").await;
    let (id, thread) = born_beside(&mut core, &other, "Pixel").await;
    core.rests(thread).await;
    core.stop().await;
    let fact = "INSERT INTO facts (mochi, key, text, wakes, needs, at) VALUES (?1, 'bell', 'Who rings?', 1, 0, 1)";
    folder.journal().execute(fact, [id.to_string()]).unwrap();

    let core = start(&folder).await;
    let woken = async || turns(&core, thread).await.into_iter().nth(1).map(|turn| (turn.status, turn.error));
    soon("it is woken, and it answers", async || woken().await == Some((TurnStatus::Done, None))).await;
    core.stop().await;
}
