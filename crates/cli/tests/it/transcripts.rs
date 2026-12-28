//! What becomes of the files that agents keep of old conversations.

use crate::{
    claude::{scene, start, told},
    commands::boite,
    core::{Core, Folder, PIXEL, commands, soon},
    outside::{claude, codex, write},
    stage::Say,
    threads::purged,
};
use api::{
    ThreadId,
    accounts::{self, Account},
    imports::Run,
    projects, settings, threads,
    transcripts::{CompactUnlinked, Failures, List, Open, Preview, Progress, Record},
    turns::TurnStatus,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

const MONTH: i64 = 31 * 24 * 60 * 60 * 1000;

/// Has the person choose, and waits until what is due is done.
async fn choose(core: &mut Core, storage: Value) -> Progress {
    core.ask::<settings::Set>(json!({ "transcriptStorage": storage })).await;
    over(core).await
}

async fn over(core: &mut Core) -> Progress {
    let done = core.hear::<Progress>(|progress| !progress.running).await;
    assert_eq!(done.last_error, None);
    done
}

fn unpacked(pack: &Path) -> String {
    String::from_utf8(zstd::decode_all(fs::File::open(pack).unwrap()).unwrap()).unwrap()
}

/// Where Claude Code keeps what it had in a folder, beside the login in `home`.
fn project_home(home: impl AsRef<Path>, project: &Path) -> PathBuf {
    let name = project.to_string_lossy().replace(|letter: char| !letter.is_ascii_alphanumeric(), "-");
    home.as_ref().join("projects").join(name)
}

/// Where Claude Code keeps its files of an account that Boite made, one for each of `sessions`, and the conversation
/// that goes on from it. One that is `loose` has none.
async fn kept(folder: &Folder, core: &Core, sessions: &[&'static str]) -> (PathBuf, HashMap<&'static str, ThreadId>) {
    let account = core.ask::<accounts::Add>(json!({ "providerId": "claude", "label": "mine" })).await;
    kept_by(&account, folder, core, sessions).await
}

/// The same of any account.
async fn kept_by(
    account: &Account,
    folder: &Folder,
    core: &Core,
    sessions: &[&'static str],
) -> (PathBuf, HashMap<&'static str, ThreadId>) {
    let path = folder.path().join("project");
    let project = core.ask::<projects::Add>(json!({ "path": path })).await.id;
    let home = account.isolation_dir.as_ref().map_or_else(|| folder.home().join(".claude"), PathBuf::from);
    let (cwd, home) = (path.to_string_lossy().into_owned(), project_home(home, &path));
    let mut of = HashMap::new();
    for session in sessions {
        write(&home.join(format!("{session}.jsonl")), &claude(&cwd));
        if *session != "loose" {
            let asked = json!({ "projectId": project, "accountId": account.id, "sessionId": session });
            of.insert(*session, core.ask::<Run>(asked).await.read().unwrap().id);
        }
    }
    (home, of)
}

#[tokio::test]
async fn old_ones_are_packed_and_erased_as_the_person_chose() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (home, of) = kept(&folder, &core, &["idle", "gone", "shared", "copy", "linked", "loose"]).await;
    let file = |session: &str| home.join(format!("{session}.jsonl"));
    write(&home.join("idle/subagents/agent-1.jsonl"), &[json!({ "beside": true })]);
    let whole = fs::read_to_string(file("idle")).unwrap();
    // Two conversations go on from the same file, one of which had its own before. Another is one of the person's own.
    let journal = folder.journal();
    let rename = "UPDATE threads SET data = json_set(data, '$.sessionId', 'shared') WHERE id = ?1";
    journal.execute(rename, [of["copy"].to_string()]).unwrap();
    // One that ended in an error is as old as the others.
    let ended = "UPDATE threads SET data = json_set(data, '$.status', 'error') WHERE id = ?1";
    journal.execute(ended, [of["idle"].to_string()]).unwrap();
    let own = folder.path().join("own.jsonl");
    fs::rename(file("linked"), &own).unwrap();
    // Windows lets only some people do this.
    let _ = host::link_file(&own, &file("linked"));
    core.ask::<threads::Remove>(json!({ "threadId": of["gone"] })).await;
    journal.execute("UPDATE trash SET at = at - ?1", [MONTH]).unwrap();

    let storage =
        json!({ "idleCompactDays": 30, "deletedCompactDays": 30, "deletedEraseDays": null, "imagesEraseDays": null });
    let forecast = core.ask::<Preview>(json!({ "policy": storage })).await;
    assert_eq!((forecast.compact.threads, forecast.erase.threads, forecast.unlinked.sessions), (3, 0, 1));
    assert!(forecast.kept_ratio.unwrap() < 0.1 && forecast.freed_bytes > whole.len() as u64);
    assert!(file("idle").exists() && file("gone").exists(), "a look changes nothing");

    let done = choose(&mut core, json!({ "mode": "storage" })).await;
    assert_eq!((done.compacted, done.erased), (3, 0));
    let packed = folder.data().join("packed");
    let (idle, gone) = (packed.join(of["idle"].to_string()), packed.join(of["gone"].to_string()));
    assert_eq!(unpacked(&idle.join("idle/idle.jsonl.zst")), whole);
    assert!(idle.join("idle/idle/subagents/agent-1.jsonl.zst").exists() && !home.join("idle").exists());
    assert!(!file("idle").exists() && !file("gone").exists());
    assert!(file("shared").exists() && file("loose").exists() && own.exists());
    assert!(packed.join(of["copy"].to_string()).join("copy/copy.jsonl.zst").exists() && !file("copy").exists());
    assert!(unpacked(&gone.join("journal.jsonl.zst")).contains("List the files"));
    let left = journal.query_row("SELECT count(*) FROM trash", [], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!((left, core.messages(of["idle"]).await.len()), (0, 3), "one leaves the app, the other stays whole");
    for (one, goes_on_from) in [("idle", None), ("copy", Some("shared"))] {
        let session = "SELECT data ->> 'sessionId' FROM threads WHERE id = ?1";
        let session = journal.query_row(session, [of[one].to_string()], |row| row.get::<_, Option<String>>(0)).unwrap();
        assert_eq!(session.as_deref(), goes_on_from);
    }

    let custom =
        json!({ "idleCompactDays": null, "deletedCompactDays": null, "deletedEraseDays": 30, "imagesEraseDays": null });
    let done = choose(&mut core, json!({ "mode": "custom", "custom": custom })).await;
    assert_eq!((done.compacted, done.erased, gone.exists(), idle.exists()), (0, 1, false, true));

    for wrong in [json!({}), json!({ "days": -1 })] {
        let refusal = core.refused::<CompactUnlinked>(wrong).await;
        assert_eq!(refusal.data.unwrap()["field"], "days", "{}", refusal.message);
    }
    core.ask::<CompactUnlinked>(json!({ "days": 0 })).await;
    assert_eq!(over(&mut core).await.compacted, 1);
    assert!(packed.join("session-loose/loose/loose.jsonl.zst").exists() && !file("loose").exists());
    assert!(file("shared").exists() && own.exists());
    core.stop().await;
}

/// In the folders of the person's own logins too, for only they know whether they still go back to one in a terminal.
#[tokio::test]
async fn what_no_conversation_uses_is_packed_by_itself_if_the_person_says_so() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (home, _) = kept(&folder, &core, &["named", "loose"]).await;
    let path = folder.path().join("project");
    let project = core.ask::<projects::Add>(json!({ "path": path })).await.id;
    let own = async |provider: &str, label: &str| {
        let asked = json!({ "providerId": provider, "label": label, "useDefaultLocation": true });
        core.ask::<accounts::Add>(asked).await.id
    };
    // Two accounts of the same login: what one of them has a conversation in is no loose end of the other.
    let (one, _, _) = (own("claude", "one").await, own("claude", "other").await, own("codex", "one").await);
    let cwd = path.to_string_lossy();
    let projects = project_home(folder.home().join(".claude"), &path);
    let [taken, left, recent] = ["taken", "left", "recent"].map(|name| projects.join(format!("{name}.jsonl")));
    let day = folder.path().join("home/.codex/sessions/2026/09/11");
    let codexes = [("x-1", json!("cli")), ("x-2", spawned("x-1")), ("x-3", spawned("taken")), ("x-4", spawned("x-3"))];
    let [alone, child, helper, below] = codexes.map(|(session, source)| {
        let file = day.join(format!("rollout-2026-09-11T08-00-00-{session}.jsonl"));
        write(&file, &codex(&cwd, session, source));
        file
    });
    for file in [&taken, &left, &recent] {
        write(file, &claude(&cwd));
    }
    core.ask::<Run>(json!({ "projectId": project, "accountId": one, "sessionId": "taken" })).await;
    let (named, loose) = (home.join("named.jsonl"), home.join("loose.jsonl"));
    let long_ago = SystemTime::now() - Duration::from_secs(8 * 24 * 60 * 60);
    // Codex packs the old ones itself.
    let old = day.join("rollout-2026-09-11T08-00-00-x-5.jsonl.zst");
    write(&old, &codex(&cwd, "x-5", spawned("taken")));
    fs::write(&old, zstd::encode_all(&*fs::read(&old).unwrap(), 3).unwrap()).unwrap();
    for file in [&named, &loose, &taken, &left, &alone, &child, &helper, &below, &old] {
        fs::File::options().append(true).open(file).unwrap().set_modified(long_ago).unwrap();
    }

    assert_eq!(choose(&mut core, json!({ "mode": "classic" })).await.compacted, 0, "nobody said so");
    let done = choose(&mut core, json!({ "mode": "classic", "unlinked": true })).await;
    assert_eq!((done.compacted, done.erased), (3, 0), "one that another began goes with it");
    assert!([&loose, &left, &alone, &child].iter().all(|file| !file.exists()));
    assert!([&named, &taken, &recent, &helper, &below, &old].iter().all(|file| file.exists()));
    let packed = folder.data().join("packed");
    assert!(unpacked(&packed.join("session-left/left/left.jsonl.zst")).contains("List the files"));
    let forecast = core.ask::<Preview>(json!({ "policy": settings::TranscriptPolicy::default() })).await;
    assert_eq!(forecast.unlinked.sessions, 1, "the one that is not old yet");
    core.stop().await;
}

/// Nobody but the person knows what they still do in a terminal, so what a program has open stays, and what one waits in.
#[tokio::test]
async fn what_somebody_uses_is_never_packed() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let usual = json!({ "providerId": "claude", "label": "usual", "useDefaultLocation": true });
    core.ask::<accounts::Add>(usual).await;
    let path = folder.path().join("project");
    let home = folder.home().join(".claude");
    let [open, waits, left] = ["open", "waits", "left"].map(|name| {
        let file = project_home(&home, &path).join(format!("{name}.jsonl"));
        write(&file, &claude(&path.to_string_lossy()));
        let long_ago = SystemTime::now() - Duration::from_secs(8 * 24 * 60 * 60);
        fs::File::options().append(true).open(&file).unwrap().set_modified(long_ago).unwrap();
        file
    });
    let program = home.join("sessions/4321.json");
    write(&program, &[json!({ "pid": 4321, "sessionId": "waits" })]);
    let held = fs::File::open(&open).unwrap();

    choose(&mut core, json!({ "mode": "classic" })).await;
    let forecast = core.ask::<Preview>(json!({ "policy": settings::TranscriptPolicy::default() })).await;
    assert_eq!((forecast.unlinked.sessions, forecast.automatic.sessions), (0, 3), "it says what it would take");
    assert!(forecast.automatic.freed_bytes > 0);
    let done = choose(&mut core, json!({ "mode": "classic", "unlinked": true })).await;
    assert_eq!(done.compacted, 1);
    assert_eq!([&open, &waits, &left].map(|file| file.exists()), [true, true, false]);

    // A program that opens it for each line, as Claude Code does, and never makes it anew.
    let (stop, stopped) = std::sync::mpsc::channel::<()>();
    let (begins, begun) = tokio::sync::oneshot::channel::<()>();
    let written = open.clone();
    let writer = std::thread::spawn(move || {
        use std::io::Write;
        let (mut lines, mut begins) = (String::new(), Some(begins));
        while stopped.try_recv().is_err() {
            let line = format!("{{\"line\":{}}}\n", lines.len());
            match fs::File::options().append(true).open(&written) {
                Ok(mut file) => file.write_all(line.as_bytes()).unwrap(),
                // Windows gives it to nobody else in the moment in which the core asks whether it is open.
                Err(_) if written.exists() => continue,
                Err(gone) => panic!("{gone}"),
            }
            lines += &line;
            // The core is asked from here on.
            begins.take().into_iter().for_each(|begins| begins.send(()).unwrap());
        }
        lines
    });
    begun.await.unwrap();
    drop(held);
    core.ask::<CompactUnlinked>(json!({ "days": 0 })).await;
    let done = over(&mut core).await;
    stop.send(()).unwrap();
    let lines = writer.join().unwrap();
    assert_eq!(done.compacted, 0);
    assert!(!lines.is_empty() && fs::read_to_string(&open).unwrap().ends_with(&lines), "all of it is there");

    fs::remove_file(program).unwrap();
    // Nobody uses them any more, but for a child of another test that has all that is open here until it is a program.
    let mut packed = 0;
    while packed < 2 {
        core.ask::<CompactUnlinked>(json!({ "days": 0 })).await;
        packed += over(&mut core).await.compacted;
    }
    assert!(unpacked(&folder.data().join("packed/session-open/open/open.jsonl.zst")).ends_with(&lines));
    core.stop().await;
}

/// How a Codex says that another began it.
fn spawned(parent: &str) -> Value {
    json!({ "subagent": { "thread_spawn": { "parent_thread_id": parent, "depth": 1 } } })
}

/// Until the person chooses to keep them, and never what another conversation needs or a file of the person's own.
#[tokio::test]
async fn what_an_agent_kept_goes_with_a_conversation_that_is_gone() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let (home, of) = kept(&folder, &core, &["now", "before", "away", "shared", "loose"]).await;
    let file = |session: &str| home.join(format!("{session}.jsonl"));
    write(&home.join("before/subagents/agent-1.jsonl"), &[json!({ "beside": true })]);
    let journal = folder.journal();
    // It began in one session, a turn of it can go back to another that is the start of a copy, and it is in a third.
    let turns = "UPDATE turns SET data = json_set(data, '$.threadId', ?1) WHERE thread = ?2";
    journal.execute(turns, [of["now"].to_string(), of["before"].to_string()]).unwrap();
    let back = r#"UPDATE turns SET data = json_set(data, '$.checkpoint', json('{"sessionId":"shared","entry":"u1"}'))
        WHERE thread = ?1"#;
    journal.execute(back, [of["now"].to_string()]).unwrap();
    let gone = "UPDATE threads SET data = json_remove(data, '$.sessionId') WHERE id = ?1";
    journal.execute(gone, [of["before"].to_string()]).unwrap();
    // It can come back to one that it left with another account.
    let [now, away] = ["now", "away"].map(|session| of[session].to_string());
    let left = "INSERT INTO documents (id, data) SELECT 'left/' || ?1, json_object('since', 1, 'saved',
        json_object(data ->> 'accountId', json_object('provider', 'claude', 'session', 'away', 'generation', 0,
        'cwd', data ->> 'cwd'))) FROM threads WHERE id = ?1";
    journal.execute(left, [&now]).unwrap();
    journal.execute(gone, [&away]).unwrap();
    let unnamed = "UPDATE turns SET data = json_remove(data, '$.execution.sessionId') WHERE thread = ?1";
    journal.execute(unnamed, [&away]).unwrap();

    let all = ["now", "before", "away", "shared", "loose"];
    core.ask::<threads::Remove>(json!({ "threadId": of["now"] })).await;
    core.ask::<settings::Set>(json!({ "threadDeletionRetentionDays": 30 })).await;
    assert!(all.iter().all(|session| file(session).exists()), "it may come back");
    journal.execute("UPDATE trash SET at = at - ?1", [MONTH]).unwrap();
    core.ask::<settings::Set>(json!({ "threadDeletionRetentionDays": 29 })).await;
    purged(&folder).await;
    // A core does not end before its work on the disk is done.
    core.stop().await;
    assert_eq!(all.map(|session| file(session).exists()), [false, false, false, true, true]);
    assert!(!home.join("before").exists());
}

