//! What else the core before this one had going, or had put away, when this one starts in its folder.

use super::{
    Before,
    next::{MINUTE, all_here},
};
use crate::{
    core::{Core, Folder, soon, words as words_of},
    mochis_mail::google::Google,
};
use api::{
    Empty, ThreadId, Time, mochis, projects, questions,
    threads::ThreadParams,
    trash,
    workflows::{self, RunStatus},
};
use rusqlite::params;
use serde_json::{Value, json};
use std::{fs, time::Duration};
use tokio::time::timeout;

const DAY: i64 = 24 * 60 * MINUTE;

#[tokio::test]
async fn a_workflow_goes_on_with_the_step_that_was_cut() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let (parent, child) = (before.thread(1, 900), before.thread(2, 800));
    before.set(child, &format!("parent_thread_id = '{parent}'"));
    super::work::started_a_run(&before, parent, child);
    before.turn(child, 1, "running", "build it");
    before.left();

    let core = Core::start(&folder).await;
    let run = async || core.call::<workflows::List>(ThreadParams { thread_id: parent }).await.remove(0);
    soon("the run ends", async || run().await.status != RunStatus::Running).await;
    let run = run().await;
    assert_eq!((run.status, run.nodes[0].instances[0].thread_id), (RunStatus::Done, Some(child)));
    // Who started it is told.
    soon("its parent hears of it", async || !core.messages(parent).await.is_empty()).await;
    core.stop().await;
}

/// One that no agent waited for: its turn ended long ago.
#[tokio::test]
async fn a_question_that_nobody_answered_still_waits() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let thread = before.thread(1, 900);
    let turn = before.turn(thread, 1, "done", "do it");
    let sql = "CREATE TABLE pending_questions (id TEXT, thread_id TEXT, payload TEXT)";
    before.db.execute_batch(sql).unwrap();
    let asked = |number: u8, text: &str| {
        json!({ "id": format!("qst_{number:020}"), "threadId": thread, "turnId": turn, "text": text, "async": true,
            "options": [{ "id": "a", "label": "Red" }], "allowText": true, "multiple": false, "createdAt": 1 })
    };
    let (open, skipped) = (asked(1, "Which one?"), asked(2, "And then?"));
    let part = |asked: &Value| {
        json!({ "type": "question", "questionId": asked["id"], "text": asked["text"], "options": asked["options"],
            "allowText": true, "multiple": false, "async": true, "answer": null })
    };
    let sql = "INSERT INTO messages VALUES ('msg_00000000000000000009', ?1, ?2, 'assistant', ?3, 'complete', 2)";
    let parts = json!([part(&skipped), part(&open)]).to_string();
    before.db.execute(sql, params![thread.to_string(), turn.to_string(), parts]).unwrap();
    let sql = "INSERT INTO pending_questions VALUES (?1, ?2, ?3)";
    before.db.execute(sql, params![open["id"].as_str(), thread.to_string(), open.to_string()]).unwrap();
    before.left();

    let core = Core::start(&folder).await;
    let waiting = core.ask::<questions::List>(json!({ "threadId": thread })).await;
    let [waiting] = &waiting[..] else { panic!("one of the two waits: {waiting:?}") };
    assert_eq!((json!(waiting.id), core.threads().await[0].open_questions), (open["id"].clone(), 1));
    let answer = json!({ "threadId": thread, "questionId": waiting.id, "optionIds": ["a"] });
    core.ask::<questions::Answer>(answer).await;
    soon("the agent hears the answer", async || core.last_words(thread).await.contains("> Which one?")).await;
    assert!(core.last_words(thread).await.contains("Red"));
    assert_eq!(core.threads().await[0].open_questions, 0);
    core.stop().await;
}

