//! What is done for a mochi beside its conversation: its routines apart, and the passes over its memory.

use crate::{
    brain,
    commands::boite,
    core::{Core, Folder, script as script_at, sh, soon, words},
    mochis::{back_later, born, count, missed, routine, snapshot, until, woken},
    providers::describe,
    team::alone,
};
use api::{
    MochiId,
    brain::Configure,
    logs::{Level, Line},
    mochis::{GetBrain, NewSession, PassStatus, Save, Snapshot, Who},
    notebooks::{ListTidies, Note, TidyStatus, UndoTidy},
    providers::SetEnabled,
    routines::{Checkpoints, Noticed, Outcome, Routine, Run, Save as SaveRoutine},
    threads::{Archive, Thread},
    turns::{Finished, Operation},
};
use client::Client;
use serde_json::{Value, json};
use std::fs;

/// A script that the agent of a pass runs, and that waits for the file `go`.
pub fn script(folder: &Folder, commands: &str) -> String {
    let (path, place) = (folder.path().join("look.sh"), sh(folder.path()));
    let waits = "while [ ! -e go ]; do sleep 0.02; done; rm go";
    fs::write(&path, format!("cd '{place}'\n{commands}\n{waits}\n")).unwrap();
    format!("/run sh {}", path.display())
}

pub fn go(folder: &Folder) {
    fs::write(folder.path().join("go"), "").unwrap();
}

pub async fn apart(core: &Core, id: MochiId, prompt: &str) -> Routine {
    let made = routine(core, id, json!({ "kind": "interval", "everyMinutes": 60 }), prompt).await;
    let change = json!({ "id": made.id, "expectedRevision": made.revision, "value": { "apart": true } });
    core.ask::<SaveRoutine>(change).await
}

pub fn run(routine: &Routine, request: &str) -> Value {
    json!({ "routineId": routine.id, "requestId": request })
}

#[tokio::test]
async fn a_routine_apart_tells_its_mochi_only_what_is_new() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    core.ask::<Note>(json!({ "agentId": id, "text": "The tray is grey" })).await;
    let brain = core.call::<GetBrain>(Who { agent_id: Some(id), thread_id: None }).await;
    let kept = format!(
        "INSERT INTO facts (mochi, key, text, wakes, needs, at) VALUES ('{id}', 'door', 'It opened.', 0, 0, 1), ('{id}', 'bell', 'Who rings?', 0, 1, 2)"
    );
    let mut core = back_later(core, &folder, &kept).await;
    core.subscribe(thread).await;

    // It reads as its mochi and may not act.
    let look = script(
        &folder,
        "boite mochi memory > memory 2>&1; boite mochi remember Nothing > noted 2>&1; boite ask Really? > asked 2>&1
        printf 'First.\\n## Summary\\nLooked.\\n## Checked\\nThe tray.\\n## Report\\nPriority: today\\n'",
    );
    let tray = apart(&core, id, &format!("{look}\n/say The tray is empty.")).await;
    let began = core.ask::<Run>(run(&tray, "one")).await;
    let running = snapshot(&core).await.status.remove(0).passes;
    assert_eq!(running.len(), 1);
    assert!(core.refused::<Run>(run(&tray, "two")).await.message.contains("still runs"));
    core.turn(thread, "/say I am free.").await;
    assert_eq!(core.last_words(thread).await, "I am free.", "its person has it for them meanwhile");
    go(&folder);
    let (_, told) = woken(&mut core, thread, Operation::Event).await;
    for expected in ["priority today", "\"The tray is empty.\"", "- [bell] Who rings?"] {
        assert!(told.contains(expected), "{expected}: {told}");
    }
    assert!(!told.contains("It opened.") && !told.contains("First."), "{told}");
    let read = |name: &str| fs::read_to_string(folder.path().join(name)).unwrap();
    assert!(read("memory").contains("The tray is grey"), "{}", read("memory"));
    assert!(read("noted").contains("refused in a routine pass"), "{}", read("noted"));
    assert!(read("asked").contains("nobody answers a pass"), "{}", read("asked"));
    let prompt = words(&core.messages(running[0].thread_id).await[0].parts);
    for expected in ["The tray is grey", "this is its first pass", "- [door] It opened."] {
        assert!(prompt.contains(expected), "{expected}: {prompt}");
    }
    let shown =
        until(&mut core, |shown| shown.routines.iter().any(|one| one.last_outcome == Some(Outcome::Done))).await;
    assert!(
        shown.status[0].passes.is_empty()
            && count(&folder, "SELECT count(*) FROM passes WHERE data ->> '$.purpose.Routine' IS NOT NULL") == 0
    );
    let last = core.ask::<Checkpoints>(json!({ "agentId": id, "routineId": tray.id })).await.remove(0);
    let text = last.text.unwrap();
    assert!(
        last.outcome == Noticed::Finding && text.contains("## Checked\nThe tray.") && text.contains("bell"),
        "{text}"
    );

    // The same again is no news. What it wrote in the folder of its mochi is undone, and told.
    let wrote = script(&folder, &format!("echo I was here > '{}/MEMORY.md'", sh(brain.path.as_ref())));
    go(&folder);
    let mut core = back_later(core, &folder, &missed(&tray)).await;
    core.subscribe(thread).await;
    let (_, told) = woken(&mut core, thread, Operation::Event).await;
    assert!(told.contains("Boite put back MEMORY.md") && !told.contains("found something"), "{wrote}: {told}");
    assert!(fs::read_to_string(format!("{}/MEMORY.md", brain.path)).unwrap().contains("The tray is grey"));
    assert!(
        began.turn_id
            != snapshot(&core).await.routines.iter().find(|one| one.id == tray.id).unwrap().last_turn_id.unwrap()
    );
    core.stop().await;
}

