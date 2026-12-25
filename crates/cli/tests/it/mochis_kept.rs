//! What a mochi goes on knowing, and what of it lasts, when something around it is not as it was.

use crate::{
    core::{Core, Folder, soon},
    mochis::{born, born_beside, count, missed, routine, snapshot, until},
    mochis_passes::{apart, go, pass, run, script},
    team::alone,
};
use api::{
    Empty, ThreadId, Time,
    messages::{Part, PartChanged},
    mochi_settings::{Apply, Request},
    mochis::{self, Configure, GetBrain, NewSession, PassStatus, PutOnDesk, SetLimits, SetRoot, Snapshot},
    notebooks::{List, ListItems, Recall, Write},
    projects,
    questions::Asked,
    routines::{Checkpoints, Outcome, Run, Save, Schedule},
    threads::{Remove, Snooze},
    trash,
};
use serde_json::{Value, json};
use std::fs;

#[tokio::test]
async fn it_reads_which_of_its_routines_run_apart() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let hourly = json!({ "kind": "interval", "everyMinutes": 60 });
    let beside = routine(&core, id, hourly, "Look at the tray.").await;
    let away = apart(&core, id, "Look at the ink.").await;
    let told = core.answer(thread, "One.").await;
    let line = |id: api::RoutineId| told.lines().find(|line| line.contains(&id.to_string())).unwrap().to_string();
    assert!(line(away.id).ends_with(", runs apart") && !line(beside.id).contains("apart"), "{told}");
    let change = json!({ "id": away.id, "expectedRevision": away.revision, "value": { "apart": false } });
    core.ask::<Save>(change).await;
    let told = core.answer(thread, "Two.").await;
    let line = told.lines().find(|line| line.contains(&away.id.to_string()));
    assert!(line.is_some_and(|line| !line.contains("apart")), "it hears of it: {told}");
    core.stop().await;
}

#[tokio::test]
async fn it_reads_how_to_reach_work_that_is_elsewhere() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (_, thread) = born(&mut core, &folder, "Pixel").await;
    let told = core.last_words(thread).await;
    for way in [
        "`boite thread move <project> <id>`",
        "`<machine>/<thread-id>`",
        "`boite thread new <machine>/<project> <brief>`",
        "`boite delegate spawn <brief> --machine <machine> --project <project>`",
    ] {
        assert!(told.contains(way), "{way}: {told}");
    }
    core.stop().await;
}

#[tokio::test]
async fn it_reads_of_each_other_mochi_on_one_line() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let selection = snapshot(&core).await.profiles.into_iter().find(|one| one.id == id).unwrap().own.selection;
    let domain = format!("Keeps the ledger.\n\nPaused.\n{}", "And the stock. ".repeat(30));
    let value = json!({ "name": "Iris", "domain": domain, "instructions": "", "avatar": "", "status": "active",
        "selection": selection });
    core.ask::<mochis::Save>(json!({ "value": value })).await;
    let told = core.answer(thread, "One.").await;
    let line = told.lines().find(|line| line.starts_with("- Iris (")).unwrap_or_else(|| panic!("{told}"));
    assert!(line.contains(": Keeps the ledger. Paused. And the stock.") && line.ends_with("..."), "{line}");
    assert!(line.chars().count() < 250, "a role is told by its start: {line}");
    core.stop().await;
}