/// A mochi that speaks in `own`, and was yet to be told something. Gives its name.
pub(super) fn a_mochi(before: &Before, own: ThreadId) -> String {
    let [id, session] = ["profile", "session"].map(|kind| format!("agt_{kind}_{:020}", 1));
    before.set(own, &format!("agent_session_id = '{session}'"));
    let route = json!({ "providerId": "echo", "accountId": super::ACCOUNT, "model": "default", "effort": null,
        "permissionMode": "default" });
    let profile = json!({ "name": "Pixel", "domain": "the printer", "instructions": "Watch it.", "avatar": "",
        "status": "active", "selection": route });
    before.entity("profile", &id, profile);
    before.entity("session", &session, json!({ "agentId": id, "threadId": own }));
    let subagents = json!({ "enabled": true, "paused": false, "profiles": [] });
    let mut allowed = route.clone();
    allowed.as_object_mut().unwrap().extend([("id".into(), json!("default")), ("name".into(), json!("Default"))]);
    let config = json!({ "defaultRoute": route, "allowedRoutes": [allowed], "subagents": subagents });
    before.keep(&format!("agents:runtime:{id}"), &config);
    let fact = json!({ "key": "turn:1", "text": "The printer was mended.", "at": 1, "notBefore": 1, "urgent": true });
    before.keep(&format!("agents:pending:{id}"), &json!({ "facts": [fact], "events": [] }));
    id
}

/// What wakes it is as it was: a time that came while no Boite ran, a file of a project, and a webhook with its secret.
#[tokio::test]
async fn a_mochi_goes_on_with_all_that_wakes_it() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let own = before.thread(1, 900);
    let id = a_mochi(&before, own);
    let [routine, file, hook] =
        [("routine", 1), ("trigger", 1), ("trigger", 2)].map(|(kind, number)| format!("agt_{kind}_{number:020}"));
    let ink = json!({ "agentId": id, "name": "Ink", "prompt": "Look at the ink.", "enabled": true,
        "nextAt": Time::now().0 - 1, "schedule": { "kind": "interval", "everyMinutes": 60 }, "lastTurnId": null,
        "lastScheduledAt": null, "check": null });
    before.entity("routine", &routine, ink);
    let trigger = |own: &str, prompt: &str, source: Value| {
        let value = json!({ "agentId": id, "name": prompt, "prompt": prompt, "enabled": true,
            "cooldownSeconds": 1, "source": source, "hasSecret": source["kind"] == "webhook", "lastFiredAt": 7 });
        before.entity("trigger", own, value);
    };
    let files = json!({ "kind": "file", "projectId": "prj_00000000000000000001", "patterns": ["*.txt"],
        "debounceMs": 50 });
    trigger(&file, "Read the page.", files);
    trigger(&hook, "Somebody rang.", json!({ "kind": "webhook" }));
    // The last time of one was a test. A webhook came for the other since, which began no turn.
    before.keep(&format!("agents:trigger-test-at:{file}"), &json!({ "testAt": 7, "realAt": 3 }));
    before.keep(&format!("agents:trigger-webhook-at:{hook}"), &json!(9));
    let opens = json!({ hook.as_str(): "a secret of a webhook" }).to_string();
    fs::write(folder.data().join("mochi-trigger-secrets.json"), opens).unwrap();
    let mailbox = json!({ "agentId": id, "provider": "google", "serverId": null, "connector": null, "hasClient": false,
        "status": "waiting", "connectedAt": null });
    before.entity("mailbox", &format!("agt_mailbox_{:020}", 1), mailbox);
    let project = folder.path().join("project");
    fs::create_dir_all(&project).unwrap();
    before.left();

    let core = Core::start(&folder).await;
    let told =
        async |words: &str| core.messages(own).await.iter().any(|message| words_of(&message.parts).contains(words));
    soon("the time that came is not lost", async || told("Look at the ink.").await).await;
    soon("what waited is told", async || told("The printer was mended.").await).await;
    let shown = core.call::<mochis::Get>(mochis::GetParams::default()).await;
    assert!(shown.routines[0].enabled && shown.routines[0].next_at > Some(Time::now()), "{:?}", shown.routines);
    assert!(shown.triggers.iter().all(|trigger| trigger.own.enabled), "{:?}", shown.triggers);
    assert_eq!(shown.mailboxes.len(), 1);
    let times = "SELECT json_array(data -> 'fired_at', data -> 'tried_at') FROM documents WHERE id = 'trigger/' || ?1";
    let times = |id: &String| folder.journal().query_row(times, [id], |row| row.get::<_, String>(0)).unwrap();
    assert_eq!([times(&file), times(&hook)], ["[3,null]", "[7,9]"]);
    // Its folder is watched a moment after the start, and what was written before that wakes nobody.
    soon("a file wakes it", async || {
        fs::write(project.join("page.txt"), "one").unwrap();
        timeout(Duration::from_secs(2), soon("this one", async || told("Read the page.").await)).await.is_ok()
    })
    .await;
    let opens = fs::read_to_string(folder.data().join("mcp.json")).unwrap();
    assert!(opens.contains("a secret of a webhook"));
    core.stop().await;
}