/// One over the memory reads what others wrote and has to call nothing: whoever has its token gets in no more than a
/// stranger, now and once a person brought its conversation back.
#[tokio::test]
async fn the_token_of_a_pass_that_only_answers_opens_nothing() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, _) = born(&mut core, &folder, "Pixel").await;
    let look = script(&folder, "printenv BOITE_AGENT_TOKEN > said; mv said token");
    let look = apart(&core, id, &look).await;
    core.ask::<Run>(run(&look, "one")).await;
    let thread = snapshot(&core).await.status.remove(0).passes.remove(0).thread_id;
    let path = folder.path().join("token");
    soon("a token", async || path.exists()).await;
    let token = fs::read_to_string(path).unwrap().trim().to_string();
    // It looks around. The same one, if it only answered:
    let seal = |sealed: bool| {
        let sql = "UPDATE documents SET data = json_set(data, '$.sealed', json(?1)) WHERE id = 'child/' || ?2";
        assert_eq!(folder.journal().execute(sql, [sealed.to_string(), thread.to_string()]).unwrap(), 1);
    };
    for sealed in [false, true] {
        seal(sealed);
        assert_eq!(Client::connect(&core.url, &token, "boite").await.is_err(), sealed);
    }
    go(&folder);
    until(&mut core, |shown| shown.status[0].passes.is_empty()).await;

    core.ask::<Archive>(json!({ "threadId": thread, "archived": false })).await;
    core.subscribe(thread).await;
    let token = core.answer(thread, "/run printenv BOITE_AGENT_TOKEN").await.trim().to_string();
    assert!(Client::connect(&core.url, &token, "boite").await.is_err(), "it stays shut");
    seal(false);
    let told = core.answer(thread, "/run boite ask Really? 2>&1").await;
    assert!(told.contains("nobody answers a pass"), "{told}");
    core.stop().await;
}

#[tokio::test]
async fn a_pass_that_fails_is_told_once_and_one_that_is_stopped_never() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    core.subscribe(thread).await;
    let ink = apart(&core, id, "/say Never said.\n/fail No ink.").await;
    let is = |outcome: Outcome| {
        move |shown: &Snapshot| {
            shown.status[0].passes.is_empty() && shown.routines.iter().any(|one| one.last_outcome == Some(outcome))
        }
    };
    core.ask::<Run>(run(&ink, "one")).await;
    let (_, told) = woken(&mut core, thread, Operation::Event).await;
    assert!(told.contains("run apart, failed: \"No ink.\""), "{told}");
    let turn = core.ask::<Run>(run(&ink, "two")).await.turn_id;
    core.hear::<api::mochis::Changed>(|_| true).await;
    until(&mut core, |shown| shown.status[0].passes.is_empty()).await;
    assert_eq!(count(&folder, "SELECT count(*) FROM facts"), 0, "it heard of it: {turn}");
    core.ask::<Run>(run(&ink, "three")).await;
    let (_, told) = woken(&mut core, thread, Operation::Event).await;
    assert!(told.contains("failed apart 3 times in a row"), "{told}");

    let look = script(&folder, "echo");
    let change = json!({ "id": ink.id, "value": { "prompt": look } });
    let revision = snapshot(&core).await.routines.iter().find(|one| one.id == ink.id).unwrap().revision;
    let mut change = change;
    change["expectedRevision"] = json!(revision);
    core.ask::<SaveRoutine>(change).await;
    core.ask::<Run>(run(&ink, "four")).await;
    core.ask::<api::turns::Stop>(json!({ "threadId": thread })).await;
    until(&mut core, is(Outcome::Stopped)).await;
    assert_eq!(count(&folder, "SELECT count(*) FROM facts"), 0);

    // One that takes too long is stopped by the core.
    core.ask::<Run>(run(&ink, "five")).await;
    let mut core =
        back_later(core, &folder, "UPDATE timers SET at = 0 WHERE what LIKE '%pass%' OR what LIKE '%Pass%'").await;
    until(&mut core, is(Outcome::Error)).await;
    core.stop().await;
}

#[tokio::test]
async fn a_pass_does_without_the_brain_of_its_person() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    core.subscribe(thread).await;
    // The turn of whoever reads this one fails.
    let root = brain::make(&folder);
    fs::write(root.join("AGENTS.md"), "a".repeat(70_000)).unwrap();
    core.call::<Configure>(brain::config(&root)).await;
    let ink = apart(&core, id, "/say There is ink.").await;
    core.ask::<Run>(run(&ink, "one")).await;
    let (_, told) = woken(&mut core, thread, Operation::Event).await;
    assert!(told.contains("There is ink."), "{told}");
    core.stop().await;
}

