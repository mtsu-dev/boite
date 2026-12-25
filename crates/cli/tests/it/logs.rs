//! What Boite says of itself: who reads it, and what they never read in it.

use crate::{
    core::{Core, Folder, script, soon},
    devices::paired,
    providers::describe,
    threads::purged,
};
use api::{
    Time,
    branches::{Fork, ForkParams, PointParams},
    logs::{
        Export, ExportFile, ExportParams, Exported, IssueParams, Level, Line, Login, LogsParams, NoChoice, Origin,
        Query, Read as ReadLog, Report, SummaryParams,
    },
    messages::Role,
    projects, settings,
    threads::{Remove, Subscribe, Thread, ThreadParams, Update},
    trace::{Get, GetParams},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::TcpStream,
    process::Command,
    time::Duration,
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

    fs::create_dir_all(folder.data().join("providers")).unwrap();
    fs::write(folder.data().join("providers/broken.json"), "{}").unwrap();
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

    // A file that describes no agent is told of there too, and which model gives the titles.
    let titles = json!({ "titleModel": { "providerId": "echo", "model": "default" } });
    core.call::<settings::Set>(titles.as_object().unwrap().clone()).await;
    let environment = core.call::<api::logs::Summarize>(SummaryParams::default()).await.environment;
    let broken = environment.providers.iter().find(|it| it.id == "broken.json").expect("the file is named");
    assert!(broken.state.starts_with("rejected: "), "{}", broken.state);
    assert_eq!(
        (&environment.settings["titleModel"], &environment.settings["publicUrl"]),
        (&json!("echo/default"), &json!("unset"))
    );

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
    let refused = boite(&folder, &["logs", "--since", "yesterday"]);
    assert!(refused.starts_with("--since expects 30m, 2h, 1d or a date, got yesterday\nusage: "), "{refused}");
    core.stop().await;
}

/// It can repeat what a person wrote.
#[tokio::test]
async fn what_an_agent_prints_stays_with_the_owner() {
    let folder = Folder::new();
    let dies =
        "case \"$*\" in *stream-json*) echo 'a plan in the open'; echo 'a plan gone wrong' >&2; exit 17;; esac\nexit 1";
    let program = script(&folder.path().join("played"), dies);
    let file = json!([{ "kind": "file", "value": program }]);
    describe(&folder, "played", file, json!({ "protocol": "claude-sdk" }));
    let mut core = Core::start(&folder).await;
    let thread = core.thread_with(&folder, "played").await.id;
    let turn = core.turn(thread, "hello").await;
    let why = "the played agent exited with code 17";
    assert_eq!(turn.error, Some(format!("{why}: a plan gone wrong")), "the person reads all of it");

    let asked = Query { thread_id: Some(thread), ..Query::default() };
    let ends = ["turn.failed", "turn.failed.stderr", "turn.attempt.finished"];
    soon("the log says how it ended", async || {
        let kept = core.call::<ReadLog>(asked.clone()).await;
        ends.iter().all(|event| kept.iter().any(|kept| kept.line.event == *event))
    })
    .await;
    let kept = core.call::<ReadLog>(asked.clone()).await;
    let line = |event: &str| &kept.iter().find(|kept| kept.line.event == event).expect(event).line;
    assert_eq!(line("turn.failed").message, format!("turn {} failed: {why}", turn.id));
    assert!(line("turn.attempt.finished").message.ends_with(why));
    let last = line("turn.failed.stderr");
    assert_eq!((last.level, last.turn_id), (Level::Warn, Some(turn.id)));
    assert_eq!(last.data.as_ref().unwrap()["stderrTail"], "a plan gone wrong");
    assert!(line("provider.output").message.ends_with("a plan in the open"));

    let veiled = core.call::<ReadLog>(Query { anonymize: Some(true), ..asked }).await;
    let exported = core.call::<Export>(ExportParams::default()).await.text;
    for text in [serde_json::to_string(&veiled).unwrap(), exported] {
        assert!(text.contains(why) && text.contains("[agent output kept on this machine]"), "{text}");
        assert!(!text.contains("a plan"), "{text}");
    }
    core.stop().await;
}