/// The mail of a mochi, and the trigger that reads it.
pub(super) fn a_mailbox(before: &Before, id: &str) -> [String; 2] {
    let [mailbox, trigger] = ["mailbox", "trigger"].map(|kind| format!("agt_{kind}_{:020}", 1));
    let (now, address) = (Time::now().0, "https://gmailmcp.googleapis.com/mcp/v1");
    let server = json!({ "id": "gmail", "name": "Gmail", "enabled": false, "scope": "global", "projectIds": [],
        "transport": "http", "url": address, "oauth": {}, "env": {}, "headers": {}, "envKeys": [], "headerKeys": [],
        "secretEnvKeys": [], "secretHeaderKeys": [] });
    before.keep("mcp:servers", &json!([server]));
    let grant = json!({ "url": address, "resource": address, "issuer": "https://accounts.google.com",
        "tokenEndpoint": "https://oauth2.googleapis.com/token",
        "clients": { "https://accounts.google.com": { "clientId": "boite", "authMethod": "none", "source": "user" } },
        "tokens": { "accessToken": "access-of-0", "refreshToken": "renew-of-0", "expiresAt": now + 60 * MINUTE } });
    fs::write(before.folder.join("mcp-oauth.json"), json!({ "gmail": grant }).to_string()).unwrap();
    let row = json!({ "agentId": id, "provider": "google", "serverId": "gmail", "connector": "Gmail",
        "hasClient": true, "status": "connected", "connectedAt": 1 });
    before.entity("mailbox", &mailbox, row);
    let source = json!({ "kind": "mail", "mailboxId": mailbox, "filter": "all" });
    let reads = json!({ "agentId": id, "name": "Inbox", "prompt": "Read the mail.", "enabled": true,
        "cooldownSeconds": 1, "source": source, "hasSecret": false });
    before.entity("trigger", &trigger, reads);
    [mailbox, trigger]
}

/// A mail that was told there is not told again, and one that waited there is.
#[tokio::test]
async fn a_mailbox_is_read_on_from_where_it_was() {
    let (google, folder) = (Google::open().await, Folder::new());
    google.comes("Told there", json!({ "id": "told" }));
    google.comes("It waited there", json!({ "id": "waited" }));
    let before = Before::in_place(&folder);
    let own = before.thread(1, 900);
    let id = a_mochi(&before, own);
    let ([mailbox, trigger], now) = (a_mailbox(&before, &id), Time::now().0);
    let read = json!({ "since": now - 60 * MINUTE, "checkedAt": now - MINUTE, "fullAt": now - MINUTE, "idleSince": null,
        "seen": { "told": now - MINUTE, "waited": now - MINUTE }, "queues": { trigger.as_str(): ["waited"] },
        "sorted": {} });
    before.keep(&format!("agents:mail-state:{mailbox}"), &read);
    before.left();

    let core = google.core(&folder).await;
    let told =
        async |words: &str| core.messages(own).await.iter().any(|message| words_of(&message.parts).contains(words));
    soon("the mail that waited is told", async || told("It waited there").await).await;
    google.comes("It came here", json!({ "id": "here" }));
    soon("the next one is told", async || told("It came here").await).await;
    google.goes_by().await;
    assert_eq!(google.read(), ["waited", "here"], "each of them once");
    core.stop().await;
}