/// The person may have the same in a terminal, where nothing tells this core.
#[tokio::test]
async fn beside_the_usual_login_only_what_the_person_chose_takes_files() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let usual = json!({ "providerId": "claude", "label": "usual", "useDefaultLocation": true });
    let [account, same] = [core.ask::<accounts::Add>(usual.clone()).await, core.ask::<accounts::Add>(usual).await];
    let all = ["before", "idle", "used", "gone", "shared", "copy", "loose"];
    let (home, of) = kept_by(&account, &folder, &core, &all).await;
    let file = |session: &str| home.join(format!("{session}.jsonl"));
    for session in ["idle", "shared"] {
        let long_ago = SystemTime::now() - Duration::from_millis(MONTH as u64);
        fs::File::options().append(true).open(file(session)).unwrap().set_modified(long_ago).unwrap();
    }
    // Two conversations go on from the same file, each with an account of its own.
    let journal = folder.journal();
    let rename = "UPDATE threads SET data = json_set(data, '$.sessionId', 'shared', '$.accountId', ?1) WHERE id = ?2";
    journal.execute(rename, [same.id.to_string(), of["copy"].to_string()]).unwrap();
    let delete = async |core: &Core, session: &str| {
        core.ask::<threads::Remove>(json!({ "threadId": of[session] })).await;
        journal.execute("UPDATE trash SET at = at - ?1", [MONTH]).unwrap();
    };

    delete(&core, "before").await;
    core.ask::<settings::Set>(json!({ "threadDeletionRetentionDays": 29 })).await;
    purged(&folder).await;
    // A core does not end before its work on the disk is done.
    core.stop().await;
    assert_eq!(all.map(|session| file(session).exists()), [true; 7], "nobody chose yet");

    core = Core::start(&folder).await;
    delete(&core, "gone").await;
    let storage =
        json!({ "idleCompactDays": 30, "deletedCompactDays": 30, "deletedEraseDays": null, "imagesEraseDays": null });
    let forecast = core.ask::<Preview>(json!({ "policy": storage })).await;
    assert_eq!((forecast.compact.threads, forecast.unlinked.sessions), (2, 0));
    assert_eq!(choose(&mut core, json!({ "mode": "storage" })).await.compacted, 2);
    core.ask::<CompactUnlinked>(json!({ "days": 0 })).await;
    assert_eq!(over(&mut core).await.compacted, 0);
    let left = all.map(|session| file(session).exists());
    assert_eq!(left, [true, false, true, false, true, true, true]);
    let pack = folder.data().join("packed").join(of["idle"].to_string()).join("idle/idle.jsonl.zst");
    assert!(unpacked(&pack).contains("List the files"));
    core.stop().await;
}

