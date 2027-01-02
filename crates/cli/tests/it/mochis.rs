//! Mochis: who one is to its agent, what wakes it, and what its person hears of it.

use crate::{
    core::{Core, Folder, commands},
    team::alone,
};
use api::{
    MochiId, ThreadId, Time, capabilities, code,
    messages::{Prompts, Role},
    mochis::{
        Approve, Brain, Changed, Configure, Create, CreateAnswer, Get, GetBrain, GetConfig, GetParams, MochiParams,
        NewSession, PutOnDesk, Root, Save, SaveBrain, SetLimits, SetRoot, Snapshot, Standing, Tell, WatchState, Who,
    },
    notebooks::{AddItem, CloseItem, ListItems, Note, Recall, Write},
    projects::AddCategory,
    routines::{self, Outcome, Routine},
    settings::SettingAsk,
    talk,
    threads::{Archive, Thread, ThreadParams},
    turns::{Finished, Operation, Turn},
};
use serde_json::{Value, json};
use std::path::Path;

/// A mochi that has introduced itself. What it is told goes by at once.
pub async fn born(core: &mut Core, folder: &Folder, name: &str) -> (MochiId, ThreadId) {
    let other = core.thread(folder).await;
    born_beside(core, &other, name).await
}

/// The same on the agent of another conversation.
pub async fn born_beside(core: &mut Core, other: &Thread, name: &str) -> (MochiId, ThreadId) {
    let selection = json!({ "providerId": other.provider_id, "accountId": other.account_id, "model": other.model,
        "effort": null, "permissionMode": "default" });
    let value = json!({ "name": name, "domain": "the printer", "instructions": "/slow 0\nWatch the printer.",
        "avatar": "", "status": "active", "selection": selection });
    let id = core.ask::<Save>(json!({ "value": value })).await.id;
    let thread = snapshot(core).await.sessions.into_iter().find(|session| session.agent_id == id).unwrap().thread_id;
    core.subscribe(thread).await;
    until(core, |snapshot| snapshot.status.iter().any(|status| status.agent_id == id && status.last.is_some())).await;
    (id, thread)
}

pub async fn snapshot(core: &Core) -> Snapshot {
    core.call::<Get>(GetParams::default()).await
}

/// What is shown of the mochis, once it is so.
pub async fn until(core: &mut Core, is_so: impl Fn(&Snapshot) -> bool) -> Snapshot {
    loop {
        let shown = snapshot(core).await;
        if is_so(&shown) {
            return shown;
        }
        core.hear::<Changed>(|_| true).await;
    }
}

/// The next turn of a conversation that nobody asked for, once it is over, with what its agent was told.
pub async fn woken(core: &mut Core, thread: ThreadId, operation: Operation) -> (Turn, String) {
    let is_it = |ended: &Finished| ended.0.thread_id == thread && ended.0.execution.operation == Some(operation);
    let turn = core.hear::<Finished>(is_it).await.0;
    let told = core.messages(thread).await.into_iter().find(|message| message.head.turn_id == turn.id).unwrap();
    (turn, crate::core::words(&told.parts))
}

/// The core goes away, what was to come later is due, and it comes back.
pub async fn back_later(core: Core, folder: &Folder, change: &str) -> Core {
    core.crash().await;
    folder.journal().execute_batch(change).unwrap();
    Core::start(folder).await
}

/// Has the mochis live in another folder, once no pass works in the one they have.
pub async fn settle(core: &mut Core, path: &Path) -> Root {
    loop {
        match core.attempt::<SetRoot>(json!({ "path": path })).await {
            Ok(root) => return root,
            Err(why) => assert!(why.message.contains("once they finish"), "{why:?}"),
        }
        core.hear::<Changed>(|_| true).await;
    }
}

pub async fn routine(core: &Core, id: MochiId, schedule: Value, prompt: &str) -> Routine {
    let value = json!({ "agentId": id, "name": "Look", "prompt": prompt, "schedule": schedule, "enabled": true,
        "nextAt": null, "lastTurnId": null, "lastScheduledAt": null, "check": null });
    core.ask::<routines::Save>(json!({ "value": value })).await
}

/// The moment of a routine went by.
pub fn missed(routine: &Routine) -> String {
    format!(
        "UPDATE timers SET at = 0 WHERE what LIKE '%{0}%'; UPDATE routines SET data = json_set(data, '$.nextAt', 1) WHERE id = '{0}'",
        routine.id
    )
}

