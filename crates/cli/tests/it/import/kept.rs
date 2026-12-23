//! What else the core before this one had going, or had put away, when this one starts in its folder.

use super::{
    Before,
    next::{MINUTE, all_here},
};
use crate::{
    core::{Core, Folder, soon, words as words_of},
    group::AsItIs,
};
use api::{
    Empty, ThreadId, Time, mochis, projects, questions, settings,
    threads::{self, ThreadParams},
    transcripts, trash,
    workflows::{self, RunStatus},
};
use rusqlite::params;
use serde_json::{Value, json};
use std::{fs, path::Path};

#[cfg(unix)]
use crate::mochis_mail::google::Google;

const DAY: i64 = 24 * 60 * MINUTE;

/// The index of what the old Boite packed, with one conversation.
const PACKED: &str = "
    CREATE TABLE threads (id TEXT PRIMARY KEY, title, project_path, provider, model, created_at, updated_at, deleted_at,
      compacted_at, erased_at, images_erased_at);
    CREATE TABLE sessions (thread_id, id, file, records, first_at);
    CREATE TABLE failures (thread_id, session_id, line, at, kind, tool, text);
    CREATE TABLE blobs (sha256 TEXT PRIMARY KEY, ext);
    CREATE TABLE blob_refs (sha256, thread_id);
    INSERT INTO threads VALUES ('thr_00000000000000000009', 'Long gone', '/here', 'claude', 'opus', 1, 2, 4, 5, NULL, NULL),
      ('thr_00000000000000000008', 'Erased', '/here', 'claude', 'opus', 1, 2, 4, 5, 6, NULL);
    INSERT INTO sessions VALUES ('thr_00000000000000000009', 'one',
      'sessions/thr_00000000000000000009/one.jsonl.zst', 2, 5);
    INSERT INTO failures VALUES ('thr_00000000000000000009', 'one', 2, 6, 'tool', 'Bash', 'no such file');
    INSERT INTO blobs VALUES ('abcd', 'png');
    INSERT INTO blob_refs VALUES ('abcd', 'thr_00000000000000000009');";

#[tokio::test]
async fn a_workflow_goes_on_with_the_step_that_was_cut() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let (parent, child) = (before.thread(1, 900), before.thread(2, 800));
    before.set(child, &format!("parent_thread_id = '{parent}'"));
    super::work::started_a_run(&before, parent, child);
    let cut = before.turn(child, 1, "stopped", "build it");
    let cuts = json!([{ "turnId": cut, "threadId": child, "was": "running" }]);
    before.keep("restart-handoff", &json!({ "at": Time::now(), "turns": cuts }));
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

impl Before {
    /// A mochi whose own conversation this is.
    fn mochi(&self, own: ThreadId) -> String {
        let [id, session] = ["profile", "session"].map(|kind| format!("agt_{kind}_{:020}", 1));
        self.set(own, &format!("agent_session_id = '{session}'"));
        let route = json!({ "providerId": "echo", "accountId": super::ACCOUNT, "model": null, "effort": null,
            "permissionMode": "default" });
        let profile = json!({ "name": "Pixel", "domain": "the printer", "instructions": "Watch it.", "avatar": "",
            "status": "active", "selection": route });
        self.entity("profile", &id, profile);
        self.entity("session", &session, json!({ "agentId": id, "threadId": own }));
        self.keep(&format!("agents:runtime:{id}"), &json!({ "defaultRoute": route, "allowedRoutes": [] }));
        id
    }
}

/// What wakes it is as it was: a time that came while no Boite ran, a file of a project, and a webhook with its secret.
#[tokio::test]
async fn a_mochi_goes_on_with_all_that_wakes_it() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let own = before.thread(1, 900);
    let id = before.mochi(own);
    let [routine, file, hook] =
        [("routine", 1), ("trigger", 1), ("trigger", 2)].map(|(kind, number)| format!("agt_{kind}_{number:020}"));
    let ink = json!({ "agentId": id, "name": "Ink", "prompt": "Look at the ink.", "enabled": true,
        "nextAt": Time::now().0 - 1, "schedule": { "kind": "interval", "everyMinutes": 60 }, "lastTurnId": null,
        "lastScheduledAt": null, "check": null });
    before.entity("routine", &routine, ink);
    let trigger = |own: &str, prompt: &str, source: Value| {
        let value = json!({ "agentId": id, "name": prompt, "prompt": prompt, "enabled": true,
            "cooldownSeconds": 1, "source": source, "hasSecret": source["kind"] == "webhook" });
        before.entity("trigger", own, value);
    };
    let files = json!({ "kind": "file", "projectId": "prj_00000000000000000001", "patterns": ["*.txt"],
        "debounceMs": 50 });
    trigger(&file, "Read the page.", files);
    trigger(&hook, "Somebody rang.", json!({ "kind": "webhook" }));
    let opens = json!({ hook.as_str(): "a secret of a webhook" }).to_string();
    fs::write(folder.data().join("mochi-trigger-secrets.json"), opens).unwrap();
    let mailbox = json!({ "agentId": id, "provider": "google", "serverId": null, "connector": null, "hasClient": false,
        "status": "waiting", "connectedAt": null });
    before.entity("mailbox", &format!("agt_mailbox_{:020}", 1), mailbox);
    let fact = json!({ "key": "turn:1", "text": "The printer was mended.", "at": 1, "notBefore": 1, "urgent": true });
    before.keep(&format!("agents:pending:{id}"), &json!({ "facts": [fact], "events": [] }));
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
    fs::write(project.join("page.txt"), "one").unwrap();
    soon("a file wakes it", async || told("Read the page.").await).await;
    let opens = fs::read_to_string(folder.data().join("mcp.json")).unwrap();
    assert!(opens.contains("a secret of a webhook"));
    core.stop().await;
}

