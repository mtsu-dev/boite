//! Pull requests: `gh` is a script here, which answers from files that a test writes.

mod links;
mod settled;
mod watches;

use crate::core::{Core, Folder, git, script, soon};
use api::{
    ThreadId,
    projects::{self, Project},
    pulls,
    threads::{self, Thread},
    turns::{Finished, Operation},
};
use serde_json::{Value, json};
use std::{cell::Cell, fs, path::PathBuf, time::Duration};

/// Answers with the file named after the question, and keeps count of the questions it answered.
const GH: &str = r#"
cd "$(dirname "$0")" || exit 1
for arg; do
  case "$arg" in
    number=*) what="pull-${arg#number=}" ;;
    *"pullRequests(first"*) what=page ;;
    *"pullRequests(last"*) what=branch ;;
    repos/*) what=files ;;
    cursor=*) more=".${arg#cursor=}" ;;
  esac
done
what="$what$more"
if [ -e fails ]; then echo "$what" >> asked; cat fails >&2; exit 1; fi
cat "$what.json"
echo "$what" >> asked
if [ -e lacks ]; then cat lacks >&2; exit 1; fi
"#;

/// GitHub, as `gh` shows it, and how many of the questions were seen.
pub struct GitHub(PathBuf, Cell<usize>);

impl GitHub {
    pub fn new(folder: &Folder) -> Self {
        let bin = folder.path().join("bin");
        script(&bin.join("gh"), GH);
        let github = Self(bin, Cell::new(0));
        github.answer("asked", "");
        github.list("page", &[]);
        github.list("branch", &[]);
        github
    }

    pub async fn core(&self, folder: &Folder) -> Core {
        Core::start_with(folder, [("GH_HOST", String::new())]).await
    }

    /// Whole at once, for a script that may be reading.
    fn answer(&self, name: &str, text: &str) {
        fs::write(self.0.join("new"), text).unwrap();
        fs::rename(self.0.join("new"), self.0.join(name)).unwrap();
    }

    pub fn list(&self, name: &str, pulls: &[Value]) {
        let list = json!({ "nodes": pulls, "pageInfo": { "hasNextPage": true } });
        self.answer(
            &format!("{name}.json"),
            &json!({ "data": { "repository": { "pullRequests": list } } }).to_string(),
        );
    }

    pub fn show(&self, pull: &Value) {
        self.show_as(&format!("pull-{}", pull["number"]), pull);
    }

    fn show_as(&self, name: &str, pull: &Value) {
        let found = json!({ "data": { "viewer": { "login": "ada" }, "repository": {
            "defaultBranchRef": { "name": "main" }, "pullRequest": pull } } });
        self.answer(&format!("{name}.json"), &found.to_string());
    }

    /// What it was asked since the last time. The file only grows: a question may come as it is read.
    pub fn asked(&self) -> Vec<String> {
        let all = fs::read_to_string(self.0.join("asked")).unwrap();
        let asked: Vec<_> = all.lines().skip(self.1.get()).map(str::to_string).collect();
        self.1.set(self.1.get() + asked.len());
        asked
    }
}

pub fn url(number: u32) -> String {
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

pub async fn link(core: &Core, thread: ThreadId, number: u32) {
    core.ask::<pulls::Link>(json!({ "threadId": thread, "url": url(number) })).await;
}

/// A project that is on GitHub.
pub async fn repository(core: &Core, folder: &Folder) -> Project {
    let path = folder.path().join("project");
    git(&path, &["init", "-q"]);
    git(&path, &["commit", "-q", "--allow-empty", "-m", "first"]);
    git(&path, &["remote", "add", "origin", "git@github.com:o/r.git"]);
    core.ask::<projects::Add>(json!({ "path": path })).await
}

/// A conversation in a worktree of its own.
pub async fn own_branch(core: &Core, project: &Project, branch: &str) -> Thread {
    let accounts = core.ask::<api::accounts::List>(json!({})).await;
    let account = accounts.iter().find(|account| account.provider_id == "echo").unwrap().id;
    let params = json!({ "projectId": project.id, "providerId": "echo", "accountId": account, "subscribe": true,
        "worktree": { "branch": branch } });
    core.ask::<threads::Create>(params).await.read().unwrap()
}

/// A check that failed.
pub fn failed(name: &str) -> Value {
    let run = json!({ "name": name, "status": "COMPLETED", "conclusion": "FAILURE", "detailsUrl": "https://x/run" });
    json!({ "nodes": [{ "commit": { "statusCheckRollup": { "first": { "totalCount": 1, "nodes": [run] } } } }] })
}

/// Has every timer of a kind end now. A core that is asked for something later looks at them all.
pub async fn fire(core: &Core, folder: &Folder, thread: ThreadId, kind: &str) {
    let due = format!("UPDATE timers SET at = 0 WHERE what LIKE '{{\"{kind}\"%'");
    folder.journal().execute(&due, []).unwrap();
    for until in [Some(api::Time::now() + Duration::from_secs(3600)), None] {
        core.ask::<threads::Snooze>(json!({ "threadId": thread, "until": until })).await;
    }
}

/// What a conversation knows of its pull requests.
fn known(folder: &Folder, thread: ThreadId) -> Value {
    let row = "SELECT data FROM documents WHERE id = ?1";
    let data = folder.journal().query_row(row, [format!("pulls/{thread}")], |row| row.get::<_, String>(0));
    serde_json::from_str(&data.unwrap()).unwrap()
}

/// All that is watched is read again, until `thread` is to be told something.
pub async fn read_again(core: &Core, folder: &Folder, thread: ThreadId) {
    fire(core, folder, thread, "Pull").await;
    let waits = |told: &Value| told["since"].is_number();
    let is_known = async || known(folder, thread)["told"].as_object().unwrap().values().any(waits);
    soon("something is new", is_known).await;
}

/// Something new is read, and long enough passes for it to be told.
pub async fn news(core: &Core, folder: &Folder, thread: ThreadId) {
    read_again(core, folder, thread).await;
    let journal = folder.journal();
    journal.execute_batch("BEGIN IMMEDIATE").unwrap();
    let told = "UPDATE documents SET data = json_set(data, '$.told', json((SELECT json_group_object(key, \
                iif(value ->> 'since' IS NULL, json(value), json_set(value, '$.since', 1))) \
                FROM json_each(data, '$.told')))) WHERE id LIKE 'pulls/%'";
    journal.execute_batch(&format!("{told}; COMMIT")).unwrap();
    fire(core, folder, thread, "Pull").await;
}

/// The end of the turn that `thread` was woken for, and what it was told.
async fn woken(core: &mut Core, thread: ThreadId) -> String {
    let [said] = all_woken(core, [thread]).await;
    said
}

/// The same for several at once, whichever is done first.
async fn all_woken<const N: usize>(core: &mut Core, threads: [ThreadId; N]) -> [String; N] {
    let mut waits = threads.to_vec();
    while !waits.is_empty() {
        let Finished(turn) = core.hear::<Finished>(|told| waits.contains(&told.0.thread_id)).await;
        assert_eq!(turn.execution.operation, Some(Operation::PullRequest));
        waits.retain(|thread| *thread != turn.thread_id);
    }
    let mut said = threads.map(|_| String::new());
    for (said, thread) in said.iter_mut().zip(threads) {
        *said = core.last_words(thread).await;
    }
    said
}
