//! The core starts in the folder of the Boite before it, and is what that one became.

use super::{ACCOUNT, Before, text};
use crate::{
    ahead::{look, ready},
    core::{Core, Folder, PATIENCE, soon, words as words_of},
    devices::{Browser, hex},
    group::AsItIs,
    turns::pipes,
};
use api::{
    Empty, ThreadId, Time, TurnId, accounts, composer, devices,
    messages::Role,
    mochis, projects, pulls, push, settings, shared, threads,
    turns::{Turn, TurnStatus},
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as BASE64_URL};
use client::Client;
use futures_util::future::join_all;
use ring::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair},
};
use rusqlite::params;
use serde_json::json;
use std::{fs, process::Stdio};
use tokio::{join, process::Command, time::timeout};

pub(super) const MINUTE: i64 = 60_000;

impl Before {
    /// In the folder that the core gets, which that Boite left a minute ago.
    pub(super) fn in_place(folder: &Folder) -> Self {
        let before = Self::at(folder, folder.data());
        before
            .db
            .execute_batch(
                "CREATE TABLE events (id INTEGER PRIMARY KEY, thread_id, ts, type, version, payload);
                 ALTER TABLE thread_deletions ADD COLUMN root_id;
                 ALTER TABLE thread_deletions ADD COLUMN deleted_at;
                 ALTER TABLE thread_deletions ADD COLUMN archived;
                 CREATE INDEX messages_by_thread ON messages (thread_id);
                 CREATE INDEX messages_user_time ON messages (thread_id, created_at DESC) WHERE role = 'user';",
            )
            .unwrap();
        before.ended(MINUTE);
        before
    }

    /// Something happened there last so long ago.
    pub(super) fn ended(&self, ago: i64) {
        let sql = "INSERT INTO events (ts, type, version, payload) VALUES (?1, 'x', 1, '{}')";
        self.db.execute("DELETE FROM events", []).unwrap();
        self.db.execute(sql, [Time::now().0 - ago]).unwrap();
    }

    /// Something that was said and answered, or not yet.
    pub(super) fn turn(&self, thread: ThreadId, number: i64, status: &str, words: &str) -> TurnId {
        self.say(thread, number, "user", &text(words));
        let (id, at) = (format!("trn_{number:020}"), Time::now().0 - MINUTE);
        let sql = "UPDATE turns SET status = ?2, queued_at = ?3, started_at = iif(?2 = 'queued', NULL, ?3),
            finished_at = iif(?2 IN ('queued', 'running'), NULL, ?3) WHERE id = ?1";
        self.db.execute(sql, params![id, status, at]).unwrap();
        id.parse().unwrap()
    }

    /// Lets go of the journal, and gives its bytes.
    pub(super) fn left(self) -> Vec<u8> {
        let journal = self.folder.join("journal.db");
        self.db.close().unwrap();
        fs::read(journal).unwrap()
    }
}

/// What a core says that does not start.
pub(super) async fn refused(folder: &Folder) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_boite"));
    command.args(["core", "--port", "0"]).env("BOITE_DATA_DIR", folder.data()).env("BOITE_TAILNET", "0");
    command.env("HOME", folder.path()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
    let ended = timeout(PATIENCE, command.output()).await.expect("it ends").unwrap();
    assert!(!ended.status.success());
    String::from_utf8(ended.stderr).unwrap()
}

/// How many conversations are on the list without their words.
pub(super) fn to_come(folder: &Folder) -> i64 {
    let sql = "SELECT count(*) FROM documents WHERE id LIKE 'imported:thr%' AND data = '0'";
    folder.journal().query_row(sql, [], |row| row.get(0)).unwrap()
}

pub(super) async fn all_here(folder: &Folder) {
    let sql = "SELECT count(*) FROM documents WHERE id = 'imported'";
    let done = || folder.journal().query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap() == 1;
    soon("all of it comes in", async || done()).await;
}