/// A mail that was told there is not told again, and one that waited there is.
#[cfg(unix)]
#[tokio::test]
async fn a_mailbox_is_read_on_from_where_it_was() {
    let (google, folder) = (Google::open().await, Folder::new());
    google.comes("Told there", json!({ "id": "told" }));
    google.comes("It waited there", json!({ "id": "waited" }));
    let before = Before::in_place(&folder);
    let own = before.thread(1, 900);
    let id = before.mochi(own);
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
    fs::write(folder.data().join("mcp-oauth.json"), json!({ "gmail": grant }).to_string()).unwrap();
    let row = json!({ "agentId": id, "provider": "google", "serverId": "gmail", "connector": "Gmail",
        "hasClient": true, "status": "connected", "connectedAt": 1 });
    before.entity("mailbox", &mailbox, row);
    let source = json!({ "kind": "mail", "mailboxId": mailbox, "filter": "all" });
    let reads = json!({ "agentId": id, "name": "Inbox", "prompt": "Read the mail.", "enabled": true,
        "cooldownSeconds": 1, "source": source, "hasSecret": false });
    before.entity("trigger", &trigger, reads);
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

/// From the trash, and with a project that was taken off the list. What is watched is watched on.
#[tokio::test]
async fn what_was_put_away_can_come_back() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let path = folder.path().join("gone");
    fs::create_dir(&path).unwrap();
    before.db.execute("UPDATE projects SET path = ?1 WHERE removed_at IS NOT NULL", [path.to_string_lossy()]).unwrap();
    let [away, deleted, helper, old, watches] = [1, 2, 3, 4, 5].map(|number| before.thread(number, 900 - number));
    before.set(away, "project_id = 'prj_00000000000000000002'");
    before.set(helper, &format!("parent_thread_id = '{deleted}'"));
    for (number, thread) in (1..).zip([away, deleted, helper, old, watches]) {
        before.turn(thread, number, "done", &format!("words of {number}"));
    }
    let more = "ALTER TABLE thread_deletions ADD COLUMN root_id; ALTER TABLE thread_deletions ADD COLUMN deleted_at;
        ALTER TABLE thread_deletions ADD COLUMN archived;";
    before.db.execute_batch(more).unwrap();
    for (thread, root, days) in [(deleted, deleted, 1), (helper, deleted, 1), (old, old, 100)] {
        let gone = params![thread.to_string(), root.to_string(), Time::now().0 - days * DAY];
        before.db.execute("INSERT INTO thread_deletions VALUES (?1, ?2, ?3, 0)", gone).unwrap();
    }
    let url = "https://github.com/o/r/pull/7";
    let known = json!({ "head": "a", "passed": [], "conflicting": false, "behind": false, "queued": false,
        "remarksThrough": "2026-01-01T00:00:00Z", "remarkIds": [] });
    let watch = json!([{ "url": url, "repository": "o/r", "number": 7, "since": 5, "seen": null, "memory": known,
        "pending": [] }]);
    before.keep(&format!("pr-watches:{watches}"), &watch);
    before.left();

    let core = Core::start(&folder).await;
    let trash = async || core.call::<trash::Deleted>(Empty {}).await.read().unwrap();
    let ids = trash().await.iter().map(|gone| gone.thread.id).collect::<Vec<_>>();
    assert_eq!(ids, [deleted], "the one from long ago is forgotten");
    core.ask::<trash::Restore>(json!({ "threadId": deleted })).await;
    for (thread, words) in [(deleted, "words of 2"), (helper, "words of 3")] {
        assert_eq!(core.last_words(thread).await, words);
    }
    all_here(&folder).await;
    let [listed] = &core.call::<projects::List>(Empty {}).await[..] else { panic!("one project") };
    let project = core.ask::<projects::Add>(json!({ "path": path })).await;
    assert_ne!(listed.id, project.id);
    assert_eq!(project.id.to_string(), "prj_00000000000000000002", "it is the same one again");
    let threads = core.threads().await;
    let find = |id: ThreadId| threads.iter().find(|thread| thread.id == id).unwrap();
    assert_eq!((find(away).archived, &*core.last_words(away).await), (false, "words of 1"));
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

/// What the old Boite packed is read here too, and what this one erases of it stays there.
#[tokio::test]
async fn what_was_packed_is_not_copied_and_not_lost() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    before.thread(1, 1);
    let there = folder.data().join("transcripts");
    let gone = "thr_00000000000000000009";
    let (file, image) = (there.join("sessions").join(gone).join("one.jsonl.zst"), there.join("blobs/ab/abcd.png"));
    for file in [&file, &image] {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
    }
    let lines = "{\"k\":\"user\",\"t\":5,\"text\":\"hello\"}\n{\"k\":\"result\",\"t\":6,\"error\":true}\n";
    fs::write(&file, zstd::encode_all(lines.as_bytes(), 3).unwrap()).unwrap();
    fs::write(&image, b"an image").unwrap();
    let index = rusqlite::Connection::open(there.join("index.db")).unwrap();
    index.execute_batch(PACKED).unwrap();
    index.close().unwrap();
    before.keep("settings", &json!({ "transcriptStorage": { "mode": "classic" } }));
    let whole = files(&there);
    drop(before);

    let mut core = Core::start(&folder).await;
    all_here(&folder).await;
    let packed = async || core.ask::<transcripts::List>(json!({})).await.pop();
    soon("what was packed is here", async || packed().await.is_some()).await;
    let one = packed().await.unwrap();
    assert_eq!((one.thread_id.as_str(), one.title.as_str(), one.sessions), (gone, "Long gone", 1));
    assert_eq!((one.records, one.failures, one.deleted_at), (2, 1, Some(Time(4))));
    let wrong = core.ask::<transcripts::Failures>(json!({ "query": "no such" })).await.pop().unwrap();
    assert_eq!((wrong.line, wrong.tool.as_deref()), (2, Some("Bash")));
    let page = core.ask::<transcripts::Open>(json!({ "conversation": gone, "kinds": ["user"] })).await;
    assert_eq!((page.records.len(), &page.records[0].record["text"]), (1, &json!("hello")));
    let here = folder.data().join("packed").join(gone);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let place = |file: &Path| fs::metadata(file).unwrap().ino();
        assert_eq!(place(&here.join("one.jsonl.zst")), place(&file), "it takes its room once");
    }

    // By its age it is due for all of it.
    let policy =
        json!({ "idleCompactDays": null, "deletedCompactDays": null, "deletedEraseDays": 1, "imagesEraseDays": null });
    core.ask::<settings::Set>(json!({ "transcriptStorage": { "mode": "custom", "custom": policy } })).await;
    core.hear::<transcripts::Progress>(|progress| !progress.running).await;
    assert!(!here.exists() && files(&there) == whole);
    core.stop().await;

    let core = Core::start(&folder).await;
    assert!(core.ask::<transcripts::List>(json!({})).await.is_empty(), "what was erased does not come back");
    core.stop().await;
}