/// Codex packs some files itself, puts others in another folder, and has one for each agent that another one started.
#[tokio::test]
async fn all_that_codex_kept_of_a_conversation_is_packed_with_it() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let path = folder.path().join("project");
    let project = core.ask::<projects::Add>(json!({ "path": path })).await.id;
    let account = core.ask::<accounts::Add>(json!({ "providerId": "codex", "label": "mine" })).await;
    let (cwd, home) = (path.to_string_lossy().into_owned(), PathBuf::from(account.isolation_dir.unwrap()));
    let (day, next) = (home.join("sessions/2026/09/11"), home.join("sessions/2026/09/12"));
    let file = |folder: &Path, session: &str| folder.join(format!("rollout-2026-09-11T08-00-00-{session}.jsonl"));
    let by = |parent: &str| json!({ "subagent": { "thread_spawn": { "parent_thread_id": parent } } });
    write(&file(&day, "one"), &codex(&cwd, "one", json!("cli")));
    let asked = json!({ "projectId": project, "accountId": account.id, "sessionId": "one" });
    let id = core.ask::<Run>(asked).await.read().unwrap().id;
    let said = fs::read(file(&day, "one")).unwrap();
    let packed = file(&home.join("archived_sessions"), "one").with_extension("jsonl.zst");
    fs::create_dir_all(packed.parent().unwrap()).unwrap();
    fs::write(&packed, zstd::encode_all(&*said, 3).unwrap()).unwrap();
    fs::remove_file(file(&day, "one")).unwrap();
    write(&file(&day, "two"), &codex(&cwd, "two", by("one")));
    write(&file(&next, "three"), &codex(&cwd, "three", by("two")));
    // Its parent is not here: it is of no conversation.
    write(&file(&day, "four"), &codex(&cwd, "four", by("lost")));

    assert_eq!(choose(&mut core, json!({ "mode": "storage" })).await.compacted, 1);
    let pack = folder.data().join("packed").join(id.to_string()).join("one");
    let kept = ["one", "two", "three"].map(|session| unpacked(&file(&pack, session).with_extension("jsonl.zst")));
    assert_eq!(kept[0].as_bytes(), said);
    assert!(kept[1].contains(r#""id":"two""#) && kept[2].contains(r#""id":"three""#));
    let left = [&packed, &file(&day, "two"), &file(&next, "three"), &file(&day, "four")].map(|file| file.exists());
    assert_eq!(left, [false, false, false, true]);
    let sessions = core.ask::<Open>(json!({ "conversation": id })).await.sessions;
    assert_eq!(sessions.len(), 3, "{sessions:?}");
    core.stop().await;
}

/// An OpenCode 2 that works for another conversation through the gateway has a database of its own.
#[tokio::test]
async fn the_database_of_an_agent_goes_with_an_incognito_conversation() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let account = core.ask::<accounts::Add>(json!({ "providerId": "opencode-v2", "label": "mine" })).await;
    let home = Path::new(account.isolation_dir.as_ref().unwrap()).join("opencode");
    let all = [core.incognito("echo").await.id, core.thread(&folder).await.id];
    let database = |thread: ThreadId| home.join(format!("boite-{thread}.db"));
    fs::create_dir_all(&home).unwrap();
    for thread in all {
        fs::write(database(thread), "said").unwrap();
        core.ask::<threads::Remove>(json!({ "threadId": thread })).await;
    }
    // A core does not end before its work on the disk is done.
    core.stop().await;
    assert_eq!(all.map(|thread| database(thread).exists()), [false, true], "the other may come back");
}