#[tokio::test]
async fn a_brief_is_prepared_apart_and_said_by_the_mochi() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let shown = snapshot(&core).await;
    let mut own = json!(shown.profiles[0]);
    let revision = own["revision"].take();
    for name in ["id", "revision", "createdAt", "updatedAt"] {
        own.as_object_mut().unwrap().remove(name);
    }
    own["notify"] = json!("morning-only");
    core.ask::<Save>(json!({ "id": id, "expectedRevision": revision, "value": own })).await;
    core.ask::<api::notebooks::AddItem>(json!({ "agentId": id, "text": "Order toner", "waits": "user" })).await;
    let found = routine(&core, id, json!({ "kind": "interval", "everyMinutes": 60 }), "/say The ink is low.").await;
    let turn = core.ask::<Run>(run(&found, "one")).await.turn_id;
    assert_eq!(core.finished(turn).await.execution.defer_notification, Some(true), "it waits for the brief");
    core.ask::<api::threads::MarkRead>(json!({ "threadId": thread })).await;

    core.unsubscribe(thread).await;
    let brief = shown.routines.into_iter().find(|one| one.builtin.is_some()).unwrap();
    let change = json!({ "id": brief.id, "expectedRevision": brief.revision, "value": { "prompt": "/say Priority: today\n/say The ink, then the toner." } });
    core.ask::<SaveRoutine>(change).await;
    let turn = core.ask::<Run>(run(&brief, "two")).await.turn_id;
    let pass = core.hear::<Finished>(|_| true).await.0;
    let (_, told) = woken(&mut core, thread, Operation::Event).await;
    assert!(told.contains("write it to the user now as your brief"), "{told}");
    let prompt = words(&core.messages(pass.thread_id).await[0].parts);
    assert_eq!(pass.id, turn);
    for expected in
        ["held for this brief", "\"The ink is low.\"", "blockers first in the brief", "waits user: Order toner"]
    {
        assert!(prompt.contains(expected), "{expected}: {prompt}");
    }
    let thread: Thread = serde_json::from_value(core.open(thread).await).unwrap();
    assert!(thread.unread, "a brief is for its person to read");
    core.stop().await;
}

/// A prompt that the pass over it answers so.
pub fn pass(answer: &str) -> String {
    format!("/pass {answer}")
}

fn memory(folder: &str) -> String {
    fs::read_to_string(format!("{folder}/MEMORY.md")).unwrap()
}

#[tokio::test]
async fn its_memory_learns_from_what_was_said_and_keeps_only_the_words_it_was_told() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let path = core.call::<GetBrain>(Who { agent_id: Some(id), thread_id: None }).await.path;
    core.ask::<api::notebooks::AddItem>(json!({ "agentId": id, "text": "Which ink?", "waits": "user" })).await;
    let state = |wanted: PassStatus| {
        move |shown: &Snapshot| shown.status[0].memory.as_ref().is_some_and(|last| last.status == wanted)
    };
    until(&mut core, state(PassStatus::Unchanged)).await;

    let today = fs::read_to_string(format!("{path}/OPEN.md")).unwrap();
    let item = today.split_once("- [").unwrap().1.split_once(']').unwrap().0.to_string();
    let day = today.rsplit_once("opened ").unwrap().1[..10].to_string();
    let said = format!(
        "SUMMARY: Learned of the ink.\n<memory>\n# Printer\n- Ink: black, see notebooks/ink.md\n- user said \"always bl~ue\" ({day})\n- user said \"in black please\" ({day})\n</memory>\n<notebook name=\"Ink\">\nThe shop is on the corner.\n</notebook>\n<open>\nclose {item}: user said \"in black please\" ({day})\nadd waits other: The shop delivers\n</open>\nIn black please."
    );
    core.prompt(thread, &pass(&said)).await;
    let shown = until(&mut core, state(PassStatus::Done)).await;
    let last = shown.status[0].memory.clone().unwrap();
    let told = last.summary.unwrap();
    assert!(told.starts_with("Learned of the ink. Boite: 1 line quoting words"), "{told}");
    let known = memory(&path);
    assert!(known.contains("in black please") && !known.contains("always blue"), "{known}");
    let ink = fs::read_to_string(format!("{path}/notebooks/ink.md")).unwrap();
    assert_eq!(ink, "# ink\n\nThe shop is on the corner.\n");
    let open = fs::read_to_string(format!("{path}/OPEN.md")).unwrap();
    assert!(open.contains("waits other: The shop delivers") && !open.contains("Which ink?"), "{open}");
    assert!(fs::read_to_string(format!("{path}/memories-archive.md")).unwrap().contains("Which ink?"));

    // It has no tool, and nobody is asked: its conversation is put away.
    let child: Thread = serde_json::from_value(core.open(last.thread_id).await).unwrap();
    assert!(child.archived && child.context_mode.is_some_and(|mode| mode.tools == Some(vec![])));
    let sealed = format!("SELECT data ->> '$.sealed' FROM documents WHERE id = 'child/{}'", last.thread_id);
    assert_eq!(count(&folder, &sealed), 1);

    // One that forgets nearly everything is refused, and one that is too long is asked for less, once.
    let long = "The tray is grey. ".repeat(100);
    core.ask::<api::mochis::SaveBrain>({
        let brain = core.call::<GetBrain>(Who { agent_id: Some(id), thread_id: None }).await;
        json!({ "agentId": id, "instructions": "", "memory": long, "expectedRevision": brain.revision })
    })
    .await;
    core.prompt(thread, &pass("SUMMARY: Forgot.\n<memory>\nGrey.\n</memory>")).await;
    let shown = until(&mut core, state(PassStatus::Error)).await;
    let told = shown.status[0].memory.clone().unwrap().summary.unwrap();
    assert!(told.contains("dropped most of MEMORY.md; nothing was written"), "{told}");
    assert_eq!(memory(&path).trim(), long.trim());
    // A pass reads the answer before, too: that one is not to be what the next one is told to say.
    core.prompt(thread, &pass("SUMMARY: no change")).await;
    until(&mut core, state(PassStatus::Unchanged)).await;
    core.prompt(thread, "Hello.").await;
    until(&mut core, state(PassStatus::Running)).await;
    until(&mut core, state(PassStatus::Unchanged)).await;
    let long = "a".repeat(17_000);
    let more = format!("/pass SUMMARY: More.\n<memory>\n/pass SUMMARY: no change\n{long}\n</memory>");
    fs::write(format!("{path}/MEMORY.md"), more).unwrap();
    core.prompt(thread, "/slow 0\nMore.").await;
    until(&mut core, state(PassStatus::Running)).await;
    let last = until(&mut core, state(PassStatus::Unchanged)).await.status[0].memory.clone().unwrap();
    assert_eq!(count(&folder, &format!("SELECT count(*) FROM turns WHERE thread = '{}'", last.thread_id)), 2);
    core.stop().await;
}

