//! The core starts in the folder of the Boite before it, and is what that one became.

use super::{ACCOUNT, Before, text};
use crate::{
    core::{Core, Folder, PATIENCE, soon, words as words_of},
    devices::{Browser, hex},
    group::AsItIs,
};
use api::{
    Empty, ThreadId, Time, TurnId, accounts, composer,
    messages::Role,
    mochis, projects, push, settings, threads, transcripts,
    turns::{Turn, TurnStatus},
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as BASE64_URL};
use client::Client;
use ring::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair},
};
use rusqlite::params;
use serde_json::{Value, json};
use std::{fs, path::Path, process::Stdio};
use tokio::{process::Command, time::timeout};

const MINUTE: i64 = 60_000;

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

impl Before {
    /// In the folder that the core gets, which that Boite left a minute ago.
    fn in_place(folder: &Folder) -> Self {
        let before = Self::at(folder, folder.data());
        before
            .db
            .execute_batch(
                "CREATE TABLE events (id INTEGER PRIMARY KEY, thread_id, ts, type, version, payload);
                 CREATE INDEX messages_by_thread ON messages (thread_id);
                 CREATE INDEX messages_user_time ON messages (thread_id, created_at DESC) WHERE role = 'user';",
            )
            .unwrap();
        before.ended(MINUTE);
        before
    }

    /// Something happened there last so long ago.
    fn ended(&self, ago: i64) {
        let sql = "INSERT INTO events (ts, type, version, payload) VALUES (?1, 'x', 1, '{}')";
        self.db.execute("DELETE FROM events", []).unwrap();
        self.db.execute(sql, [Time::now().0 - ago]).unwrap();
    }

    /// Something that was said and answered, or not yet.
    fn turn(&self, thread: ThreadId, number: i64, status: &str, words: &str) -> TurnId {
        self.say(thread, number, "user", &text(words));
        let (id, at) = (format!("trn_{number:020}"), Time::now().0 - MINUTE);
        let sql = "UPDATE turns SET status = ?2, queued_at = ?3, started_at = iif(?2 = 'queued', NULL, ?3),
            finished_at = iif(?2 IN ('queued', 'running'), NULL, ?3) WHERE id = ?1";
        self.db.execute(sql, params![id, status, at]).unwrap();
        id.parse().unwrap()
    }

    /// Lets go of the journal, and gives its bytes.
    fn left(self) -> Vec<u8> {
        let journal = self.folder.join("journal.db");
        self.db.close().unwrap();
        fs::read(journal).unwrap()
    }
}

/// What a core says that does not start.
async fn refused(folder: &Folder) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_boite"));
    command.args(["core", "--port", "0"]).env("BOITE_DATA_DIR", folder.data()).env("BOITE_TAILNET", "0");
    command.env("HOME", folder.path()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
    let ended = timeout(PATIENCE, command.output()).await.expect("it ends").unwrap();
    assert!(!ended.status.success());
    String::from_utf8(ended.stderr).unwrap()
}

/// How many conversations are on the list without their words.
fn to_come(folder: &Folder) -> i64 {
    let sql = "SELECT count(*) FROM documents WHERE id LIKE 'imported:thr%' AND data = '0'";
    folder.journal().query_row(sql, [], |row| row.get(0)).unwrap()
}

async fn all_here(folder: &Folder) {
    let sql = "SELECT count(*) FROM documents WHERE id = 'imported'";
    let done = || folder.journal().query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap() == 1;
    soon("all of it comes in", async || done()).await;
}

async fn turns(core: &Core, thread_id: ThreadId) -> Vec<Turn> {
    let whole = core.ask::<AsItIs<threads::Get>>(json!({ "threadId": thread_id })).await;
    serde_json::from_value(whole["turns"].clone()).unwrap()
}

/// The prompts of a conversation, once `is_so` of its turns.
async fn until(core: &Core, thread: ThreadId, what: &str, is_so: impl Fn(&[Turn]) -> bool) -> Vec<Turn> {
    soon(what, async || is_so(&turns(core, thread).await)).await;
    turns(core, thread).await
}

