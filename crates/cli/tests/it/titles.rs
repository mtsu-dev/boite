//! What a conversation is called. The test agent answers a question apart from a conversation with what follows
//! `/aside` in what it is shown.

use crate::{
    commands::boite,
    core::{Core, Folder, PIXEL, shown, soon},
};
use api::{
    ThreadId, branches, projects,
    threads::{Create, Retitle, Thread, ThreadParams, TitleSource, Updated},
    turns::{self, Finished},
};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

/// The files of a kind in a folder and in those inside it.
pub fn files(folder: &Path, kind: &str) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let inside = |path: PathBuf| if path.is_dir() { files(&path, kind) } else { vec![path] };
    entries.flat_map(inside).filter(|path| path.extension().is_some_and(|it| it == kind)).collect()
}

/// Waits until the row was named that often.
pub async fn named(core: &mut Core, version: u32) -> Thread {
    let is_it = |row: &Updated| shown(row).title_state.is_some_and(|state| state.version >= version);
    shown(&core.hear::<Updated>(is_it).await)
}

fn answer(title: &str, vague: bool) -> String {
    format!("/aside {}", json!({ "title": title, "needsRefinement": vague, "branch": "fix-login" }))
}

#[tokio::test]
async fn a_conversation_is_named_while_it_is_answered() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core
        .prompt(
            thread.id,
            &format!("Fix the login\n{}\n/slow 300\nsome words that take time", answer("\"Login\"", false)),
        )
        .await;
    assert_eq!(core.row(thread.id).await.title, "Fix the login");
    let first = named(&mut core, 2).await;
    assert_eq!((&*first.title, first.title_source), ("Login", TitleSource::Agent));
    assert!(first.running_since.is_some(), "its agent still works");
    assert!(!first.title_state.unwrap().needs_refinement);
    core.finished(turn.id).await;
    core.stop().await;
}

/// The test agent says back the images of a prompt, which are no part of a name.
#[tokio::test]
async fn an_image_is_no_part_of_a_name() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let image = json!({ "kind": "image", "mimeType": "image/png", "data": PIXEL, "name": "dot.png" });
    for (prompt, title) in [("", "Echo: image"), ("Look at this", "Echo: Look at this")] {
        let thread = core.thread(&folder).await;
        let asked = json!({ "threadId": thread.id, "prompt": prompt, "attachments": [image] });
        core.ask::<turns::Start>(asked).await;
        let named = named(&mut core, 2).await;
        assert_eq!((named.id, &*named.title, named.title_source), (thread.id, title, TitleSource::Agent));
    }
    core.stop().await;
}

#[tokio::test]
async fn a_guess_is_refined_once_and_across_a_restart() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.prompt(thread.id, &format!("fix this\n/pause 500\n{}", answer("A guess", true))).await;
    assert_eq!(named(&mut core, 3).await.title_state.map(|state| state.needs_refinement), Some(false));

    // A core that ended before it had a name to give.
    core.stop().await;
    let undone = "UPDATE threads SET data = json_set(data, '$.titleSource', 'prompt', '$.title', 'fix this',
                    '$.titleState', json('{\"version\":1,\"needsRefinement\":true}'))";
    folder.journal().execute(undone, []).unwrap();
    let mut core = Core::start(&folder).await;
    let again = match core.row(thread.id).await {
        done if done.title == "A guess" => done,
        _ => named(&mut core, 2).await,
    };
    assert_eq!((&*again.title, again.title_state.unwrap().needs_refinement), ("A guess", false));
    core.stop().await;
}

/// A model that answers half an object that many times, then a name.
fn learns(folder: &Folder, tries: usize) -> (Vec<PathBuf>, String) {
    let made: Vec<_> = (0..tries).map(|n| folder.path().join(format!("try-{n}"))).collect();
    let half: String = made.iter().map(|made| format!("mkdir {} && echo {{ || ", made.display())).collect();
    (made, format!("fix this\n/aside /shell {half}echo Second"))
}

#[tokio::test]
async fn an_answer_that_names_nothing_is_asked_again() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.prompt(thread.id, &learns(&folder, 1).1).await;
    assert_eq!(named(&mut core, 2).await.title, "Second");
    core.stop().await;
}

#[tokio::test]
async fn a_guess_that_could_not_be_refined_is_by_the_next_core() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let (made, prompt) = learns(&folder, 3);
    made.iter().for_each(|made| std::fs::create_dir(made).unwrap());
    core.turn(thread.id, &prompt).await;
    named(&mut core, 2).await;
    core.stop().await;

    made.iter().for_each(|made| std::fs::remove_dir(made).unwrap());
    let undone = "UPDATE threads SET data = json_set(data, '$.title', 'fix this',
                    '$.titleState', json('{\"version\":1,\"needsRefinement\":true}'))";
    folder.journal().execute(undone, []).unwrap();
    let core = Core::start(&folder).await;
    soon("the last try", async || made.iter().all(|made| made.exists())).await;
    // It has read the answer by then.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(core.row(thread.id).await.title, "fix this");
    core.stop().await;

    let mut core = Core::start(&folder).await;
    let again = match core.row(thread.id).await {
        done if done.title == "Second" => done,
        _ => named(&mut core, 2).await,
    };
    assert_eq!((&*again.title, again.title_state.unwrap().needs_refinement), ("Second", false));
    core.stop().await;
}