/// An agent at work in an incognito conversation, and the database that it writes to until it is ended.
async fn at_its_database(core: &Core) -> (ThreadId, PathBuf) {
    let account = core.ask::<accounts::Add>(json!({ "providerId": "opencode-v2", "label": "mine" })).await;
    let home = Path::new(account.isolation_dir.as_ref().unwrap()).join("opencode");
    fs::create_dir_all(&home).unwrap();
    let thread = core.incognito("echo").await.id;
    let database = home.join(format!("boite-{thread}.db"));
    let at = database.display();
    // Windows erases no file that a program holds. Elsewhere it is there again with the next word.
    let writes = match cfg!(windows) {
        true => format!(
            "powershell -NoProfile -Command $held=[IO.File]::Open('{at}','Create','Write','Read');Start-Sleep 1000"
        ),
        false => format!("while :; do echo said > '{at}'; done"),
    };
    core.prompt(thread, &format!("/shell {writes}")).await;
    soon("it writes", async || database.exists()).await;
    (thread, database)
}

#[tokio::test]
async fn the_database_that_an_agent_holds_goes_with_its_incognito_conversation() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let (thread, database) = at_its_database(&core).await;
    core.ask::<threads::Remove>(json!({ "threadId": thread })).await;
    soon("it is gone", async || !database.exists()).await;
    core.stop().await;
    assert!(!database.exists());
}