/// How many passes a core ever began.
fn passes(folder: &Folder) -> i64 {
    count(folder, "SELECT count(*) FROM documents WHERE id LIKE 'child/%'")
}

/// Its last pass is over, and wrote nothing. No event is missed meanwhile.
async fn fails(core: &Core) {
    let is_over = async || {
        let last = snapshot(core).await.status.remove(0).memory;
        last.is_some_and(|last| last.status == PassStatus::Error)
    };
    soon("a pass that failed", is_over).await;
}

#[tokio::test]
async fn what_a_pass_that_failed_was_to_read_waits_for_one_that_works() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let path = core.call::<GetBrain>(Who { agent_id: Some(id), thread_id: None }).await.path;
    let state = |wanted: PassStatus| {
        move |shown: &Snapshot| shown.status[0].memory.as_ref().is_some_and(|last| last.status == wanted)
    };
    until(&mut core, state(PassStatus::Unchanged)).await;
    // A pass alone reads the notebook that is named, and does what stands in it.
    fs::create_dir_all(format!("{path}/notebooks")).unwrap();
    let ink = |text: &str| fs::write(format!("{path}/notebooks/ink.md"), text).unwrap();

    // It fails once, without another try before there is something new to read.
    ink("[error]");
    let before = passes(&folder);
    core.prompt(thread, "/slow 0\nThe ink is black.").await;
    fails(&core).await;
    assert_eq!(passes(&folder), before + 1);

    // Then its model has nothing left. The first line that its person is told is that one, and there is one of them.
    ink("[usage-limit:3600000]");
    core.prompt(thread, "/slow 0\nThe paper is white.").await;
    let line = core.hear::<Line>(|line| line.level == Level::Error).await;
    assert_eq!((&*line.event, line.thread_id), ("memory.refused", None), "{}", line.message);
    assert!(line.message.contains("and what was said waits until it is back"), "{}", line.message);
    fails(&core).await;
    core.prompt(thread, "/fail The desk is on fire.").await;
    let line = core.hear::<Line>(|line| line.level == Level::Error).await;
    assert_eq!((&*line.event, line.thread_id), ("turn.failed", Some(thread)), "{}", line.message);
    core.turn(thread, "/slow 0\nThe tray is grey.").await;
    assert_eq!(passes(&folder), before + 2, "a model that has nothing left was asked again");

    // Once it is back, the next pass reads all of it, though nobody says a word.
    ink("It is in the drawer.");
    let later = "UPDATE documents SET data = (SELECT json_group_object(key, 0) FROM json_each(documents.data))
            WHERE id LIKE 'refused/%';
        UPDATE timers SET at = 0 WHERE what LIKE '%efused%'";
    let mut core = back_later(core, &folder, later).await;
    let last = until(&mut core, state(PassStatus::Unchanged)).await.status[0].memory.clone().unwrap();
    let read = words(&core.messages(last.thread_id).await[0].parts);
    for said in ["The ink is black.", "The paper is white.", "The tray is grey."] {
        assert!(read.contains(said), "{said}: {read}");
    }
    assert_eq!(passes(&folder), before + 3);
    assert_eq!(count(&folder, "SELECT count(*) FROM documents WHERE id LIKE 'refused/%'"), 0);
    core.stop().await;
}