pub fn count(folder: &Folder, sql: &str) -> i64 {
    folder.journal().query_row(sql, [], |row| row.get(0)).unwrap()
}

#[tokio::test]
async fn a_mochi_is_told_who_it_is_then_only_what_changed() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    assert!(core.last_words(thread).await.contains("Watch the printer."), "its first turn says who it is");
    let brain = core.call::<GetBrain>(Who { agent_id: Some(id), thread_id: None }).await;
    assert_eq!(std::fs::read_to_string(format!("{}/MEMORY.md", brain.path)).unwrap(), "");

    core.turn(thread, "One.").await;
    assert_eq!(core.last_words(thread).await.trim(), "One.", "it knows who it is");

    core.ask::<Note>(json!({ "agentId": id, "text": "It stands in the hall, behind the blue door" })).await;
    core.turn(thread, "And?").await;
    let told = core.last_words(thread).await;
    assert!(told.starts_with("Boite: your memory was replaced.") && told.contains("the blue door"), "{told}");

    let noted = core.ask::<Note>(json!({ "agentId": id, "text": "It jams\non Mondays" })).await;
    assert!(noted.memory.ends_with(" It jams on Mondays\n"), "{}", noted.memory);
    let older = json!({ "agentId": id, "instructions": "", "memory": "", "expectedRevision": brain.revision });
    assert!(core.refused::<SaveBrain>(older).await.message.contains("revision changed"));
    core.turn(thread, "Two.").await;
    let told = core.last_words(thread).await;
    assert!(
        told.contains("Lines added") && told.contains("It jams on Mondays") && told.trim().ends_with("Two."),
        "{told}"
    );
    assert!(!told.contains("Watch the printer.") && !told.contains("the blue door"), "{told}");

    core.ask::<NewSession>(json!({ "agentId": id, "note": "the toner is on its way" })).await;
    core.turn(thread, "Three.").await;
    let told = core.last_words(thread).await;
    for expected in ["Watch the printer.", "It jams on Mondays", "the toner is on its way"] {
        assert!(told.contains(expected), "a new session knows {expected:?}: {told}");
    }
    core.stop().await;
}

#[tokio::test]
async fn what_comes_while_it_works_is_told_once_and_quietly() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    core.ask::<api::threads::MarkRead>(json!({ "threadId": thread })).await;
    let busy = core.prompt(thread, "/ask Ready?").await;
    let asked = core.hear::<api::questions::Asked>(|_| true).await.0;

    let soon = json!({ "kind": "once", "at": Time::now().0 + 300 });
    let due = routine(&core, id, soon, "/say [quiet] Nothing new.").await;
    for text in ["it opened", "it closed"] {
        core.ask::<Tell>(json!({ "agent": "pixel", "key": "door", "text": text })).await;
    }
    let of = |snapshot: &Snapshot| snapshot.routines.iter().find(|routine| routine.id == due.id).cloned().unwrap();
    until(&mut core, |snapshot| of(snapshot).last_scheduled_at.is_some()).await;
    core.reply(&asked, "yes").await;
    core.finished(busy.id).await;
    let (turn, told) = woken(&mut core, thread, Operation::Routine).await;
    assert!(told.contains("it closed") && !told.contains("it opened"), "{told}");
    assert_eq!(turn.quiet, Some(true));

    let shown = until(&mut core, |snapshot| of(snapshot).last_outcome == Some(Outcome::Quiet)).await;
    assert_eq!(shown.status[0].today.quiet, 1);
    assert_eq!(count(&folder, "SELECT count(*) FROM facts"), 0, "all of it was told");
    core.stop().await;
}

#[tokio::test]
async fn a_routine_missed_while_the_core_was_away_runs_once() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    assert_eq!(snapshot(&core).await.status[0].today.wakes, 0, "its person had it introduce itself");
    let due = routine(&core, id, json!({ "kind": "interval", "everyMinutes": 60 }), "/say The paper is low.").await;
    let mut core = back_later(core, &folder, &missed(&due)).await;
    let of = |snapshot: &Snapshot| snapshot.routines.iter().find(|routine| routine.id == due.id).cloned().unwrap();
    let shown = until(&mut core, |snapshot| of(snapshot).last_outcome == Some(Outcome::Done)).await;
    assert!(of(&shown).next_at.unwrap() > Time::now(), "the next one is to come");
    assert_eq!(shown.status[0].today.wakes, 1);
    assert_eq!(core.last_words(thread).await, "The paper is low.");
    let ran = "SELECT count(*) FROM turns WHERE data ->> '$.execution.operation' = 'routine'";
    assert_eq!(count(&folder, ran), 1, "however many times it was missed");
    let person: Thread = serde_json::from_value(core.open(thread).await).unwrap();
    assert!(person.unread, "a finding is for its person to read");
    core.stop().await;
}

