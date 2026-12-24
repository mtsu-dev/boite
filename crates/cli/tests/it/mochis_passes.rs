//! What is done for a mochi beside its conversation: its routines apart, and the passes over its memory.

use crate::{
    brain,
    core::{Core, Folder, sh, soon, words},
    mochis::{back_later, born, count, missed, routine, snapshot, until, woken},
    team::alone,
};
use api::{
    MochiId,
    brain::Configure,
    mochis::{GetBrain, NewSession, PassStatus, Save, Snapshot, Who},
    notebooks::{ListTidies, Note, TidyStatus, UndoTidy},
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
    core.prompt(thread, "Hello.").await;
    until(&mut core, state(PassStatus::Running)).await;
    until(&mut core, state(PassStatus::Error)).await;
    let long = "a".repeat(17_000);
    let more = format!("/pass SUMMARY: More.\n<memory>\n/pass SUMMARY: no change\n{long}\n</memory>");
    fs::write(format!("{path}/MEMORY.md"), more).unwrap();
    core.prompt(thread, "/slow 0\nMore.").await;
    let last = until(&mut core, state(PassStatus::Unchanged)).await.status[0].memory.clone().unwrap();
    assert_eq!(count(&folder, &format!("SELECT count(*) FROM turns WHERE thread = '{}'", last.thread_id)), 2);
    core.stop().await;
}

#[tokio::test]
async fn a_night_puts_its_memory_in_order_and_can_be_undone() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let path = core.call::<GetBrain>(Who { agent_id: Some(id), thread_id: None }).await.path;
    let old = "- [abc] waits other: The shop delivers | opened 2020-01-01\n";
    fs::write(format!("{path}/OPEN.md"), old).unwrap();
    fs::write(format!("{path}/MEMORY.md"), "# Printer\n- It is grey.\n- The ink is low.\n").unwrap();
    let night =
        "SUMMARY: In order.\n<memory>\n# Printer\n- It is grey.\n</memory>\n<note>\nThe ink was bought.\n</note>";
    core.turn(thread, &pass(night)).await;
    until(&mut core, |shown| shown.status[0].memory.as_ref().is_some_and(|last| last.status != PassStatus::Running))
        .await;
    // Yesterday, as far as the night knows.
    fs::write(format!("{path}/MEMORY.md"), "# Printer\n- It is grey.\n- The ink is low.\n").unwrap();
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
    assert_eq!(memory(&path), "# Printer\n- It is grey.\n");
    let archive = || fs::read_to_string(format!("{path}/memories-archive.md")).unwrap_or_default();
    assert!(archive().contains("out of MEMORY.md: The ink is low."), "{}", archive());

    // Undone unless somebody wrote there since.
    core.ask::<Note>(json!({ "agentId": id, "text": "The tray is full" })).await;
    let refused = core.refused::<UndoTidy>(json!({ "agentId": id })).await.message;
    assert!(refused.contains("changed since that tidy: MEMORY.md"), "{refused}");
    core.turn(thread, "/run boite mochi tidy undo --force\n/run boite mochi tidy").await;
    let said = core.last_words(thread).await;
    let restored = r#""restored":["MEMORY.md","OPEN.md","memories-archive.md"]"#;
    assert!(said.contains(restored) && said.contains("\"undone\":\"20"), "{said}");
    assert_eq!(memory(&path), "# Printer\n- It is grey.\n- The ink is low.\n");
    assert_eq!((fs::read_to_string(format!("{path}/OPEN.md")).unwrap(), archive()), (old.into(), String::new()));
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
