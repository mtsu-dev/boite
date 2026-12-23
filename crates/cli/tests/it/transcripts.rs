//! What becomes of the files that agents keep of old conversations.

use crate::{
    claude::{scene, start, told},
    commands::boite,
    core::{Core, Folder, PIXEL, commands},
    outside::{claude, write},
    stage::Say,
};
use api::{
    ThreadId,
    accounts::{self, Account},
    imports::Run,
    projects, settings, threads,
    transcripts::{CompactUnlinked, Failures, List, Open, Preview, Progress},
    turns::TurnStatus,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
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

/// Where Claude Code keeps what it had in a folder.
fn project_home(account: &Account, project: &Path) -> PathBuf {
    let name = project.to_string_lossy().replace(|letter: char| !letter.is_ascii_alphanumeric(), "-");
    Path::new(account.isolation_dir.as_ref().unwrap()).join("projects").join(name)
}

/// Where Claude Code keeps its files of an account that Boite made, one for each of `sessions`, and the conversation
/// that goes on from it. One that is `loose` has none.
async fn kept(folder: &Folder, core: &Core, sessions: &[&'static str]) -> (PathBuf, HashMap<&'static str, ThreadId>) {
    let path = folder.path().join("project");
    let project = core.ask::<projects::Add>(json!({ "path": path })).await.id;
    let account = core.ask::<accounts::Add>(json!({ "providerId": "claude", "label": "mine" })).await;
    let (cwd, home) = (path.to_string_lossy().into_owned(), project_home(&account, &path));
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
    let left = journal.query_row("SELECT count(*) FROM trash", [], |row| row.get::<_, i64>(0)).unwrap();
    // A core does not end before its work on the disk is done.
    core.stop().await;
    assert_eq!((left, all.map(|session| file(session).exists())), (0, [false, false, false, true, true]));
    assert!(!home.join("before").exists());
}

/// By the owner and by an agent, and by both with a command.
#[tokio::test]
async fn what_is_packed_is_read_line_by_line() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let path = folder.path().join("project");
    let project = core.ask::<projects::Add>(json!({ "path": path })).await.id;
    let account = core.ask::<accounts::Add>(json!({ "providerId": "claude", "label": "mine" })).await;
    let home = project_home(&account, &path);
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