pub(super) async fn turns(core: &Core, thread_id: ThreadId) -> Vec<Turn> {
    let whole = core.ask::<AsItIs<threads::Get>>(json!({ "threadId": thread_id })).await;
    serde_json::from_value(whole["turns"].clone()).unwrap()
}

/// The prompts of a conversation, once `is_so` of its turns.
pub(super) async fn until(core: &Core, thread: ThreadId, what: &str, is_so: impl Fn(&[Turn]) -> bool) -> Vec<Turn> {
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
    let was = before.turn(cut, 3, "stopped", "what was cut");
    let cuts = json!([{ "turnId": was, "threadId": cut, "was": "running" }]);
    before.keep("restart-handoff", &json!({ "at": Time::now(), "turns": cuts }));
    before.turn(again, 4, "done", "go on");
    let course = json!({ "status": "active", "iterations": 1, "error": null, "prompt": "once more",
        "intervalMs": 60 * MINUTE, "maxIterations": 2, "nextRunAt": Time::now().0 - 1, "history": [] });
    let activity = json!({ "goal": null, "loop": course, "tasks": [], "tasksDismissed": false });
    before.keep(&format!("activity:{again}"), &activity);
    let over = before.turn(stopped, 5, "stopped", "never mind");
    // Sent while the agent worked, and sent as the first prompt of a conversation that does not exist yet.
    let input = |text: &str| {
        json!({ "input": { "text": "", "attachments": [], "queued": [{ "id": text, "text": text, "attachments": [] }],
            "paused": false },
            "draft": { "projectId": "prj_00000000000000000001", "worktree": false },
            "choice": { "providerId": "echo", "accountId": ACCOUNT, "permissionMode": "default", "model": null,
                "effort": null } })
    };
    before.write("inputs", queued, 5, &input("after that"));
    before.write("drafts", "draft", 5, &input("a new one"));
    let old = before.left();
    let starting = folder.data().join("core.starting.json");
    fs::write(&starting, "{}").unwrap();

    let mut core = Core::start(&folder).await;
    assert!(!starting.exists(), "the desktop app waits for nothing any more");
    let done = |count: usize| {
        move |turns: &[Turn]| turns.len() == count && turns.iter().all(|turn| turn.finished_at.is_some())
    };
    let sent = until(&core, queued, "what waited is sent", done(3)).await;
    assert_eq!((sent[1].status, sent[2].status), (TurnStatus::Done, TurnStatus::Done));
    let said = core.messages(queued).await.iter().map(|message| words_of(&message.parts)).collect::<String>();
    assert!(said.find("what waited") < said.find("after that"), "{said}");
    soon("the draft is a conversation", async || core.threads().await.len() == 5).await;
    let resumed = until(&core, cut, "the turn that was cut is taken up", done(2)).await;
    assert_eq!((resumed[0].id, resumed[1].status), (was, TurnStatus::Done));
    assert_eq!((resumed[0].status, &resumed[0].error), (TurnStatus::Stopped, &None), "that is no failure");
    assert!(super::handed::shows(&core, cut, "Resumed after a restart").await);
    let looped = until(&core, again, "the loop goes on", done(2)).await;
    assert_eq!(looped[1].status, TurnStatus::Done);
    let said = core.last_words(again).await;
    assert!(said.trim_end().ends_with("once more"), "{said:?}");
    let [turn] = &turns(&core, stopped).await[..] else { panic!("nobody asked for more") };
    assert_eq!((turn.id, turn.status), (over, TurnStatus::Stopped));

    all_here(&folder).await;
    core.turn(stopped, "and now").await;
    core.stop().await;
    assert!(fs::read(folder.data().join("journal.db")).unwrap() == old, "that Boite finds its journal as it left it");
    let core = Core::start(&folder).await;
    assert_eq!(turns(&core, queued).await.len(), 3, "each of them once");
    assert_eq!(turns(&core, stopped).await.len(), 2, "what was said here stays");
    core.stop().await;
}

