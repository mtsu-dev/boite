//! The question whether a conversation is done, once what it made is merged.

use super::{GitHub, all_woken, fire, link, news, own_branch, pull, repository, url, woken};
use crate::core::{Core, Folder, commands, git, soon, write};
use api::{
    ThreadId, projects, pulls, threads,
    turns::{Operation, Turn},
};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};

/// How often a conversation was woken for its pull requests.
async fn times(core: &Core, thread: ThreadId) -> usize {
    let turns: Vec<Turn> = serde_json::from_value(core.open(thread).await["turns"].clone()).unwrap();
    turns.iter().filter(|turn| turn.execution.operation == Some(Operation::PullRequest)).count()
}

/// A minute passes, and the core looks whether there is something to ask.
async fn look(core: &Core, folder: &Folder, thread: ThreadId) {
    // There is none while its agent works.
    let next = || {
        let row = "SELECT at FROM timers WHERE what = ?1";
        let what = json!({ "Settled": thread }).to_string();
        folder.journal().query_row(row, [what], |row| row.get::<_, i64>(0)).optional().unwrap()
    };
    fire(core, folder, thread, "Settled").await;
    soon("it looks again in a minute", async || next().is_some_and(|at| at > 0)).await;
}

#[tokio::test]
async fn a_conversation_whose_branch_is_merged_is_asked_whether_it_is_done() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let mut core = github.core(&folder).await;
    let project = repository(&core, &folder).await;
    let (asked, left) = (own_branch(&core, &project, "one").await, own_branch(&core, &project, "two").await);
    let tip = || git(asked.cwd.as_ref(), &["rev-parse", "HEAD"]).trim().to_string();
    let merged = |tip: &str| pull(1, json!({ "headRefName": "one", "headRefOid": tip, "state": "MERGED" }));
    github.show(&pull(1, json!({ "headRefName": "one", "headRefOid": tip() })));
    github.show(&pull(2, json!({})));
    for (thread, number) in [(&asked, 1), (&left, 2)] {
        core.turn(thread.id, "work").await;
        link(&core, thread.id, number).await;
    }

    // What is only there is not merged: a file that nobody committed, or another commit. Each look goes on beside the
    // test, which changes nothing here that would have an earlier one find all of it merged.
    write(asked.cwd.as_ref(), "new", "words");
    github.show(&merged(&tip()));
    core.ask::<pulls::Linked>(json!({ "threadId": asked.id, "refresh": true })).await;
    look(&core, &folder, asked.id).await;
    git(asked.cwd.as_ref(), &["add", "new"]);
    git(asked.cwd.as_ref(), &["commit", "-q", "-m", "new"]);
    github.asked();
    look(&core, &folder, asked.id).await;
    soon("GitHub is asked for its last commit", async || !github.asked().is_empty()).await;
    assert_eq!(times(&core, asked.id).await, 0);

    github.show(&merged(&tip()));
    look(&core, &folder, asked.id).await;
    let said = woken(&mut core, asked.id).await;
    let question = "Boite: every pull request of this thread is now merged or closed (#1 merged).\nRun `boite";
    assert!(said.contains(question), "{said}");
    look(&core, &folder, asked.id).await;

    // It says yes, and is heard until its turn ends: only then does its token go with the conversation.
    let said = crate::talk::said(&mut core, asked.id, &commands(["thread done", "projects"])).await;
    let (done, after) = said.split_once("This thread goes to Done when this turn ends").expect(&said);
    assert!(!done.contains(&project.path) && after.contains(&project.path), "{said}");
    assert!(core.row(asked.id).await.archived);
    let doors = "SELECT count(*) FROM doors WHERE thread = ?1";
    assert_eq!(folder.journal().query_row(doors, [asked.id.to_string()], |row| row.get(0)), Ok(0));

    // The project may not want it.
    let switch = json!({ "projectId": project.id, "enabled": false });
    assert_eq!(core.ask::<projects::SetAutoArchiveMergedPr>(switch).await.auto_archive_merged_pr, Some(false));
    core.ask::<pulls::Watch>(json!({ "threadId": left.id })).await;
    github.show(&closed());
    news(&core, &folder, left.id).await;
    let said = woken(&mut core, left.id).await;
    assert!(said.contains("- grace closed the pull request") && !said.contains("thread done"), "{said}");
    assert_eq!(times(&core, asked.id).await, 1, "it is asked once");
    core.stop().await;
}