/// Claude Code, for whoever pays by the token and has nothing left for its small model.
const UNPAID: &str = r#"
say() { printf '%s\n' "$1"; }
while read -r line; do
    case "$line" in
        *'"type":"user"'*)
            id=${line##*'"uuid":"'}
            say '{"type":"system","subtype":"init","session_id":"s","model":"default"}'
            say "{\"type\":\"command_lifecycle\",\"command_uuid\":\"${id%%\"*}\",\"state\":\"started\"}"
            text='Fine.' error= failed='"is_error":false'
            case "$*" in *haiku*)
                text='API Error: 402 This account has no credits left.'
                error='"error":"unknown",' failed='"is_error":true,"api_error_status":402' ;;
            esac
            said="\"id\":\"m\",\"role\":\"assistant\",\"model\":\"default\",\"content\":[{\"type\":\"text\",\"text\":\"$text\"}]"
            say "{\"type\":\"assistant\",$error\"session_id\":\"s\",\"message\":{$said}}"
            say "{\"type\":\"result\",\"subtype\":\"success\",$failed,\"result\":\"$text\"}" ;;
        *'"control_request"'*)
            id=${line##*'"request_id":"'}
            said="\"subtype\":\"success\",\"request_id\":\"${id%%\"*}\",\"response\":{}"
            say "{\"type\":\"control_response\",\"response\":{$said}}" ;;
    esac
done"#;

#[tokio::test]
async fn a_small_model_that_nobody_pays_for_leaves_its_memory_to_the_model_of_the_mochi() {
    let folder = Folder::new();
    let file = json!([{ "kind": "file", "value": script_at(&folder.path().join("unpaid"), UNPAID) }]);
    let models = json!([{ "id": "big", "name": "Big", "default": true }, { "id": "claude-haiku-5-5", "name": "Haiku" },
        { "id": "openrouter/anthropic/claude-haiku-5.5", "name": "Haiku" }]);
    describe(&folder, "unpaid", file, json!({ "protocol": "claude-sdk", "models": models }));
    let mut core = alone(&folder).await;
    core.ask::<SetEnabled>(json!({ "providerId": "unpaid", "enabled": true })).await;
    let beside = Thread { model: Some("big".into()), ..core.thread_with(&folder, "unpaid").await };
    let value = json!({ "name": "Pixel", "selection": { "providerId": "unpaid", "accountId": beside.account_id,
        "model": "big", "permissionMode": "default" } });
    core.ask::<Save>(json!({ "value": value })).await;
    let line = core.hear::<Line>(|line| line.level == Level::Error).await;
    assert_eq!(line.event, "memory.refused", "{}", line.message);
    assert!(line.message.starts_with("claude-haiku-5-5 refuses to write the memory"), "{}", line.message);
    assert!(line.message.contains("with its own model meanwhile") && line.message.contains("402"), "{}", line.message);
    let is_read = async || {
        let last = snapshot(&core).await.status.remove(0).memory;
        last.is_some_and(|last| last.status == PassStatus::Unchanged)
    };
    soon("a pass that works", is_read).await;

    let thread = snapshot(&core).await.sessions[0].thread_id;
    let ran = || {
        let every = "SELECT group_concat(data ->> 'model', ' ') FROM (SELECT threads.data FROM threads
            JOIN documents ON documents.id = 'child/' || (threads.data ->> 'id') ORDER BY threads.data ->> 'createdAt')";
        folder.journal().query_row(every, (), |row| row.get::<_, String>(0)).unwrap()
    };
    assert_eq!(ran(), "claude-haiku-5-5 big");
    core.turn(thread, "The ink is black.").await;
    assert_eq!(ran(), "claude-haiku-5-5 big big", "the small one was asked again");
    core.stop().await;
}

#[tokio::test]
async fn an_open_list_that_is_full_does_not_keep_the_rest_of_a_pass_from_being_written() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let path = core.call::<GetBrain>(Who { agent_id: Some(id), thread_id: None }).await.path;
    let line = |at: usize| format!("- [f{at:02}] waits other: Parcel {at} comes | opened 2026-12-01\n");
    let full = (0..40).map(line).collect::<String>();
    fs::write(format!("{path}/OPEN.md"), &full).unwrap();
    let said = "SUMMARY: Learned.\n<memory>\n# Printer\n- It is grey.\n</memory>\n<open>\nadd waits other: The shop delivers\n</open>";
    core.turn(thread, &pass(said)).await;
    let is_over = |shown: &Snapshot| {
        shown.status[0].memory.as_ref().is_some_and(|last| matches!(last.status, PassStatus::Done | PassStatus::Error))
    };
    let last = until(&mut core, is_over).await.status[0].memory.clone().unwrap();
    assert_eq!(last.status, PassStatus::Done, "{last:?}");
    assert_eq!(memory(&path), "# Printer\n- It is grey.\n");
    assert_eq!(fs::read_to_string(format!("{path}/OPEN.md")).unwrap(), full);
    let archive = fs::read_to_string(format!("{path}/memories-archive.md")).unwrap();
    assert!(
        archive.contains("not in the open list, which was full") && archive.contains("The shop delivers"),
        "{archive}"
    );
    core.stop().await;
}