#[tokio::test]
async fn the_database_that_an_agent_holds_goes_with_its_core() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let (_, database) = at_its_database(&core).await;
    core.stop().await;
    assert!(!database.exists());
}

/// By the owner and by an agent, and by both with a command.
#[tokio::test]
async fn what_is_packed_is_read_line_by_line() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let path = folder.path().join("project");
    let project = core.ask::<projects::Add>(json!({ "path": path })).await.id;
    let account = core.ask::<accounts::Add>(json!({ "providerId": "claude", "label": "mine" })).await;
    let home = project_home(account.isolation_dir.as_ref().unwrap(), &path);
    let mut lines = claude(&path.to_string_lossy());
    let source = json!({ "type": "base64", "media_type": "image/png", "data": PIXEL });
    let content = json!([{ "type": "text", "text": "No such folder" }, { "type": "image", "source": source }]);
    let failed = json!({ "type": "tool_result", "tool_use_id": "t1", "is_error": true, "content": content });
    lines[3]["message"]["content"] = json!([failed]);
    lines.push(json!({ "type": "user", "timestamp": "2026-09-10T08:00:06.000Z", "message": { "content": "é".repeat(200_000) } }));
    lines
        .push(json!({ "type": "user", "timestamp": "2026-09-10T08:00:07.000Z", "message": { "content": "The last" } }));
    write(&home.join("one.jsonl"), &lines);
    let asked = json!({ "projectId": project, "accountId": account.id, "sessionId": "one" });
    let id = core.ask::<Run>(asked).await.read().unwrap().id;
    core.ask::<threads::Remove>(json!({ "threadId": id })).await;
    folder.journal().execute("UPDATE trash SET at = at - ?1", [MONTH]).unwrap();
    assert_eq!(choose(&mut core, json!({ "mode": "storage" })).await.compacted, 1);

    let found = core.ask::<List>(json!({ "query": "LISTING" })).await;
    let [one] = &found[..] else { panic!("{found:?}") };
    assert_eq!((one.thread_id.clone(), one.title.as_str(), one.sessions), (id.to_string(), "Folder listing", 2));
    assert!(one.deleted_at.is_some());
    assert_eq!((one.failures, one.records > lines.len() as u64), (2, true), "the journal has it too");
    assert_eq!(one.project_path.as_deref(), path.to_str());
    assert!(core.ask::<List>(json!({ "query": "nowhere" })).await.is_empty());

    let wrong = core.ask::<Failures>(json!({ "conversation": id, "query": "bash" })).await;
    let [wrong] = &wrong.iter().filter(|wrong| wrong.session_id == "one").collect::<Vec<_>>()[..] else {
        panic!("{wrong:?}")
    };
    let place = (wrong.session_id.as_str(), wrong.line, wrong.at.unwrap().iso());
    assert_eq!(place, ("one", 4, "2026-09-10T08:00:03Z".into()));
    assert_eq!((wrong.kind.as_str(), wrong.text.as_str()), ("tool", "No such folder"));

    let read = async |more: Value| {
        let mut asked = json!({ "conversation": id, "sessionId": "one" });
        asked.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        core.ask::<Open>(asked).await
    };
    let page = read(json!({ "after": 3, "limit": 1 })).await;
    let mut shown = lines[3].clone();
    shown["message"]["content"][0]["content"][1]["source"]["data"] = json!("");
    shown["t"] = json!(1_789_027_203_000_i64);
    assert_eq!((page.records[0].line, &page.records[0].record, page.next), (4, &shown, Some(4)));
    let page = read(json!({ "kinds": ["user"], "after": 4 })).await;
    assert_eq!((page.records.len(), page.next), (1, Some(7)), "a page is not too heavy");
    let page = read(json!({ "after": 7 })).await;
    assert_eq!((page.records[0].line, page.records.len(), page.next), (8, 1, Some(8)), "but holds one at least");
    let page = read(json!({ "after": 8 })).await;
    assert_eq!((page.records[0].line, page.next), (9, None));
    assert_eq!(read(json!({ "query": "many files" })).await.records[0].line, 5);
    let page = core.ask::<Open>(json!({ "conversation": id, "sessionId": "journal", "kinds": ["turn"] })).await;
    assert!(!page.records.is_empty() && page.records.iter().all(|line| line.record["k"] == "turn"));
    for (kind, role) in [("user", "user"), ("assistant", "assistant"), ("call", "assistant"), ("result", "assistant")] {
        let page = core.ask::<Open>(json!({ "conversation": id, "sessionId": "journal", "kinds": [kind] })).await;
        let is_right = |line: &Record| line.record["message"]["role"] == role && line.record["t"].is_i64();
        assert!(!page.records.is_empty() && page.records.iter().all(is_right), "{kind}: {page:?}");
    }
    let lines = async |kind: &str| {
        let page = read(json!({ "kinds": [kind], "limit": 4 })).await;
        page.records.iter().map(|record| record.line).collect::<Vec<_>>()
    };
    assert_eq!((lines("call").await, lines("result").await), (vec![3], vec![4]), "a result is no word of a person");
    let page = core.ask::<Open>(json!({ "conversation": "../accounts" })).await;
    assert_eq!((page.session_id, page.sessions.len(), page.next), (None, 0, None));
    for (asked, field) in [
        (json!({ "conversation": "" }), "conversation"),
        (json!({ "conversation": id, "sessionId": "x" }), "sessionId"),
    ] {
        let error = core.client.call::<Open>(&serde_json::from_value(asked).unwrap()).await.unwrap_err();
        assert_eq!(error.data.unwrap()["field"], field);
    }

    let said = boite(&folder, &["transcripts"]).unwrap();
    assert!(said.starts_with(&format!("{id}  ")) && said.contains(", 2 failures  Folder listing"), "{said}");
    let said = boite(&folder, &["transcripts", "failures"]).unwrap();
    assert!(said.contains(&format!("2026-09-10T08:00:03Z  {id} one:4  tool Bash: No such folder")), "{said}");
    let words = id.to_string();
    let said = boite(&folder, &["transcripts", "read", &words, "--session", "one", "--after", "8"]).unwrap();
    assert!(
        said.starts_with("9\t{") && said.ends_with("\nend of session one; other sessions: --session journal"),
        "{said}"
    );
    let agent = core.thread(&folder).await;
    let read = format!("transcripts read {id} --session one --limit 1");
    core.turn(agent.id, &commands([&*read])).await;
    let said = core.last_words(agent.id).await;
    assert!(said.contains(&format!("more: boite transcripts read {id} --session one --after 1")), "{said}");
    core.stop().await;
}

