//! What Boite says of itself: who reads it, and what they never read in it.

use crate::core::{Core, Folder, script};
use api::{
    logs::{
        ExportFile, IssueParams, Level, Line, Login, LogsParams, NoChoice, Origin, Query, Read as ReadLog, Report,
        SummaryParams,
    },
    settings,
    threads::{Thread, Update},
};
use serde_json::json;
use std::{
    io::{Read, Write},
    net::TcpStream,
    process::Command,
};

/// Looks like a key, and opens nothing.
const KEY: &str = "sk-ant-api03-aaaaBBBBccccDDDDeeeeFFFFgggg";

/// What the owner reads after a command, or why it was refused.
fn boite(folder: &Folder, words: &[&str]) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_boite"));
    for name in [api::agent::env::URL, api::agent::env::TOKEN, api::agent::env::THREAD] {
        command.env_remove(name);
    }
    let ran = command.args(words).env("BOITE_DATA_DIR", folder.data()).current_dir(folder.path()).output().unwrap();
    String::from_utf8(ran.stdout).unwrap() + &String::from_utf8(ran.stderr).unwrap()
}

/// A core whose `gh` is signed in nowhere, and a conversation whose turn failed.
async fn failed(folder: &Folder) -> (Core, Thread) {
    script(&folder.path().join("bin/gh"), "exit 1");
    let mut core = Core::start(folder).await;
    let thread = core.thread(folder).await;
    // A person named it: no agent is asked for a title, which would be one more line.
    let title = serde_json::from_value(json!({ "threadId": thread.id, "title": "Broken" })).unwrap();
    core.call::<Update>(title).await;
    let file = folder.path().join("project").join("notes.txt");
    let turn = core.prompt(thread.id, &format!("broken\n/fail {KEY} is no key for {}", file.display())).await;
    // The first line that is told of it: how a turn went is in the log alone, and a client shows an error it hears of.
    let line = core.hear::<Line>(|line| line.thread_id == Some(thread.id)).await;
    assert_eq!(line.event, "turn.failed");
    assert_eq!((line.level, line.thread_id, line.turn_id), (Level::Error, Some(thread.id), Some(turn.id)));
    assert!(line.message.contains("notes.txt") && !line.message.contains("BBBB"), "{}", line.message);
    (core, thread)
}

#[tokio::test]
async fn the_log_outlives_the_core_and_goes_out_without_what_is_personal() {
    let folder = Folder::new();
    let (core, thread) = failed(&folder).await;
    let home = folder.path().display().to_string();
    let said = json!({ "records": [{ "level": "warn", "at": 1, "source": "ui.page", "event": "crashed",
        "message": format!("it broke in {home}/project/a.ts with token={KEY}"), "threadId": thread.id,
        "data": { "status": 500, "password": "hunter2hunter2" } },
        { "level": "debug", "at": 1, "source": "ui.page", "event": "opened", "message": "m", "threadId": "thr_invented" }] });
    assert_eq!(core.ask::<Report>(said).await.accepted, 2);
    core.stop().await;

    let core = Core::start(&folder).await;
    let warnings = Query { min_level: Some(Level::Warn), thread_id: Some(thread.id), ..Query::default() };
    let kept = core.call::<ReadLog>(warnings.clone()).await;
    let names: Vec<_> = kept.iter().map(|kept| &*kept.line.event).collect();
    assert_eq!(names, ["crashed", "turn.failed", "turn.finished", "turn.attempt.finished"]);
    let (page, turn) = (&kept[0], &kept[1]);
    assert_eq!((page.origin, turn.origin, turn.provider_id.as_deref()), (Origin::Ui, Origin::Core, Some("echo")));
    assert!(page.line.message.contains(&home), "the owner reads it as it is: {}", page.line.message);
    let text = serde_json::to_string(&kept).unwrap();
    assert!(!text.contains("BBBB") && !text.contains("hunter2") && text.contains("\"status\":500"), "{text}");

    let veiled = core.call::<ReadLog>(Query { anonymize: Some(true), ..warnings }).await;
    let text = serde_json::to_string(&veiled).unwrap();
    assert!(!text.contains(&home) && text.contains("<project:") && text.contains("a.ts"), "{text}");
    let summary = core.call::<api::logs::Summarize>(SummaryParams::default()).await;
    let kinds: Vec<_> = summary.problems.iter().map(|it| (&*it.source, &*it.event, it.count)).collect();
    assert!(kinds.contains(&("echo", "turn.failed", 1)) && kinds.contains(&("ui.page", "crashed", 1)), "{kinds:?}");
    let [failed] = &summary.turn_problems[..] else { panic!("one cause: {:?}", summary.turn_problems) };
    assert_eq!((&*failed.cause, failed.threads, failed.recovered, failed.failed), ("other", 1, 0, 1));
    let mentioned = summary.threads.iter().find(|it| it.thread_id == thread.id).unwrap();
    // The end of the turn and why, and how its only attempt ended beside what the page said.
    assert_eq!((mentioned.errors, mentioned.warnings), (2, 2));

    let file = core.call::<ExportFile>(NoChoice {}).await;
    let host = core.url.trim_start_matches("http://");
    let mut stream = TcpStream::connect(host).unwrap();
    write!(stream, "GET {} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n", file.url).unwrap();
    let mut fetched = String::new();
    stream.read_to_string(&mut fetched).unwrap();
    assert!(fetched.ends_with('\n') && fetched.contains(&thread.id.to_string()));
    let titles: Vec<_> = fetched.lines().filter_map(|line| line.strip_prefix("## ")?.split(" (").next()).collect();
    let usual = ["Environment", "Agents", "Settings", "Problems", "Threads", "Log files", "Timeline"];
    assert_eq!(titles, usual, "{fetched}");
    assert!(!fetched.contains(&home) && !fetched.contains("BBBB"), "{fetched}");

    let id = thread.id.to_string();
    let listed = boite(&folder, &["logs", "--level", "error", "--thread", &id, "--since", "1h"]);
    assert!(listed.lines().count() == 2 && listed.contains(" ERROR core  turns/turn.finished ["), "{listed}");
    let stands = boite(&folder, &["doctor"]);
    let told = ["\nNothing here can keep this computer awake", "\nagent echo - available\n", "\nagent muse - "];
    assert!(told.iter().all(|told| stands.contains(told)), "{stands}");
    let problems = boite(&folder, &["logs", "problems"]);
    assert!(problems.contains("1x Error core/turns/turn.finished, last "), "{problems}");
    let table = "\ncause             threads  recovered  failed  unknown\nother                    1          0       1        0\n";
    assert!(problems.contains(table), "{problems}");
    let exported = boite(&folder, &["logs", "export", "--out", "given.txt"]);
    assert!(exported.contains("\nwritten: given.txt") && folder.path().join("given.txt").exists(), "{exported}");
    assert!(boite(&folder, &["logs", "--since", "yesterday"]).starts_with("error: --since takes 30m, 2h or 1d"));
    core.stop().await;
}

