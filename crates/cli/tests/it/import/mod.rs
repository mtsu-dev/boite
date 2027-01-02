//! Taking over from the Boite before this one.

mod again;
mod agents;
mod beside;
mod copies;
#[cfg(target_os = "linux")]
mod cut;
mod elsewhere;
mod first;
mod habits;
mod handed;
mod kept;
mod left;
mod next;
mod people;
mod person;
mod plugins;
mod shared;
mod since;
mod since_mochis;
mod since_people;
mod since_profile;
mod since_things;
#[cfg(target_os = "linux")]
mod sources;
#[cfg(unix)]
mod told;
mod trash;
mod work;

pub use next::refused;

use crate::core::{Core, Folder, PIXEL, words};
use api::{
    Empty, MessageId, ThreadId, accounts,
    attachments::Read,
    incidents,
    messages::{Message, Part, PartParams, Role, ToolParams, ToolPart},
    mochis, projects,
    pulls::{Linked, LookParams},
    search::{Search, SearchParams},
    settings,
    threads::{self, Thread, ThreadParams},
    todos,
};

use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::path::PathBuf;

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
    CREATE TABLE workflow_runs (id TEXT PRIMARY KEY, root_id, status, data);
    CREATE TABLE workflow_steps (thread_id TEXT PRIMARY KEY, run_id, step_key);
    CREATE TABLE debates (id TEXT PRIMARY KEY, parent_thread_id, data, created_at);
    CREATE TABLE debate_posts (debate_id, seq, id TEXT UNIQUE, round, author, text, to_id, in_reply_to, created_at);
    CREATE TABLE debate_children (thread_id TEXT PRIMARY KEY, debate_id);
    CREATE TABLE composer_records (section, id, revision, updated_at, value, PRIMARY KEY (section, id));
    CREATE TABLE composer_assets (id TEXT PRIMARY KEY, attachment);
    CREATE TABLE removed_turn_usage (finished_at, provider_id, model, usage, unsure);
    INSERT INTO settings VALUES ('project-categories',
      '{\"categories\":[{\"id\":\"mine\",\"name\":\"Mine\"}],\"placed\":{\"prj_00000000000000000001\":\"mine\"}}');
    INSERT INTO accounts VALUES ('acc_00000000000000000001', 'echo', 'Default', NULL, 'ok', NULL, 1);
    INSERT INTO projects VALUES ('prj_00000000000000000002', 'gone', '/gone', 1, 0, NULL, 5);";

const ACCOUNT: &str = "acc_00000000000000000001";

/// The Boite before this one, as it left its folder.
struct Before {
    folder: PathBuf,
    db: Connection,
}

impl Before {
    fn new(folder: &Folder) -> Self {
        Self::at(folder, folder.path().join("before"))
    }