/// No turn says so.
#[cfg(unix)]
#[tokio::test]
async fn an_agent_that_ends_between_two_turns_is_in_the_log() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "/leave 60000 the build\nstarted").await;
    let known = core.call::<Get>(GetParams { thread_id: thread, limit: None }).await;
    let agent = known.iter().find(|it| it.exited_at.is_none()).expect("it stays for what it left").pid;
    let killed = Command::new("kill").args(["-9", &agent.to_string()]).status().unwrap();
    assert!(killed.success());
    let asked = || Query { thread_id: Some(thread), search: Some("driver.process.crashed".into()), ..Query::default() };
    soon("the log says so", async || core.call::<ReadLog>(asked()).await.len() == 1).await;
    core.stop().await;
}

/// The desktop app writes beside this core, and the Boite of before did.
#[tokio::test]
async fn what_others_wrote_in_the_log_is_read_with_it() {
    let folder = Folder::new();
    let logs = folder.data().join("logs");
    fs::create_dir_all(&logs).unwrap();
    let home = folder.data().display().to_string();
    let line = |name: &str, more: Value| {
        let mut line = json!({ "id": name, "runId": "r", "at": Time::now(), "level": "error", "source": "main",
            "event": name, "message": format!("{name} in {home} with token={KEY}") });
        line.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        line.to_string() + "\n"
    };
    let of_the_app = json!({ "origin": "shell", "data": { "password": "hunter2hunter2", "code": 7 } });
    // The last one is told late, with the moment it began.
    let shell = line("window.hung", of_the_app) + &line("window.waited", json!({ "at": 1, "origin": "shell" }));
    fs::write(logs.join("shell.0.ndjson"), shell).unwrap();
    fs::write(logs.join("core.0.ndjson"), line("core.before", json!({}))).unwrap();
    // Nothing can be written there, as on a disk that is full.
    fs::create_dir(logs.join("core.ndjson")).unwrap();
    let raw = format!("{}the core of {home} fell\nWarn echo/provider.output: a plan\n", "x".repeat(70_000) + "\n");
    fs::write(folder.data().join("core-output.log"), raw).unwrap();

    let core = Core::start(&folder).await;
    let said =
        json!({ "records": [{ "level": "warn", "at": 1, "source": "ui.page", "event": "early", "message": "m" }] });
    core.ask::<Report>(said.clone()).await;
    let events = async |core: &Core, asked: Query| {
        let kept = core.call::<ReadLog>(asked).await;
        kept.into_iter().map(|kept| (kept.line.event, kept.line.message, kept.line.data)).collect::<Vec<_>>()
    };
    let since = Some(Time::now() - Duration::from_secs(3600));
    let shells = events(&core, Query { origin: Some(Origin::Shell), since, ..Query::default() }).await;
    let [(hung, message, Some(data))] = &shells[..] else { panic!("{shells:?}") };
    assert!(hung == "window.hung" && message.contains(&home) && !message.contains("BBBB"), "{message}");
    assert_eq!(serde_json::to_value(data).unwrap(), json!({ "password": "[redacted]", "code": 7 }));
    let before = events(&core, Query { search: Some("core.before".into()), ..Query::default() }).await;
    assert_eq!(before.len(), 1);

    let Exported { text, summary, .. } = core.call::<Export>(ExportParams::default()).await;
    let files: Vec<_> = summary.log_files.iter().map(|file| &*file.name).filter(|name| name.contains(".0.")).collect();
    assert_eq!(files, ["core.0.ndjson", "shell.0.ndjson"]);
    assert!(text.contains("\n## core-output.log (its end)\nthe core of <data> fell\n\n## Timeline"), "{text}");
    assert!(text.contains("window.hung in <data>") && !text.contains(&home) && !text.contains("a plan"), "{text}");

    fs::remove_dir(logs.join("core.ndjson")).unwrap();
    core.ask::<Report>(said).await;
    core.stop().await;
    let core = Core::start(&folder).await;
    let early = Query { source: Some("ui.page".into()), ..Query::default() };
    assert_eq!(events(&core, early).await.len(), 2, "what the disk had no room for is there once it has");
    core.stop().await;
}