/// A client that lost its answer asks again, a conversation gets its name, and a project its mark.
#[tokio::test]
async fn what_was_almost_done_is_not_done_twice_and_not_left() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let thread = before.thread(1, 900);
    let named = json!({ "title": "A better name", "needsRefinement": false, "branch": "better" });
    let turn = before.turn(thread, 1, "done", &format!("fix this\n/aside {named}"));
    let newer = "ALTER TABLE threads ADD COLUMN title_state;
        CREATE TABLE turn_requests (thread_id, request_id, fingerprint, turn_id, message_id)";
    before.db.execute_batch(newer).unwrap();
    let vague = json!({ "version": 1, "needsRefinement": true });
    before.set(thread, &format!("title_source = 'prompt', title_state = '{vague}'"));
    let sql = "INSERT INTO turn_requests VALUES (?1, 'once', 'x', ?2, NULL)";
    before.db.execute(sql, [thread.to_string(), turn.to_string()]).unwrap();
    let project = folder.path().join("project");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("Cargo.toml"), "").unwrap();
    before.left();

    let core = Core::start(&folder).await;
    assert_eq!(core.prompt_as("once", thread, "fix this").await.id, turn);
    soon("it is named", async || core.threads().await[0].title == "A better name").await;
    let marked = async || core.call::<projects::List>(Empty {}).await[0].icon.is_some();
    soon("the project has its mark", marked).await;
    core.stop().await;
}

impl Before {
    /// In the trash there since so many days, with the one it was deleted with.
    pub(super) fn deleted(&self, thread: ThreadId, root: ThreadId, days: i64) {
        let gone = params![thread.to_string(), root.to_string(), Time::now().0 - days * DAY];
        self.db.execute("INSERT INTO thread_deletions VALUES (?1, ?2, ?3, 0)", gone).unwrap();
    }
}

