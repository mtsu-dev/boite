//! Taking over from the Boite before this one.

use crate::{
    core::{Core, Folder, words},
    devices::Phone,
};
use api::{
    AccountId, Empty, MessageId, ThreadId, Time, accounts,
    activity::CourseStatus,
    attachments::Read,
    composer::{self, Key, Section},
    core::Principal,
    council, devices, group, incidents,
    letters::LetterStatus,
    mcp,
    messages::{Message, Part, PartParams, Tool, ToolParams, ToolPart},
    mochis, projects,
    pulls::{Linked, LookParams},
    search::{Search, SearchParams},
    settings, team,
    threads::{self, Thread, ThreadParams},
    todos,
    usage::{History, HistoryParams},
    workflows::{self, RunStatus, StepStatus},
};
use client::Client;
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
      archived_at, created_at, updated_at, team_id, debate_id, agent_session_id, incognito, context_mode);
    CREATE TABLE agent_entities (kind, id, revision, created_at, updated_at, data);
    CREATE TABLE thread_deletions (thread_id TEXT PRIMARY KEY);
    CREATE TABLE turns (id TEXT PRIMARY KEY, thread_id, status, queued_at, started_at, finished_at, usage, error,
      execution, checkpoint);
    CREATE TABLE messages (id TEXT PRIMARY KEY, thread_id, turn_id, role, parts, state, created_at);
    CREATE TABLE part_blobs (message_id, part_index, field, data, codec,
      PRIMARY KEY (message_id, part_index, field));
    CREATE TABLE sessions (id TEXT PRIMARY KEY, token_hash, client_name, client_version, created_at, last_seen_at, role);
    CREATE TABLE delegated_agents (thread_id TEXT PRIMARY KEY, root_id, profile_id, task);
    CREATE TABLE delegation_messages (id TEXT PRIMARY KEY, root_id, status, created_at, data);
    CREATE TABLE workflow_runs (id TEXT PRIMARY KEY, root_id, data);
    CREATE TABLE workflow_steps (thread_id TEXT PRIMARY KEY, run_id, step_key);
    CREATE TABLE debates (id TEXT PRIMARY KEY, parent_thread_id, data, created_at);
    CREATE TABLE debate_posts (debate_id, seq, id TEXT UNIQUE, round, author, text, to_id, in_reply_to, created_at);
    CREATE TABLE debate_children (thread_id TEXT PRIMARY KEY, debate_id);
    CREATE TABLE composer_records (section, id, revision, updated_at, value, PRIMARY KEY (section, id));
    CREATE TABLE composer_assets (id TEXT PRIMARY KEY, attachment);
    CREATE TABLE removed_turn_usage (finished_at, provider_id, model, usage);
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
            0, 0, NULL, NULL, 1, ?3, NULL, NULL, NULL, 0, NULL)";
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

    /// What is being written: `revision` says when.
    fn write(&self, section: &str, id: impl ToString, revision: i64, value: &Value) {
        let sql = "INSERT OR REPLACE INTO composer_records VALUES (?1, ?2, ?3, ?3, ?4)";
        self.db.execute(sql, params![section, id.to_string(), revision, value.to_string()]).unwrap();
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

#[tokio::test]
async fn a_mochi_comes_in_with_its_conversation_and_its_routines_wait() {
    let folder = Folder::new();
    let before = Before::new(&folder);
    let (own, other, unread) = (before.thread(1, 500), before.thread(2, 900), before.thread(3, 600));
    let [id, session, routine, unread_id, unread_session] =
        ["profile_0", "session_0", "routine_0", "profile_1", "session_1"]
            .map(|id| format!("agt_{id}0000000000000000001"));
    before.set(unread, &format!("agent_session_id = '{unread_session}'"));
    before.set(own, &format!("agent_session_id = '{session}'"));
    before.say(own, 1, "assistant", &text("the printer is out of ink"));
    let route = json!({ "providerId": "echo", "accountId": "acc_00000000000000000001", "model": null, "effort": null,
        "permissionMode": "default" });
    let entity = |kind: &str, id: &str, value: Value| {
        let mut data = json!({ "id": id, "revision": 3, "createdAt": 1, "updatedAt": 2 });
        data.as_object_mut().unwrap().extend(value.as_object().unwrap().clone());
        let sql = "INSERT INTO agent_entities VALUES (?1, ?2, 3, 1, 2, ?3)";
        before.db.execute(sql, params![kind, id, data.to_string()]).unwrap();
    };
    let there = format!("{}/prj_00000000000000000002", "a".repeat(64));
    let profile = json!({ "name": "Pixel", "domain": "the printer", "instructions": "Watch it.", "avatar": "",
        "status": "active", "selection": route, "projectIds": ["prj_00000000000000000001", there] });
    entity("profile", &id, profile);
    entity("session", &session, json!({ "agentId": id, "threadId": own }));
    entity("profile", &unread_id, json!({ "name": "Later", "status": "of another version" }));
    entity("session", &unread_session, json!({ "agentId": unread_id, "threadId": unread }));
    let ink = json!({ "agentId": id, "name": "Ink", "prompt": "Look at the ink.", "enabled": true, "nextAt": 5,
        "schedule": { "kind": "interval", "everyMinutes": 60 }, "lastTurnId": null, "lastScheduledAt": null,
        "check": null });
    entity("routine", &routine, ink);
    let runtime = json!({ "defaultRoute": route, "allowedRoutes": [], "dailyBudgetUsd": 2.5,
        "subagents": { "enabled": false, "paused": false, "profiles": [] } });
    before.keep(&format!("agents:runtime:{id}"), &runtime);
    let remote = "agt_remote_00000000000000000001";
    let bot = json!({ "agentId": id, "name": "Bot", "enabled": true, "endpointPath": format!("/mcp/mochi/{remote}"),
        "notify": { "url": null, "hasHeader": true, "onReply": true }, "lastCall": null, "lastNotice": null,
        "hasToken": true });
    entity("remote", remote, bot);
    before.keep(&format!("agents:remote-log:{remote}"), &json!({ "seq": 7, "requests": [], "items": [] }));
    let opens = json!({ remote: { "token": "a".repeat(64), "notifyHeader": "X-Key: hidden-4242" } });
    std::fs::write(before.folder.join("mochi-remote-secrets.json"), opens.to_string()).unwrap();

    let mut core = before.taken_over(&folder, other).await;
    let shown = core.call::<mochis::Get>(mochis::GetParams::default()).await;
    let pixel = shown.profiles.iter().find(|profile| profile.id.to_string() == id).expect("it came in");
    assert_eq!(pixel.own.name, "Pixel");
    assert!(json!(pixel).get("projectIds").is_none(), "no mochi has projects of its own any more");
    assert_eq!((shown.sessions.len(), shown.sessions[0].thread_id), (1, own));
    let is_unread = |thread: &Thread| thread.id == unread;
    assert!(!core.threads().await.iter().any(is_unread), "a mochi that cannot be read stays there whole");
    let ink = shown.routines.iter().find(|routine| routine.name == "Ink").expect("its routine");
    assert_eq!((ink.enabled, ink.next_at), (false, None), "the old Boite may still run it");
    let bot = &shown.remote_accesses[0];
    assert!(!bot.enabled && bot.has_token && bot.notify.has_header, "it waits too: {bot:?}");
    let opens = std::fs::read_to_string(folder.data().join("mcp.json")).unwrap();
    assert!(opens.contains("hidden-4242") && !opens.contains(&"a".repeat(64)), "only the hash of its token is kept");
    let config = core.call::<mochis::GetConfig>(mochis::MochiParams { agent_id: pixel.id }).await;
    assert_eq!(config.daily_budget_usd, Some(2.5));
    let brain = core.call::<mochis::GetBrain>(mochis::Who { thread_id: None, agent_id: Some(pixel.id) }).await;
    assert!(brain.path.starts_with(&*before.folder.to_string_lossy()), "its folder stays where it was: {}", brain.path);

    let turn = core.prompt(own, "and now").await;
    core.finished(turn.id).await;
    let told = core.last_words(own).await;
    assert!(told.contains("Watch it.") && told.contains("and now"), "it goes on as the same mochi: {told}");
    core.stop().await;
}

const ACCOUNT: &str = "acc_00000000000000000001";

#[tokio::test]
async fn a_phone_and_what_a_person_chose_come_too() {
    let folder = Folder::new();
    let before = Before::new(&folder);
    let last = before.thread(1, 500);
    before.keep("group:sessions", &json!({ "ses_00000000000000000002": format!("core:{}", "0".repeat(64)) }));
    for (id, token) in [("ses_00000000000000000001", "a token of a browser"), ("ses_00000000000000000002", "a machine")]
    {
        let sql = "INSERT INTO sessions VALUES (?1, ?2, 'Browser', '1', 1, 2, 'owner')";
        before.db.execute(sql, params![id, crate::devices::hex(token.as_bytes())]).unwrap();
    }

    before.keep("settings", &json!({ "listenOnLan": true, "shortAnswers": false, "quotaOrder": [ACCOUNT] }));
    let shared = before.folder.to_string_lossy().into_owned();
    let pull = json!({ "onStartup": true, "intervalMinutes": 5 });
    let brain = json!({ "path": shared, "enabled": true, "autoPull": pull, "globalInstructions": true });
    before.keep("brain", &brain);
    before.keep("quota-accounts", &json!({ ACCOUNT: false }));
    before.keep("provider-switches", &json!({ "echo": true, "claude": false }));
    before.keep("subscription-proxy-key", &json!(["not a key, but a secret word"]));
    std::fs::create_dir(before.folder.join("providers")).unwrap();
    std::fs::write(before.folder.join("providers/mine.json"), "{}").unwrap();

    // Somebody had a look at this core first: it has an account of its own.
    Core::start(&folder).await.stop().await;
    let core = before.taken_over(&folder, last).await;
    assert!(Client::connect(&core.url, "a token of a browser", "browser").await.is_ok());
    assert!(Client::connect(&core.url, "a machine", "boite").await.is_err());
    let known = core.call::<devices::List>(Empty {}).await;
    assert_eq!(known.iter().map(|device| &*device.client.name).collect::<Vec<_>>(), ["Browser"]);

    let settings = core.call::<settings::Get>(Empty {}).await;
    assert!(!settings.short_answers && !settings.listen_on_lan, "one was chosen, the other waits for a person");
    let account =
        core.call::<accounts::List>(Empty {}).await.into_iter().find(|one| one.provider_id == "echo").unwrap();
    assert_ne!(account.id, ACCOUNT.parse::<AccountId>().unwrap(), "it has another name here");
    assert_eq!(json!(settings.quota_order), json!([account.id]));
    let kept = "SELECT data FROM documents WHERE id = ?1";
    let kept = |name: &str| folder.journal().query_row(kept, [name], |row| row.get::<_, String>(0)).unwrap();
    assert_eq!(kept("limits.off"), json!([account.id]).to_string());
    assert_eq!(serde_json::from_str::<Value>(&kept("providers")).unwrap()["claude"], false);
    assert!(folder.data().join("providers/mine.json").exists());
    let brain = core.call::<api::brain::Get>(Empty {}).await;
    assert_eq!(json!(brain.config), json!({ "path": shared, "enabled": true }), "its links wait for a person");
    assert!(brain.links.is_empty());
    core.call::<devices::Revoke>(devices::RevokeParams { session_id: known[0].id }).await;
    core.stop().await;

    // The log is of the core, and has no word of a person.
    let logs = std::fs::read_dir(folder.data().join("logs")).unwrap();
    let log = logs.map(|file| std::fs::read_to_string(file.unwrap().path()).unwrap()).collect::<String>();
    assert!(log.contains("listenOnLan") && log.contains("subscription-proxy-key stays there"), "{log}");
    assert!(log.contains("brain.globalInstructions, brain.autoPull"), "{log}");
    assert!(!log.contains("secret word"), "{log}");

    let next = before.thread(2, 1);
    let core = before.taken_over(&folder, next).await;
    assert_eq!(core.call::<devices::List>(Empty {}).await.len(), 0, "one that was sent away here stays away");
    core.stop().await;
}

/// Two cores that are one machine would be a fault, so this one is that machine only for whoever asked for it.
#[tokio::test]
async fn the_machine_itself_comes_when_that_is_asked() {
    let folders = [Folder::new(), Folder::new(), Folder::new()];
    let before = Before::new(&folders[0]);
    // The key as the old core writes it: 32 bytes, without the public half that goes with them.
    let own = Phone::new();
    std::fs::write(before.folder.join("coordination-key.pem"), own.pem()).unwrap();
    let from = before.folder.to_string_lossy().into_owned();
    let home = || group::NameParams { name: "Home".into() };
    let core = Core::start_as(&folders[0], &["--import", &from], []).await;
    assert_ne!(core.call::<group::Create>(home()).await.own, own.core_id());
    core.stop().await;

    // The list of a group is written the same in both.
    let core = Core::start_as(&folders[1], &["--import", &from, "--take-identity"], []).await;
    let first = core.call::<group::Create>(home()).await;
    assert_eq!(first.own, own.core_id());
    let link = core.call::<group::AddDevice>(Empty {}).await.url;
    let phone = Phone::new();
    let grant = link.split_once("?grant=").unwrap().1.split_once('#').unwrap().0;
    Client::open(&core.url, &phone.offer(grant)).await.unwrap();
    core.stop().await;
    let list = "SELECT data FROM documents WHERE id = 'group'";
    let list = folders[1].journal().query_row(list, [], |row| row.get::<_, String>(0)).unwrap();
    before.keep("group", &serde_json::from_str(&list).unwrap());

    let core = Core::start_as(&folders[2], &["--import", &from, "--take-identity"], []).await;
    let (_, welcome, _) = Client::open(&core.url, &phone.proof(&own.core_id(), Time::now())).await.unwrap();
    assert_eq!(welcome.principal, Principal::Session, "it is the machine that the phone knows");
    assert_eq!(core.call::<group::Get>(Empty {}).await.unwrap().id, first.id);
    core.stop().await;
}

#[tokio::test]
async fn the_mcp_servers_come_with_their_keys_and_wait() {
    let folder = Folder::new();
    let before = Before::new(&folder);
    let last = before.thread(1, 500);
    let server = |id: &str, more: Value| {
        let mut server = json!({ "id": id, "name": id, "enabled": true, "scope": "projects",
            "projectIds": ["prj_00000000000000000001"], "env": {}, "headers": {}, "envKeys": [], "headerKeys": [],
            "secretEnvKeys": [], "secretHeaderKeys": [] });
        server.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        server
    };
    let notes = json!({ "transport": "stdio", "command": "sh", "args": [], "secretEnvKeys": ["KEY"] });
    let site = json!({ "transport": "http", "url": "https://site.example/mcp", "oauth": {} });
    before.keep("mcp:servers", &json!([server("notes", notes), server("site", site), { "id": "of another time" }]));
    let given = json!({ "notes": { "env": { "KEY": "hidden-4242" }, "headers": {} } });
    std::fs::write(before.folder.join("mcp-secrets.json"), given.to_string()).unwrap();
    let grant = json!({ "url": "https://site.example/mcp", "issuer": "https://site.example",
        "tokenEndpoint": "https://site.example/token", "resource": "https://site.example/mcp",
        "clients": { "https://site.example": { "clientId": "boite", "authMethod": "none", "source": "dcr" } },
        "tokens": { "accessToken": "token-4242", "refreshToken": "again-4242", "expiresAt": 5, "scope": "read" } });
    std::fs::write(before.folder.join("mcp-oauth.json"), json!({ "site": grant }).to_string()).unwrap();

    let core = before.taken_over(&folder, last).await;
    let servers = core.call::<mcp::List>(Empty {}).await.servers;
    let project = core.call::<projects::List>(Empty {}).await.pop().unwrap();
    assert_eq!(
        servers.iter().map(|one| (&*one.id, one.enabled)).collect::<Vec<_>>(),
        [("notes", false), ("site", false)]
    );
    assert_eq!(servers[0].project_ids, [project.id]);
    let site = core.call::<mcp::Standing>(mcp::ServerParams { id: "site".into() }).await;
    assert_eq!(site.state, mcp::SignInState::Connected);
    let opens = std::fs::read_to_string(folder.data().join("mcp.json")).unwrap();
    assert!(["hidden-4242", "again-4242"].iter().all(|key| opens.contains(key)));
    core.call::<mcp::Remove>(mcp::ServerParams { id: "notes".into() }).await;
    core.stop().await;

    let next = before.thread(2, 1);
    let core = before.taken_over(&folder, next).await;
    assert_eq!(core.call::<mcp::List>(Empty {}).await.servers.len(), 1, "one that was removed here stays away");
}

#[tokio::test]
async fn a_council_comes_in_with_what_was_said_and_its_round_is_over() {
    let folder = Folder::new();
    let before = Before::new(&folder);
    let (parent, member) = (before.thread(1, 900), before.thread(2, 800));
    before.set(member, &format!("parent_thread_id = '{parent}'"));
    let convene = |id: &str, number, status: &str| {
        let salon = before.thread(number, 700);
        before.set(salon, &format!("debate_id = '{id}'"));
        let seat = json!({ "id": "p1", "name": "One", "handle": "One", "providerId": "echo", "model": "default",
            "effort": null, "threadId": member, "readOnly": "native", "absent": [], "pending": status == "running",
            "scores": [8.5] });
        let whole = json!({ "id": id, "request": "Is it good?", "parentThreadId": parent, "salonThreadId": salon,
            "round": 1, "roundsDone": 1, "status": status, "members": [seat], "timeoutMinutes": 30, "note": null,
            "delivered": status != "running", "roundDeadline": 1, "warnings": [], "createdAt": number, "updatedAt": 1,
            "finishedAt": null, "version": 7, "internal": { "options": {} } });
        let sql = "INSERT INTO debates VALUES (?1, ?2, ?3, ?4)";
        before.db.execute(sql, params![id, parent.to_string(), whole.to_string(), number]).unwrap();
        for (seq, author) in [(1, "p1"), (2, "owner")] {
            let sql = "INSERT INTO debate_posts VALUES (?1, ?2, ?1 || ?2, 1, ?3, 'said', NULL, NULL, 1)";
            before.db.execute(sql, params![id, seq, author]).unwrap();
        }
        salon
    };
    let (open, cut) = ("cnl_00000000000000000001", "cnl_00000000000000000002");
    convene(open, 3, "waiting");
    let last = convene(cut, 4, "running");
    before.db.execute("INSERT INTO debate_children VALUES (?1, ?2)", params![member.to_string(), cut]).unwrap();

    before.taken_over(&folder, last).await.stop().await;
    before.set(parent, "updated_at = updated_at + 1000");
    let last = before.thread(5, 1);
    let core = before.taken_over(&folder, last).await;
    let get = |id: &str| core.call::<council::Get>(council::CouncilParams { council_id: id.into() });
    let (open, cut) = (get(open).await, get(cut).await);
    assert_eq!(open.council.status, council::Status::Waiting, "its members can be asked again");
    assert_eq!(open.posts.iter().map(|post| (post.seq, &*post.author)).collect::<Vec<_>>(), [(1, "p1"), (2, "owner")]);
    assert_eq!((cut.council.status, cut.council.members[0].pending), (council::Status::Stopped, false));
    assert_eq!((cut.posts.len(), &*cut.posts[2].author), (3, "system"), "it says why, once");

    let threads = core.threads().await;
    let salon = threads.iter().find(|thread| thread.id == cut.council.salon_thread_id).unwrap();
    assert_eq!((salon.council_id, salon.parent_thread_id), (Some(cut.council.id), Some(parent)));
    let team = core.call::<team::Get>(team::GetParams { thread_id: parent }).await;
    assert!(team.agents.is_empty(), "who sits on a council is on the council's own page");
    core.stop().await;
}

#[tokio::test]
async fn a_child_on_another_machine_and_its_parent_still_know_each_other() {
    let folder = Folder::new();
    let before = Before::new(&folder);
    let (parent, guest) = (before.thread(1, 2), before.thread(2, 1));
    let child: ThreadId = "thr_00000000000000000009".parse().unwrap();
    let mut row = json!({ "id": child, "status": "running", "runningSince": 5, "title": "There", "createdAt": 5 });
    let turn = json!({ "id": "trn_00000000000000000009", "threadId": child, "status": "running", "queuedAt": 5,
        "startedAt": 5, "finishedAt": null, "usage": null, "error": null, "execution": { "providerId": "echo",
        "accountId": "acc_00000000000000000001", "model": null, "effort": null, "permissionMode": "default",
        "sessionId": null, "sessionGeneration": 0, "selectionVersion": 0 } });
    let shape = json!({ "projectId": null, "parentThreadId": null, "titleSource": "user", "providerId": "echo",
        "accountId": "acc_00000000000000000001", "model": null, "effort": null, "permissionMode": "default", "cwd": "/",
        "branch": null, "sessionId": null, "context": null, "unread": false, "archived": false, "pinned": false,
        "updatedAt": 5 });
    row.as_object_mut().unwrap().extend(shape.as_object().unwrap().clone());
    let state = json!({ "thread": row, "lastTurn": turn, "result": null, "reportsWatchChanges": true });
    let there = |more: Value| {
        let mut there = json!({ "coreId": "c".repeat(64), "machine": "Attic", "requestId": "one", "fingerprint": "f",
            "at": 5, "title": "There", "project": "shed", "projectId": "prj_00000000000000000009" });
        there.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        there
    };
    let known = there(json!({ "childId": child, "task": "paint", "profileId": "conversation", "state": state,
        "createdAt": 4 }));
    let unseen = there(json!({ "childId": null, "requestId": "two", "task": "dry", "profileId": "conversation",
        "state": null, "createdAt": 4 }));
    before.keep(&format!("remote-delegates:{parent}"), &json!([known, unseen]));
    before.keep(&format!("remote-parent:{guest}"), &there(json!({ "parentId": child, "stop": 3 })));

    let core = before.taken_over(&folder, guest).await;
    let team = core.call::<team::Get>(team::GetParams { thread_id: parent }).await;
    let [found] = &team.agents[..] else { panic!("{:?}", team.agents) };
    assert_eq!((&*found.task, &*found.machine.as_ref().unwrap().name), ("paint", "Attic"));
    let last = found.last_turn.as_ref().unwrap();
    assert!(last.error.as_ref().unwrap().starts_with("This was under way in the Boite before this one"));
    let more = json!({ "threadId": guest, "task": "more", "requestId": "3" });
    let why = core.client.call::<team::Spawn>(&serde_json::from_value(more).unwrap()).await.unwrap_err();
    assert!(why.message.contains("one level"), "{}", why.message);
}

#[tokio::test]
async fn nothing_goes_on_by_itself() {
    let folder = Folder::new();
    let before = Before::new(&folder);
    std::fs::write(before.folder.join("coordination-key.pem"), "-----BEGIN\ntorn\n").unwrap();
    let (parent, child) = (before.thread(1, 900), before.thread(2, 800));
    before.set(child, &format!("parent_thread_id = '{parent}'"));
    before.say(child, 1, "user", &text("whole"));
    let torn = before.say(child, 2, "assistant", &json!([]));
    before.db.execute("UPDATE messages SET parts = '[{' WHERE id = ?1", [torn.to_string()]).unwrap();
    let course = json!({ "status": "active", "iterations": 1, "error": null });
    let mut again = json!({ "prompt": "again", "intervalMs": 1, "maxIterations": null, "nextRunAt": 1,
        "history": [{ "iteration": 1, "turnId": "trn_00000000000000000009", "status": "running", "summary": "",
            "startedAt": 1, "finishedAt": null }] });
    again.as_object_mut().unwrap().extend(course.as_object().unwrap().clone());
    before.keep(
        &format!("activity:{child}"),
        &json!({ "goal": null, "loop": again, "tasks": [], "tasksDismissed": false }),
    );

    let sql = "INSERT INTO composer_assets VALUES ('digest', ?1)";
    let file = json!({ "kind": "file", "mimeType": "text/plain", "data": "YSBmaWxl", "name": "note.txt" });
    before.db.execute(sql, [file.to_string()]).unwrap();
    let named = json!([{ "kind": "file", "mimeType": "text/plain", "name": "note.txt", "assetId": "digest" }]);
    let waits = json!([{ "id": "waits", "text": "later", "attachments": named }]);
    let written = |text: &str, queued: &Value| {
        json!({ "input": { "text": text, "attachments": [], "queued": queued, "paused": false },
            "draft": { "projectId": "prj_00000000000000000001", "worktree": false } })
    };
    before.write("inputs", parent, 5, &written("half a thought", &waits));
    before.write("inputs", child, 5, &written("first", &json!([])));
    before.write("drafts", "draft", 5, &written("", &waits));

    let run = "wfr_00000000000000000001";
    let step = json!({ "id": "build", "task": "build it" });
    let one = json!({ "key": "build", "index": null, "label": "", "threadId": child, "providerId": null, "model": null,
        "effort": null, "contextMode": null, "usage": null, "status": "running", "attempts": 1, "task": null,
        "result": null, "output": null, "error": null, "startedAt": 1, "finishedAt": null });
    let node = json!({ "id": "build", "title": "build", "profileId": null, "after": [], "forEach": null,
        "status": "running", "instances": [one], "error": null, "startedAt": 1, "finishedAt": null });
    let nothing = json!({ "inputTokens": 0, "outputTokens": 0, "cacheReadTokens": 0, "cacheWriteTokens": 0,
        "costUsdEquivalent": null });
    let whole = json!({ "id": run, "rootThreadId": parent, "name": "Ship", "status": "running",
        "plan": { "name": "Ship", "steps": [step] }, "nodes": [node], "limits": { "maxConcurrent": 4, "maxSteps": 40 },
        "error": null, "launchedBy": "agent", "templateId": null, "delivered": false, "usage": nothing, "createdAt": 1,
        "updatedAt": 1, "finishedAt": null });
    before
        .db
        .execute("INSERT INTO workflow_runs VALUES (?1, ?2, ?3)", params![run, parent.to_string(), whole.to_string()])
        .unwrap();
    before.db.execute("INSERT INTO workflow_steps VALUES (?1, ?2, 'build')", params![child.to_string(), run]).unwrap();
    let sql = "INSERT INTO delegated_agents VALUES (?1, ?2, 'default', 'build it')";
    let spawned = before.thread(5, 850);
    before.set(spawned, &format!("parent_thread_id = '{parent}'"));
    before.db.execute(sql, params![spawned.to_string(), parent.to_string()]).unwrap();
    before.keep(&format!("delegation-worktree:{spawned}"), &json!({ "state": "kept", "commits": 2, "dirty": true }));
    let config = json!({ "enabled": true, "paused": false, "anyModel": false, "profiles": [{ "id": "own", "name": "Own",
        "providerId": "echo", "accountId": ACCOUNT, "model": "default", "effort": null }] });
    before.keep(&format!("delegation:{parent}"), &config);
    let letter = |id: &str, status: &str| {
        let from = json!({ "coreId": "local", "threadId": child, "title": "", "machine": "", "resources": "",
            "status": "idle", "mode": "team" });
        let data = json!({ "id": id, "origin": "result", "from": from, "toTitle": "", "toMachine": "", "text": "done",
            "to": { "coreId": "local", "threadId": parent }, "replyTo": null, "createdAt": 1, "status": status,
            "expiresAt": 9_007_199_254_740_991_i64, "error": null });
        let sql = "INSERT INTO delegation_messages VALUES (?1, ?2, ?3, ?4, ?5)";
        before.db.execute(sql, params![id, parent.to_string(), status, id.len() as i64, data.to_string()]).unwrap();
    };
    letter("one", "uncertain");
    letter("other", "queued");
    before
        .db
        .execute("INSERT INTO delegation_messages VALUES ('bad', ?1, 'queued', 9, '{}')", [parent.to_string()])
        .unwrap();

    // What was spent in a conversation that is gone, in the journal still or not.
    let deleted = before.thread(3, 700);
    before.say(deleted, 7, "user", &text("a word that nobody wants back"));
    before.db.execute("INSERT INTO thread_deletions VALUES (?1)", [deleted.to_string()]).unwrap();
    let used =
        json!({ "inputTokens": 100, "outputTokens": 5, "cacheReadTokens": 60, "cacheWriteTokens": 0 }).to_string();
    before.db.execute("UPDATE turns SET finished_at = 7, usage = ?1 WHERE id LIKE '%7'", [&used]).unwrap();
    before.db.execute("INSERT INTO removed_turn_usage VALUES (8, 'codex', 'a-model', ?1)", [&used]).unwrap();

    before.taken_over(&folder, child).await.stop().await;
    // The second core finds all of it as a crash would leave it.
    let mut core = before.taken_over(&folder, child).await;
    let running = "SELECT count(*) FROM turns WHERE status IN ('queued', 'running')";
    let idle = |folder: &Folder| folder.journal().query_row(running, [], |row| row.get::<_, i64>(0)).unwrap() == 0;
    assert!(idle(&folder));
    assert_eq!(core.last_words(child).await, "whole", "it comes without the message that nobody can read");
    let shown = core.open(child).await;
    let it = &shown["activity"]["loop"];
    assert_eq!(
        (&it["status"], &it["nextRunAt"], &it["history"][0]["status"]),
        (&json!("paused"), &json!(null), &json!("stopped"))
    );
    assert!(it["error"].as_str().unwrap().contains("before this one"), "it says why");
    let row = core.threads().await.into_iter().find(|thread| thread.id == child).unwrap();
    assert_eq!(row.activity_controls.unwrap().r#loop, Some(CourseStatus::Paused));

    let runs = core.call::<workflows::List>(workflows::ListParams { thread_id: parent }).await;
    assert_eq!(
        (runs.len(), runs[0].status, runs[0].nodes[0].instances[0].status),
        (1, RunStatus::Stopped, StepStatus::Stopped)
    );
    let seen = core.call::<team::Get>(team::GetParams { thread_id: parent }).await;
    let agents = seen
        .agents
        .iter()
        .map(|agent| (agent.thread.read().unwrap().id, &*agent.task, &*agent.profile_id))
        .collect::<Vec<_>>();
    assert_eq!(agents, [(spawned, "build it", "default")], "a step is seen in its run");
    assert_eq!(runs[0].nodes[0].instances[0].thread_id, Some(child));
    assert_eq!((seen.config.any_model, seen.config.profiles.len()), (Some(false), 1));
    let letters = seen.messages.iter().map(|letter| (&*letter.id, letter.status)).collect::<Vec<_>>();
    assert_eq!(letters, [("one", LetterStatus::Delivered), ("other", LetterStatus::Expired)]);

    let find = |section, id: String| core.call::<composer::Get>(Key { section, id });
    for (section, id) in [(Section::Inputs, parent.to_string()), (Section::Drafts, "draft".into())] {
        let input = find(section, id).await.value.unwrap().input;
        assert!(input.paused && input.queued[0].text == "later", "it waits for a person");
        let asset_id = input.queued[0].attachments[0].asset_id.clone();
        assert_eq!(core.call::<composer::AssetGet>(composer::Asset { asset_id }).await.data, "YSBmaWxl");
    }
    let asked = HistoryParams { edges: vec![Time(1), Time(9)], provider_id: None, project_id: None };
    let past = core.call::<History>(asked).await.rows;
    let codex = past.iter().find(|row| row.provider_id == "codex").unwrap();
    assert_eq!((codex.turns, codex.usage.input_tokens), (1, 40), "what the cache gave is not counted twice");
    assert_eq!(past.iter().map(|row| row.reported).sum::<u64>(), 2, "each of them once");

    // One box went on here, the other there.
    let here =
        json!({ "section": "inputs", "id": parent, "expectedRevision": 5, "value": written("mine", &json!([])) });
    core.call::<composer::Put>(serde_json::from_value(here).unwrap()).await;
    core.stop().await;
    before.write("inputs", parent, 6, &written("theirs", &json!([])));
    before.write("inputs", child, 6, &written("theirs", &json!([])));
    let last = before.thread(4, 1);
    core = before.taken_over(&folder, last).await;
    for (thread, text) in [(parent, "mine"), (child, "theirs")] {
        let key = Key { section: Section::Inputs, id: thread.to_string() };
        assert_eq!(core.call::<composer::Get>(key).await.value.unwrap().input.text, text);
    }
    assert!(idle(&folder));
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_that_left_leads_where_it_went() {
    let folder = Folder::new();
    let before = Before::new(&folder);
    let (gone, going, came) = (before.thread(1, 900), before.thread(2, 800), before.thread(3, 700));
    let target = json!({ "coreId": "core_far", "machine": "Far", "projectId": "prj_far", "project": "here" });
    let link = json!({ "threadId": "thr_far", "title": "Before 1", "projectId": "prj_far", "project": "here",
        "machine": "Far" });
    let left = json!({ "status": "moved", "target": target, "thread": link });
    before.keep(&format!("thread-machine-out:{gone}"), &json!({ "id": "tm_1", "view": left }));
    let asked = json!({ "status": "confirming", "target": target, "reason": "it is off" });
    before.keep(&format!("thread-machine-out:{going}"), &json!({ "id": "tm_2", "view": asked }));
    let end = |name: &str| json!({ "projectId": "prj", "name": name, "cwd": "/" });
    let note = json!({ "from": end("Far"), "to": end("here"), "note": "You came from Far.\n\n", "at": 1 });
    before.keep(&format!("move-note:{came}"), &note);
    let core = before.taken_over(&folder, came).await;
    let rows = core.threads().await;
    let row = |id: ThreadId| json!(rows.iter().find(|row| row.id == id).unwrap());
    assert_eq!(row(gone)["machineMove"], left);
    assert_eq!(row(going)["machineMove"]["status"], "failed");
    assert_eq!(row(came)["moveNote"], note);
}