fn closed() -> Value {
    let by = json!({ "nodes": [{ "actor": { "login": "grace" } }] });
    pull(2, json!({ "state": "CLOSED", "mergedBy": null, "closedAt": "2026-12-02T10:00:00Z", "timelineItems": by }))
}

/// The turn that tells how a watch ended asks as well, unless a person brought the conversation back since.
#[tokio::test]
async fn the_end_of_a_watch_asks_too() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let mut core = github.core(&folder).await;
    let project = repository(&core, &folder).await;
    let (asked, back) = (own_branch(&core, &project, "one").await.id, own_branch(&core, &project, "two").await.id);
    let away = own_branch(&core, &project, "three").await.id;
    github.show(&pull(2, json!({})));
    github.show(&pull(3, json!({})));
    for archived in [true, false] {
        core.ask::<threads::Archive>(json!({ "threadId": back, "archived": archived })).await;
    }
    for thread in [asked, back] {
        core.subscribe(thread).await;
        core.ask::<pulls::Watch>(json!({ "threadId": thread, "url": url(2) })).await;
    }
    github.show(&closed());
    news(&core, &folder, asked).await;
    let [asked, back] = all_woken(&mut core, [asked, back]).await;
    let question = "Every pull request of this thread is now merged or closed. Run `boite thread done`";
    assert!(asked.contains(question), "{asked}");
    assert!(back.contains("- grace closed the pull request") && !back.contains("thread done"), "{back}");

    // Nor is one whose whole project was put away.
    core.subscribe(away).await;
    core.ask::<pulls::Watch>(json!({ "threadId": away, "url": url(3) })).await;
    core.ask::<projects::Archive>(json!({ "projectId": project.id })).await;
    let mut end = closed();
    (end["number"], end["url"]) = (3.into(), url(3).into());
    github.show(&end);
    news(&core, &folder, away).await;
    let said = woken(&mut core, away).await;
    assert!(said.contains("- grace closed the pull request") && !said.contains("thread done"), "{said}");
    core.stop().await;
}

/// Its agent may have named the branch itself, or be on none: its folder tells what it has.
#[tokio::test]
async fn a_branch_that_the_agent_made_is_looked_at_too() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let mut core = github.core(&folder).await;
    let project = repository(&core, &folder).await;
    let (named, loose) = (own_branch(&core, &project, "one").await, own_branch(&core, &project, "two").await);
    git(named.cwd.as_ref(), &["switch", "-q", "-c", "fix/it"]);
    git(loose.cwd.as_ref(), &["switch", "-q", "--detach"]);
    git(loose.cwd.as_ref(), &["commit", "-q", "--allow-empty", "-m", "more"]);
    let merged = |number: u32, cwd: &str, head: &str| {
        let tip = git(cwd.as_ref(), &["rev-parse", "HEAD"]).trim().to_string();
        pull(number, json!({ "headRefName": head, "headRefOid": tip, "state": "MERGED" }))
    };
    let own = merged(1, &named.cwd, "fix/it");
    github.list("branch", std::slice::from_ref(&own));
    github.show(&merged(2, &loose.cwd, "pushed-as"));
    for thread in [named.id, loose.id] {
        core.turn(thread, "work").await;
    }
    link(&core, loose.id, 2).await;
    look(&core, &folder, named.id).await;
    let said = all_woken(&mut core, [named.id, loose.id]).await;
    for (said, number) in said.iter().zip([1, 2]) {
        assert!(said.contains(&format!("is now merged or closed (#{number} merged).")), "{said}");
    }
    core.stop().await;
}