#[tokio::test]
async fn a_name_a_person_writes_stays() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let slow = "/aside /slow 400\n/aside one two";
    core.turn(thread.id, &format!("Fix the login\n{slow}")).await;
    named(&mut core, 2).await;
    let named = core.change(thread.id, json!({ "title": "Mine" })).await;
    assert_eq!(json!(named)["title"], "Mine");
    // Asked for by hand, another name replaces it, unless one is written meanwhile.
    let asked = ThreadParams { thread_id: thread.id };
    let mine = async {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        core.change(thread.id, json!({ "title": "Still mine" })).await
    };
    let (kept, _) = tokio::join!(core.call::<Retitle>(asked), mine);
    assert_eq!(json!(kept)["title"], "Still mine");
    let named = core.call::<Retitle>(asked).await;
    assert_eq!((&json!(named)["title"], &json!(named)["titleSource"]), (&json!("one two"), &json!("agent")));
    core.stop().await;
}

/// Its first turn finds a name for it, which is for one that nobody named.
#[tokio::test]
async fn a_name_given_in_a_terminal_stays() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    core.thread(&folder).await;
    let prompt = format!("Fix the login\n{}", answer("Login", false));
    boite(&folder, &["thread", "new", "PROJECT", &prompt, "--title", "Kept"]).unwrap();
    let turn = core.hear::<Finished>(|_| true).await.0;
    let made = core.row(turn.thread_id).await;
    assert_eq!((&*made.title, made.title_source), ("Kept", TitleSource::User));
    core.stop().await;
}

/// A repository with one commit, and what git says there.
fn repo(folder: &Folder) -> (PathBuf, impl Fn(&[&str]) -> String + use<>) {
    let repo = folder.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let at = repo.clone();
    let git = move |args: &[&str]| {
        let who = ["-c", "user.name=t", "-c", "user.email=t@t"];
        let done = Command::new("git").current_dir(&at).args(who).args(args).output().unwrap();
        String::from_utf8(done.stdout).unwrap()
    };
    git(&["init", "-b", "main"]);
    git(&["commit", "--allow-empty", "-m", "one"]);
    (repo, git)
}

/// A conversation in a worktree of its own there, whose branch has yet to be named.
async fn in_a_worktree(core: &Core, folder: &Folder, repo: &Path) -> ThreadId {
    let project = core.ask::<projects::Add>(json!({ "path": repo })).await;
    let model = core.thread(folder).await;
    let asked = json!({ "projectId": project.id, "providerId": "echo", "accountId": model.account_id, "worktree": {}, "subscribe": true });
    let thread = json!(core.ask::<Create>(asked).await);
    assert_eq!(thread["branchNamingPending"], true);
    serde_json::from_value(thread["id"].clone()).unwrap()
}

#[tokio::test]
async fn a_branch_is_named_with_its_conversation() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (repo, git) = repo(&folder);
    let id = in_a_worktree(&core, &folder, &repo).await;
    core.prompt(id, &format!("Fix the login\n{}", answer("Login", false))).await;
    let named = named(&mut core, 2).await;
    assert_eq!((named.branch.as_deref(), named.branch_naming_pending), (Some("boite/fix-login"), false));
    let branches: Vec<_> = git(&["branch", "--format=%(refname:short)"]).lines().map(Value::from).collect();
    assert_eq!(branches, ["boite/fix-login", "main"]);
    core.stop().await;
}

/// A copy has the name of its source, and its branch gets one with the next name.
#[tokio::test]
async fn the_branch_of_a_copy_is_named_when_its_person_asks() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (repo, _) = repo(&folder);
    let id = in_a_worktree(&core, &folder, &repo).await;
    core.prompt(id, &format!("Fix the login\n{}", answer("Login", false))).await;
    named(&mut core, 2).await;
    core.turn(id, "Go on").await;
    let last = core.messages(id).await.pop().unwrap().head.id;
    let asked = json!({ "threadId": id, "messageId": last, "worktree": true });
    let copy = core.ask::<branches::Fork>(asked).await.read().unwrap();
    assert!(copy.branch.unwrap().starts_with("boite/wt-"));
    let named = core.call::<Retitle>(ThreadParams { thread_id: copy.id }).await.read().unwrap();
    assert_eq!(named.branch.as_deref(), Some("boite/fix-login-2"));
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_has_its_name_when_its_branch_cannot_have_one() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (repo, git) = repo(&folder);
    git(&["branch", "boite/fix-login"]);
    for number in 2..=20 {
        git(&["branch", &format!("boite/fix-login-{number}")]);
    }
    let id = in_a_worktree(&core, &folder, &repo).await;
    core.prompt(id, &format!("Fix the login\n{}", answer("Login", false))).await;
    let named = named(&mut core, 2).await;
    assert_eq!((&*named.title, named.branch_naming_pending), ("Login", true));
    core.stop().await;
}
