//! What a person said to an agent outside Boite, brought in from the files of that agent.

use crate::core::{Core, Folder};
use api::{
    accounts,
    imports::{Importable, List, Run},
    projects::{self, ProjectParams},
    threads,
};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub fn write(file: &Path, lines: &[Value]) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, lines.iter().map(|line| format!("{line}\n")).collect::<String>()).unwrap();
}

/// A conversation as Claude Code writes it, too long for a list to read whole.
pub fn claude(cwd: &str) -> Vec<Value> {
    let at = |second: u32| format!("2026-09-10T08:00:{second:02}.000Z");
    let user = |second, content: Value| json!({ "type": "user", "cwd": cwd, "timestamp": at(second), "message": { "content": content } });
    let agent = |second, block: Value| {
        let message = json!({ "id": "m1", "model": "claude-sonnet-5", "content": [block] });
        json!({ "type": "assistant", "timestamp": at(second), "message": message })
    };
    let result = json!({ "type": "tool_result", "tool_use_id": "t1", "content": "a.md\n".repeat(200_000) });
    vec![
        user(1, json!("List the files")),
        json!({ "type": "ai-title", "aiTitle": "Not the last title" }),
        agent(2, json!({ "type": "tool_use", "id": "t1", "name": "Bash", "input": { "command": "ls" } })),
        user(3, json!([result])),
        agent(4, json!({ "type": "text", "text": "Many files." })),
        json!({ "type": "ai-title", "aiTitle": "Folder listing" }),
        user(5, json!("Thanks")),
    ]
}

/// The same as Codex writes it.
fn codex(cwd: &str, session: &str, source: Value) -> Vec<Value> {
    let line =
        |kind: &str, body: Value| json!({ "timestamp": "2026-09-11T08:00:00.000Z", "type": kind, "payload": body });
    let item = |kind: &str| json!({ "type": "item_completed", "item": { "type": kind, "content": [{ "type": "text", "text": "Count the files" }] } });
    vec![
        line("session_meta", json!({ "id": session, "cwd": cwd, "source": source })),
        line("event_msg", item("UserMessage")),
        line("event_msg", item("AgentMessage")),
    ]
}

#[tokio::test]
async fn a_conversation_is_listed_and_brought_in_once() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let path = folder.path().join("project");
    let project = core.ask::<projects::Add>(json!({ "path": path })).await.id;
    let cwd = folder.path().join("project").to_string_lossy().into_owned();
    let home = async |provider: &str| {
        let account = core.ask::<accounts::Add>(json!({ "providerId": provider, "label": "mine" })).await;
        (account.id, std::path::PathBuf::from(account.isolation_dir.unwrap()))
    };
    let ((claude_id, claude_home), (codex_id, codex_home)) = (home("claude").await, home("codex").await);
    let name = cwd.replace(|letter: char| !letter.is_ascii_alphanumeric(), "-");
    write(&claude_home.join("projects").join(&name).join("c-1.jsonl"), &claude(&cwd));
    write(&claude_home.join("projects").join(&name).join("c-2.jsonl"), &claude("/elsewhere"));
    let day = codex_home.join("sessions/2026/09/11");
    for (session, cwd, source) in
        [("x-1", &*cwd, json!("cli")), ("x-2", "/elsewhere", json!("cli")), ("x-3", &cwd, json!({ "subagent": {} }))]
    {
        write(&day.join(format!("rollout-2026-09-11T08-00-00-{session}.jsonl")), &codex(cwd, session, source));
    }

    let list = async || {
        let mut listed = core.call::<List>(ProjectParams { project_id: project }).await;
        listed.sort_by(|one, other| one.session_id.cmp(&other.session_id));
        listed
    };
    let shown =
        |listed: &Importable| (listed.session_id.clone(), listed.title.clone(), listed.account_id, listed.thread_id);
    let listed: Vec<_> = list().await.iter().map(shown).collect();
    let expected = [("c-1", "Folder listing", claude_id), ("x-1", "Count the files", codex_id)];
    assert_eq!(listed, expected.map(|(id, title, account)| (id.into(), title.into(), account, None)));

    let asked = json!({ "projectId": project, "accountId": claude_id, "sessionId": "c-1" });
    let asked = serde_json::from_value(asked).unwrap();
    let (one, other) = tokio::join!(core.client.call::<Run>(&asked), core.client.call::<Run>(&asked));
    let refused = [&one, &other].into_iter().find_map(|answer| answer.as_ref().err()).expect("only one of two clicks");
    assert_eq!(refused.message, "this session is already a thread");
    let thread = one.or(other).unwrap().read().unwrap();
    let about = (&*thread.title, thread.session_id.as_deref(), thread.model.as_deref(), thread.title_source);
    assert_eq!(about, ("Folder listing", Some("c-1"), Some("claude-sonnet-5"), threads::TitleSource::Agent));
    assert_eq!(
        (thread.created_at.iso(), thread.updated_at.iso()),
        ("2026-09-10T08:00:01Z".into(), "2026-09-10T08:00:05Z".into())
    );
    let page = core.ask::<threads::Get>(json!({ "threadId": thread.id })).await;
    let page = serde_json::to_value(&page).unwrap();
    let said: Vec<_> = page["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|message| (&message["role"], &message["parts"][0]["type"]))
        .collect();
    assert_eq!(json!(said), json!([["user", "text"], ["assistant", "tool"], ["user", "text"]]));
    assert!(page["turns"].as_array().unwrap().iter().all(|turn| turn["status"] == "done"), "{}", page["turns"]);
    assert_eq!(list().await[0].thread_id, Some(thread.id));

    let run = json!({ "projectId": project, "accountId": codex_id, "sessionId": "x-1" });
    let thread = core.ask::<Run>(run).await.read().unwrap();
    assert_eq!((&*thread.title, thread.title_source), ("Count the files", threads::TitleSource::Prompt));
    let gone = json!({ "projectId": project, "accountId": codex_id, "sessionId": "x-2" });
    let wrong = core.refused::<Run>(gone).await;
    assert_eq!(wrong.message, format!("transcript cwd: expected {cwd}"));
    core.stop().await;
}