/// The files that the Boite before this one has in its folder, and what is in each.
fn files(folder: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = vec![];
    let mut left = vec![folder.to_path_buf()];
    while let Some(folder) = left.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                left.push(path)
            } else if path.is_file() {
                found.push((path.to_string_lossy().into(), fs::read(path).unwrap()))
            }
        }
    }
    found.sort();
    found
}

/// From the Boite of today to this one, and back, where that one is installed.
#[tokio::test]
async fn a_person_can_go_back() {
    let folder = Folder::new();
    let Some(mut core) = Core::shipped(&folder).await else { return };
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "said there").await;
    let whole = async |core: &Core| core.ask::<AsItIs<threads::Get>>(json!({ "threadId": thread })).await;
    // Its test agent repeats all that it was told.
    let last = async |core: &Core| {
        let said = whole(core).await["messages"].as_array().unwrap().last().unwrap()["parts"].clone();
        said.as_array().unwrap().iter().filter_map(|part| part["text"].as_str()).collect::<String>()
    };
    let (token, row, said) = (core.token.clone(), whole(&core).await, last(&core).await);
    assert!(said.contains("said there"), "{said}");
    core.stop().await;
    let old = files(&folder.data());

    let mut core = Core::start(&folder).await;
    assert_eq!(core.token, token);
    let shown = |row: &Value| json!([row["title"], row["accountId"], row["cwd"], row["createdAt"]]);
    assert_eq!(shown(&whole(&core).await), shown(&row));
    assert_eq!(last(&core).await, said);
    core.turn(thread, "said here").await;
    let here = last(&core).await;
    assert!(here.contains("said here"), "{here}");
    all_here(&folder).await;
    core.stop().await;
    let changed = files(&folder.data());
    for (name, bytes) in &old {
        let is_ours = ["core.json", "core.lock", "journal.db-shm", ".log"].iter().any(|end| name.ends_with(end));
        let now = changed.iter().find(|(other, _)| other == name);
        assert!(is_ours || now.is_some_and(|(_, now)| now == bytes), "{name} is not as it was");
    }

    let mut core = Core::shipped(&folder).await.unwrap();
    assert_eq!(last(&core).await, said, "without what was said here");
    core.turn(thread, "said there again").await;
    core.stop().await;
    let core = Core::start(&folder).await;
    assert_eq!(last(&core).await, here, "it went on in both: each keeps its own");
    core.stop().await;
}