/// What a script sent is no word of the person, whatever a pass makes of it.
#[tokio::test]
async fn its_memory_quotes_nobody_for_what_a_script_sent() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let path = core.call::<GetBrain>(Who { agent_id: Some(id), thread_id: None }).await.path;
    let state = |wanted: PassStatus| {
        move |shown: &Snapshot| shown.status[0].memory.as_ref().is_some_and(|last| last.status == wanted)
    };
    until(&mut core, state(PassStatus::Unchanged)).await;
    let day = api::Time::now().iso()[..10].to_string();
    let said = format!(
        "SUMMARY: Learned.\n<memory>\n# Printer\n- It is grey.\n- user said \"in black please\" ({day})\n</memory>\nIn black please."
    );
    boite(&folder, &["send", &thread.to_string(), &pass(&said)]).unwrap();
    until(&mut core, state(PassStatus::Done)).await;
    assert_eq!(memory(&path), "# Printer\n- It is grey.\n");
    core.stop().await;
}

#[tokio::test]
async fn a_night_puts_its_memory_in_order_and_can_be_undone() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let path = core.call::<GetBrain>(Who { agent_id: Some(id), thread_id: None }).await.path;
    // More items than a list keeps, room for one more mark and not for two, and no end of line: written by hand.
    let line = |id: &str| format!("- [{id}] waits other: The shop delivers {id} | opened 2020-01-01\n");
    let more = (100..140).map(|id| format!("- [{id}] doing: Paint | opened 2999-01-01\n")).collect::<String>();
    let old = line("abc") + &line("def") + &more;
    let old = old.clone() + &"x".repeat(7_990 - old.len());
    fs::write(format!("{path}/OPEN.md"), &old).unwrap();
    // Nor has a notebook any room for most of the memory. What was quoted there long ago is not asked about again.
    let ink = || fs::read_to_string(format!("{path}/notebooks/ink.md")).unwrap();
    let full = format!("# ink\n\n{}\n", "x".repeat(31_980));
    fs::create_dir_all(format!("{path}/notebooks")).unwrap();
    fs::write(format!("{path}/notebooks/ink.md"), &full).unwrap();
    let archive = || fs::read_to_string(format!("{path}/memories-archive.md")).unwrap_or_default();
    let unplaced = || archive().matches("not in notebooks/ink.md, which was full: The shop is on the corner.").count();
    let shop =
        format!("- The shop is on the corner.{}\n- user said \"always black\" (2020-01-01)\n", "y".repeat(1_480));
    let known = format!("# Printer\n- It is grey.\n- The ink is low.\n{shop}");
    fs::write(format!("{path}/MEMORY.md"), &known).unwrap();
    let night = format!(
        "SUMMARY: In order.\n<memory>\n# Printer\n- It is grey.\n</memory>\n<notebook name=\"ink\">\n{shop}- user said \"never grey\" (2020-01-01)\n</notebook>\n<note>\nThe ink was bought.\n</note>"
    );
    core.turn(thread, &pass(&night)).await;
    until(&mut core, |shown| shown.status[0].memory.as_ref().is_some_and(|last| last.status != PassStatus::Running))
        .await;
    assert_eq!((&*memory(&path), ink() == full, unplaced()), ("# Printer\n- It is grey.\n", true, 1));
    let before = archive();
    // Yesterday, as far as the night knows.
    fs::write(format!("{path}/MEMORY.md"), &known).unwrap();
    let day = 24 * 60 * 60 * 1_000;
    let yesterday = format!(
        "UPDATE messages SET data = json_set(data, '$.createdAt', (data ->> 'createdAt') - {day});
         DELETE FROM documents WHERE id LIKE 'nights/%'; UPDATE timers SET at = 0 WHERE what LIKE '%ight%'"
    );
    let mut core = back_later(core, &folder, &yesterday).await;
    let notes = loop {
        let nights = core.ask::<ListTidies>(json!({ "agentId": id })).await;
        if !nights.notes.is_empty() {
            break nights.notes;
        }
        core.hear::<api::mochis::Changed>(|_| true).await;
    };
    let note = &notes[0];
    assert!(
        note.status == TidyStatus::Done && note.note.starts_with("The ink was bought.\nBoite: MEMORY.md"),
        "{note:?}"
    );
    assert!(note.note.contains("marked stale [abc]") && note.note.contains("1 line out of MEMORY.md kept"), "{note:?}");
    assert!(!note.note.contains("[def]"), "{note:?}");
    assert!(note.note.contains("notebooks/ink.md had no room for 2 lines"), "{note:?}");
    assert_eq!((ink() == full, unplaced()), (true, 2));
    assert!(archive().contains("always black") && !archive().contains("never grey"), "{}", archive());
    let list = || fs::read_to_string(format!("{path}/OPEN.md")).unwrap();
    assert_eq!(list(), old.replacen("2020-01-01\n", "2020-01-01 | stale\n", 1) + "\n");
    assert_eq!(memory(&path), "# Printer\n- It is grey.\n");
    assert!(archive().contains("out of MEMORY.md: The ink is low."), "{}", archive());

    // Undone unless somebody wrote there since.
    core.ask::<Note>(json!({ "agentId": id, "text": "The tray is full" })).await;
    let refused = core.refused::<UndoTidy>(json!({ "agentId": id })).await.message;
    assert!(refused.contains("changed since that tidy: MEMORY.md"), "{refused}");
    core.turn(thread, "/run boite mochi tidy undo --force\n/run boite mochi tidy").await;
    let said = core.last_words(thread).await;
    let restored = r#""restored":["MEMORY.md","OPEN.md","memories-archive.md"]"#;
    assert!(said.contains(restored) && said.contains("\"undone\":\"20"), "{said}");
    assert_eq!(memory(&path), known);
    assert_eq!((list(), archive()), (old + "\n", before));
    core.stop().await;
}