#[tokio::test]
async fn what_claude_code_sends_first_is_read_in_its_file() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let cwd = folder.path().join("project").to_string_lossy().into_owned();
    let project = core.ask::<projects::Add>(json!({ "path": cwd })).await.id;
    let account = core.ask::<accounts::Add>(json!({ "providerId": "claude", "label": "mine" })).await;
    let name = cwd.replace(|letter: char| !letter.is_ascii_alphanumeric(), "-");
    let home = std::path::PathBuf::from(account.isolation_dir.unwrap());
    let file = home.join("projects").join(name).join("c-1.jsonl");
    let mut lines = claude(&cwd);
    write(&file, &lines);
    let asked = json!({ "projectId": project, "accountId": account.id, "sessionId": "c-1" });
    let thread = core.ask::<Run>(asked).await.read().unwrap().id;
    let shape = async || core.ask::<threads::GetShape>(json!({ "threadId": thread })).await;
    assert_eq!(shape().await.status, threads::ShapeStatus::Unrecorded, "an older one says nothing of it");

    let sent = |hash: &str, system: &str, tools: Value| {
        let shape = json!({ "system": [{ "type": "text", "text": system }], "tools": tools });
        json!({ "type": "api-request-shape", "shapeHash": hash, "version": "2.1.300", "shape": shape })
    };
    let request = |hash: &str, effort: &str| {
        let thinking = json!({ "type": "enabled", "budget_tokens": 2048 });
        let params = json!({ "model": "claude-test-1", "max_tokens": 64000, "thinking": thinking, "output_config": { "effort": effort } });
        json!({ "type": "api-request", "timestamp": "2026-10-15T08:02:00.000Z", "shapeHash": hash, "params": params })
    };
    let tools = json!([{ "name": "Small", "description": "a" }, { "name": "Large", "description": "b".repeat(500) }]);
    let too_long = json!({ "type": "api-request", "params": { "model": "never", "pad": "y".repeat(9 << 20) } });
    lines.extend([sent("old", "Old prompt", json!([])), request("old", "low"), request("new", "high")]);
    lines.extend([sent("new", &"z".repeat(40_000), tools), too_long]);
    write(&file, &lines);
    let read = shape().await;
    let about = (read.status, read.model.as_deref(), read.effort.as_deref(), read.thinking.as_deref());
    let ready = threads::ShapeStatus::Ready;
    assert_eq!(about, (ready, Some("claude-test-1"), Some("high"), Some("enabled 2048")));
    let block = &read.system[0];
    assert_eq!((block.chars, block.text.len(), block.truncated), (40_000, 32_000, true));
    assert_eq!(read.tools.iter().map(|tool| &*tool.name).collect::<Vec<_>>(), ["Large", "Small"]);

    fs::remove_file(&file).unwrap();
    assert_eq!(shape().await.status, threads::ShapeStatus::NoTranscript);
    let echo = core.thread(&folder).await.id;
    let refused = core.refused::<threads::GetShape>(json!({ "threadId": echo })).await;
    assert_eq!(refused.data.unwrap()["field"], "providerId");
    core.stop().await;
}