#[tokio::test]
async fn it_reads_since_when_its_desk_is_silent() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let other = core.thread(&folder).await.id;
    core.ask::<PutOnDesk>(json!({ "agentId": id, "watchThreadId": other, "watched": true })).await;
    let turn = core.prompt(other, "Wait.\n/pause 60000").await;
    core.hear::<PartChanged>(|part| matches!(part.part.read(), Ok(Part::Text(_)))).await;
    let long_ago = Time(Time::now().0 - 21 * 60_000);
    let silent = format!("UPDATE runs SET data = json_set(data, '$.seen', {}) WHERE id = '{other}'", long_ago.0);
    folder.journal().execute_batch(&silent).unwrap();
    core.ask::<NewSession>(json!({ "agentId": id, "note": "Go on." })).await;
    let told = core.answer(thread, "Three.").await;
    assert!(told.contains(&format!(r#""silentSince":"{}""#, long_ago.iso())), "{told}");
    core.stop_turn(&turn).await;
    core.stop().await;
}

#[tokio::test]
async fn a_file_that_another_program_wrote_stops_nothing() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let home = std::path::PathBuf::from(core.ask::<GetBrain>(json!({ "agentId": id })).await.path);
    core.ask::<Write>(json!({ "agentId": id, "name": "Ink", "text": "It is black" })).await;
    fs::write(home.join("MEMORY.md"), b"- The caf\xe9 is shut.\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(home.join("MEMORY.md"), home.join("notebooks/linked.md")).unwrap();
    let told = core.answer(thread, "One.").await;
    assert!(told.contains("- The caf\u{fffd} is shut."), "{told}");
    let shelf = core.ask::<List>(json!({ "agentId": id })).await.notebooks;
    assert_eq!(shelf.iter().map(|one| &*one.name).collect::<Vec<_>>(), ["ink"]);
    core.stop().await;
}

#[tokio::test]
async fn an_item_that_is_too_long_costs_a_pass_only_its_end() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let said = format!("SUMMARY: One more.\n<open>\nadd waits other: {}\n</open>", "ink ".repeat(100));
    // The one of its birth is over.
    let is_learnt = |shown: &Snapshot| shown.status[0].memory.as_ref().map(|last| last.status);
    until(&mut core, |shown| is_learnt(shown) == Some(PassStatus::Unchanged)).await;
    core.prompt(thread, &pass(&said)).await;
    let is_told = |shown: &Snapshot| {
        let last = shown.status[0].memory.as_ref();
        last.is_some_and(|last| matches!(last.status, PassStatus::Done | PassStatus::Error))
    };
    let last = until(&mut core, is_told).await.status.remove(0).memory.unwrap();
    assert_eq!(last.status, PassStatus::Done, "{last:?}");
    let items = core.ask::<ListItems>(json!({ "agentId": id })).await.items;
    let text = &items[0].text;
    assert!(items.len() == 1 && text.starts_with("ink ink ") && text.chars().count() <= 300, "{items:?}");
    core.stop().await;
}

/// What it said on the way was for the person who read along.
#[tokio::test]
async fn it_recalls_what_its_desk_answered_and_not_what_was_said_on_the_way() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, _) = born(&mut core, &folder, "Pixel").await;
    let other = core.thread(&folder).await.id;
    core.subscribe(other).await;
    core.ask::<PutOnDesk>(json!({ "agentId": id, "watchThreadId": other, "watched": true })).await;
    let turn = core.prompt(other, "It could be granite.\n/ask Ready?\nIt is marble.").await;
    let asked = core.hear::<Asked>(|asked| asked.0.thread_id == other).await.0;
    core.steer(&turn, "Look again.").await;
    core.reply(&asked, "yes").await;
    core.done(turn.id).await;
    assert!(!core.last_words(other).await.contains("granite"));
    let found = async |word: &str| core.ask::<Recall>(json!({ "agentId": id, "query": word })).await.hits.len();
    assert_eq!((found("granite").await, found("marble").await), (0, 1));
    core.stop().await;
}

#[tokio::test]
async fn its_folder_stays_while_a_pass_works_in_it() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, _) = born(&mut core, &folder, "Pixel").await;
    let look = apart(&core, id, &script(&folder, "echo")).await;
    core.ask::<Run>(run(&look, "one")).await;
    let refused = core.refused::<SetRoot>(json!({ "path": folder.path().join("brains") })).await.message;
    assert!(refused.contains("move their brains once they finish"), "{refused}");
    go(&folder);
    core.stop().await;
}