#[tokio::test]
async fn what_was_under_way_goes_on() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let [queued, cut, again, stopped] = [1, 2, 3, 4].map(|number| before.thread(number, 900 - number));
    before.turn(queued, 1, "done", "first");
    before.turn(queued, 2, "queued", "what waited");
    let was = before.turn(cut, 3, "interrupted", "what was cut");
    let cuts = json!([{ "turnId": was, "threadId": cut, "was": "running" }]);
    before.keep("restart-handoff", &json!({ "at": Time::now(), "turns": cuts }));
    before.turn(again, 4, "done", "go on");
    let course = json!({ "status": "active", "iterations": 1, "error": null, "prompt": "once more",
        "intervalMs": 60 * MINUTE, "maxIterations": 2, "nextRunAt": Time::now().0 - 1, "history": [] });
    let activity = json!({ "goal": null, "loop": course, "tasks": [], "tasksDismissed": false });
    before.keep(&format!("activity:{again}"), &activity);
    let over = before.turn(stopped, 5, "stopped", "never mind");
    let old = before.left();

    let mut core = Core::start(&folder).await;
    let done = |count: usize| {
        move |turns: &[Turn]| turns.len() == count && turns.iter().all(|turn| turn.finished_at.is_some())
    };
    let sent = until(&core, queued, "what waited is sent", done(2)).await;
    assert_eq!(sent[1].status, TurnStatus::Done);
    assert!(core.last_words(queued).await.ends_with("what waited\n"));
    let resumed = until(&core, cut, "the turn that was cut is taken up", done(2)).await;
    assert_eq!((resumed[0].id, resumed[1].status), (was, TurnStatus::Done));
    let looped = until(&core, again, "the loop goes on", done(2)).await;
    assert_eq!(looped[1].status, TurnStatus::Done);
    assert!(core.last_words(again).await.ends_with("once more\n"));
    let [turn] = &turns(&core, stopped).await[..] else { panic!("nobody asked for more") };
    assert_eq!((turn.id, turn.status), (over, TurnStatus::Stopped));

    all_here(&folder).await;
    core.turn(stopped, "and now").await;
    core.stop().await;
    assert!(fs::read(folder.data().join("journal.db")).unwrap() == old, "that Boite finds its journal as it left it");
    let core = Core::start(&folder).await;
    assert_eq!(turns(&core, queued).await.len(), 2, "each of them once");
    assert_eq!(turns(&core, stopped).await.len(), 2, "what was said here stays");
    core.stop().await;
}

#[tokio::test]
async fn after_a_long_absence_a_person_says_what_goes_on() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let thread = before.thread(1, 900);
    before.turn(thread, 1, "queued", "what waited");
    let day = 24 * 60 * MINUTE;
    before.db.execute("UPDATE turns SET queued_at = queued_at - ?1", [day]).unwrap();
    before.ended(day);
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    let [turn] = &turns(&core, thread).await[..] else { panic!("one turn") };
    assert_eq!((turn.status, turn.queue_hold.is_some()), (TurnStatus::Queued, true));
    core.stop().await;
}

#[tokio::test]
async fn the_machine_is_the_one_that_it_was() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    before.thread(1, 900);
    let session = "ses_00000000000000000001";
    let sql = "INSERT INTO sessions VALUES (?1, ?2, 'Phone', '1', 1, 2, 'device')";
    before.db.execute(sql, params![session, hex("a token of a phone".as_bytes())]).unwrap();
    let made = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new()).unwrap();
    let (private, public) = (&made.as_ref()[36..68], &made.as_ref()[73..]);
    let public = BASE64_URL.encode(public);
    before.keep("web-push.keys", &json!({ "publicKey": public, "privateKey": BASE64_URL.encode(private) }));
    before.keep("web-push.subscriptions", &json!({ session: Browser::new().subscription() }));
    before.keep("settings", &json!({ "shortAnswers": false, "quotaOrder": [ACCOUNT] }));
    let queue = json!([{ "id": "waits", "text": "later", "attachments": [] }]);
    let input = json!({ "input": { "text": "half a thought", "attachments": [], "queued": queue, "paused": false },
        "draft": { "projectId": "prj_00000000000000000001", "worktree": false } });
    before.write("drafts", "draft", 5, &input);
    before.left();
    let record = json!({ "host": "127.0.0.1", "port": 1, "token": "t".repeat(43), "version": "2.0.0", "pid": 1,
        "startedAt": 1 });
    fs::write(folder.data().join("core.json"), record.to_string()).unwrap();

    let core = Core::start(&folder).await;
    assert_eq!(core.token, "t".repeat(43), "the app and the scripts of this machine still open it");
    let (phone, ..) = Client::connect(&core.url, "a token of a phone", "phone").await.unwrap();
    let status = phone.call::<push::Status>(&Empty {}).await.unwrap();
    assert_eq!((status.subscribed, status.public_key), (true, public), "what its browser subscribed to");
    let chosen = core.call::<settings::Get>(Empty {}).await;
    assert_eq!(json!([chosen.short_answers, chosen.quota_order]), json!([false, [ACCOUNT]]));
    assert_eq!(core.call::<accounts::List>(Empty {}).await[0].id.to_string(), ACCOUNT);
    let [project] = &core.call::<projects::List>(Empty {}).await[..] else { panic!("one project") };
    assert_eq!(project.auto_remove_worktrees, None, "nothing is held back");
    assert!(!core.call::<mochis::Get>(mochis::GetParams::default()).await.limits.paused);
    let key = composer::Key { section: composer::Section::Drafts, id: "draft".into() };
    let input = core.call::<composer::Get>(key).await.value.unwrap().input;
    assert_eq!((&*input.text, input.paused), ("half a thought", false));
    core.stop().await;
}