/// From the trash, and with a project that was taken off the list. What is watched is watched on.
#[tokio::test]
async fn what_was_put_away_can_come_back() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let path = folder.path().join("gone");
    fs::create_dir(&path).unwrap();
    before.db.execute("UPDATE projects SET path = ?1 WHERE removed_at IS NOT NULL", [path.to_string_lossy()]).unwrap();
    let [away, deleted, helper, old, watches, over, open] =
        [1, 2, 3, 4, 5, 6, 7].map(|number| before.thread(number, 900 - number));
    // Whoever takes a project off the list there archives what was open in it, which older versions did not.
    let removed = "prj_00000000000000000002";
    for (thread, archived) in [(away, 1), (over, 1), (open, 0)] {
        before.set(thread, &format!("project_id = '{removed}', archived = {archived}"));
    }
    before.keep(&format!("removed-project-open:{removed}"), &json!([away]));
    before.set(helper, &format!("parent_thread_id = '{deleted}'"));
    for (number, thread) in (1..).zip([away, deleted, helper, old, watches]) {
        before.turn(thread, number, "done", &format!("words of {number}"));
    }
    for (thread, root, days) in [(deleted, deleted, 1), (helper, deleted, 1), (old, old, 100)] {
        before.deleted(thread, root, days);
    }
    let url = "https://github.com/o/r/pull/7";
    let known = json!({ "head": "a", "passed": [], "conflicting": false, "behind": false, "queued": false,
        "remarksThrough": "2026-01-01T00:00:00Z", "remarkIds": [] });
    // An older version did not say whether it was behind.
    let seen = json!({ "checkedAt": 6, "head": "a", "base": "main", "checks": { "total": 0, "running": 0, "failed": 0 },
        "conflicting": false, "queue": null });
    let watch = json!([{ "url": url, "repository": "o/r", "number": 7, "since": 5, "seen": seen, "memory": known,
        "pending": [] }]);
    before.keep(&format!("pr-watches:{watches}"), &watch);
    before.left();

    let core = Core::start(&folder).await;
    core.ask::<trash::Restore>(json!({ "threadId": deleted })).await;
    for (thread, words) in [(deleted, "words of 2"), (helper, "words of 3")] {
        assert_eq!(core.last_words(thread).await, words);
    }
    all_here(&folder).await;
    let trash = core.call::<trash::Deleted>(Empty {}).await.read().unwrap();
    let words = "SELECT count(*) FROM messages WHERE thread = ?1";
    let words = folder.journal().query_row(words, [old.to_string()], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!((trash.len(), words), (0, 0), "the one from long ago is forgotten, and what was said in it");
    let [listed] = &core.call::<projects::List>(Empty {}).await[..] else { panic!("one project") };
    let project = core.ask::<projects::Add>(json!({ "path": path })).await;
    assert_ne!(listed.id, project.id);
    assert_eq!(project.id.to_string(), removed, "it is the same one again");
    let threads = core.threads().await;
    let find = |id: ThreadId| threads.iter().find(|thread| thread.id == id).unwrap();
    assert_eq!((find(away).archived, &*core.last_words(away).await), (false, "words of 1"));
    assert!(!find(open).archived && core.row(over).await.archived, "each is as it was");
    let [watched] = &find(watches).pull_request_watches[..] else { panic!("one is watched") };
    assert_eq!((&*watched.url, watched.since), (url, Time(5)));
    core.stop().await;
}

/// Those that the other Boite would have found again: they speak to nobody else, and would hold the conversation.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn what_the_boite_before_left_running_ends() {
    use api::terminals::{self, OpenParams, WriteParams};
    let folder = Folder::new();
    let run = folder.path().join("run");
    fs::create_dir(&run).unwrap();
    let env = |name: &'static str, value: &str| (name, value.to_string());
    let place = env("XDG_RUNTIME_DIR", &run.to_string_lossy());
    let own = [place.clone(), env("BOITE_KEEPER", "1"), env("BOITE_KEEPER_IDLE_MS", "1000"), env("SHELL", "/bin/sh")];
    let Some(core) = Core::shipped_with(&folder, own).await else { return };
    let thread_id = core.thread(&folder).await.id;
    let shell = core.call::<terminals::Open>(OpenParams { thread_id, cols: 80, rows: 24, terminal_id: None }).await;
    let file = folder.path().join("pid");
    let line = format!("echo $$ > '{}'; exec sleep 1000\n", file.display());
    core.call::<terminals::Write>(WriteParams { id: shell.id, data: line }).await;
    let pid = || fs::read_to_string(&file).ok().filter(|pid| pid.ends_with('\n')).map(|pid| pid.trim().to_string());
    soon("it runs", async || pid().is_some()).await;
    let process = format!("/proc/{}/cmdline", pid().unwrap());
    let is_there = || fs::read(&process).is_ok_and(|line| line.starts_with(b"sleep"));
    soon("the shell became another", async || is_there()).await;
    core.crash().await;
    assert!(is_there(), "it outlives its core");

    let core = Core::start_with(&folder, [place]).await;
    soon("it ends", async || !is_there()).await;
    core.stop().await;
}

