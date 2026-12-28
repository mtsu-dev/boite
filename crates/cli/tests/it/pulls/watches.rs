//! What wakes an agent that watches a pull request, and in which words.

use super::{GitHub, all_woken, failed, fire, link, news, pull, read_again, url, woken};
use crate::{
    commands::boite,
    core::{Core, Folder, commands, shown, soon},
    team::{only_echo, spawn},
};
use api::{
    ThreadId,
    pulls::{self, PauseReason, PullRequestWatch, PullState},
    threads,
    turns::{self, Finished, Operation},
};
use serde_json::json;
use std::fs;

const FAILED: &str = "- Checks failed on aaaaaaa:\n  - test https://x/run\n- The branch now conflicts with main.";
const LIMIT: &str = "gh: API rate limit exceeded for user\n";

async fn watch(core: &Core, thread: ThreadId, number: u32) -> PullRequestWatch {
    core.ask::<pulls::Watch>(json!({ "threadId": thread, "url": url(number) })).await
}

/// The watches of a conversation, once they are as `wanted`.
async fn watches(core: &mut Core, thread: ThreadId, wanted: fn(&[PullRequestWatch]) -> bool) -> Vec<PullRequestWatch> {
    let is_wanted = |row: &threads::Thread| row.id == thread && wanted(&row.pull_request_watches);
    let told = core.hear::<threads::Updated>(|told| is_wanted(&shown(told))).await;
    shown(&told).pull_request_watches
}

#[tokio::test]
async fn what_changes_on_github_wakes_whoever_watches_it() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let mut core = github.core(&folder).await;
    let (one, two) = (core.thread(&folder).await.id, core.thread(&folder).await.id);
    github.show(&pull(1, json!({})));
    let lines = [format!("pr link {}", url(1)), "pr watch".into(), "pr".into(), format!("pr review {}", url(1))];
    core.turn(one, &commands(lines)).await;
    let said = core.last_words(one).await;
    for expected in [
        &format!("OPEN #1 Change 1 (work-1 -> main) {}\n", url(1)),
        &format!("watching #1 {}: head aaaaaaa; no checks\nBoite wakes this thread when it changes: end", url(1)),
        "error: threads.pullRequestReview is not one of the agent's methods: the owner and paired devices call it",
    ] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }
    watch(&core, two, 1).await;

    // One reading serves them all, and what it brings waits for more.
    github.asked();
    github.show(&pull(1, json!({ "commits": failed("test") })));
    read_again(&core, &folder, one).await;
    assert_eq!(github.asked(), ["pull-1"], "nobody wrote anything, so it was read once");
    github.show(&pull(1, json!({ "commits": failed("test"), "mergeable": "CONFLICTING" })));
    news(&core, &folder, one).await;
    for said in all_woken(&mut core, [one, two]).await {
        assert!(said.contains(FAILED), "both in one turn:\n{said}");
    }

    // A stop ends a watch, and so does the end of what is watched.
    core.ask::<turns::Stop>(json!({ "threadId": two })).await;
    assert!(core.row(two).await.pull_request_watches.is_empty());
    let remark = json!({ "id": "c", "body": "Nice.", "createdAt": "2026-12-01T10:00:00Z", "url": "https://x/c",
        "author": { "__typename": "User", "login": "grace" } });
    let merged = json!({ "state": "MERGED", "mergedBy": { "login": "grace" }, "closedAt": "2026-12-02T10:00:00Z",
        "count": { "totalCount": 1 }, "comments": { "totalCount": 1, "nodes": [remark] } });
    github.show(&pull(1, merged));
    news(&core, &folder, one).await;
    let said = woken(&mut core, one).await;
    let told = "- 1 new comment or review:\n  - grace: \"Nice.\" https://x/c\n- grace merged the pull request; its watch ended.";
    assert!(said.contains(told) && !said.contains("thread done"), "it has no branch of its own:\n{said}");
    assert!(core.row(one).await.pull_request_watches.is_empty());
    let links = core.ask::<pulls::Linked>(json!({ "threadId": one })).await;
    assert_eq!(links[0].state, PullState::Merged);
    core.stop().await;
}

/// Whoever reads the inbox would take it for the end, and it has more to say.
#[tokio::test]
async fn what_is_done_but_still_watched_is_not_news() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let mut core = github.core(&folder).await;
    let (watches, rests) = (core.thread(&folder).await.id, core.thread(&folder).await.id);
    // Its checks still run. Those of the other one are over: it waits for a person, as the conversation does.
    let run = json!({ "name": "test", "status": "IN_PROGRESS", "conclusion": null, "detailsUrl": "https://x/run" });
    let rollup = json!({ "statusCheckRollup": { "first": { "totalCount": 1, "nodes": [run] } } });
    github.show(&pull(1, json!({ "commits": { "nodes": [{ "commit": rollup }] } })));
    github.show(&pull(2, json!({})));
    core.unsubscribe(watches).await;
    core.unsubscribe(rests).await;
    for (thread, number) in [(watches, 1), (rests, 2)] {
        let lines = [format!("pr link {}", url(number)), "pr watch".into(), "thread done".into()];
        core.turn(thread, &commands(lines)).await;
        let row = core.row(thread).await;
        assert!(row.unread && row.agent_done_at.is_some() && row.pull_request_watches.len() == 1, "{row:?}");
    }
    let told = boite(&folder, &["state", "inbox", "--json"]).unwrap();
    assert!(told.contains(&rests.to_string()) && !told.contains(&watches.to_string()), "{told}");
    core.stop().await;
}