/// Fills a folder with long conversations: the last is the last to come in.
fn long(before: &Before, count: i64, words: i64) -> Vec<ThreadId> {
    before.db.execute_batch("BEGIN").unwrap();
    let threads = (0..count).map(|at| {
        let thread = before.thread(at + 1, 1_000_000 - at);
        for said in 0..words {
            before.turn(thread, 1 + at * words + said, "done", &format!("words {said} of {at} {}", "x".repeat(2000)));
        }
        thread
    });
    let threads = threads.collect();
    before.db.execute_batch("COMMIT").unwrap();
    threads
}

/// Whether a conversation has each of its messages once, in their order.
async fn is_whole(core: &Core, thread: ThreadId, at: usize, words: usize) {
    let said = core.messages(thread).await;
    let said = said.iter().map(|message| words_of(&message.parts)).collect::<Vec<_>>();
    let heads = said.iter().map(|said| said.split(" x").next().unwrap().to_string()).collect::<Vec<_>>();
    let expected = (0..words).map(|word| format!("words {word} of {at}")).collect::<Vec<_>>();
    assert_eq!(heads, expected);
}

#[tokio::test]
async fn a_start_that_is_cut_goes_on_with_what_is_left() {
    const WORDS: i64 = 60;
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let threads = long(&before, 40, WORDS);
    let old = before.left();

    let core = Core::start(&folder).await;
    let last = *threads.last().unwrap();
    is_whole(&core, last, threads.len() - 1, WORDS as usize).await;
    assert!(to_come(&folder) > 0, "it came before the others, for whoever asked");
    assert_eq!(core.threads().await.len(), threads.len(), "all of them are on the list");
    core.crash().await;

    let left = to_come(&folder);
    assert!(left > 0 && left < threads.len() as i64, "{left} are left");
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    for (at, thread) in threads.iter().enumerate() {
        is_whole(&core, *thread, at, WORDS as usize).await;
    }
    core.stop().await;
    assert!(fs::read(folder.data().join("journal.db")).unwrap() == old);
}

#[tokio::test]
async fn a_journal_that_cannot_be_read_is_not_taken_for_an_empty_one() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let thread = before.thread(1, 900);
    before.turn(thread, 1, "done", "said long ago");
    before.db.execute_batch("PRAGMA user_version = 26").unwrap();
    assert!(refused(&folder).await.contains("too old for this one (26). Update that one first."));
    // One of a later Boite is read as far as this one knows it.
    before.db.execute_batch("PRAGMA user_version = 99; ALTER TABLE threads ADD COLUMN later").unwrap();
    let journal = folder.data().join("journal.db");
    let old = before.left();
    fs::write(&journal, "this is no journal, though it has the name of one".repeat(100)).unwrap();
    assert!(refused(&folder).await.contains("journal.db cannot be read"));

    fs::write(&journal, &old).unwrap();
    let core = Core::start(&folder).await;
    assert_eq!(core.last_words(thread).await, "said long ago");
    core.stop().await;
    // By now the person has all of it here.
    fs::remove_file(&journal).unwrap();
    fs::write(&journal, "gone bad").unwrap();
    let core = Core::start(&folder).await;
    assert_eq!(core.last_words(thread).await, "said long ago");
    core.stop().await;
    fs::remove_file(&journal).unwrap();
    let core = Core::start(&folder).await;
    assert_eq!(core.last_words(thread).await, "said long ago", "it needs the old journal no more");
    core.stop().await;
}

#[tokio::test]
async fn a_damaged_page_takes_only_what_was_on_it() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let threads = long(&before, 3, 20);
    let mut old = before.left();
    let words = b"words 7 of 1 ";
    let at = old.windows(words.len()).rposition(|there| there == words).unwrap();
    let page = at / 4096 * 4096;
    old[page..page + 4096].fill(0xff);
    fs::write(folder.data().join("journal.db"), &old).unwrap();

    let core = Core::start(&folder).await;
    all_here(&folder).await;
    is_whole(&core, threads[0], 0, 20).await;
    is_whole(&core, threads[2], 2, 20).await;
    let left = core.messages(threads[1]).await;
    assert!((15..20).contains(&left.len()), "{} of 20", left.len());
    assert!(left.iter().all(|message| message.head.role == Role::User));
    core.stop().await;
}

#[tokio::test]
async fn two_cores_are_never_in_one_folder() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    before.thread(1, 900);
    before.left();
    let core = Core::start(&folder).await;
    assert!(refused(&folder).await.contains("another core is already running"));
    core.stop().await;

    let Some(shipped) = Core::shipped(&Folder::new()).await else { return };
    shipped.stop().await;
    let folder = Folder::new();
    let shipped = Core::shipped(&folder).await.unwrap();
    assert!(refused(&folder).await.contains("another core is already running"));
    shipped.stop().await;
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
            } else {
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
