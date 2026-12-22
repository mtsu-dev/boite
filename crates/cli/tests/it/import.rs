//! Taking over from the Boite before this one.

use crate::core::{Core, Folder, words};
use api::{
    Empty, MessageId, ThreadId, accounts,
    attachments::Read,
    incidents,
    messages::{Message, Part, PartParams, Tool, ToolParams, ToolPart},
    projects,
    pulls::{Linked, LookParams},
    search::{Search, SearchParams},
    settings,
    threads::{self, Thread, ThreadParams},
    todos,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::path::PathBuf;

const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

/// The tables of the old journal, with the columns that are read. The others are left out.
const TABLES: &str = "
    PRAGMA user_version = 55;
    CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT);
    CREATE TABLE accounts (id TEXT PRIMARY KEY, provider_id, label, isolation_dir, status, identity, created_at);
    CREATE TABLE projects (id TEXT PRIMARY KEY, name, path, created_at, archived, worktree_default, removed_at);
    CREATE TABLE threads (id TEXT PRIMARY KEY, project_id, parent_thread_id, fork_origin, title, title_source,
      provider_id, account_id, model, effort, speed, permission_mode, cwd, branch, worktree_start, selection_version,
      session_id, session_generation, session_resume_at, status, context, unread, archived, pinned, done_at,
      archived_at, created_at, updated_at, team_id, debate_id, agent_session_id, incognito);
    CREATE TABLE thread_deletions (thread_id TEXT PRIMARY KEY);
    CREATE TABLE turns (id TEXT PRIMARY KEY, thread_id, status, queued_at, started_at, finished_at, usage, error,
      execution, checkpoint);
    CREATE TABLE messages (id TEXT PRIMARY KEY, thread_id, turn_id, role, parts, state, created_at);
    CREATE TABLE part_blobs (message_id, part_index, field, data, codec,
      PRIMARY KEY (message_id, part_index, field));
    INSERT INTO settings VALUES ('project-categories',
      '{\"categories\":[{\"id\":\"mine\",\"name\":\"Mine\"}],\"placed\":{\"prj_00000000000000000001\":\"mine\"}}');
    INSERT INTO accounts VALUES ('acc_00000000000000000001', 'echo', 'Default', NULL, 'ok', NULL, 1);
    INSERT INTO projects VALUES ('prj_00000000000000000002', 'gone', '/gone', 1, 0, NULL, 5);";

/// The Boite before this one, as it left its folder.
struct Before {
    folder: PathBuf,
    db: Connection,
}

impl Before {
    fn new(folder: &Folder) -> Self {
        let (project, folder) = (folder.path().join("project"), folder.path().join("before"));
        std::fs::create_dir(&folder).unwrap();
        let db = Connection::open(folder.join("journal.db")).unwrap();
        db.execute_batch(TABLES).unwrap();
        let sql = "INSERT INTO projects VALUES ('prj_00000000000000000001', 'here', ?1, 1, 0, 1, NULL)";
        db.execute(sql, [project.to_string_lossy()]).unwrap();
        Self { folder, db }
    }

    /// A conversation that moved last at `moved`.
    fn thread(&self, number: i64, moved: i64) -> ThreadId {
        let id = format!("thr_{number:020}");
        let sql = "INSERT INTO threads VALUES (?1, 'prj_00000000000000000001', NULL, NULL, 'Before ' || ?2, 'user', 'echo',
            'acc_00000000000000000001', NULL, NULL, NULL, 'default', '/', NULL, NULL, 0, NULL, 0, NULL, 'running', NULL, 1,
            0, 0, NULL, NULL, 1, ?3, NULL, NULL, NULL, 0)";
        self.db.execute(sql, params![id, number, moved]).unwrap();
        id.parse().unwrap()
    }

    /// What is kept beside a row.
    fn keep(&self, key: &str, value: &Value) {
        self.db.execute("INSERT INTO settings VALUES (?1, ?2)", params![key, value.to_string()]).unwrap();
    }

    fn set(&self, thread: ThreadId, change: &str) {
        self.db.execute(&format!("UPDATE threads SET {change} WHERE id = ?1"), [thread.to_string()]).unwrap();
    }

    /// Something said in a turn of its own.
    fn say(&self, thread: ThreadId, number: i64, role: &str, parts: &Value) -> MessageId {
        let (id, turn, thread) = (format!("msg_{number:020}"), format!("trn_{number:020}"), thread.to_string());
        let sql = "INSERT INTO messages VALUES (?1, ?2, ?3, ?4, ?5, 'streaming', ?6)";
        self.db.execute(sql, params![id, thread, turn, role, parts.to_string(), number]).unwrap();
        let sql = "INSERT INTO turns VALUES (?1, ?2, 'running', ?3, NULL, NULL, NULL, NULL, NULL, NULL)";
        self.db.execute(sql, params![turn, thread, number]).unwrap();
        id.parse().unwrap()
    }

    /// A new core that takes over, once `last` came in: the one that moved first.
    async fn taken_over(&self, folder: &Folder, last: ThreadId) -> Core {
        let mut core = Core::start_as(folder, &["--import", &self.folder.to_string_lossy()], []).await;
        if !core.threads().await.iter().any(|thread| thread.id == last) {
            core.hear::<threads::Updated>(|updated| updated.0.read().unwrap().id == last).await;
        }
        core
    }
}