#[tokio::test]
async fn an_agent_reads_its_own_log_for_as_long_as_the_owner_lets_it() {
    let folder = Folder::new();
    let (mut core, other) = failed(&folder).await;
    let agent = core.thread(&folder).await;
    let mine = format!(
        "/run boite logs --mine --min-level debug\n/run boite logs --search {}\n/run boite logs --level error\n\
         /run boite issue submit --title Broken --description See:{}/a.ts",
        other.id,
        folder.path().join("project").display()
    );
    core.turn(agent.id, "hello").await;
    core.turn(agent.id, &mine).await;
    let said = core.last_words(agent.id).await;
    assert!(said.contains(&format!("turns/turn.finished [{} echo", agent.id)), "{said}");
    assert!(!said.contains(&other.id.to_string()) && said.contains("no records match"), "{said}");
    assert!(said.contains("--level, --turn and --anonymize are the owner's"), "{said}");
    assert!(said.contains("draft for mtsu-dev/boite, not sent: Broken") && said.contains("cannot publish"), "{said}");
    assert!(!said.contains(&folder.path().display().to_string()) && said.contains(">/a.ts"), "{said}");

    let draft = IssueParams {
        thread_id: None,
        title: "It broke".into(),
        description: format!("With {KEY}"),
        include_logs: None,
        submit: Some(true),
    };
    let drafted = core.call::<api::logs::Issue>(draft).await;
    assert_eq!((drafted.gh, drafted.url.as_deref()), (Login::Unauthenticated, None));
    assert!(!drafted.body.contains("BBBB") && drafted.body.contains("turns/turn.finished"), "{}", drafted.body);
    assert!(drafted.prefill_url.len() < 4000, "{}", drafted.prefill_url.len());

    let closed = json!({ "agentLogAccess": false });
    core.call::<settings::Set>(closed.as_object().unwrap().clone()).await;
    core.turn(agent.id, "/run boite logs").await;
    let said = core.last_words(agent.id).await;
    assert!(said.contains("does not let agents read its log"), "{said}");
    let asked = LogsParams { thread_id: Some(agent.id), ..LogsParams::default() };
    assert!(!core.call::<api::logs::Logs>(asked).await.is_empty(), "its owner still does");
    core.stop().await;
}

/// What somebody wrote in the journal by hand is found, and nothing it holds is said.
#[tokio::test]
async fn the_journal_is_looked_through_a_page_at_a_time() {
    let folder = Folder::new();
    let (core, thread) = failed(&folder).await;
    let whole = boite(&folder, &["journal-check"]);
    assert!(whole.starts_with("checked: ") && whole.contains("; issues: 0; more: no"), "{whole}");
    let journal = folder.journal();
    let id = thread.id.to_string();
    let source = json!({ "threadId": id, "messageId": null, "turnId": null, "mode": "seeded" }).to_string();
    journal
        .execute("UPDATE threads SET data = json_set(data, '$.forkOrigin', json(?1)) WHERE id = ?2", [&source, &id])
        .unwrap();
    journal.execute("UPDATE messages SET data = json_set(data, '$.state', 'streaming')", []).unwrap();
    let told = boite(&folder, &["journal-check", "--limit", "1"]);
    let lines: Vec<_> = told.lines().collect();
    assert_eq!(lines[0], "checked: 1; issues: 1; more: yes");
    assert!(lines[1].starts_with("threads row 1: invalid-fork-origin (fork_origin: a source"), "{told}");
    let [_, _, next] = &lines[..] else { panic!("{told}") };
    let next: Vec<_> = next.strip_prefix("next: boite ").unwrap().split(' ').collect();
    let told = boite(&folder, &next);
    assert!(told.contains("terminal-streaming-message (state: ") && !told.contains(&id), "{told}");
    let wrong = core.refused::<api::journal::Inspect>(json!({ "limit": 501 })).await;
    assert_eq!(wrong.message, "limit: expected an integer from 1 to 500");
    core.stop().await;
}