/// A night with too much to read for the time it has goes on with less at once, from where it stood.
#[tokio::test]
async fn a_long_day_is_read_in_parts_and_none_of_it_is_left_out() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let path = core.call::<GetBrain>(Who { agent_id: Some(id), thread_id: None }).await.path;
    let days = ["Monday", "Tuesday", "Friday"];
    for day in days {
        core.turn(thread, &format!("/slow 0\n{day}: {}", "ink ".repeat(600))).await;
    }
    let rests = async || count(&folder, "SELECT count(*) FROM passes") == 0;
    soon("a memory that rests", rests).await;
    fs::create_dir_all(format!("{path}/notebooks")).unwrap();
    let ink = |text: &str| fs::write(format!("{path}/notebooks/ink.md"), text).unwrap();
    ink("[sleep:600000]");
    let day = 24 * 60 * 60 * 1_000;
    let yesterday = format!(
        "UPDATE messages SET data = json_set(data, '$.createdAt', (data ->> 'createdAt') - {day});
         DELETE FROM documents WHERE id LIKE 'nights/%';
         INSERT INTO documents (id, data) VALUES ('nights/{id}', '{{\"size\":10000}}');
         UPDATE timers SET at = 0 WHERE what LIKE '%ight%'"
    );
    let core = back_later(core, &folder, &yesterday).await;
    let runs = async || core.ask::<ListTidies>(json!({ "agentId": id })).await.running;
    soon("a night that lasts", runs).await;

    // Its time is up. Each of the next ones reads half as much.
    ink("It is in the drawer.");
    let late = "UPDATE passes SET data = json_set(data, '$.at', 0); UPDATE timers SET at = 0 WHERE what LIKE '%ass%'";
    let core = back_later(core, &folder, late).await;
    let is_read = async || {
        let left = "SELECT data ->> 'goal' FROM documents WHERE id LIKE 'nights/%'";
        !core.ask::<ListTidies>(json!({ "agentId": id })).await.running && count(&folder, left) == 0
    };
    soon("all of the day is read", is_read).await;
    let nights: Vec<String> = {
        let every =
            "SELECT data ->> 'id' FROM threads WHERE data ->> 'title' LIKE 'Tidy%' ORDER BY data ->> 'createdAt'";
        let journal = folder.journal();
        let mut every = journal.prepare(every).unwrap();
        every.query_map((), |row| row.get(0)).unwrap().map(Result::unwrap).collect()
    };
    let mut read = vec![];
    for night in &nights[1..] {
        read.push(words(&core.messages(night.parse().unwrap()).await[0].parts));
    }
    let place = |day: &str| read.iter().position(|read| read.contains(&format!("{day}: ink")));
    let places: Vec<_> = days.iter().map(|day| place(day).unwrap_or_else(|| panic!("{day} was never read"))).collect();
    assert!(places.is_sorted(), "{places:?}");
    assert!(places[0] < places[2], "all at once: {places:?}");
    core.stop().await;
}