impl Core {
    async fn threads(&self) -> Vec<Thread> {
        let all = threads::ListParams { project_id: None, include_archived: true };
        self.call::<threads::List>(all).await.read().unwrap()
    }
}

fn text(text: &str) -> Value {
    json!([{ "type": "text", "text": text }])
}

fn head(message: &Message) -> Value {
    json!(message.head)
}

#[tokio::test]
async fn all_that_was_said_before_is_here() {
    let folder = Folder::new();
    let before = Before::new(&folder);
    let (recent, old) = (before.thread(1, 900), before.thread(2, 500));
    before.set(old, "archived = 1, title = 'Old'");
    before.set(recent, "pinned = 1, session_id = 'session'");
    // These are not for a person to read.
    let hidden = [before.thread(3, 1000), before.thread(4, 1000), before.thread(5, 1000)];
    before.set(hidden[0], "project_id = 'prj_00000000000000000002'");
    before.set(hidden[1], "debate_id = 'debate'");
    before.db.execute("INSERT INTO thread_deletions VALUES (?1)", [hidden[2].to_string()]).unwrap();

    // One that is merged is not read again on GitHub.
    let url = "https://github.com/o/r/pull/7";
    let link = json!([{ "url": url, "host": "github.com", "repository": "o/r", "number": 7, "title": "", "state": "MERGED",
        "draft": false, "head": "a", "base": "main", "headRepository": "o/r", "checkedAt": 1 }]);
    let card = json!([{ "id": "todo", "projectId": "prj_00000000000000000001", "text": "a card", "status": "open",
        "threadId": old, "goalThreadId": null, "createdAt": 1, "updatedAt": 1 }]);
    before.keep(&format!("linked-pull-requests:{old}"), &link);
    let removed = json!({ "path": "/gone", "branch": "b", "branchDeleted": true, "reason": "clean", "removedAt": 1 });
    before.keep(&format!("worktree-removed:{old}"), &removed);
    before.keep("todos:prj_00000000000000000001", &card);
    let owner = json!({ "kind": "owner", "label": "Owner" });
    let incident = json!({ "id": 7, "projectId": "prj_00000000000000000001", "threadId": old, "title": "It broke", "body": "",
        "status": "open", "priority": "P1", "tags": [], "machine": "here", "reporter": owner, "assignee": null,
        "resolution": null, "reports": 1, "createdAt": 1, "updatedAt": 1, "resolvedAt": null,
        "history": [{ "at": 1, "actor": owner, "action": "created", "to": "P1" }] });
    before.keep("incidents:prj_00000000000000000001", &json!({ "next": 8, "incidents": [incident] }));

    before.say(old, 1, "user", &text("a common word"));
    let image = json!({ "type": "image", "mimeType": "image/png", "data": PNG, "alt": null });
    before.say(recent, 2, "user", &json!([{ "type": "text", "text": "a common word" }, image]));
    let output = "a long output ".repeat(1000);
    let call = json!({ "type": "tool", "toolId": "call", "name": "Bash", "input": {}, "output": "", "status": "done",
        "documents": [], "$blob": ["output"], "nativeAgents": [] });
    let hook = json!({ "type": "hook", "event": "Stop", "outcome": "blocked", "message": "no" });
    let answer = before.say(recent, 3, "assistant", &json!([call, hook]));
    let packed = zstd::encode_all(output.as_bytes(), 3).unwrap();
    before
        .db
        .execute("INSERT INTO part_blobs VALUES (?1, 0, 'output', ?2, 1)", params![answer.to_string(), packed])
        .unwrap();

    let mut core = before.taken_over(&folder, old).await;
    let accounts = core.call::<accounts::List>(Empty {}).await;
    let echo = accounts.iter().filter(|account| account.provider_id == "echo").collect::<Vec<_>>();
    assert_eq!(echo.len(), 1, "the login that both use is one account");
    let project = core.call::<projects::List>(Empty {}).await.pop().expect("the one that was not removed");
    assert_eq!((project.name.as_str(), project.category.as_deref()), ("here", Some("mine")));
    assert_eq!((project.worktree_default, project.archived_threads), (Some(true), Some(1)));

    let threads = core.threads().await;
    assert_eq!(threads.iter().map(|thread| thread.id).collect::<Vec<_>>(), [recent, old]);
    let thread = &threads[0];
    assert_eq!((thread.account_id, thread.project_id, thread.pinned), (echo[0].id, Some(project.id), true));
    assert_eq!(json!([thread.status, thread.last_user_message_at]), json!(["idle", 2]));
    assert_eq!(json!(threads[1].worktree_removed), removed);

    let said = core.messages(recent).await;
    assert_eq!(head(&said[0])["state"], "complete", "nothing is under way any more");
    assert_eq!(words(&said[0].parts), "a common word");
    let Part::Image(image) = said[0].parts[1].read().unwrap() else { panic!("an image") };
    assert_eq!((image.data.as_str(), image.outline.width), ("", Some(1)), "a page has its size, not its bytes");
    let place = PartParams { thread_id: recent, message_id: said[0].head.id, part_index: 1 };
    assert_eq!(core.call::<Read>(place.into()).await.data, PNG);
    assert_eq!(serde_json::from_str::<Value>(said[1].parts[1].text()).unwrap(), hook, "as it was, known or not");
    let asked = ToolParams { thread_id: recent, message_id: answer, tool_id: "call".into() };
    let Part::Tool(Tool { output: whole, .. }) = core.call::<ToolPart>(asked).await.part.read().unwrap() else {
        panic!("a call")
    };
    assert_eq!(whole.as_deref(), Some(&*output));

    let links = core.call::<Linked>(LookParams { thread_id: old, refresh: false }).await;
    assert_eq!(links.iter().map(|link| link.url.as_str()).collect::<Vec<_>>(), [url]);
    let cards = core.call::<todos::List>(ThreadParams { thread_id: recent }).await;
    assert_eq!(cards.iter().map(|card| card.text.as_str()).collect::<Vec<_>>(), ["a card"]);
    core.call::<settings::Set>(json!({ "incidents": true }).as_object().unwrap().clone()).await;
    let asked = json!({ "threadId": recent, "title": "It broke again" });
    let next = core.call::<incidents::Create>(serde_json::from_value(asked).unwrap()).await;
    assert_eq!(next.incident.id, 8, "the numbers go on");

    let query = SearchParams { query: "common".into(), limit: None, include_archived: None };
    let found = core.call::<Search>(query).await.matches;
    assert_eq!(found.iter().map(|found| found.thread_id).collect::<Vec<_>>(), [recent, old]);

    let turn = core.prompt(recent, "and now").await;
    core.finished(turn.id).await;
    assert_eq!(core.last_words(recent).await, "and now\n");
    core.stop().await;
}

