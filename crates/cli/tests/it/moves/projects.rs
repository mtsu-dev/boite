//! A conversation that goes on in another project of the same machine.

use crate::{
    commands::boite,
    core::{Core, Folder, git, holds, repository, soon},
};
use api::{
    ProjectId, accounts,
    branches::Memory,
    messages::{Delta, Role},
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
    soon("its branch has a name", async || !row(&core).await.branch_naming_pending).await;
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
    assert!(now.branch_naming_pending, "the new one is yet to have its own");
    let why = core.refused::<moves::Move>(json!({ "threadId": thread.id, "projectId": shop.id })).await;
    assert!(why.message.contains("already"), "{}", why.message);
}

/// A person names it in a terminal as in every other command.
#[tokio::test]
async fn a_command_moves_the_conversation_it_names() {
    let (folder, core, thread, shop) = shop().await;
    let id = thread.id.to_string();
    let told = boite(&folder, &["thread", "move", "shop", "--thread", &id]).unwrap();
    assert!(told.starts_with("Moved to shop ("), "{told}");
    assert_eq!(core.row(thread.id).await.project_id, Some(shop.id));
    core.stop().await;
}

#[tokio::test]
async fn a_person_says_whether_what_still_runs_ends_with_the_move() {
    let (_folder, mut core, thread, shop) = shop().await;
    core.turn(thread.id, "/leave 600000 the build\nstarted").await;
    let to = |project: ProjectId, stops: Option<bool>| json!({ "threadId": thread.id, "projectId": project, "stopBackground": stops });
    let why = core.refused::<moves::Move>(to(shop.id, None)).await.data.unwrap();
    assert_eq!(why["field"], "stopBackground");
    assert!(why["expected"].as_str().unwrap().contains(&thread.cwd), "{why}");
    let row = core.ask::<moves::Move>(to(shop.id, Some(false))).await.read().unwrap();
    assert_eq!((row.project_id, row.background_work.is_some()), (Some(shop.id), true));
    let home = thread.project_id.unwrap();
    let row = core.ask::<moves::Move>(to(home, Some(true))).await.read().unwrap();
    assert_eq!(row.project_id, Some(home));
    soon("the build is over", async || core.row(thread.id).await.background_work.is_none()).await;
}

/// Its agent would look for what it knew in the folder it left, and work in there.
#[tokio::test]
async fn a_prompt_that_is_written_again_says_the_move_again() {
    let (_folder, mut core, thread, shop) = shop().await;
    core.ask::<moves::Move>(json!({ "threadId": thread.id, "projectId": shop.id })).await;
    core.turn(thread.id, "Which color?").await;
    let before = "This thread moved from project project";
    assert!(core.last_words(thread.id).await.contains(before));

    let prompt = core.messages(thread.id).await.into_iter().rfind(|message| message.head.role == Role::User).unwrap();
    let rewound = core.rewind(thread.id, prompt.head.id).await;
    assert_eq!(rewound.session, Memory::Seeded, "its session is in the folder it left");
    core.unrewind(thread.id, prompt.head.id).await.unwrap();
    core.turn(thread.id, "Is it dry?").await;
    assert!(!core.last_words(thread.id).await.contains(before), "it was said");

    core.rewind(thread.id, prompt.head.id).await;
    core.turn(thread.id, "Which one?").await;
    let said = core.last_words(thread.id).await;
    assert!(said.contains(before) && said.contains(&shop.path), "{said}");
}

/// One that did not hear of the move, or was not there, would look for the files of before in the new folder.
#[tokio::test]
async fn an_agent_that_missed_the_move_is_told_of_it() {
    let (_folder, mut core, thread, shop) = shop().await;
    core.ask::<moves::Move>(json!({ "threadId": thread.id, "projectId": shop.id })).await;
    let turn = core.prompt(thread.id, "Which color?\n/pause 60000").await;
    let mut said = String::new();
    core.hear::<Delta>(|delta| {
        said.push_str(&delta.text);
        said.contains("Which")
    })
    .await;
    core.stop_turn(&turn).await;
    let moved = "This thread moved from project project";
    let again = format!("[Earlier interrupted user message]\n{moved}");
    holds(&core.answer(thread.id, "Go on").await, &[&again, "Which color?"]);

    let second = json!({ "providerId": "echo", "label": "Second", "useDefaultLocation": true });
    let second = core.ask::<accounts::Add>(second).await.id;
    core.change(thread.id, json!({ "accountId": second })).await;
    let told = core.answer(thread.id, "Is it dry?").await;
    let place = "Continue this existing conversation. The thread moved to another folder during it";
    holds(&told, &[place, "User: I paint the shed", &format!("User: {moved}"), "Which color?"]);
    core.stop().await;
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
