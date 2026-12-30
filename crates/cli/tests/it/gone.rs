//! What Boite no longer keeps of an old conversation: whoever asks for it is told, and what was said goes on.

use crate::{
    commands::boite,
    core::{Core, Folder, PIXEL, holds, soon, tools, words},
    outside,
};
use api::{
    ThreadId, Time, accounts,
    branches::{Fork, ForkParams, PointParams},
    imports,
    messages::{Document, Gone, Part, Role, Tool, ToolParams, ToolPart},
    projects, turns,
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

/// Leaves a part as a clean-up does, in the place of whatever its message had of this kind.
fn fade(folder: &Folder, kind: &str, change: impl Fn(&mut Value)) {
    let journal = folder.journal();
    let sql = "SELECT rowid, head FROM parts WHERE head ->> 'type' = ?1";
    let mut asked = journal.prepare(sql).unwrap();
    let found = asked.query_map([kind], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))).unwrap();
    for (row, head) in found.map(Result::unwrap).collect::<Vec<_>>() {
        let mut head: Value = serde_json::from_str(&head).unwrap();
        change(&mut head);
        let head = head.to_string();
        journal.execute("UPDATE parts SET head = ?2, body = NULL WHERE rowid = ?1", (row, head)).unwrap();
    }
}

impl Core {
    /// The only call of the last message, whole.
    async fn call_of(&self, thread_id: ThreadId, diffs_only: bool) -> Tool {
        let message = self.messages(thread_id).await.pop().unwrap();
        let tool_id = tools(self.parts(thread_id).await).remove(0).tool_id;
        let asked = ToolParams { thread_id, message_id: message.head.id, tool_id, diffs_only };
        let Part::Tool(call) = self.call::<ToolPart>(asked).await.part.read().unwrap() else { panic!("a call") };
        call
    }
}

#[tokio::test]
async fn an_agent_is_told_what_is_no_longer_kept_of_a_step() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    core.turn(id, "/show diff").await;
    fade(&folder, "tool", |head| {
        head["gone"] = json!("details");
        head["output"] = Value::Null;
        head["documents"][0]["oldText"] = json!("");
        head["documents"][0]["newText"] = json!("");
    });
    let call = core.call_of(id, false).await;
    assert_eq!((call.gone, call.documents.len()), (Some(Gone::Details), 1));
    let bare = core.call_of(id, true).await;
    assert_eq!((bare.gone, bare.documents.len()), (Some(Gone::Details), 0), "an empty text is no change");

    let (own, entry) = (id.to_string(), core.messages(id).await.pop().unwrap().head.id.to_string());
    let asked = ["threads", "read", &own, "--entry", &entry, "--tool", &call.tool_id, "--thread", &own];
    let read = boite(&folder, &asked).unwrap();
    holds(&read, &[&call.name, "[Boite no longer keeps the details of this step.]"]);
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_goes_on_without_the_pictures_of_before() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let picture = json!({ "kind": "image", "mimeType": "image/png", "data": PIXEL, "name": "dot.png" });
    let asked = json!({ "threadId": id, "prompt": "Look at the dot.", "attachments": [picture] });
    let turn = core.ask::<turns::Start>(asked).await;
    core.finished(turn.id).await;
    core.turn(id, "And then?").await;
    fade(&folder, "image", |head| {
        head["gone"] = json!(true);
        head["data"] = json!("");
        head.as_object_mut().unwrap().remove("dataDeferred");
    });
    let said = core.said_by(Role::User, id).await;
    let Part::Image(image) = core.messages(id).await[0].parts[1].read().unwrap() else { panic!("an image") };
    assert_eq!((image.alt.as_deref(), image.outline.gone), (Some("dot.png"), Some(true)));

    // An agent that was not there reads that there was one.
    let point = PointParams { thread_id: id, message_id: said[1] };
    let fork = core.call::<Fork>(ForkParams { point, worktree: false }).await.read().unwrap().id;
    core.subscribe(fork).await;
    let told = core.answer(fork, "Go on.").await;
    holds(&told, &["Look at the dot.", "[Image: dot.png, no longer kept]", "Go on."]);

    let back = core.rewind(id, said[0]).await;
    assert_eq!((back.prompt.as_str(), back.attachments.len()), ("Look at the dot.", 0));
    let again = core.answer(id, &back.prompt).await;
    assert!(!again.contains("[image"), "{again}");
    assert_eq!(words(&core.messages(id).await[0].parts), "Look at the dot.");
    core.stop().await;
}

/// Lets time pass for all that was said: a core that starts finds that its turns ended `hours` ago.
async fn later(folder: &Folder, core: Core, hours: i64) -> Core {
    core.stop().await;
    ended(folder, hours);
    look_now(folder);
    Core::start(folder).await
}

fn ended(folder: &Folder, hours: i64) {
    let ended = "UPDATE turns SET data = json_set(data, '$.finishedAt', ?1)";
    folder.journal().execute(ended, [Time::now().0 - hours * 60 * 60 * 1000]).unwrap();
}

/// The next core looks at once for what is old.
fn look_now(folder: &Folder) {
    folder.journal().execute("UPDATE timers SET at = 0 WHERE what = '\"Tidy\"'", []).unwrap();
}