#[tokio::test]
async fn a_routine_that_its_person_runs_says_when_it_ran() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, _) = born(&mut core, &folder, "Pixel").await;
    let to_come = Time(Time::now().0 + 86_400_000);
    for (schedule, is_dated) in [
        (json!({ "kind": "interval", "everyMinutes": 60 }), true),
        // It would be over with its date.
        (json!({ "kind": "once", "at": to_come }), false),
    ] {
        let look = routine(&core, id, schedule, "/say The paper is low.").await;
        core.runs(&look).await;
        let of = |shown: &Snapshot| shown.routines.iter().find(|one| one.id == look.id).cloned().unwrap();
        let ran = until(&mut core, |shown| of(shown).last_outcome == Some(Outcome::Done)).await;
        assert_eq!((of(&ran).last_scheduled_at.is_some(), of(&ran).next_at), (is_dated, look.next_at));
    }
    core.stop().await;
}

#[tokio::test]
async fn a_check_wakes_it_only_for_what_is_new() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let hourly = json!({ "kind": "interval", "everyMinutes": 60 });
    let ink = routine(&core, id, hourly, "/say The ink is low.").await;
    let check = json!({ "id": ink.id, "expectedRevision": ink.revision, "value": { "check": "echo '3 percent'" } });
    core.ask::<routines::Save>(check).await;
    let of = |snapshot: &Snapshot| snapshot.routines.iter().find(|routine| routine.id == ink.id).cloned().unwrap();

    let mut core = back_later(core, &folder, &missed(&ink)).await;
    until(&mut core, |snapshot| of(snapshot).last_outcome == Some(Outcome::Done)).await;
    let told = core.messages(thread).await.iter().map(|message| crate::core::words(&message.parts)).collect::<String>();
    assert!(told.contains("check printed something new") && told.contains("Output: \"3 percent\""), "{told}");

    let mut core = back_later(core, &folder, &missed(&ink)).await;
    until(&mut core, |snapshot| of(snapshot).last_outcome == Some(Outcome::Nothing)).await;
    let ran = "SELECT count(*) FROM turns WHERE data ->> '$.execution.operation' = 'routine'";
    assert_eq!(count(&folder, ran), 1, "the same again costs no turn");
    core.stop().await;
}

/// A command that says it began, then prints once it may.
fn holds(began: &Path, go: &Path) -> String {
    let [began, go] = [began.display(), go.display()];
    if cfg!(windows) {
        format!("New-Item '{began}' | Out-Null; while (!(Test-Path '{go}')) {{ sleep -m 50 }}; echo alpha")
    } else {
        format!("touch '{began}'; until [ -e '{go}' ]; do sleep 0.05; done; echo alpha")
    }
}

/// What a command printed says nothing of the one that took its place while it ran.
#[tokio::test]
async fn a_check_that_changes_while_it_runs_is_looked_at_anew() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let hourly = json!({ "kind": "interval", "everyMinutes": 60 });
    let ink = routine(&core, id, hourly, "/say The ink is low.").await;
    let [began, go] = ["began", "go"].map(|name| folder.path().join(name));
    let slow = holds(&began, &go);
    let change = async |core: &Core, check: &str| {
        core.ask::<routines::Save>(json!({ "id": ink.id, "value": { "check": check } })).await;
    };
    change(&core, &slow).await;
    let mut core = back_later(core, &folder, &missed(&ink)).await;
    crate::core::soon("its check runs", async || began.exists()).await;
    change(&core, "echo beta").await;
    std::fs::write(&go, "").unwrap();
    let is_done = |one: &Routine| one.id == ink.id && one.last_outcome == Some(Outcome::Done);
    until(&mut core, |snapshot| snapshot.routines.iter().any(is_done)).await;
    let told = core.messages(thread).await.iter().map(|message| crate::core::words(&message.parts)).collect::<String>();
    assert!(told.contains("Check: \"echo beta\"\nOutput: \"beta\""), "{told}");
    assert!(!told.contains("alpha"), "{told}");
    core.stop().await;
}