/// GitHub minds the pace of all that ask, and answers all of them again.
#[tokio::test]
async fn watches_wait_together_when_there_were_too_many_questions() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let mut core = github.core(&folder).await;
    let (one, two) = (core.thread(&folder).await.id, core.thread(&folder).await.id);
    for (thread, number) in [(one, 1), (two, 2)] {
        github.show(&pull(number, json!({ "commits": failed("test") })));
        link(&core, thread, number).await;
    }
    watch(&core, one, 1).await;
    // The first question of a watch may be the one that has no answer.
    github.answer("fails", LIMIT);
    let first = watch(&core, two, 2).await.paused.unwrap();
    assert_eq!((first.reason, &*first.message), (PauseReason::RateLimit, "API rate limit exceeded for user"));
    let row = core.row(one).await.pull_request_watches.remove(0);
    assert_eq!(row.paused.unwrap(), first);
    assert_eq!(row.seen.unwrap().checks.failed, 1, "what is known stays");
    let answer = watch(&core, two, 2).await;
    assert!(answer.paused.is_some() && answer.seen.is_none(), "it is the same watch");

    fs::remove_file(github.0.join("fails")).unwrap();
    news(&core, &folder, two).await;
    let said = woken(&mut core, two).await;
    assert!(said.contains("- Checks failed on aaaaaaa:"), "nobody had told it of that:\n{said}");
    for thread in [one, two] {
        assert!(core.row(thread).await.pull_request_watches[0].paused.is_none());
    }
    // Another failure is of one pull request alone.
    github.answer("fails", "gh: Something is wrong on their side\n");
    fire(&core, &folder, one, "Pull").await;
    let paused = watches(&mut core, one, |all| all[0].paused.is_some()).await.remove(0).paused.unwrap();
    assert_eq!((paused.reason, &*paused.message), (PauseReason::Unreachable, "Something is wrong on their side"));
    core.stop().await;
}

#[tokio::test]
async fn the_checks_past_the_first_and_the_last_hundred_count() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let core = github.core(&folder).await;
    let id = core.thread(&folder).await.id;
    let run = |name: &str, conclusion: &str| json!({ "name": name, "status": "COMPLETED", "conclusion": conclusion });
    let checks = |rollup| json!({ "nodes": [{ "commit": { "oid": "aaaaaaaaaaaa", "statusCheckRollup": rollup } }] });
    let first = json!({ "totalCount": 201, "pageInfo": { "endCursor": "c1" }, "nodes": [run("a", "SUCCESS")] });
    let ends = json!({ "first": first, "last": { "nodes": [run("z", "SUCCESS")] } });
    let middle = json!({ "contexts": { "pageInfo": { "endCursor": "c2" }, "nodes": [run("m", "FAILURE")] } });
    github.show(&pull(1, json!({ "commits": checks(ends) })));
    github.show_as("pull-1.c1", &json!({ "commits": checks(middle) }));
    let seen = watch(&core, id, 1).await.seen.unwrap();
    assert_eq!((seen.checks.total, seen.checks.failed), (3, 1));
    core.stop().await;
}

/// GitHub tells the rules of a private repository only to who pays: it answers the rest, and complains.
#[tokio::test]
async fn a_repository_without_rules_requires_nothing() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let core = github.core(&folder).await;
    let id = core.thread(&folder).await.id;
    github.show(&pull(1, json!({ "commits": failed("test"), "baseRef": null })));
    github.answer("lacks", "gh: Upgrade to GitHub Pro or make this repository public to enable this feature.\n");
    let watched = watch(&core, id, 1).await;
    assert!(watched.paused.is_none(), "{watched:?}");
    assert_eq!(watched.seen.unwrap().checks.failed, 1);
    core.stop().await;
}

/// How many letters to a conversation are there.
fn letters(folder: &Folder, reader: ThreadId, status: &str) -> u32 {
    let count = "SELECT count(*) FROM letters WHERE reader = ?1 AND status LIKE ?2";
    folder.journal().query_row(count, (reader.to_string(), status), |row| row.get(0)).unwrap()
}

