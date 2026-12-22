//! Pull requests: `gh` is a script here, which answers from files that a test writes.

use crate::core::{Core, Folder};
use api::{
    Method, Problem, ThreadId,
    projects::{self, Project},
    pulls::{self, LinksChanged, PauseReason, PullRequestWatch, PullState},
    threads::{self, Thread, ThreadStatus},
    turns::{self, Finished, Operation},
};
use serde_json::{Value, json};
use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

/// Answers with the file named after the question, and keeps count of the questions.
const GH: &str = r#"#!/bin/sh
cd "$(dirname "$0")" || exit 1
for arg; do
  case "$arg" in
    number=*) what="pull-${arg#number=}" ;;
    *"pullRequests(first"*) what=page ;;
    *"pullRequests(last"*) what=branch ;;
    repos/*) what=files ;;
  esac
done
echo "$what" >> asked
if [ -e fails ]; then cat fails >&2; exit 1; fi
cat "$what.json"
"#;

/// GitHub, as `gh` shows it.
pub struct GitHub(PathBuf);

impl GitHub {
    pub fn new(folder: &Folder) -> Self {
        let bin = folder.path().join("bin");
        fs::create_dir(&bin).unwrap();
        fs::write(bin.join("gh"), GH).unwrap();
        fs::set_permissions(bin.join("gh"), fs::Permissions::from_mode(0o755)).unwrap();
        let github = Self(bin);
        github.answer("asked", "");
        github.list("page", &[]);
        github.list("branch", &[]);
        github
    }

    pub async fn core(&self, folder: &Folder) -> Core {
        let path = format!("{}:{}", self.0.display(), env::var("PATH").unwrap());
        Core::start_with(folder, [("PATH", path), ("GH_HOST", String::new())]).await
    }

    /// Whole at once, for a script that may be reading.
    fn answer(&self, name: &str, text: &str) {
        fs::write(self.0.join("new"), text).unwrap();
        fs::rename(self.0.join("new"), self.0.join(name)).unwrap();
    }

    fn list(&self, name: &str, pulls: &[Value]) {
        let list = json!({ "nodes": pulls, "pageInfo": { "hasNextPage": true } });
        self.answer(
            &format!("{name}.json"),
            &json!({ "data": { "repository": { "pullRequests": list } } }).to_string(),
        );
    }

    pub fn show(&self, pull: &Value) {
        let found = json!({ "data": { "viewer": { "login": "ada" }, "repository": { "pullRequest": pull } } });
        self.answer(&format!("pull-{}.json", pull["number"]), &found.to_string());
    }

    fn asked(&self) -> Vec<String> {
        let asked = fs::read_to_string(self.0.join("asked")).unwrap();
        self.answer("asked", "");
        asked.lines().map(str::to_string).collect()
    }
}

fn url(number: u32) -> String {
    format!("https://github.com/o/r/pull/{number}")
}

/// A pull request that is open, with whatever is particular about it.
pub fn pull(number: u32, more: Value) -> Value {
    let mut pull = json!({
        "number": number, "url": url(number), "title": format!("Change {number}"), "state": "OPEN", "isDraft": false,
        "headRefName": format!("work-{number}"), "baseRefName": "main", "isCrossRepository": false,
        "headRepository": { "nameWithOwner": "o/r" }, "headRefOid": "aaaaaaaaaaaa", "mergeable": "MERGEABLE",
        "mergeStateStatus": "CLEAN", "updatedAt": "2026-12-01T10:00:00Z", "count": { "totalCount": 0 }, "body": "Why.",
    });
    pull.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    pull
}

fn git(folder: &Path, args: &[&str]) {
    let identity = ["-c", "user.name=Ada", "-c", "user.email=ada@example.com", "-c", "init.defaultBranch=main"];
    assert!(Command::new("git").current_dir(folder).args(identity).args(args).status().unwrap().success(), "{args:?}");
}

async fn attempt<M: Method>(core: &Core, params: Value) -> Result<M::Answer, Problem> {
    core.client.call::<M>(&serde_json::from_value(params).unwrap()).await
}

async fn ask<M: Method>(core: &Core, params: Value) -> M::Answer {
    core.call::<M>(serde_json::from_value(params).unwrap()).await
}

pub async fn link(core: &Core, thread: ThreadId, number: u32) {
    ask::<pulls::Link>(core, json!({ "threadId": thread, "url": url(number) })).await;
}

/// A project that is on GitHub.
async fn repository(core: &Core, folder: &Folder) -> Project {
    let path = folder.path().join("project");
    git(&path, &["init", "-q"]);
    git(&path, &["commit", "-q", "--allow-empty", "-m", "first"]);
    git(&path, &["remote", "add", "origin", "git@github.com:o/r.git"]);
    ask::<projects::Add>(core, json!({ "path": path })).await
}

/// A conversation in a worktree of its own.
async fn own_branch(core: &Core, project: &Project, branch: &str) -> Thread {
    let accounts = ask::<api::accounts::List>(core, json!({})).await;
    let account = accounts.iter().find(|account| account.provider_id == "echo").unwrap().id;
    let params = json!({ "projectId": project.id, "providerId": "echo", "accountId": account, "subscribe": true,
        "worktree": { "branch": branch } });
    ask::<threads::Create>(core, params).await.read().unwrap()
}

#[tokio::test]
async fn a_conversation_links_pull_requests_and_reads_them_again() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let mut core = github.core(&folder).await;
    let id = core.thread(&folder).await.id;

    for (address, why) in [
        ("https://github.com/o/r/issues/1", "pull request url must be https://host/owner/repository/pull/number"),
        ("https://example.com/o/r/pull/1", "pull request host must be github.com"),
    ] {
        let problem = attempt::<pulls::Link>(&core, json!({ "threadId": id, "url": address })).await.unwrap_err();
        assert_eq!(problem.message, why);
    }
    github.show(&pull(1, json!({})));
    github.show(&pull(2, json!({ "baseRefName": "work-1" })));
    link(&core, id, 2).await;
    link(&core, id, 1).await;
    core.hear::<LinksChanged>(|told| told.pull_requests.iter().map(|pull| pull.number).eq([1, 2])).await;
    github.asked();

    // They are known, so nobody asks GitHub. Then everybody asks at once, for more than is known.
    let known = json!({ "threadId": id });
    assert_eq!(ask::<pulls::Linked>(&core, known.clone()).await.len(), 2);
    assert_eq!(ask::<pulls::Badged>(&core, known.clone()).await.unwrap().number, 2);
    assert!(github.asked().is_empty());
    github.show(&pull(2, json!({ "baseRefName": "work-1", "state": "MERGED" })));
    github.answer("fails", "gh: Something is wrong on their side\n");
    let links = ask::<pulls::Linked>(&core, json!({ "threadId": id, "refresh": true })).await;
    assert_eq!(links[0].error.as_deref(), Some("Something is wrong on their side"));
    assert_eq!((links[1].state, &*links[1].title), (PullState::Open, "Change 2"), "what is known stays");
    fs::remove_file(github.0.join("fails")).unwrap();
    let links = ask::<pulls::Linked>(&core, json!({ "threadId": id, "refresh": true })).await;
    assert_eq!((links[0].error.as_ref(), links[1].state), (None, PullState::Merged));

    let left = ask::<pulls::Unlink>(&core, json!({ "threadId": id, "url": url(1) })).await;
    assert_eq!(left.iter().map(|pull| pull.number).collect::<Vec<_>>(), [2]);
    core.stop().await;
}

#[tokio::test]
async fn a_branch_finds_its_own_pull_request() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let core = github.core(&folder).await;
    let project = repository(&core, &folder).await;
    let own = async |branch: &str| own_branch(&core, &project, branch).await;
    let (first, second, third) = (own("one").await, own("two").await, own("three").await);

    // Whoever asks about one repository is served by the same reading.
    let of = |number: u32, head: &str, more: Value| {
        let mut found = pull(number, more);
        found["headRefName"] = head.into();
        found
    };
    github.list(
        "page",
        &[
            of(9, "one", json!({ "isCrossRepository": true })),
            of(5, "one", json!({ "state": "CLOSED" })),
            of(4, "one", json!({})),
        ],
    );
    github.list("branch", &[of(3, "two", json!({ "state": "MERGED" }))]);
    let badge = async |thread: &Thread| ask::<pulls::Badged>(&core, json!({ "threadId": thread.id })).await;
    let (one, two) = (badge(&first).await.unwrap(), badge(&second).await.unwrap());
    assert_eq!((one.number, one.state), (4, PullState::Open));
    assert_eq!((two.number, two.state), (3, PullState::Merged));
    assert_eq!(badge(&second).await.unwrap().number, 3);
    assert_eq!(github.asked(), ["page", "branch"]);

    // A machine without a login has none to show, and says why to whoever wants to know.
    github.answer("fails", "To get started with GitHub CLI, please run:  gh auth login\n");
    assert!(badge(&third).await.is_none());
    let why = attempt::<pulls::Badged>(&core, json!({ "threadId": third.id, "refresh": true })).await.unwrap_err();
    assert_eq!(why.message, "`gh` is not signed in to github.com. Run `gh auth login`.");
    core.stop().await;
}

#[tokio::test]
async fn a_review_is_read_in_the_app() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let core = github.core(&folder).await;
    let id = core.thread(&folder).await.id;
    let said = |id: &str, at: &str, more: Value| {
        let mut said = json!({ "id": id, "body": id, "createdAt": at, "url": format!("https://x/{id}"),
            "author": { "__typename": "User", "login": "grace" } });
        said.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        said
    };
    let run = json!({ "name": "test", "status": "IN_PROGRESS", "conclusion": null, "detailsUrl": "https://x/run" });
    let on_a_line = said("line", "2026-12-01T09:00:00Z", json!({ "publishedAt": "2026-12-01T12:00:00Z" }));
    github.show(&pull(
        1,
        json!({
            "commits": { "nodes": [{ "commit": { "statusCheckRollup": { "first": { "totalCount": 1, "nodes": [run] } } } }] },
            "comments": { "totalCount": 1, "nodes": [said("early", "2026-12-01T10:00:00Z", json!({}))] },
            "reviews": { "totalCount": 1, "nodes": [said("no", "2026-12-01T11:00:00Z", json!({ "state": "CHANGES_REQUESTED" }))] },
            "reviewThreads": { "totalCount": 80, "nodes": [{ "path": "a.rs", "line": 3, "comments": { "totalCount": 1, "nodes": [on_a_line] } }] },
        }),
    ));
    let about = |more: Value| {
        let mut about = json!({ "threadId": id, "url": url(1) });
        about.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        about
    };
    let refused = attempt::<pulls::ReadReview>(&core, about(json!({}))).await.unwrap_err();
    assert_eq!(refused.message, "link this pull request to the conversation before reading its review");
    link(&core, id, 1).await;
    let review = ask::<pulls::ReadReview>(&core, about(json!({}))).await;
    assert_eq!((&*review.checks[0].name, &*review.checks[0].state, &*review.body), ("test", "IN_PROGRESS", "Why."));
    assert_eq!(review.comments.iter().map(|comment| &*comment.body).collect::<Vec<_>>(), ["early", "line"]);
    assert_eq!((review.comments[1].path.as_deref(), review.comments[1].line), (Some("a.rs"), Some(3)));
    assert_eq!(review.reviews[0].state.as_deref(), Some("CHANGES_REQUESTED"));
    assert!(review.truncated, "there are more threads than it has");

    let file =
        |name: &str| json!({ "filename": name, "status": "added", "additions": 1, "deletions": 0, "patch": "+a" });
    github.answer("files.json", &json!([file("a.rs"), file("bun.lock")]).to_string());
    let files = ask::<pulls::ReadFiles>(&core, about(json!({ "page": 1 }))).await;
    assert_eq!((files.files[0].patch.as_deref(), files.has_more), (Some("+a"), false));
    assert!(files.files[1].patch.as_ref().unwrap().starts_with("[generated or lock file: +1 -0"));
    let whole = ask::<pulls::ReadFiles>(&core, about(json!({ "page": 1, "path": "bun.lock" }))).await;
    assert_eq!((whole.files.len(), whole.files[0].patch.as_deref()), (1, Some("+a")));
    core.stop().await;
}

/// A check that failed.
fn failed(name: &str) -> Value {
    let run = json!({ "name": name, "status": "COMPLETED", "conclusion": "FAILURE", "detailsUrl": "https://x/run" });
    json!({ "nodes": [{ "commit": { "statusCheckRollup": { "first": { "totalCount": 1, "nodes": [run] } } } }] })
}

async fn snooze(core: &Core, thread: ThreadId) {
    let until = api::Time::now() + Duration::from_secs(3600);
    ask::<threads::Snooze>(core, json!({ "threadId": thread, "until": until })).await;
}

/// Whoever comes back wants to know at once.
async fn come_back(core: &Core, thread: ThreadId) {
    ask::<threads::Snooze>(core, json!({ "threadId": thread, "until": null })).await;
}

/// The end of the turn that `thread` was woken for, and what it was told.
async fn woken(core: &mut Core, thread: ThreadId) -> String {
    let Finished(turn) = core.hear::<Finished>(|told| told.0.thread_id == thread).await;
    assert_eq!(turn.execution.operation, Some(Operation::PullRequest));
    core.last_words(thread).await
}

/// The watches of a conversation, once they are as `wanted`.
async fn watches(core: &mut Core, thread: ThreadId, wanted: fn(&[PullRequestWatch]) -> bool) -> Vec<PullRequestWatch> {
    let read = |told: &threads::Updated| -> Thread { told.0.read().unwrap() };
    let is_wanted = |row: &Thread| row.id == thread && wanted(&row.pull_request_watches);
    let told = core.hear::<threads::Updated>(|told| is_wanted(&read(told))).await;
    read(&told).pull_request_watches
}

#[tokio::test]
async fn what_changes_on_github_wakes_whoever_watches_it() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let mut core = github.core(&folder).await;
    let (one, two) = (core.thread(&folder).await.id, core.thread(&folder).await.id);
    github.show(&pull(1, json!({})));
    let lines = [format!("pr link {}", url(1)), "pr watch".into(), "pr".into(), format!("pr review {}", url(1))];
    let turn = core.prompt(one, &lines.map(|line| format!("/run boite {line}")).join("\n")).await;
    core.finished(turn.id).await;
    let said = core.last_words(one).await;
    for expected in [
        &format!("OPEN #1 Change 1 (work-1 -> main) {}\n", url(1)),
        &format!("watching #1 {}: head aaaaaaa; no checks\nBoite wakes this thread when it changes: end", url(1)),
        "error: threads.pullRequestReview is not for you to call.",
    ] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }
    ask::<pulls::Watch>(&core, json!({ "threadId": two, "url": url(1) })).await;

    // Whoever is put aside hears nothing, and the others share one reading.
    snooze(&core, two).await;
    snooze(&core, one).await;
    github.asked();
    github.show(&pull(1, json!({ "commits": failed("test"), "mergeable": "CONFLICTING" })));
    come_back(&core, one).await;
    let told = "- Checks failed on aaaaaaa:\n  - test https://x/run\n- The branch now conflicts with main.";
    assert!(woken(&mut core, one).await.contains(told));
    assert_eq!(github.asked(), ["pull-1"], "nobody wrote anything, so it was read once");
    come_back(&core, two).await;
    assert!(woken(&mut core, two).await.contains(told));

    github.answer("fails", "gh: API rate limit exceeded for user\n");
    snooze(&core, one).await;
    come_back(&core, one).await;
    let paused = watches(&mut core, one, |all| all[0].paused.is_some()).await.remove(0);
    assert_eq!(paused.paused.unwrap().reason, PauseReason::RateLimit);
    assert_eq!(paused.seen.unwrap().checks.failed, 1, "what is known stays");
    fs::remove_file(github.0.join("fails")).unwrap();

    // A stop ends a watch, and so does the end of what is watched.
    ask::<turns::Stop>(&core, json!({ "threadId": two })).await;
    assert!(watches(&mut core, two, |all| all.is_empty()).await.is_empty());
    let remark = json!({ "id": "c", "body": "Nice.", "createdAt": "2026-12-01T10:00:00Z", "url": "https://x/c",
        "author": { "__typename": "User", "login": "grace" } });
    let merged = json!({ "state": "MERGED", "mergedBy": { "login": "grace" }, "closedAt": "2026-12-02T10:00:00Z",
        "count": { "totalCount": 1 }, "comments": { "totalCount": 1, "nodes": [remark] } });
    github.show(&pull(1, merged));
    snooze(&core, one).await;
    come_back(&core, one).await;
    let said = woken(&mut core, one).await;
    let told = "- 1 new comment or review:\n  - grace: \"Nice.\" https://x/c\n- grace merged the pull request; its watch ended.";
    assert!(said.contains(told) && !said.contains("thread done"), "it has no branch of its own:\n{said}");
    let row = serde_json::from_value::<Thread>(core.open(one).await).unwrap();
    assert!(row.pull_request_watches.is_empty());
    let links = ask::<pulls::Linked>(&core, json!({ "threadId": one })).await;
    assert_eq!(links[0].state, PullState::Merged);
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_whose_pull_requests_are_merged_is_asked_whether_it_is_done() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let mut core = github.core(&folder).await;
    let project = repository(&core, &folder).await;
    let (asked, left) = (own_branch(&core, &project, "one").await.id, own_branch(&core, &project, "two").await.id);
    github.show(&pull(1, json!({})));
    github.show(&pull(2, json!({})));
    for (thread, number) in [(asked, 1), (left, 2)] {
        let turn = core.prompt(thread, "work").await;
        core.finished(turn.id).await;
        link(&core, thread, number).await;
    }
    let refresh = async |core: &Core, thread: ThreadId| {
        ask::<pulls::Linked>(core, json!({ "threadId": thread, "refresh": true })).await;
    };
    github.show(&pull(1, json!({ "state": "MERGED" })));
    refresh(&core, asked).await;
    let waits = "SELECT count(*) FROM timers WHERE what LIKE '{\"Settled\"%'";
    let count = |folder: &Folder| folder.journal().query_row(waits, [], |row| row.get::<_, u32>(0)).unwrap();
    assert_eq!(count(&folder), 1);

    // A minute later, for which nobody waits here.
    core.stop().await;
    folder.journal().execute("UPDATE timers SET at = 0", []).unwrap();
    core = github.core(&folder).await;
    let row = serde_json::from_value::<Thread>(core.open(asked).await).unwrap();
    if row.status != ThreadStatus::Idle {
        woken(&mut core, asked).await;
    }
    let said = core.last_words(asked).await;
    assert!(
        said.contains("Boite: every pull request of this thread is now merged or closed (#1 merged).\nRun `boite"),
        "{said}"
    );
    refresh(&core, asked).await;
    assert_eq!(count(&folder), 0, "it is asked once");

    // The project may not want it.
    let switch = json!({ "projectId": project.id, "enabled": false });
    assert_eq!(ask::<projects::SetAutoArchiveMergedPr>(&core, switch).await.auto_archive_merged_pr, Some(false));
    core.open(left).await;
    ask::<pulls::Watch>(&core, json!({ "threadId": left })).await;
    github.show(&pull(
        2,
        json!({ "state": "CLOSED", "mergedBy": null, "closedAt": "2026-12-02T10:00:00Z",
        "timelineItems": { "nodes": [{ "actor": { "login": "grace" } }] } }),
    ));
    snooze(&core, left).await;
    come_back(&core, left).await;
    let said = woken(&mut core, left).await;
    assert!(said.contains("- grace closed the pull request") && !said.contains("thread done"), "{said}");
    core.stop().await;
}