/// One that its person turned off while it ran runs no other command.
#[tokio::test]
async fn a_check_that_changes_while_its_routine_goes_off_is_not_run() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, _) = born(&mut core, &folder, "Pixel").await;
    let hourly = json!({ "kind": "interval", "everyMinutes": 60 });
    let ink = routine(&core, id, hourly, "/say The ink is low.").await;
    let [began, go, other] = ["began", "go", "other"].map(|name| folder.path().join(name));
    let slow = holds(&began, &go);
    core.ask::<routines::Save>(json!({ "id": ink.id, "value": { "check": slow } })).await;
    let mut core = back_later(core, &folder, &missed(&ink)).await;
    crate::core::soon("its check runs", async || began.exists()).await;
    let off = json!({ "check": format!("echo no > '{}'", other.display()), "enabled": false });
    core.ask::<routines::Save>(json!({ "id": ink.id, "value": off })).await;
    std::fs::write(&go, "").unwrap();
    let is_skipped = |one: &Routine| one.id == ink.id && one.last_outcome == Some(Outcome::Skipped);
    until(&mut core, |snapshot| snapshot.routines.iter().any(is_skipped)).await;
    assert!(!other.exists());
    core.stop().await;
}

/// Two of one name cannot be told apart, and an agent that names one reaches neither.
#[tokio::test]
async fn two_mochis_never_have_one_name() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (pixel, own) = born(&mut core, &folder, "Pixel").await;
    let (ink, _) = born(&mut core, &folder, "Ink").await;
    let of = async |id: MochiId| snapshot(&core).await.profiles.into_iter().find(|one| one.id == id).unwrap();
    let change = async |id: MochiId, value: Value| json!({ "id": id, "expectedRevision": of(id).await.revision, "value": value });
    let new = json!({ "value": { "name": " pixel ", "domain": "", "instructions": "", "avatar": "", "status": "active",
        "selection": of(pixel).await.own.selection } });
    for taken in [new, change(ink, json!({ "name": "PIXEL" })).await] {
        let refused = core.refused::<Save>(taken).await;
        assert!(refused.message.contains("Another mochi is already named Pixel"), "{}", refused.message);
        assert_eq!(refused.data.unwrap()["says"], "mochi-name");
    }
    // Its own name, in other letters, is not taken, and one that was put away leaves its own.
    core.ask::<Save>(change(pixel, json!({ "name": "pixel" })).await).await;
    core.ask::<Save>(change(pixel, json!({ "status": "archived" })).await).await;
    core.ask::<Save>(change(ink, json!({ "name": "Pixel" })).await).await;
    let back = core.refused::<Save>(change(pixel, json!({ "status": "active" })).await).await;
    assert_eq!(back.data.unwrap()["says"], "mochi-name");
    // Nor does it come back with its conversation.
    let back = core.refused::<Archive>(json!({ "threadId": own, "archived": false })).await;
    assert_eq!(back.data.unwrap()["says"], "mochi-name");
    assert_eq!(of(pixel).await.own.status, Standing::Archived);
    core.stop().await;
}