/// Its core waited for the answer, and that one is gone: nobody goes on with it, and what it had to look at waits for the
/// next one. A child that a person brought back stays, though all it was asked is done.
#[tokio::test]
async fn a_pass_that_was_under_way_is_over_and_what_was_brought_back_stays() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let own = before.thread(1, 900);
    let id = a_mochi(&before, own);
    let passes = [("apart-run", 2), ("tidy-run", 3), ("keeper", 4)].map(|(kind, number)| {
        let pass = before.thread(number, 900 - number);
        before.set(pass, &format!("parent_thread_id = '{own}'"));
        let turn = before.turn(pass, number, "stopped", "look at the printer");
        let read = json!({ "key": "turn:2", "text": "The ink is low.", "at": 1, "notBefore": 1, "urgent": true });
        let facts = if kind == "apart-run" { json!([read, { "key": 5 }]) } else { json!([]) };
        before.keep(&format!("agents:{kind}:{pass}"), &json!({ "agentId": id, "facts": facts, "startedAt": 5 }));
        json!({ "turnId": turn, "threadId": pass, "was": "running" })
    });
    before.keep("restart-handoff", &json!({ "at": Time::now(), "turns": passes }));
    let [done, back] = [5, 6].map(|number| {
        let child = before.thread(number, 900 - number);
        before.set(child, &format!("parent_thread_id = '{own}'"));
        let turn = before.turn(child, number, "done", "mend it");
        let sql = "INSERT INTO delegated_agents (thread_id, root_id, profile_id, task) VALUES (?1, ?2, 'x', 'mend it')";
        before.db.execute(sql, [child.to_string(), own.to_string()]).unwrap();
        let sql = "INSERT INTO delegation_messages VALUES (?1, ?2, 'delivered', 5, ?3)";
        let result = format!("result:{turn}");
        let from = json!({ "coreId": "local", "threadId": child, "title": "", "machine": "", "resources": "",
            "status": "idle", "mode": "team" });
        let told = json!({ "id": result, "origin": "result", "from": from, "toTitle": "", "toMachine": "",
            "to": { "coreId": "local", "threadId": own }, "text": "done", "replyTo": null, "createdAt": 5,
            "status": "delivered", "expiresAt": 9_007_199_254_740_991_i64, "error": null, "turnId": turn });
        before.db.execute(sql, params![result, own.to_string(), told.to_string()]).unwrap();
        (child, turn)
    });
    before.keep(&format!("delegation-kept:{}", back.0), &json!(back.1));
    let salon = before.thread(7, 700);
    before.set(salon, "debate_id = 'cnl_00000000000000000001'");
    let council = json!({ "id": "cnl_00000000000000000001", "request": "Is it good?", "parentThreadId": own,
        "salonThreadId": salon, "round": 1, "roundsDone": 1, "status": "done", "members": [], "timeoutMinutes": 30,
        "note": null, "delivered": true, "roundDeadline": 1, "warnings": [], "createdAt": 1, "updatedAt": 1,
        "finishedAt": 1, "version": 7, "internal": { "options": {} } });
    let sql = "INSERT INTO debates VALUES (?1, ?2, ?3, 1)";
    before.db.execute(sql, params!["cnl_00000000000000000001", own.to_string(), council.to_string()]).unwrap();
    before.left();

    let core = Core::start(&folder).await;
    all_here(&folder).await;
    soon("it hears what the pass was told", async || core.was_told(own, "The ink is low.").await == 1).await;
    for pass in passes.iter().map(|cut| cut["threadId"].as_str().unwrap().parse().unwrap()) {
        assert_eq!(super::next::turns(&core, pass).await.len(), 1, "nobody goes on with it");
        assert!(core.row(pass).await.archived);
    }
    soon("the other is put away", async || core.row(done.0).await.archived).await;
    assert!(!core.row(back.0).await.archived, "a person brought it back");
    // What a mochi has others do is on the list of the project, and counts there once it is over.
    assert!(core.row(back.0).await.parent_is_bot && !core.row(own).await.parent_is_bot);
    assert!(core.row(salon).await.parent_is_bot, "it is a child of the mochi that called the council");
    core.stop().await;
}