#[tokio::test]
async fn a_brief_that_a_card_moves_keeps_its_days_and_its_place() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (_, thread) = born(&mut core, &folder, "Pixel").await;
    let brief = snapshot(&core).await.routines.into_iter().find(|one| one.builtin.is_some()).unwrap();
    let schedule = |time: &str| json!({ "kind": "daily", "time": time, "days": [1, 2], "timezone": "Asia/Tokyo" });
    core.ask::<Save>(json!({ "id": brief.id, "value": { "schedule": schedule("09:00") } })).await;
    let card = json!({ "threadId": thread, "key": "morningBrief", "value": "07:30", "reason": "Why." });
    let card = core.ask::<Request>(card).await;
    core.ask::<Apply>(json!({ "threadId": thread, "questionId": card.question_id })).await;
    let shown = snapshot(&core).await.routines.into_iter().find(|one| one.id == brief.id).unwrap();
    let wanted: Schedule = serde_json::from_value(schedule("07:30")).unwrap();
    assert_eq!(json!(shown.schedule), json!(wanted));
    core.stop().await;
}

/// Its mochi is at work when it is due, and may not run it any more once it is free.
#[tokio::test]
async fn a_routine_that_waits_goes_with_what_lets_it_run() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let other = core.thread(&folder).await.id;
    let ink = routine(&core, id, json!({ "kind": "interval", "everyMinutes": 60 }), "Look at the ink.").await;
    let news = folder.path().join("news");
    let prints = |text| fs::write(&news, text).unwrap();
    let change = json!({ "id": ink.id, "value": { "check": format!("cat '{}'", news.display()) } });
    core.ask::<Save>(change).await;
    let waiting = || count(&folder, "SELECT count(*) FROM facts WHERE key LIKE 'routine:%' AND turn IS NULL");
    let is_due = async || {
        folder.journal().execute_batch(&missed(&ink)).unwrap();
        // The core looks at its timers when one is set.
        let until = Time::now().0 + 60_000;
        core.ask::<Snooze>(json!({ "threadId": other, "until": until })).await;
    };
    let now = async || snapshot(&core).await.routines.into_iter().find(|one| one.id == ink.id).unwrap();
    let waits = async || soon("it waits for its mochi", async || waiting() == 1).await;

    prints("low ink");
    is_due().await;
    soon("its mochi reads it", async || now().await.last_outcome == Some(Outcome::Done)).await;
    let read = now().await.check_seen;
    assert!(read.is_some());

    core.prompt(thread, "/ask Ready?").await;
    prints("no ink");
    is_due().await;
    waits().await;
    core.ask::<SetLimits>(json!({ "paused": true })).await;
    let skipped = now().await;
    assert_eq!((waiting(), skipped.last_outcome), (0, Some(Outcome::Skipped)));
    assert_eq!(skipped.check_seen, read, "it read no more than that");

    core.ask::<SetLimits>(json!({ "paused": false })).await;
    prints("low ink");
    is_due().await;
    let is_over = async || waiting() == 1 || now().await.last_outcome == Some(Outcome::Nothing);
    soon("its check is over", is_over).await;
    assert_eq!((waiting(), now().await.last_outcome), (0, Some(Outcome::Nothing)), "it read that before");

    prints("no ink");
    is_due().await;
    waits().await;
    core.ask::<Save>(json!({ "id": ink.id, "value": { "enabled": false } })).await;
    assert_eq!(waiting(), 0, "it was turned off");
    core.stop().await;
}

#[tokio::test]
async fn its_last_words_are_of_a_turn_that_is_over() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (_, thread) = born(&mut core, &folder, "Pixel").await;
    core.turn(thread, "/say All is well.").await;
    let last = async |core: &Core| snapshot(core).await.status.remove(0).last.unwrap().text;
    assert_eq!(last(&core).await, "All is well.");
    let half = core.prompt(thread, "Half of it.\n/ask Ready?").await;
    core.hear::<Asked>(|asked| asked.0.thread_id == thread).await;
    assert_eq!(last(&core).await, "All is well.");
    core.stop_turn(&half).await;
    assert_eq!(last(&core).await, "All is well.");
    core.stop().await;
}

