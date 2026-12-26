//! What becomes of a worktree that was being made when Boite stopped.

use super::{add_project, converse};
use crate::{
    core::{Core, Folder, git, repository, slow_checkout, soon},
    team::spawn_with,
};
use api::{
    ThreadId,
    threads::Thread,
    turns::{self, Turn, TurnStatus},
};
use serde_json::json;
use std::{fs, path::Path};

/// How long a checkout takes that a git goes on with after a crash. The next core waits for it.
const SLOW: u32 = 20;

async fn ends(core: Core, crashes: bool) {
    if crashes { core.crash().await } else { core.hand_over().await }
}

async fn turns_of(core: &Core, thread: ThreadId) -> Vec<Turn> {
    serde_json::from_value(core.open(thread).await["turns"].take()).unwrap()
}

fn is_whole(thread: &Thread) {
    assert_eq!(git(Path::new(&thread.cwd), &["status", "--porcelain"]), "", "all its files are there");
    assert_eq!(fs::read_to_string(Path::new(&thread.cwd).join("src/main.rs")).unwrap().lines().count(), 2);
    assert_eq!((&thread.folder_gone, &thread.worktree_removed), (&None, &None));
}

#[tokio::test]
async fn a_subagent_whose_worktree_was_being_made_begins_when_boite_is_back() {
    for crashes in [false, true] {
        let folder = Folder::new();
        let path = repository(&folder);
        let mut core = Core::start(&folder).await;
        let parent = core.thread(&folder).await.id;
        let begun = slow_checkout(&path, SLOW);
        let task = "/shell git status --porcelain && echo mine > notes.txt";
        let child = spawn_with(&core, parent, task, json!({ "worktree": true })).await;
        soon("its folder is being made", async || begun.exists()).await;
        ends(core, crashes).await;

        core = Core::start(&folder).await;
        soon("it is over", async || {
            let row = core.row(child).await;
            assert!(row.folder_gone.is_none() && row.recovery.is_none(), "it was only Boite that stopped: {row:?}");
            !turns_of(&core, child).await.iter().any(|turn| turn.finished_at.is_none())
        })
        .await;
        let turns = turns_of(&core, child).await;
        assert_eq!(turns.iter().map(|turn| turn.status).collect::<Vec<_>>(), [TurnStatus::Done], "{crashes}");
        let row = core.row(child).await;
        assert_eq!(git(Path::new(&row.cwd), &["status", "--porcelain"]), "?? notes.txt", "{crashes}");
        assert_eq!(row.worktree_start.unwrap().commit, git(&path, &["rev-parse", "HEAD"]));
        core.stop().await;
    }
}

#[tokio::test]
async fn a_worktree_that_was_coming_back_is_whole_for_the_next_prompt() {
    for crashes in [false, true] {
        let folder = Folder::new();
        let path = repository(&folder);
        let mut core = Core::start(&folder).await;
        let project = add_project(&core, &path).await;
        let thread = converse(&core, &project, json!({ "worktree": { "branch": "mine" } })).await.unwrap();
        git(&path, &["worktree", "remove", &thread.cwd]);
        let begun = slow_checkout(&path, SLOW);
        let client = core.client.clone();
        let asked = serde_json::from_value(json!({ "threadId": thread.id, "prompt": "hello" })).unwrap();
        let asking = host::task::spawn(async move { client.call::<turns::Start>(&asked).await.map(drop) });
        soon("its folder comes back", async || begun.exists()).await;
        ends(core, crashes).await;
        assert!(asking.await.unwrap().is_err());

        core = Core::start(&folder).await;
        let row = core.row(thread.id).await;
        assert!(row.folder_gone.is_none(), "nobody has to choose another folder: {:?}", row.folder_gone);
        core.subscribe(thread.id).await;
        assert_eq!(core.turn(thread.id, "hello again").await.status, TurnStatus::Done);
        is_whole(&core.row(thread.id).await);
        core.stop().await;
    }
}
