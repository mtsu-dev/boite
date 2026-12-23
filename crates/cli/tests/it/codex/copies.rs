//! A conversation that goes on from one of its turns.

use super::Set;
use crate::{core::repository, stage::Say};
use api::{
    branches::{Fork, Memory},
    messages::Role,
};
use serde_json::json;

#[tokio::test]
async fn a_prompt_said_anew_goes_to_the_session_as_it_was() {
    let script =
        ["Apricot noted.", "Blueberry noted.", "Cherry noted.", "Date noted."].map(|text| vec![Say::Text(text)]);
    let Some(set) = Set::open(script).await else { return };
    repository(&set.folder);
    let mut core = set.core().await;
    let thread = core.thread_with(&set.folder, "codex").await;
    for prompt in ["Buy an apricot", "Buy a blueberry"] {
        let turn = core.prompt(thread.id, prompt).await;
        core.done(turn.id).await;
    }
    let prompts = core.said_by(Role::User, thread.id).await;
    assert_eq!(core.rewind(thread.id, prompts[1]).await.session, Memory::Native);
    let turn = core.prompt(thread.id, "Buy a cherry").await;
    core.done(turn.id).await;
    let heard = set.stage.heard();
    assert!(heard.contains("Apricot noted") && heard.contains("Buy a cherry"), "{heard}");
    assert!(!heard.contains("lueberry"), "{heard}");

    // A copy of it goes on in a folder of its own.
    let answers = core.said_by(Role::Assistant, thread.id).await;
    let point = json!({ "threadId": thread.id, "messageId": answers[0], "worktree": true });
    let copy = core.ask::<Fork>(point).await.read().unwrap();
    assert_eq!(copy.fork_origin.unwrap().mode, Memory::Native);
    core.subscribe(copy.id).await;
    assert_eq!(core.answer(copy.id, "Buy a date").await, "Date noted.");
    let heard = set.stage.heard();
    let folder = json!(copy.cwd).to_string();
    assert!(heard.contains("Apricot noted") && heard.contains(folder.trim_matches('"')), "{heard}");
    assert!(!heard.contains("herry") && !heard.contains("User: "), "{heard}");
    core.stop().await;
}