#[tokio::test]
async fn what_nobody_reads_any_more_leaves_by_itself() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let reasons = "because it is so ".repeat(50);
    let picture = json!({ "kind": "image", "mimeType": "image/png", "data": PIXEL, "name": "dot.png" });
    let prompt = format!("/think {reasons}\n/show image\n/show diff\n/tool short\nLook at the dot.");
    let asked = json!({ "threadId": id, "prompt": prompt, "attachments": [picture] });
    let turn = core.ask::<turns::Start>(asked).await;
    core.finished(turn.id).await;
    let (said, count) = (core.said(id).await, core.parts(id).await.len());
    let gone = async |core: &Core| tools(core.parts(id).await).iter().map(|call| call.gone).collect::<Vec<_>>();
    let files = || fs::read_dir(folder.data().join("files")).unwrap().count();
    assert_eq!((gone(&core).await, files()), (vec![None; 3], 1));
    // When the index was told of its name.
    let indexed = "SELECT origin FROM words_docsize JOIN parts ON seq = id WHERE head LIKE '{\"type\":\"image\"%'";
    let indexed = || folder.journal().query_row(indexed, [], |row| row.get::<_, i64>(0)).unwrap();
    let since = indexed();

    let core = later(&folder, core, 2).await;
    let kinds = [Some(Gone::Pictures), None, None];
    soon("the pictures of its calls leave", async || gone(&core).await == kinds).await;
    let image = async |core: &Core| match core.messages(id).await[0].parts[1].read().unwrap() {
        Part::Image(image) => image.outline.gone,
        _ => panic!("an image"),
    };
    assert_eq!((image(&core).await, files()), (None, 1), "what was sent is still looked at");

    let core = later(&folder, core, 8 * 24).await;
    let kinds = [Some(Gone::Pictures), Some(Gone::Details), None];
    soon("the rest of them does", async || gone(&core).await == kinds).await;
    soon("the file that nobody shows does too", async || files() == 0).await;
    assert_eq!(
        (image(&core).await, indexed()),
        (Some(true), since),
        "each word that the index loses slows searches down"
    );
    let parts = core.parts(id).await;
    let thoughts = parts.iter().filter_map(|part| match part {
        Part::Thinking(thought) => {
            Some((&*thought.text, thought.title.as_deref().is_some_and(|title| !title.is_empty())))
        }
        _ => None,
    });
    assert_eq!(thoughts.collect::<Vec<_>>(), [("", true)]);
    let calls = tools(parts.clone());
    assert!(
        matches!(&calls[1].documents[..], [Document::Diff { path, new_text, .. }] if path == "src/app.ts" && new_text.is_empty())
    );
    assert_eq!(calls[2].output.as_deref(), Some("short"));

    // What was said is all there, in the same places, and it goes on.
    assert_eq!((core.said(id).await, parts.len()), (said, count));
    let mut core = core;
    core.subscribe(id).await;
    assert_eq!(core.answer(id, "And then?").await, "And then?");
    core.stop().await;
}

/// Its turns ended long ago, and those of their time were gone through by then.
#[tokio::test]
async fn what_comes_in_later_is_gone_through_too() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    // More than are read at once.
    core.turn(id, &["/show diff"; 70].join("\n")).await;
    core.turn(id, "And then?").await;
    core.stop().await;
    ended(&folder, 8 * 24);
    let through = json!({ "hour": Time::now(), "week": Time::now() }).to_string();
    folder.journal().execute("INSERT INTO documents (id, data) VALUES ('faded/turns', ?1)", [through]).unwrap();

    let core = Core::start(&folder).await;
    let point = PointParams { thread_id: id, message_id: core.said_by(Role::User, id).await[1] };
    let fork = async || core.call::<Fork>(ForkParams { point, worktree: false }).await.read().unwrap().id;
    let (fork, undone) = (fork().await, fork().await);
    // What is taken out of this one is not there when it is gone through.
    let first = core.said_by(Role::User, undone).await[0];
    core.rewind(undone, first).await;
    let path = folder.path().join("project");
    let project = core.ask::<projects::Add>(json!({ "path": path })).await.id;
    let account = core.ask::<accounts::Add>(json!({ "providerId": "claude", "label": "mine" })).await;
    let cwd = path.to_string_lossy();
    let name = cwd.replace(|letter: char| !letter.is_ascii_alphanumeric(), "-");
    let file = PathBuf::from(account.isolation_dir.unwrap()).join("projects").join(name).join("c-1.jsonl");
    outside::write(&file, &outside::claude(&cwd));
    let asked = json!({ "projectId": project, "accountId": account.id, "sessionId": "c-1" });
    let brought = core.ask::<imports::Run>(asked).await.read().unwrap().id;
    core.stop().await;
    look_now(&folder);
    let core = Core::start(&folder).await;
    let gone = async |core: &Core, id| {
        let parts = core.messages(id).await.into_iter().flat_map(|message| message.parts);
        tools(parts.map(|part| part.read().unwrap()).collect()).iter().map(|call| call.gone).collect::<Vec<_>>()
    };
    for (later, calls) in [(fork, 70), (brought, 1)] {
        let old = vec![Some(Gone::Details); calls];
        soon("its old turns are gone through", async || gone(&core, later).await == old).await;
    }
    assert_eq!(gone(&core, id).await, [None; 70], "this one was gone through before");
    let late = "SELECT count(*) FROM documents WHERE id LIKE 'late/%'";
    let late = || folder.journal().query_row(late, [], |row| row.get::<_, i64>(0)).unwrap();
    soon("so were they all", async || late() == 0).await;
    assert!(core.unrewind(undone, first).await.is_some());
    assert_eq!(gone(&core, undone).await, [None; 70]);
    core.stop().await;
    look_now(&folder);
    let core = Core::start(&folder).await;
    soon("what was put back too", async || gone(&core, undone).await == [Some(Gone::Details); 70]).await;
    core.stop().await;
}