#[tokio::test]
async fn it_reads_the_runs_of_its_own_routines_alone() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, _) = born(&mut core, &folder, "Pixel").await;
    let other = core.thread(&folder).await;
    let (ada, _) = born_beside(&mut core, &other, "Ada").await;
    let ink = routine(&core, id, json!({ "kind": "interval", "everyMinutes": 60 }), "Look at the ink.").await;
    let of = |mochi: api::MochiId| json!({ "agentId": mochi, "routineId": ink.id });
    assert!(core.ask::<Checkpoints>(of(id)).await.is_empty());
    let refused = core.refused::<Checkpoints>(of(ada)).await.message;
    assert!(refused.contains("is no routine of Ada"), "{refused}");
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_that_comes_back_is_on_its_desk_again() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, _) = born(&mut core, &folder, "Pixel").await;
    let other = core.thread(&folder).await;
    let watched = async || {
        let watches = snapshot(&core).await.watches;
        watches.into_iter().map(|watch| (watch.thread_id, watch.origin)).collect::<Vec<_>>()
    };
    core.ask::<PutOnDesk>(json!({ "agentId": id, "watchThreadId": other.id, "watched": true })).await;
    let before = watched().await;
    assert_eq!(before.len(), 1);
    let about = |thread: ThreadId| -> Value { json!({ "threadId": thread }) };
    core.ask::<Remove>(about(other.id)).await;
    assert!(watched().await.is_empty());
    core.ask::<trash::Restore>(about(other.id)).await;
    assert_eq!(watched().await, before);

    // Its project goes from the list, and is added again.
    let listed = core.call::<projects::List>(Empty {}).await;
    let path = listed.into_iter().find(|one| Some(one.id) == other.project_id).unwrap().path;
    core.ask::<projects::Remove>(json!({ "projectId": other.project_id })).await;
    assert!(watched().await.is_empty());
    core.ask::<projects::Add>(json!({ "path": path })).await;
    assert_eq!(watched().await, before);
    assert_eq!(count(&folder, "SELECT count(*) FROM documents WHERE id LIKE 'desk/%'"), 0);
    core.stop().await;
}

#[tokio::test]
async fn it_thinks_less_hard_on_a_model_that_its_agent_lists_no_more() {
    let folder = Folder::new();
    folder.offers("pair", &["former", "latter"]);
    let mut core = Core::start(&folder).await;
    let other = core.thread_with(&folder, "pair").await.id;
    core.change(other, json!({ "model": "former" })).await;
    let other = core.row(other).await;
    let (id, _) = born_beside(&mut core, &other, "Pixel").await;
    let hard = |config: &mut Value| {
        (config["defaultRoute"]["effort"], config["allowedRoutes"][0]["effort"]) = (json!("high"), json!("high"));
    };
    let asked = core.settings(id, hard).await;
    core.ask::<Configure>(asked).await;
    core.stop().await;
    folder.offers("pair", &["latter"]);
    let core = Core::start(&folder).await;

    let own = snapshot(&core).await.profiles.remove(0);
    let mut selection = json!(own.own.selection);
    selection["effort"] = Value::Null;
    let less = json!({ "id": id, "expectedRevision": own.revision, "value": { "selection": selection } });
    let own = core.ask::<mochis::Save>(less).await.own.selection;
    assert_eq!((own.model.as_deref(), own.effort), (Some("former"), None));
    let asked = core.settings(id, |config| config["allowedRoutes"][0]["effort"] = Value::Null).await;
    core.ask::<Configure>(asked).await;
    let asked = core.settings(id, |config| config["allowedRoutes"][0]["effort"] = json!("low")).await;
    let why = core.refused::<Configure>(asked).await.message;
    assert!(why.contains("offers latter"), "to think harder is a choice of today: {why}");
    core.stop().await;
}