/// With Claude Code itself: it begins anew, and is told what was said.
#[tokio::test]
async fn one_whose_files_are_packed_goes_on() {
    let script = ["Nice to meet you.", "You are Ada."].map(|text| vec![Say::Text(text)]);
    let Some(mut scene) = scene(script).await else { return };
    let account = scene.core.ask::<accounts::Add>(json!({ "providerId": "claude", "label": "mine" })).await;
    let home = account.isolation_dir.unwrap();
    for name in ["settings.json", ".credentials.json"] {
        fs::copy(scene.folder.path().join("home/.claude").join(name), Path::new(&home).join(name)).unwrap();
    }
    let new = json!({ "projectId": scene.thread.project_id, "providerId": "claude", "accountId": account.id, "subscribe": true });
    let thread = scene.core.ask::<threads::Create>(new).await.read().unwrap().id;
    assert_eq!(scene.core.turn(thread, "My name is Ada").await.status, TurnStatus::Done);
    let kept = || {
        fs::read_dir(Path::new(&home).join("projects"))
            .unwrap()
            .flatten()
            .flat_map(|folder| fs::read_dir(folder.path()).unwrap())
            .count()
    };
    assert_eq!(kept(), 1);

    // Its process is gone with the core: a conversation that has one is not at rest.
    scene.core.stop().await;
    let backdate = "UPDATE threads SET data = json_set(data, '$.updatedAt', data ->> 'updatedAt' - ?1)";
    scene.folder.journal().execute(backdate, [MONTH]).unwrap();
    scene.core = start(&scene.folder, &scene.stage).await;
    scene.core.subscribe(thread).await;
    assert_eq!(choose(&mut scene.core, json!({ "mode": "storage" })).await.compacted, 1);
    assert_eq!(kept(), 0);

    assert_eq!(scene.core.turn(thread, "Who am I?").await.status, TurnStatus::Done);
    let told = told(&scene.stage.asked()[1]);
    assert!(told.contains("My name is Ada") && told.contains("Nice to meet you."), "{told}");
    scene.core.stop().await;
}