/// Whoever stops it knows, and its last answer about the pull request is no result.
#[tokio::test]
async fn a_subagent_that_is_stopped_while_it_watches_does_not_wake_its_parent() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let mut core = github.core(&folder).await;
    only_echo(&core).await;
    let parent = core.thread(&folder).await.id;
    github.show(&pull(1, json!({})));
    let child = spawn(&core, parent, &commands([format!("pr link {}", url(1)), "pr watch".into()])).await;
    core.hear::<Finished>(|told| told.0.thread_id == parent).await;
    github.show(&pull(1, json!({ "commits": failed("test") })));
    news(&core, &folder, child).await;
    soon("its answer is there to read", async || letters(&folder, parent, "delivered") == 2).await;

    core.ask::<turns::Stop>(json!({ "threadId": child })).await;
    assert!(core.row(child).await.pull_request_watches.is_empty());
    assert_eq!(letters(&folder, parent, "%"), 2);
    assert_eq!(core.open(parent).await["turns"].as_array().unwrap().len(), 1);
    core.stop().await;
}

/// What a subagent says of the news of its pull request wakes its parent only once it watches no more.
#[tokio::test]
async fn a_subagent_that_watches_does_not_wake_its_parent() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let mut core = github.core(&folder).await;
    only_echo(&core).await;
    let parent = core.thread(&folder).await.id;
    github.show(&pull(1, json!({})));
    let child = spawn(&core, parent, &commands([format!("pr link {}", url(1)), "pr watch".into()])).await;
    core.hear::<Finished>(|told| told.0.thread_id == parent).await;
    let turns = async |core: &Core| core.open(parent).await["turns"].as_array().unwrap().len();
    let letters = |status: &str| letters(&folder, parent, status);
    assert_eq!((letters("delivered"), turns(&core).await), (1, 1), "it hears of the task that is done");

    github.show(&pull(1, json!({ "commits": failed("test") })));
    news(&core, &folder, child).await;
    let said = woken(&mut core, child).await;
    assert!(
        said.contains("While you watch a pull request, your answer to this update shows in your parent's"),
        "{said}"
    );
    soon("the next answer is there to read", async || letters("delivered") == 2).await;
    assert_eq!(turns(&core).await, 1, "and the parent was not woken");

    core.ask::<pulls::Unwatch>(json!({ "threadId": child })).await;
    let Finished(turn) = core.hear::<Finished>(|told| told.0.thread_id == parent).await;
    assert_eq!((turn.execution.operation, turns(&core).await), (Some(Operation::Delegation), 2));
    assert!(core.last_words(parent).await.contains("- Checks failed on aaaaaaa:"));
    core.stop().await;
}

#[tokio::test]
async fn what_cannot_be_watched_says_why() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let policy = folder.path().join("policy.json");
    let file = policy.to_string_lossy().into_owned();
    let core = Core::start_with(&folder, [("GH_HOST", String::new()), ("BOITE_POLICY_FILE", file)]).await;
    let id = core.thread(&folder).await.id;
    let asked = |url: Option<&str>| json!({ "threadId": id, "url": url });
    let why = async |url: Option<&str>| core.refused::<pulls::Watch>(asked(url)).await.message;
    let none = "this conversation has no linked pull request: run boite pr link <url> first, or name its URL";
    assert_eq!(why(None).await, none);
    for number in 1..=3 {
        let state = if number == 3 { "MERGED" } else { "OPEN" };
        github.show(&pull(number, json!({ "state": state })));
        link(&core, id, number).await;
    }
    let several = why(None).await;
    assert!(several.starts_with("this conversation links several pull requests (#1 https://"), "{several}");
    assert!(several.ends_with("); name the one to watch"), "{several}");
    assert_eq!(why(Some("#3")).await, "pull request #3 is merged; there is nothing to watch");
    assert_eq!(why(Some("7")).await, "no linked pull request is #7; name its URL to link and watch it");
    let refused = core.refused::<pulls::Unwatch>(asked(Some("#1"))).await.message;
    assert_eq!(refused, "this conversation does not watch #1");

    // The administrator turns it off: whoever watches is told nothing more, and is not told that it is over.
    core.ask::<pulls::Watch>(asked(Some("#1"))).await;
    fs::write(&policy, r#"{ "pullRequests": false }"#).unwrap();
    github.asked();
    let is_off = async || why(Some("#9")).await.contains("blocked by your organization's policy");
    soon("the rule counts", is_off).await;
    fire(&core, &folder, id, "Pull").await;
    let is_paused = async || core.row(id).await.pull_request_watches[0].paused.is_some();
    soon("it waits", is_paused).await;
    assert_eq!(github.asked(), [""; 0], "nobody asked GitHub");
    fs::remove_file(&policy).unwrap();
    soon("the rule is gone", async || !is_off().await).await;
    assert_eq!(core.ask::<pulls::Unwatch>(asked(Some("#1"))).await, []);

    // A conversation that is put away watches nothing, also once it is back.
    core.ask::<pulls::Watch>(asked(Some("#2"))).await;
    for archived in [true, false] {
        core.ask::<threads::Archive>(json!({ "threadId": id, "archived": archived })).await;
        assert!(core.row(id).await.pull_request_watches.is_empty());
        if archived {
            assert_eq!(why(Some("#2")).await, "watching a pull request needs an active conversation");
        }
    }
    core.stop().await;
}