#[tokio::test]
async fn its_conversation_has_no_copy() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (_, thread) = born(&mut core, &folder, "Pixel").await;
    let can = core.ask::<capabilities::Get>(json!({ "threadId": thread })).await.fork;
    assert_eq!((can.seeded.reason, can.native.available), (Some(capabilities::Reason::AgentSession), false));
    let last = core.messages(thread).await.pop().unwrap().head.id;
    let copied = json!({ "threadId": thread, "messageId": last, "worktree": false });
    let why = core.refused::<api::branches::Fork>(copied).await;
    assert!(why.message.contains("no project to fork into"), "{why:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_wake_that_fails_is_told_again_later() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    // It says nothing before it fails: one that began to answer was told.
    let silent = "/fail No paper.\n/say Never said.";
    let due = routine(&core, id, json!({ "kind": "interval", "everyMinutes": 60 }), silent).await;
    let of = |snapshot: &Snapshot| snapshot.routines.iter().find(|routine| routine.id == due.id).cloned().unwrap();
    let mut core = back_later(core, &folder, &missed(&due)).await;
    until(&mut core, |snapshot| of(snapshot).last_outcome == Some(Outcome::Error)).await;
    let waits = "SELECT count(*) FROM facts JOIN timers ON what LIKE '%Facts%' WHERE turn IS NULL AND tries = 1";
    assert_eq!(count(&folder, waits), 0, "it goes on by itself first, with what it has to tell");

    assert!(core.ask::<api::turns::CancelRetry>(json!({ "threadId": thread })).await.cancelled);
    assert_eq!(count(&folder, waits), 1);
    let mut core =
        back_later(core, &folder, "UPDATE facts SET at = 0; UPDATE timers SET at = 0 WHERE what LIKE '%Facts%'").await;
    until(&mut core, |snapshot| snapshot.status[0].today.wakes == 2).await;
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_on_its_desk_tells_it_how_it_ended() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let other = core.thread(&folder).await.id;
    let watch = json!({ "agentId": id, "watchThreadId": other, "watched": true });
    assert!(core.ask::<PutOnDesk>(watch).await.is_some());
    core.turn(other, "/say The build is broken.").await;
    assert_eq!(count(&folder, "SELECT count(*) FROM facts"), 1);

    let mut core =
        back_later(core, &folder, "UPDATE facts SET at = 0; UPDATE timers SET at = 0 WHERE what LIKE '%Facts%'").await;
    until(&mut core, |snapshot| snapshot.status[0].today.wakes == 1).await;
    let told = core.messages(thread).await.iter().map(|message| crate::core::words(&message.parts)).collect::<String>();
    assert!(told.contains("The build is broken."), "{told}");
    core.stop().await;
}

#[tokio::test]
async fn it_leads_the_conversations_it_starts() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (_, thread) = born(&mut core, &folder, "Pixel").await;
    core.turn(thread, "/run boite thread new project '/say The ink is dry.' --title Helper").await;
    let has_said = |snapshot: &Snapshot| snapshot.watches.first().is_some_and(|watch| watch.state == WatchState::Idle);
    let watch = until(&mut core, has_said).await.watches.remove(0);
    assert_eq!((watch.origin, count(&folder, "SELECT count(*) FROM facts")), (api::mochis::Origin::Started, 1));
    assert_eq!(count(&folder, "SELECT count(*) FROM letters"), 0, "its desk tells it already");

    // Whatever that conversation allows to other agents.
    let off = json!({ "mode": "off", "resources": "", "remote": false, "paused": false });
    core.ask::<talk::Configure>(json!({ "threadId": watch.thread_id, "config": off })).await;
    core.subscribe(watch.thread_id).await;
    core.prompt(thread, &format!("/run boite send {} 'Then print again.'", watch.thread_id)).await;
    core.hear::<Finished>(|ended| ended.0.thread_id == watch.thread_id).await;
    let read = core.messages(watch.thread_id).await;
    assert!(read.iter().any(|message| crate::core::words(&message.parts).contains("Then print again.")));
    let written = core.call::<Prompts>(ThreadParams { thread_id: watch.thread_id }).await.prompts;
    assert!(written.is_empty(), "a person wrote none of it: {written:?}");
    let by = &json!(read)[0]["parts"][0]["startedBy"];
    assert_eq!(
        (&by["title"], &by["project"]),
        (&json!("Pixel"), &json!("project")),
        "it names the project it works on"
    );
    core.stop().await;
}

#[tokio::test]
async fn a_mochi_that_spent_its_budget_wakes_no_more_and_still_answers() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let mut config = json!(core.call::<GetConfig>(MochiParams { agent_id: id }).await);
    config["dailyBudgetUsd"] = json!(0.5);
    let revision = snapshot(&core).await.profiles[0].revision;
    core.ask::<Configure>(json!({ "agentId": id, "expectedRevision": revision, "config": config })).await;
    // Its agent says what it used and not what that costs: the public price does.
    let spent = "UPDATE turns SET data = json_set(json_remove(data, '$.usage.costUsdEquivalent'),
                   '$.usage.outputTokens', 1000000, '$.execution.effectiveModel', 'claude-opus-5-5')";
    let mut core = back_later(core, &folder, spent).await;
    core.subscribe(thread).await;

    for text in ["one", "two"] {
        core.ask::<Tell>(json!({ "agent": id, "key": text, "text": text })).await;
    }
    let said = core.messages(thread).await.iter().map(|message| crate::core::words(&message.parts)).collect::<String>();
    assert_eq!(said.matches("Skipped a wake").count(), 1, "it says so once: {said}");
    assert_eq!(count(&folder, "SELECT count(*) FROM facts"), 2, "what waits is kept");
    core.turn(thread, "/say Here.").await;
    assert_eq!(core.last_words(thread).await, "Here.");

    core.ask::<SetLimits>(json!({ "paused": true })).await;
    assert_eq!(json!(snapshot(&core).await.status[0].state), "paused");
    core.stop().await;
}