#[tokio::test]
async fn what_was_closed_on_purpose_waits_for_a_person() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let thread = before.thread(1, 900);
    before.turn(thread, 1, "running", "what was cut");
    before.keep("auto-continue-stopped", &json!(Time::now()));
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    let [turn] = &turns(&core, thread).await[..] else { panic!("it is not taken up") };
    assert_eq!(turn.status, TurnStatus::Error);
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
    before.keep("agents:limits", &json!({ "paused": true, "backgroundConcurrency": 2 }));
    let agent = |mode: &str, value: &str| json!({ "mode": mode, "value": value });
    let profiles = |mode: &str| {
        json!([{ "id": "work", "name": "Work", "userAgent": agent(mode, "Mozilla/5.0 (X11) Stage/1") },
            { "id": "shop", "name": "Shop", "userAgent": agent("suffix", "Stage/1") }, { "id": "bare", "name": "Bare" }])
    };
    let settings = json!({ "shortAnswers": false, "quotaOrder": [ACCOUNT], "browserProfiles": profiles("suffix") });
    before.keep("settings", &settings);
    let input = json!({ "input": { "text": "half a thought", "attachments": [], "queued": [], "paused": false },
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
    assert_eq!(json!(chosen.browser_profiles), profiles("replace"), "a whole one was read as one in place of its own");
    assert_eq!(core.call::<accounts::List>(Empty {}).await[0].id.to_string(), ACCOUNT);
    let [project] = &core.call::<projects::List>(Empty {}).await[..] else { panic!("one project") };
    assert_eq!(project.auto_remove_worktrees, Some(true), "nothing is held back");
    assert!(core.call::<mochis::Get>(mochis::GetParams::default()).await.limits.paused, "as its person left them");
    let key = composer::Key { section: composer::Section::Drafts, id: "draft".into() };
    assert_eq!(core.call::<composer::Get>(key).await.value.unwrap().input.text, "half a thought");
    core.stop().await;
}

/// Fills a folder with long conversations: the last is the last to come in.
pub(super) fn long(before: &Before, count: i64, words: i64) -> Vec<ThreadId> {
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
pub(super) async fn is_whole(core: &Core, thread: ThreadId, at: usize, words: usize) {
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
    // What is said meanwhile takes the place of nothing that is to come.
    let new = core.thread(&folder).await.id;
    core.ask::<api::turns::Start>(json!({ "threadId": new, "prompt": "said meanwhile" })).await;
    core.crash().await;

    let left = to_come(&folder);
    assert!(left > 0 && left < threads.len() as i64, "{left} are left");
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    for (at, thread) in threads.iter().enumerate() {
        is_whole(&core, *thread, at, WORDS as usize).await;
    }
    assert_eq!(words_of(&core.messages(new).await[0].parts), "said meanwhile");
    core.stop().await;
    assert!(fs::read(folder.data().join("journal.db")).unwrap() == old);
}

/// An interface that connects asks something of all it lists, and says where its person looks.
#[tokio::test]
async fn whoever_opens_a_conversation_waits_for_none_that_is_only_listed() {
    const WORDS: usize = 60;
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let threads = long(&before, 100, WORDS as i64);
    before.left();
    let core = Core::start(&folder).await;
    let (last, others) = threads.split_last().unwrap();

    let opens = async {
        is_whole(&core, *last, others.len(), WORDS).await;
        to_come(&folder)
    };
    let looks = async {
        let written = others.iter().map(ToString::to_string).collect::<Vec<_>>();
        core.ask::<devices::Focus>(json!({ "threadId": others[0], "protectedThreadIds": written })).await;
        to_come(&folder)
    };
    let lists = join_all(others.iter().map(async |thread| {
        let thread = json!({ "threadId": thread });
        join!(core.ask::<shared::List>(thread.clone()), core.ask::<pulls::Badged>(thread))
    }));
    let (opened, looked, listed) = join!(opens, looks, lists);
    assert!(opened > 0, "it came before those that are only listed");
    assert!(looked > 0, "where a person looks is known at once");
    assert!(listed.iter().all(|(shared, badge)| shared.is_empty() && badge.is_none()));
    all_here(&folder).await;
    core.stop().await;
}

/// One that was ready sooner would end as what was left of the last one comes in.
#[tokio::test]
async fn an_agent_is_ready_once_the_words_of_its_conversation_are_here() {
    let folder = Folder::new();
    pipes::install(&folder, "acp");
    let before = Before::in_place(&folder);
    let thread = *long(&before, 40, 60).last().unwrap();
    let account = "INSERT INTO accounts VALUES ('acc_00000000000000000002', 'piper', 'Default', NULL, 'ok', NULL, 1)";
    before.db.execute(account, []).unwrap();
    let agent = "provider_id = 'piper', account_id = 'acc_00000000000000000002'";
    before.set(thread, &format!("{agent}, cwd = '{}'", folder.path().display()));
    before.left();
    let mut core = Core::start(&folder).await;
    core.keep_agents().await;
    look(&core, Some(thread), true).await;
    assert!(to_come(&folder) > 0, "its person was there first");

    all_here(&folder).await;
    ready(&folder, thread).await;
    core.subscribe(thread).await;
    assert_eq!(core.answer(thread, "hello").await, "Fine.");
    core.stop().await;
}

/// Only where `TMPDIR` is a small disk, like a `tmpfs` of 400 MB: nobody's own disk is filled for this.
#[tokio::test]
async fn a_full_disk_makes_the_words_wait() {
    let folder = Folder::new();
    let free = || host::room(folder.path()).unwrap().0;
    if free() > 1 << 30 {
        return;
    }
    let full = folder.path().join("full");
    let fill = || fs::write(&full, vec![0; usize::try_from(free()).unwrap() - (100 << 20)]).unwrap();
    let before = Before::in_place(&folder);
    let threads = long(&before, 40, 60);
    before.left();
    fill();
    assert!(refused(&folder).await.contains("The disk is full"), "the Boite before it can still go on");
    fs::remove_file(&full).unwrap();
    Core::start(&folder).await.crash().await;
    assert!(to_come(&folder) > 0);

    fill();
    let core = Core::start(&folder).await;
    assert_eq!(core.threads().await.len(), threads.len(), "with the list, it serves");
    let last = *threads.last().unwrap();
    let said = core.refused::<api::messages::List>(json!({ "threadId": last })).await.message;
    assert!(said.contains("The disk is full"), "{said}");
    fs::remove_file(&full).unwrap();
    is_whole(&core, last, threads.len() - 1, 60).await;
    all_here(&folder).await;
    core.stop().await;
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
    before.write("inputs", threads[0], 5, &json!({ "input": { "text": "after that" } }));
    before.write("drafts", "draft", 5, &json!({ "input": { "text": "half a thought" } }));
    let mut old = before.left();
    let words = b"words 7 of 1 ";
    let at = old.windows(words.len()).rposition(|there| there == words).unwrap();
    old[at / 4096 * 4096..][..4096].fill(0xff);
    let is_written = |there: &[u8]| there == b"inputsthr_" || there == b"draftsdraf";
    let written = old.chunks_mut(4096).filter(|page| page.windows(10).any(is_written)).collect::<Vec<_>>();
    assert_eq!(written.len(), 2, "the table and its index");
    written.into_iter().for_each(|page| page.fill(0xff));
    fs::write(folder.data().join("journal.db"), &old).unwrap();

    let core = Core::start(&folder).await;
    all_here(&folder).await;
    is_whole(&core, threads[0], 0, 20).await;
    is_whole(&core, threads[2], 2, 20).await;
    let left = core.messages(threads[1]).await;
    assert!((15..20).contains(&left.len()), "{} of 20", left.len());
    assert!(left.iter().all(|message| message.head.role == Role::User));
    core.stop().await;
    let said = super::logged(&folder);
    let stay = ["a draft stays there: ", "what waits to be sent stays there: "].map(|one| said.contains(one));
    assert_eq!(stay, [true, true]);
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