/// An older core marked a day as read of which it had read the end alone.
#[tokio::test]
async fn a_day_that_an_older_core_cut_is_read_again_once_and_nothing_is_written_twice() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let path = core.call::<GetBrain>(Who { agent_id: Some(id), thread_id: None }).await.path;
    let learned = "SUMMARY: Learned.\n<memory>\n# Printer\n- It is grey.\n</memory>\n<notebook name=\"shop\">\n# shop\n\nIt is on the corner.\n</notebook>\n<open>\nadd waits other: The paper comes\n</open>";
    core.turn(thread, &pass(learned)).await;
    let rests = async || count(&folder, "SELECT count(*) FROM passes") == 0;
    soon("a memory that rests", rests).await;
    let files = || {
        ["MEMORY.md", "OPEN.md", "notebooks/shop.md"].map(|name| fs::read_to_string(format!("{path}/{name}")).unwrap())
    };
    let before = files();
    assert!(before[1].contains("The paper comes") && before[2].contains("on the corner"), "{before:?}");

    let day = 24 * 60 * 60 * 1_000;
    let cut = format!(
        "UPDATE messages SET data = json_set(data, '$.createdAt', (data ->> 'createdAt') - {day});
         DELETE FROM documents WHERE id LIKE 'nights/%';
         INSERT INTO documents (id, data) SELECT 'nights/{id}',
             json_object('until', max(data ->> 'createdAt') + 1, 'tried', 1, 'kept', json_array()) FROM messages;
         UPDATE timers SET at = 0 WHERE what LIKE '%ight%'"
    );
    let nights = || count(&folder, "SELECT count(*) FROM threads WHERE data ->> 'title' LIKE 'Tidy%'");
    let is_over = async || {
        let tried = "SELECT data ->> 'tried' FROM documents WHERE id LIKE 'nights/%'";
        count(&folder, tried) > 1 && rests().await
    };
    let core = back_later(core, &folder, &cut).await;
    soon("a night that is over", is_over).await;
    assert_eq!((nights(), files()), (1, before.clone()));

    // The next night has nothing left to read.
    let next = "UPDATE documents SET data = json_set(data, '$.tried', 1) WHERE id LIKE 'nights/%';
        UPDATE timers SET at = 0 WHERE what LIKE '%ight%'";
    let core = back_later(core, &folder, next).await;
    soon("another night that is over", is_over).await;
    assert_eq!((nights(), files()), (1, before));
    core.stop().await;
}

/// As a pass after an answer, it is asked once more, and keeps the rest of what it said.
#[tokio::test]
async fn a_night_whose_memory_is_too_long_is_asked_for_a_shorter_one() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let path = core.call::<GetBrain>(Who { agent_id: Some(id), thread_id: None }).await.path;
    core.turn(thread, "/slow 0\nMore.").await;
    until(&mut core, |shown| shown.status[0].memory.as_ref().is_some_and(|last| last.status != PassStatus::Running))
        .await;
    // What it reads of its memory is what it is told to say, and then what it is told to say of that.
    let kept = format!("- The shop has a notebook.\n- {}", "b".repeat(6_000));
    let shorter = format!("/pass SUMMARY: Shorter.\n<~~memory>\n{kept}\n</~~memory>");
    let long = format!(
        "/pass SUMMARY: More.\n<memory>\n{shorter}\n{}\n</memory>\n<notebook name=\"shop\">\nIt is on the corner.\n</notebook>\n<note>\nThe shop has a notebook.\n</note>",
        "a".repeat(17_000)
    );
    fs::write(format!("{path}/MEMORY.md"), long).unwrap();
    let day = 24 * 60 * 60 * 1_000;
    let yesterday = format!(
        "UPDATE messages SET data = json_set(data, '$.createdAt', (data ->> 'createdAt') - {day});
         DELETE FROM documents WHERE id LIKE 'nights/%'; UPDATE timers SET at = 0 WHERE what LIKE '%ight%'"
    );
    let core = back_later(core, &folder, &yesterday).await;
    let is_over = async || !core.ask::<ListTidies>(json!({ "agentId": id })).await.notes.is_empty();
    soon("a night that is over", is_over).await;
    let note = core.ask::<ListTidies>(json!({ "agentId": id })).await.notes.remove(0);
    assert!(note.status == TidyStatus::Done && note.note.starts_with("The shop has a notebook."), "{note:?}");
    assert_eq!(memory(&path), format!("{kept}\n"));
    assert_eq!(fs::read_to_string(format!("{path}/notebooks/shop.md")).unwrap(), "# shop\n\nIt is on the corner.\n");
    let asked = |what: &str| {
        let its = "SELECT id FROM threads WHERE data ->> 'title' LIKE 'Tidy%'";
        count(&folder, &format!("SELECT {what} FROM turns WHERE thread IN ({its})"))
    };
    assert_eq!(asked("count(*)"), 2);
    let used = note.usage.unwrap().output_tokens;
    assert_eq!(asked("sum(data ->> '$.usage.outputTokens')"), i64::try_from(used).unwrap());
    core.stop().await;
}

#[tokio::test]
async fn a_mochi_that_is_put_away_at_birth_introduces_itself_later() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let other = core.thread(&folder).await;
    let value = json!({ "name": "Ink", "instructions": "/slow 0", "status": "paused", "selection": {
        "providerId": other.provider_id, "accountId": other.account_id, "model": other.model, "permissionMode": "default" } });
    let born = core.ask::<Save>(json!({ "value": value })).await;
    let thread = snapshot(&core).await.sessions[0].thread_id;
    core.ask::<NewSession>(json!({ "agentId": born.id, "note": "Next: the changelog." })).await;
    let shown = core.open(thread).await;
    assert_eq!(shown["turns"], json!([]), "it was told to introduce itself");
    assert_eq!(
        shown["messages"][0]["parts"][0]["newConversation"],
        json!({ "by": "user", "note": "Next: the changelog." })
    );

    let awake = json!({ "id": born.id, "expectedRevision": born.revision, "value": { "status": "active" } });
    core.ask::<Save>(awake).await;
    let (_, told) = woken(&mut core, thread, Operation::Event).await;
    assert!(told.starts_with("You were just created."), "{told}");
    core.stop().await;
}