#[tokio::test]
async fn what_it_cost_today_counts_all_that_works_for_it() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (_, thread) = born(&mut core, &folder, "Pixel").await;
    let (child, deep, other) =
        (core.thread(&folder).await.id, core.thread(&folder).await.id, core.thread(&folder).await.id);
    for id in [child, child, deep, other] {
        core.turn(id, "/say Done.").await;
    }
    // The child works for the mochi, and the deep one for the child. A rewind took the turn of the deep one out of it,
    // and the first turn of the child was over two days ago.
    let change = format!(
        "UPDATE threads SET data = json_set(data, '$.parentThreadId', '{thread}') WHERE id = '{child}';
         UPDATE threads SET data = json_set(data, '$.parentThreadId', '{child}') WHERE id = '{deep}';
         UPDATE turns SET data = json_set(data, '$.execution.effectiveModel', 'of no price',
           '$.usage', json_object('inputTokens', 1, 'outputTokens', 1, 'cacheReadTokens', 0, 'cacheWriteTokens', 0,
                                  'costUsdEquivalent', 1)) WHERE thread IN ('{child}', '{deep}', '{other}');
         UPDATE turns SET data = json_set(data, '$.finishedAt', finished - 172800000)
           WHERE rowid = (SELECT min(rowid) FROM turns WHERE thread = '{child}');
         UPDATE turns SET data = json_set(data, '$.threadId', 'out:{deep}') WHERE thread = '{deep}';"
    );
    let core = back_later(core, &folder, &change).await;
    let cost = snapshot(&core).await.status[0].today.cost_usd;
    assert_eq!(format!("{cost:.0}"), "2");
    core.stop().await;
}

#[tokio::test]
async fn it_adds_a_project_once_it_may() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let known = folder.path().join("project");
    let lib = known.join("lib");
    std::fs::create_dir_all(&lib).unwrap();
    let add = format!("/run boite projects add {}", lib.display());

    core.turn(thread, &format!("{add}\n/run boite projects add {}", known.display())).await;
    let said = core.last_words(thread).await;
    assert!(said.contains("the owner has not let Pixel add projects"), "{said}");
    assert!(said.contains("Already a project; nothing changed."), "{said}");

    let mut config = json!(core.call::<GetConfig>(MochiParams { agent_id: id }).await);
    config["addProjects"] = json!(true);
    let revision = snapshot(&core).await.profiles[0].revision;
    core.ask::<Configure>(json!({ "agentId": id, "expectedRevision": revision, "config": config })).await;
    core.ask::<AddCategory>(json!({ "name": "Games" })).await;
    let group = |name: &str| format!("/run boite projects category set {name} Games");
    core.turn(thread, &[add, group("lib"), group("project")].join("\n")).await;
    let said = core.last_words(thread).await;
    for expected in ["Added.", " \"Games\": \"lib\"\n", " \"Games\": \"project\", \"lib\""] {
        assert!(said.contains(expected), "{expected}: {said}");
    }
    core.stop().await;
}

#[tokio::test]
async fn it_keeps_what_it_knows_in_files() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let Brain { path, .. } = core.call::<GetBrain>(Who { agent_id: Some(id), thread_id: None }).await;

    let note = json!({ "agentId": id, "name": "Home Lab", "text": "The switch is grey", "about": "the machines" });
    let written = core.ask::<Write>(note).await;
    assert!(written.created && written.text.text.starts_with("# home-lab: the machines\n\n- 2"), "{written:?}");
    let item = json!({ "agentId": id, "text": "Order | toner", "waits": "user", "due": "2026-12-24" });
    let added = core.ask::<AddItem>(item).await.item;
    assert!(
        core.refused::<AddItem>(json!({ "agentId": id, "text": "x", "due": "soon" })).await.message.contains("due:")
    );

    // Its agent reads and changes the same files by its commands.
    let prompt = format!(
        "/run boite mochi memory --domain home-lab\n/run boite mochi open\n/run boite mochi open close {} delivered\n/run boite mochi recall switch",
        added.id
    );
    core.turn(thread, &prompt).await;
    let said = core.last_words(thread).await;
    for expected in ["The switch is grey", "waits user: Order / toner", "\"items\":0,", "notebook home-lab: "] {
        assert!(said.contains(expected), "{expected}: {said}");
    }
    let archive = std::fs::read_to_string(format!("{path}/memories-archive.md")).unwrap();
    assert!(archive.contains("closed: delivered"), "{archive}");
    assert!(core.ask::<ListItems>(json!({ "agentId": id })).await.items.is_empty());
    core.refused::<CloseItem>(json!({ "agentId": id, "id": added.id })).await;
    let found = core.ask::<Recall>(json!({ "agentId": id, "query": "toner" })).await;
    assert_eq!(json!(found.hits[0].source), "archive");
    core.stop().await;
}