#[tokio::test]
async fn a_phone_says_what_failed_only_under_what_it_has_open() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let (thread, phone) = (core.thread(&folder).await.id, paired(&core).await);
    let said = |event: &str| {
        serde_json::from_value(json!({ "records": [{ "level": "warn", "at": 1, "source": "ui.page", "event": event,
            "message": "m", "threadId": thread }] }))
        .unwrap()
    };
    phone.call::<Report>(&said("before")).await.unwrap();
    phone.call::<Subscribe>(&serde_json::from_value(json!({ "threadId": thread })).unwrap()).await.unwrap();
    phone.call::<Report>(&said("after")).await.unwrap();
    let kept = core.call::<ReadLog>(Query { source: Some("ui.page".into()), ..Query::default() }).await;
    let under = |event: &str| kept.iter().find(|kept| kept.line.event == event).expect(event).line.thread_id;
    assert_eq!((under("before"), under("after")), (None, Some(thread)));
    core.stop().await;
}

/// A conversation works in a worktree or a folder that is of no project.
#[tokio::test]
async fn a_folder_beside_the_projects_is_as_personal_as_theirs() {
    let folder = Folder::new();
    let (core, thread) = failed(&folder).await;
    let moved = "UPDATE threads SET data = json_set(data, '$.cwd', '/srv/divorce') WHERE id = ?1";
    folder.journal().execute(moved, [thread.id.to_string()]).unwrap();
    let said = json!({ "records": [{ "level": "warn", "at": 1, "source": "ui.page", "event": "crashed",
        "message": "it broke in /srv/divorce/letter.txt" }] });
    core.ask::<Report>(said).await;
    let veiled = core.call::<ReadLog>(Query { anonymize: Some(true), ..Query::default() }).await;
    let text = serde_json::to_string(&veiled).unwrap();
    assert!(!text.contains("divorce") && text.contains(">/letter.txt"), "{text}");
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
    // This machine may have others.
    let agents = drafted.body.lines().find_map(|line| line.strip_prefix("Agents: ")).unwrap_or_default();
    assert!(agents.split(", ").any(|agent| agent == "echo -"), "{}", drafted.body);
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

/// What a rewind took out, what is in the trash or in a project that was removed, and the sums of what is gone for good.
#[tokio::test]
async fn what_was_put_away_is_no_fault_of_the_journal() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    core.turn(id, "one").await;
    let turn = core.prompt(id, "/slow 60000\nfar away").await;
    core.writes().await;
    core.steer(&turn, "and more").await;
    core.stop_turn(&turn).await;
    let is_whole = |when: &str| {
        let told = boite(&folder, &["journal-check"]);
        assert!(told.starts_with("checked: ") && told.contains("; issues: 0; more: no"), "{when}: {told}");
    };
    let answer = core.said_by(Role::Assistant, id).await[1];
    let point = PointParams { thread_id: id, message_id: answer };
    let fork = core.call::<Fork>(ForkParams { point, worktree: false }).await.read().unwrap();
    is_whole("a fork");

    let prompts = core.said_by(Role::User, id).await;
    let last = core.messages(id).await.into_iter().find(|said| said.head.id == prompts[2]).unwrap();
    assert_eq!(last.head.turn_id, turn.id, "it goes without its turn");
    core.rewind(id, prompts[2]).await;
    is_whole("a rewind to the middle of a turn");
    core.rewind(id, prompts[0]).await;
    is_whole("a rewind of all of it");
    core.turn(id, "again").await;
    is_whole("a rewind that stays");
    core.call::<Remove>(ThreadParams { thread_id: id }).await;
    is_whole("in the trash");

    core.stop().await;
    // Of what goes for good, the turns are sums before the last words are gone.
    let going = format!(
        "DELETE FROM trash; INSERT INTO documents (id, data) VALUES ('leaving/{id}', '[]');
         UPDATE turns SET data = json_object('finishedAt', finished, 'usage', data -> 'usage') WHERE thread = '{id}'"
    );
    folder.journal().execute_batch(&going).unwrap();
    let core = Core::start(&folder).await;
    is_whole("as it goes");
    core.stop().await;
    folder.journal().execute_batch("UPDATE timers SET at = 0").unwrap();
    let core = Core::start(&folder).await;
    purged(&folder).await;
    is_whole("gone for good");
    core.ask::<projects::Remove>(json!({ "projectId": fork.project_id })).await;
    is_whole("without its project");
    core.stop().await;
}
