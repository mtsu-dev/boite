//! A conversation that goes on in another project of the same machine.

use crate::core::{Core, Folder, git, repository};
use api::{
    moves, projects,
    questions::Asked,
    threads::{self, Thread},
};
use serde_json::json;
use std::{fs, path::Path};

/// A machine with a conversation at work in a worktree of one project, and another project.
async fn shop() -> (Folder, Core, Thread, projects::Project) {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    repository(&folder);
    let shop = folder.path().join("shop");
    fs::create_dir(&shop).unwrap();
    git(&shop, &["init", "-q", "-b", "main"]);
    git(&shop, &["commit", "-q", "--allow-empty", "-m", "First"]);
    let shop = core.ask::<projects::Add>(json!({ "path": shop })).await;
    let first = core.thread(&folder).await;
    let asked = json!({ "projectId": first.project_id, "providerId": "echo", "accountId": first.account_id,
        "title": "The shed", "worktree": {}, "subscribe": true });
    let thread: Thread = core.ask::<threads::Create>(asked).await.read().unwrap();
    core.turn(thread.id, "I paint the shed").await;
    (folder, core, thread, shop)
}

#[tokio::test]
async fn a_conversation_goes_on_in_another_project() {
    let (_folder, mut core, thread, shop) = shop().await;
    let row =
        async |core: &Core| core.ask::<threads::Get>(json!({ "threadId": thread.id })).await.read().unwrap().thread;
    let asked = json!({ "threadId": thread.id, "projectId": shop.id });
    let busy = core.prompt(thread.id, "/ask Which color?").await.id;
    let question = core.hear::<Asked>(|_| true).await.0;
    core.ask::<moves::Move>(asked.clone()).await;
    assert_eq!(row(&core).await.pending_move.unwrap().project, "shop");
    core.ask::<moves::MoveCancel>(json!({ "threadId": thread.id })).await;
    assert_eq!(row(&core).await.pending_move, None);

    // What waits to be said is said there.
    core.ask::<moves::Move>(asked).await;
    core.queue_up(thread.id, "And the door?").await;
    core.reply(&question, "Red").await;
    core.finished(busy).await;
    core.next_end(thread.id).await;
    let now = row(&core).await;
    assert_eq!((now.project_id, now.pending_move, now.move_note), (Some(shop.id), None, None));
    assert!(core.last_words(thread.id).await.contains("This thread moved from project project"));
    assert!(now.cwd.starts_with(&shop.path) && now.cwd != shop.path && Path::new(&now.cwd).is_dir(), "{}", now.cwd);
    assert_eq!(git(Path::new(&now.cwd), &["branch", "--show-current"]), now.branch.unwrap());
    let why = core.refused::<moves::Move>(json!({ "threadId": thread.id, "projectId": shop.id })).await;
    assert!(why.message.contains("already"), "{}", why.message);
}

#[tokio::test]
async fn an_agent_goes_on_in_another_project() {
    let (_folder, mut core, thread, shop) = shop().await;
    core.turn(thread.id, "/run boite thread move Shop").await;
    let said = core.last_words(thread.id).await;
    assert!(said.contains(&format!("Moves to shop ({}) when this turn ends", shop.path)), "{said}");
    core.turn(thread.id, "/run pwd").await;
    let said = core.last_words(thread.id).await;
    assert!(said.contains(&shop.path), "{said}");
    let messages = core.messages(thread.id).await;
    let lines =
        messages.iter().filter_map(|message| json!(message.parts)[0]["moved"]["note"].as_str().map(String::from));
    let lines: Vec<_> = lines.collect();
    assert!(lines.len() == 1 && lines[0].starts_with("You moved this thread from project project"), "{lines:?}");
}