    fn at(folder: &Folder, before: PathBuf) -> Self {
        let (project, folder) = (folder.path().join("project"), before);
        std::fs::create_dir_all(&folder).unwrap();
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

    /// A record of a mochi.
    fn entity(&self, kind: &str, id: &str, value: Value) {
        let mut data = json!({ "id": id, "revision": 3, "createdAt": 1, "updatedAt": 2 });
        data.as_object_mut().unwrap().extend(value.as_object().unwrap().clone());
        let sql = "INSERT INTO agent_entities VALUES (?1, ?2, 3, 1, 2, ?3)";
        self.db.execute(sql, params![kind, id, data.to_string()]).unwrap();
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
        let sql = "INSERT INTO turns (id, thread_id, status, queued_at) VALUES (?1, ?2, 'running', ?3)";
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

    /// How often an agent was told something.
    async fn was_told(&self, thread: ThreadId, what: &str) -> usize {
        let said = self.messages(thread).await;
        let is_it = |said: &&Message| said.head.role != Role::Assistant && words(&said.parts).contains(what);
        said.iter().filter(is_it).count()
    }
}

/// What a core that stopped wrote in its log.
fn logged(folder: &Folder) -> String {
    let logs = std::fs::read_dir(folder.data().join("logs")).unwrap().map(|file| file.unwrap().path());
    logs.filter(|file| file.is_file()).map(|file| std::fs::read_to_string(file).unwrap()).collect()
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
    before.set(old, "archived = 1, title = 'Old', provider_id = 'claude', model = 'claude/claude-next'");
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
        "threadId": old, "goalThreadId": null, "createdAt": 1, "updatedAt": 1 }, { "id": "older", "done": true }]);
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
    // JavaScript cuts a text in the middle of a character, and keeps it.
    before.db.execute(r"UPDATE messages SET parts = replace(parts, 'word', 'word \ud83d')", []).unwrap();
    let image = json!({ "type": "image", "mimeType": "image/png", "data": PIXEL, "alt": null });
    before.say(recent, 2, "user", &json!([{ "type": "text", "text": "a common word" }, image]));
    let output = "a long output ".repeat(1000);
    // One picture is in the table of long values, and an older Boite left the other beside its document.
    let [diff, picture] = [
        json!({ "kind": "diff", "path": "a.md", "oldText": "", "newText": "a" }),
        json!({ "kind": "image", "mimeType": "image/png", "data": "", "alt": null }),
    ];
    let call = json!({ "type": "tool", "toolId": "call", "name": "Bash", "input": {}, "output": "", "status": "done",
        "documents": [diff, picture, picture], "$blob": ["output", "documents.1"], "documents.2": PIXEL,
        "nativeAgents": [] });
    let hook = json!({ "type": "hook", "event": "Stop", "outcome": "blocked", "message": "no" });
    let answer = before.say(recent, 3, "assistant", &json!([call, hook]));
    let packed = zstd::encode_all(output.as_bytes(), 3).unwrap();
    for (field, data, codec) in [("output", &*packed, 1), ("documents.1", PIXEL.as_bytes(), 0)] {
        let moved = params![answer.to_string(), field, data, codec];
        before.db.execute("INSERT INTO part_blobs VALUES (?1, 0, ?2, ?3, ?4)", moved).unwrap();
    }
    // Of what is long over, less comes.
    let now = params![api::Time::now().0, recent.to_string()];
    before.db.execute("UPDATE turns SET started_at = ?1 WHERE thread_id = ?2", now).unwrap();

    let mut core = before.taken_over(&folder, old).await;
    let accounts = core.call::<accounts::List>(Empty {}).await;
    let echo = accounts.iter().filter(|account| account.provider_id == "echo").collect::<Vec<_>>();
    assert_eq!(echo.len(), 1, "the login that both use is one account");
    let project = core.call::<projects::List>(Empty {}).await.pop().expect("the one that was not removed");
    assert_eq!((project.name.as_str(), project.category.as_deref()), ("here", Some("mine")));
    assert_eq!((project.worktree_default, project.archived_threads), (Some(true), Some(1)));

    let threads = core.threads().await;
    assert_eq!(threads.iter().map(|thread| thread.id).collect::<Vec<_>>(), [recent, old]);
    assert_eq!(threads[1].model.as_deref(), Some("claude-next"), "the name that its provider lists");
    let thread = &threads[0];
    assert_eq!((thread.account_id, thread.project_id, thread.pinned), (echo[0].id, Some(project.id), true));
    assert_eq!(json!([thread.status, thread.last_user_message_at]), json!(["idle", 2]));
    assert_eq!(json!(threads[1].worktree_removed), removed);
    assert_eq!(core.last_words(old).await, "a common word \u{FFFD}");

    let said = core.messages(recent).await;
    assert_eq!(head(&said[0])["state"], "complete", "nothing is under way any more");
    assert_eq!(words(&said[0].parts), "a common word");
    let Part::Image(image) = said[0].parts[1].read().unwrap() else { panic!("an image") };
    assert_eq!((image.data.as_str(), image.outline.width), ("", Some(1)), "a page has its size, not its bytes");
    let place = PartParams { thread_id: recent, message_id: said[0].head.id, part_index: 1 };
    assert_eq!(core.call::<Read>(place.into()).await.data, PIXEL);
    assert_eq!(serde_json::from_str::<Value>(said[1].parts[1].text()).unwrap(), hook, "as it was, known or not");
    let asked = ToolParams { thread_id: recent, message_id: answer, tool_id: "call".into(), diffs_only: false };
    let call = serde_json::from_str::<Value>(core.call::<ToolPart>(asked).await.part.text()).unwrap();
    assert_eq!(call["output"], output);
    let shown = call["documents"].as_array().unwrap().iter().map(|document| &document["data"]).collect::<Vec<_>>();
    assert_eq!(json!(shown), json!([null, PIXEL, PIXEL]));
    assert_eq!((call.get("documents.1"), call.get("documents.2")), (None, None));

    let links = core.call::<Linked>(LookParams { thread_id: old, refresh: false }).await;
    assert_eq!(links.iter().map(|link| link.url.as_str()).collect::<Vec<_>>(), [url]);
    let cards = core.call::<todos::List>(ThreadParams { thread_id: recent }).await;
    assert_eq!(cards.iter().map(|card| card.text.as_str()).collect::<Vec<_>>(), ["a card"]);
    core.call::<settings::Set>(json!({ "incidents": true }).as_object().unwrap().clone()).await;
    let asked = json!({ "threadId": recent, "title": "It broke again" });
    let next = core.ask::<incidents::Create>(asked).await;
    assert_eq!(next.incident.id, 8, "the numbers go on");

    let query = SearchParams { query: "common".into(), limit: None, include_archived: None };
    let found = core.call::<Search>(query).await.matches;
    assert_eq!(found.iter().map(|found| found.thread_id).collect::<Vec<_>>(), [recent, old]);

    core.turn(recent, "and now").await;
    let told = core.last_words(recent).await;
    assert!(told.ends_with("Current user request:\nand now"), "after what was cut there: {told}");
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
    core.turn(both, "said here").await;
    core.call::<threads::Remove>(ThreadParams { thread_id: gone }).await;
    core.stop().await;

    for (number, thread) in (0..).zip([both, there, gone]) {
        before.say(thread, number + 10, "user", &text("said there"));
        before.set(thread, "updated_at = updated_at + 1000");
    }
    let last = before.thread(4, 1);
    let core = before.taken_over(&folder, last).await;
    let told = core.last_words(both).await;
    assert!(told.ends_with("Current user request:\nsaid here"), "it went on here, and that stays: {told}");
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
    let there = format!("{}/prj_00000000000000000002", "a".repeat(64));
    let profile = json!({ "name": "Pixel", "domain": "the printer", "instructions": "Watch it.", "avatar": "",
        "status": "active", "selection": route, "projectIds": ["prj_00000000000000000001", there] });
    before.entity("profile", &id, profile);
    before.entity("session", &session, json!({ "agentId": id, "threadId": own }));
    before.entity("profile", &unread_id, json!({ "name": "Later", "status": "of another version" }));
    before.entity("session", &unread_session, json!({ "agentId": unread_id, "threadId": unread }));
    let ink = json!({ "agentId": id, "name": "Ink", "prompt": "Look at the ink.", "enabled": true, "nextAt": 5,
        "schedule": { "kind": "interval", "everyMinutes": 60 }, "lastTurnId": null, "lastScheduledAt": null,
        "check": null });
    before.entity("routine", &routine, ink);
    let mut allowed = route.clone();
    for (key, value) in [("id", "default"), ("name", "Default"), ("model", "")] {
        allowed[key] = json!(value);
    }
    let runtime = json!({ "defaultRoute": route, "allowedRoutes": [allowed], "dailyBudgetUsd": 2.5,
        "subagents": { "enabled": false, "paused": false, "profiles": [] } });
    before.keep(&format!("agents:runtime:{id}"), &runtime);
    let remote = "agt_remote_00000000000000000001";
    let bot = json!({ "agentId": id, "name": "Bot", "enabled": true, "endpointPath": format!("/mcp/mochi/{remote}"),
        "notify": { "url": null, "hasHeader": true, "onReply": true }, "lastCall": null, "lastNotice": null,
        "hasToken": true });
    before.entity("remote", remote, bot);
    before.keep(&format!("agents:remote-log:{remote}"), &json!({ "seq": 7, "requests": [], "items": [] }));
    let opens = json!({ remote: { "token": "a".repeat(64), "notifyHeader": "X-Key: hidden-4242" } });
    std::fs::write(before.folder.join("mochi-remote-secrets.json"), opens.to_string()).unwrap();
    let gmail = json!({ "agentId": id, "provider": "google", "serverId": "gmail", "connector": "Gmail",
        "status": "connected", "hasClient": true, "connectedAt": 5 });
    before.entity("mailbox", "agt_mailbox_00000000000000000001", gmail);

    let mut core = before.taken_over(&folder, other).await;
    let shown = core.call::<mochis::Get>(mochis::GetParams::default()).await;
    let pixel = shown.profiles.iter().find(|profile| profile.id.to_string() == id).expect("it came in");
    assert_eq!(pixel.own.name, "Pixel");
    assert!(json!(pixel).get("projectIds").is_none(), "no mochi has projects of its own any more");
    assert_eq!((shown.sessions.len(), shown.sessions[0].thread_id), (1, own));
    let is_unread = |thread: &Thread| thread.id == unread;
    assert!(!core.threads().await.iter().any(is_unread), "a mochi that cannot be read stays there whole");
    assert!(shown.limits.paused, "no night of one starts here: the old Boite has them, in the same folders");
    let [project] = &core.call::<projects::List>(Empty {}).await[..] else { panic!("one project came in") };
    assert_eq!(project.auto_remove_worktrees, Some(false), "both have the same worktrees");
    let ink = shown.routines.iter().find(|routine| routine.name == "Ink").expect("its routine");
    assert_eq!((ink.enabled, ink.next_at), (false, None), "the old Boite may still run it");
    let bot = &shown.remote_accesses[0];
    assert!(!bot.enabled && bot.has_token && bot.notify.has_header, "it waits too: {bot:?}");
    let mailbox = &shown.mailboxes[0];
    let kept = (mailbox.agent_id, mailbox.status, mailbox.connected_at);
    assert_eq!(kept, (pixel.id, api::mails::Access::Waiting, Some(api::Time(5))), "its person connects it again");
    let opens = std::fs::read_to_string(folder.data().join("mcp.json")).unwrap();
    assert!(opens.contains("hidden-4242") && !opens.contains(&"a".repeat(64)), "only the hash of its token is kept");
    let config = core.call::<mochis::GetConfig>(mochis::MochiParams { agent_id: pixel.id }).await;
    assert_eq!(config.daily_budget_usd, Some(2.5));
    let brain = core.call::<mochis::GetBrain>(mochis::Who { thread_id: None, agent_id: Some(pixel.id) }).await;
    assert!(brain.path.starts_with(&*before.folder.to_string_lossy()), "its folder stays where it was: {}", brain.path);

    core.turn(own, "and now").await;
    let told = core.last_words(own).await;
    assert!(told.contains("Watch it.") && told.contains("and now"), "it goes on as the same mochi: {told}");
    core.stop().await;
}