#[tokio::test]
async fn an_agent_proposes_a_mochi_and_its_person_decides() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "/say Hello.").await;

    let params = json!({ "threadId": thread, "name": "Ink", "instructions": "/slow 0", "projects": ["project"] });
    assert!(core.refused::<Create>(params).await.message.contains("no longer entrusted projects"));
    let params =
        json!({ "threadId": thread, "name": "Ink", "instructions": "/slow 0", "projects": [], "model": "echo" });
    let CreateAnswer::Asked(card) = core.ask::<Create>(params.clone()).await else { panic!("nobody was asked") };
    let SettingAsk::Bot { projects, model, .. } = &card.setting else { panic!("{:?}", card.setting) };
    assert!(projects.is_empty() && model == "Echo", "{model}");
    let again = core.refused::<Create>(json!({ "threadId": thread, "name": "ink" })).await;
    assert!(again.message.contains("already open") && again.data.unwrap()["field"] == "name", "{}", again.message);
    let decline = json!({ "threadId": thread, "questionId": card.question_id, "optionIds": ["refuse"], "text": null });
    core.ask::<api::questions::Answer>(decline).await;
    core.hear::<Finished>(|ended| ended.0.thread_id == thread).await;
    assert!(core.last_words(thread).await.contains("declined: the user did not create the mochi \"Ink\""));
    assert!(snapshot(&core).await.profiles.is_empty());
    let gone = core.refused::<Approve>(json!({ "threadId": thread, "questionId": card.question_id })).await;
    assert_eq!((gone.code, &gone.data.unwrap()["field"]), (code::NOT_FOUND, &json!("questionId")));

    let CreateAnswer::Asked(card) = core.ask::<Create>(params.clone()).await else { panic!("nobody was asked") };
    let made = core.ask::<Approve>(json!({ "threadId": thread, "questionId": card.question_id })).await;
    let turn = core.hear::<Finished>(|ended| ended.0.thread_id == thread).await.0;
    let read = core.messages(thread).await;
    let own = read.iter().find(|one| one.head.turn_id == turn.id && one.head.role == Role::User);
    let own = crate::core::words(&own.expect("the person said so").parts);
    let asked = "> Create the mochi \"Ink\", which runs with full access to this machine\n\napproved: the mochi";
    let known = format!("({}); its conversation is {}, and", made.agent.id, made.thread_id.unwrap());
    assert!(own.starts_with(asked) && own.contains(&known), "{own}");
    let again = core.refused::<Approve>(json!({ "threadId": thread, "questionId": card.question_id })).await;
    assert!(again.message.contains("is no open mochi card of thread"), "{}", again.message);

    let twin = core.refused::<Create>(json!({ "threadId": thread, "name": "ink" })).await.message;
    assert!(twin.contains("a mochi named \"Ink\" already exists"));
    core.set(json!({ "agentBotCreation": "free" })).await;
    let CreateAnswer::Made(made) = core.ask::<Create>(json!({ "threadId": thread, "name": "Quill" })).await else {
        panic!("a card where the person asked for none")
    };
    assert_eq!((&*made.agent.own.name, made.agent.own.selection.effort.as_deref()), ("Quill", None));
    core.turn(thread, &commands(["settings mochi create Sepia"])).await;
    let shown = snapshot(&core).await;
    let sepia = shown.profiles.iter().find(|profile| profile.own.name == "Sepia").expect("an agent makes one");
    assert!(shown.routines.iter().any(|routine| routine.agent_id == sepia.id), "with its morning brief");
    core.turn(thread, "/run boite settings mochi create Pen --instructions brief").await;
    let said = core.last_words(thread).await;
    assert!(said.contains("created: Pen (") && said.contains("writes to it"), "{said}");
    core.stop().await;
}
