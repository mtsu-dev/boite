//! What a person said to an agent outside Boite, brought in from the files of that agent.

use crate::core::{Core, Folder};
use api::{
    accounts,
    imports::{Importable, List, Run},
    logs,
    projects::{self, ProjectParams},
    threads, trash,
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
pub fn codex(cwd: &str, session: &str, source: Value) -> Vec<Value> {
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
    write(&claude_home.join("projects").join(&name).join("c 3@x.jsonl"), &claude(&cwd));
    let day = codex_home.join("sessions/2026/09/11");
    for (session, cwd, source) in
        [("x-1", &*cwd, json!("cli")), ("x-2", "/elsewhere", json!("cli")), ("x-3", &cwd, json!({ "subagent": {} }))]
    {
        write(&day.join(format!("rollout-2026-09-11T08-00-00-{session}.jsonl")), &codex(cwd, session, source));
    }

    // A name that says nothing is none.
    write(&codex_home.join("session_index.jsonl"), &[json!({ "id": "x-1", "thread_name": "  " })]);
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

    // What its agent was last asked with is in the same file, if it is new enough to say so.
    let shape = async || core.ask::<threads::GetShape>(json!({ "threadId": thread.id })).await;
    assert_eq!(shape().await.shape.status, threads::ShapeStatus::Unrecorded);
    let file = claude_home.join("projects").join(&name).join("c-1.jsonl");
    let form =
        json!({ "system": [{ "text": "You are a test." }], "tools": [{ "name": "Read", "description": "Reads." }] });
    let form = json!({ "type": "api-request-shape", "shapeHash": "one", "shape": form });
    let asked = json!({ "type": "api-request", "shapeHash": "one", "params": { "model": "claude-sonnet-5" } });
    write(&file, &[form, asked]);
    let found = shape().await;
    assert_eq!((found.session_id.as_deref(), &*found.shape.system[0].text), (Some("c-1"), "You are a test."));
    assert_eq!((&*found.shape.tools[0].name, found.shape.model.as_deref()), ("Read", Some("claude-sonnet-5")));
    fs::remove_file(file).unwrap();
    assert_eq!(shape().await.shape.status, threads::ShapeStatus::NoTranscript);

    // One that nobody asked anything has nothing to bring in, and says so in the language of the app.
    let silent = |line: Value| line["payload"]["item"]["type"] != "UserMessage";
    let silent = codex(&cwd, "x-4", json!("cli")).into_iter().filter(|line| silent(line.clone())).collect::<Vec<_>>();
    write(&day.join("rollout-2026-09-11T08-00-00-x-4.jsonl"), &silent);
    let refused = core.refused::<Run>(json!({ "projectId": project, "accountId": codex_id, "sessionId": "x-4" })).await;
    assert_eq!(refused.data.unwrap()["says"], "import-no-prompt");

    let run = json!({ "projectId": project, "accountId": codex_id, "sessionId": "x-1" });
    let thread = core.ask::<Run>(run).await.read().unwrap();
    assert_eq!((&*thread.title, thread.title_source), ("Count the files", threads::TitleSource::Prompt));
    let refused = core.refused::<threads::GetShape>(json!({ "threadId": thread.id })).await;
    assert_eq!(refused.data.unwrap()["field"], "providerId");
    let gone = json!({ "projectId": project, "accountId": codex_id, "sessionId": "x-2" });
    let wrong = core.refused::<Run>(gone).await;
    assert_eq!(wrong.message, format!("transcript cwd: expected {cwd}"));

    // A conversation that can come back has its session too.
    core.ask::<threads::Remove>(json!({ "threadId": thread.id })).await;
    let again = json!({ "projectId": project, "accountId": codex_id, "sessionId": "x-1" });
    assert_eq!(core.refused::<Run>(again).await.message, "this session is already a thread");
    assert_eq!(list().await[0].thread_id, Some(thread.id));
    core.ask::<trash::Restore>(json!({ "threadId": thread.id })).await;
    core.stop().await;
}

/// The first line of a file of Codex says whose it is, whatever the file is called.
#[tokio::test]
async fn a_file_of_codex_is_what_its_first_line_says() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let project = core.ask::<projects::Add>(json!({ "path": folder.path().join("project") })).await;
    let account = core.ask::<accounts::Add>(json!({ "providerId": "codex", "label": "mine" })).await;
    let home = Path::new(account.isolation_dir.as_ref().unwrap());
    let file = |name: &str| home.join(format!("sessions/2026/09/11/rollout-2026-09-11T08-00-00-{name}.jsonl"));
    let lines = |session: &str| codex(&project.path, session, json!("cli"));
    write(&file("named"), &lines("inside"));
    let names = [("named", "Of the file"), ("inside", "Of the session")];
    let names = names.map(|(id, name)| json!({ "id": id, "thread_name": name }));
    write(&home.join("session_index.jsonl"), &names);
    write(&file("helper"), &codex(&project.path, "helper", json!({ "subagent": {} })));
    // What is wrong with each, and where.
    let without = |session: &str, field: &str| {
        let mut lines = lines(session);
        lines[0]["payload"].as_object_mut().unwrap().remove(field);
        lines
    };
    write(&file("no-id"), &without("no-id", "id"));
    write(&file("no-cwd"), &without("no-cwd", "cwd"));
    write(&file("no-start"), &lines("no-start"));
    let whole = fs::read_to_string(file("no-start")).unwrap();
    fs::write(file("no-start"), format!("not json\n{whole}")).unwrap();
    write(&file("a b@c"), &lines("a b@c"));

    let listed = core.call::<List>(ProjectParams { project_id: project.id }).await;
    let listed: Vec<_> = listed.iter().map(|one| (&*one.session_id, &*one.title)).collect();
    assert_eq!(listed, [("inside", "Of the session")]);
    let log = core.ask::<logs::Read>(json!({ "search": "import: " })).await;
    for (name, flaw) in [("no-id", "payload.id"), ("no-cwd", "payload.cwd"), ("no-start", "line 1")] {
        let (file, flaw) = (format!("{name}.jsonl"), format!("{flaw}: expected"));
        let told = log.iter().filter(|one| one.line.message.contains(&file) && one.line.message.contains(&flaw));
        assert_eq!(told.count(), 1, "{name}");
    }

    let asked = |session: &str| json!({ "projectId": project.id, "accountId": account.id, "sessionId": session });
    let refused = async |session: &str| core.refused::<Run>(asked(session)).await;
    assert_eq!(refused("helper").await.data.unwrap()["says"], "import-subagent");
    for (session, flaw) in [("no-id", "payload.id"), ("no-cwd", "payload.cwd"), ("no-start", "line 1")] {
        let refused = refused(session).await;
        assert!(refused.message.contains(&format!("{flaw}: expected")), "{}", refused.message);
        assert_eq!(refused.data.unwrap()["says"], "import-damaged");
    }
    assert_eq!(refused("named").await.message, "There is no session named.");
    for session in ["a b@c", "../named", ""] {
        let message = refused(session).await.message;
        assert_eq!(message, "a session id is letters, digits, dashes and underscores");
    }
    let thread = core.ask::<Run>(asked("inside")).await.read().unwrap();
    assert_eq!((thread.session_id.as_deref(), &*thread.title), (Some("inside"), "Of the session"));
    core.stop().await;
}