#[tokio::test]
async fn what_went_on_there_comes_in_the_next_time() {
    let folder = Folder::new();
    let before = Before::new(&folder);
    let (both, there, gone) = (before.thread(1, 900), before.thread(2, 800), before.thread(3, 700));
    for (number, thread) in (0..).zip([both, there, gone]) {
        before.say(thread, number, "user", &text("first"));
    }
    // Its agent remembers: it needs not be told what was said before.
    before.set(both, "session_id = 'session'");
    let mut core = before.taken_over(&folder, gone).await;
    let turn = core.prompt(both, "said here").await;
    core.finished(turn.id).await;
    core.call::<threads::Remove>(ThreadParams { thread_id: gone }).await;
    core.stop().await;

    for (number, thread) in (0..).zip([both, there, gone]) {
        before.say(thread, number + 10, "user", &text("said there"));
        before.set(thread, "updated_at = updated_at + 1000");
    }
    let last = before.thread(4, 1);
    let core = before.taken_over(&folder, last).await;
    assert_eq!(core.last_words(both).await, "said here\n", "it went on here: that stays");
    assert_eq!(core.last_words(there).await, "said there");
    assert_eq!(core.messages(there).await.len(), 2, "once each");
    assert!(core.threads().await.iter().all(|thread| thread.id != gone), "nobody wants it back");
    core.stop().await;
}