/// Two accounts of the login that the agent has by itself, and one of its own with a conversation of the same name.
#[tokio::test]
async fn accounts_of_one_login_have_the_same_conversations() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let project = core.ask::<projects::Add>(json!({ "path": folder.path().join("project") })).await;
    let add = async |label: &str, shared: bool| {
        let asked = json!({ "providerId": "claude", "label": label, "useDefaultLocation": shared });
        core.ask::<accounts::Add>(asked).await
    };
    let (one, other, own) = (add("one", true).await, add("other", true).await, add("own", false).await);
    let name = project.path.replace(|letter: char| !letter.is_ascii_alphanumeric(), "-");
    let file = |home: &Path| home.join("projects").join(&name).join("c-1.jsonl");
    let files = [folder.path().join("home/.claude"), own.isolation_dir.unwrap().into()].map(|home| file(&home));
    files.iter().for_each(|file| write(file, &claude(&project.path)));

    let list = async || core.ask::<List>(json!({ "projectId": project.id })).await;
    let accounts = async |file: &Path| {
        let listed = list().await;
        assert_eq!(listed.len(), 2);
        let session = listed.into_iter().find(|session| Path::new(&session.file) == file).unwrap();
        (session.account_ids, session.thread_id)
    };
    assert_eq!(accounts(&files[0]).await, (vec![one.id, other.id], None));
    assert_eq!(accounts(&files[1]).await, (vec![own.id], None));
    let asked = |account| json!({ "projectId": project.id, "accountId": account, "sessionId": "c-1" });
    let thread = core.ask::<Run>(asked(other.id)).await.read().unwrap();
    assert_eq!(thread.account_id, other.id);
    for account in [one.id, own.id] {
        assert_eq!(core.refused::<Run>(asked(account)).await.message, "this session is already a thread");
    }
    core.stop().await;
}

/// The agent files a conversation under the name it had for the folder, and another folder may have the same.
#[tokio::test]
async fn a_folder_with_two_names_has_the_conversations_of_both() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let (real, link) = (folder.path().join("real"), folder.path().join("link"));
    fs::create_dir_all(&real).unwrap();
    let real = host::real(&real).unwrap();
    host::link_folder(&real, &link).unwrap();
    let project = core.ask::<projects::Add>(json!({ "path": link })).await;
    let account = core.ask::<accounts::Add>(json!({ "providerId": "claude", "label": "mine" })).await;
    let home = Path::new(account.isolation_dir.as_ref().unwrap()).join("projects");
    let under = |folder: &Path| {
        home.join(folder.to_string_lossy().replace(|letter: char| !letter.is_ascii_alphanumeric(), "-"))
    };
    let (real, asked) = (real.to_string_lossy().into_owned(), Path::new(&project.path));
    write(&under(asked).join("c-1.jsonl"), &claude("/elsewhere"));
    write(&under(Path::new(&real)).join("c-1.jsonl"), &claude(&real));
    write(&under(asked).join("c-2.jsonl"), &claude(&project.path));
    write(&under(Path::new(&real)).join("c-2.jsonl"), &claude(&real));

    let listed = core.call::<List>(ProjectParams { project_id: project.id }).await;
    let mut listed: Vec<_> = listed.into_iter().map(|one| one.session_id).collect();
    listed.sort();
    assert_eq!(listed, ["c-1", "c-2"]);
    for session in listed {
        let run = json!({ "projectId": project.id, "accountId": account.id, "sessionId": session });
        assert_eq!(core.ask::<Run>(run).await.read().unwrap().title, "Folder listing");
    }
    core.stop().await;
}
