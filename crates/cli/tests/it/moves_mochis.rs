//! A mochi that goes from one machine of a group to another, and comes back: all of it, and once.

use crate::{
    core::{Core, soon},
    group::join,
    mochis::{born, routine, snapshot},
    moves::Machine,
};
use api::{
    MochiId, ThreadId,
    mails::ProposePlan,
    mochis::{Changed, GetBrain, Status},
    moves, routines, threads, turns,
};
use serde_json::json;
use std::{collections::BTreeMap, fs, path::Path};

/// Two hundred files, some of every kind.
fn fill(brain: &Path) {
    fs::write(
        brain.join("OPEN.md"),
        "- [ink] waits other: Ink | opened 2020-01-01\n- [shop] waits user: Call the shop | opened 2020-01-02\n",
    )
    .unwrap();
    for folder in ["notebooks", "skills/press", "drafts/old one", "empty"] {
        fs::create_dir_all(brain.join(folder)).unwrap();
    }
    fs::write(brain.join("skills/press/SKILL.md"), "---\nname: press\n---\nPress it.\n").unwrap();
    fs::write(brain.join("nothing.txt"), "").unwrap();
    fs::write(brain.join("picture.bin"), (0..300_000u32).map(|at| (at * 7 % 251) as u8).collect::<Vec<_>>()).unwrap();
    for index in files(brain).len()..200 {
        fs::write(brain.join(format!("drafts/old one/{index}.txt")), format!("page {index}\r\n")).unwrap();
    }
}

/// All that a folder holds.
fn files(brain: &Path) -> BTreeMap<String, Vec<u8>> {
    let (mut found, mut open) = (BTreeMap::new(), vec![brain.to_path_buf()]);
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else {
                found.insert(path.strip_prefix(brain).unwrap().display().to_string(), fs::read(&path).unwrap());
            }
        }
    }
    found
}

async fn brain(machine: &Machine, id: MochiId) -> std::path::PathBuf {
    machine.core.ask::<GetBrain>(json!({ "agentId": id })).await.path.into()
}

async fn has(machine: &Machine, id: MochiId) -> bool {
    snapshot(&machine.core).await.profiles.iter().any(|profile| profile.id == id)
}

/// Two machines of a group, the first with a mochi that has a life behind it.
async fn pair(from: bool, to: bool) -> Option<(Machine, Machine, MochiId, ThreadId)> {
    let (mut near, mut far) = (Machine::start(from).await?, Machine::start(to).await?);
    (near.id, far.id) = join(&mut near.core, &mut far.core).await;
    let (id, thread) = born(&mut near.core, &near.folder, "Ada").await;
    fill(&brain(&near, id).await);
    let weekly = json!({ "kind": "daily", "time": "09:00", "days": [1], "timezone": "UTC" });
    routine(&near.core, id, weekly, "Look at the ink").await;
    Some((near, far, id, thread))
}

/// Sends it, once its memory has learnt from its last turn: that is a conversation beside its own.
async fn send(near: &mut Machine, far: &Machine, id: MochiId) -> moves::MochiMoved {
    loop {
        let asked = json!({ "agentId": id, "machine": far.id });
        let why = match near.core.attempt::<moves::MoveMochi>(asked).await {
            Ok(moved) => return moved,
            Err(why) => why,
        };
        assert_eq!(why.data.as_ref().unwrap()["reason"], "turn-in-flight", "{why:?}");
        near.core.hear::<Changed>(|_| true).await;
    }
}

/// It goes, and lives there alone, with all that it had.
async fn go(near: &mut Machine, far: &mut Machine, id: MochiId, thread: ThreadId) -> ThreadId {
    let (home, before) = (brain(near, id).await, files(&brain(near, id).await));
    // What a write that was cut left there is no file of its brain.
    fs::write(home.join(".MEMORY.md.0123456789abcdef01234567.tmp"), "half").unwrap();
    let moved = send(near, far, id).await;
    assert_eq!((moved.agent_id, &moved.machine), (id, &far.id));
    assert_eq!((has(near, id).await, has(far, id).await), (false, true));
    let why = near.core.refused::<turns::Start>(json!({ "threadId": thread, "prompt": "Still there?" })).await;
    // The Boite before this one calls it archived.
    assert!(["read-only here", "moved", "archived"].iter().any(|word| why.message.contains(word)), "{}", why.message);
    assert!(!home.exists());
    assert_eq!(files(&brain(far, id).await), before);
    let routines = snapshot(&far.core).await.routines;
    assert!(routines.iter().any(|routine| routine.name == "Look" && routine.agent_id == id), "{routines:?}");

    let there: ThreadId = moved.thread_id.parse().unwrap();
    let told = told(far, there).await;
    assert!(told.contains("You moved from"), "{told}");
    there
}

/// What a mochi is told in its first turn on a machine, which its agent repeats.
async fn told(far: &mut Machine, there: ThreadId) -> String {
    far.core.subscribe(there).await;
    far.core.turn(there, "What now?").await;
    // As it is: the Boite before this one does not say on what the turns ran that came with a conversation.
    let opened = far.core.open(there).await;
    opened["messages"].as_array().unwrap().last().unwrap().to_string()
}

async fn goes_and_comes_back(from: bool, to: bool) {
    let Some((mut near, mut far, id, thread)) = pair(from, to).await else { return };
    let there = go(&mut near, &mut far, id, thread).await;
    fs::write(brain(&far, id).await.join("drafts/from there.txt"), "I was away\n").unwrap();
    go(&mut far, &mut near, id, there).await;
}

#[tokio::test]
async fn a_mochi_goes_and_comes_back() {
    goes_and_comes_back(false, false).await;
}

#[tokio::test]
async fn a_mochi_visits_a_machine_that_did_not_change_yet() {
    goes_and_comes_back(false, true).await;
}

/// One of the cores ends as the other machine is asked to have it live there. Whatever was heard of that, one has it.
async fn cut(is_near: bool) {
    let (mut near, mut far, id, thread) = pair(false, false).await.unwrap();
    let before = files(&brain(&near, id).await);
    near.core.subscribe(thread).await;
    near.core.ask::<moves::QueueMochi>(json!({ "agentId": id, "machine": far.id })).await;
    let is_asked = |threads::Updated(row): &threads::Updated| json!(row)["machineMove"]["status"] == "confirming";
    near.core.hear::<threads::Updated>(is_asked).await;
    if is_near {
        near = near.crash().await;
    } else {
        far = far.crash().await;
    }
    let moved = near.settled(thread).await;
    assert_eq!(moved["status"], "moved", "{moved}");
    assert_eq!((has(&near, id).await, has(&far, id).await), (false, true));
    assert_eq!(files(&brain(&far, id).await), before);
    assert_eq!(snapshot(&far.core).await.routines.iter().filter(|routine| routine.name == "Look").count(), 1);
}

#[tokio::test]
async fn a_core_that_ends_as_a_mochi_leaves() {
    tokio::join!(cut(true), cut(false));
}

/// The core ends once the other machine has the mochi, before or after it hears so, and the folder changes meanwhile.
#[tokio::test]
async fn a_mochi_that_changes_on_the_way_is_there_as_it_was_last() {
    let (near, mut far, id, thread) = pair(false, false).await.unwrap();
    let home = brain(&near, id).await;
    let mut last = files(&home);
    near.core.ask::<moves::QueueMochi>(json!({ "agentId": id, "machine": far.id })).await;
    far.core.hear::<Changed>(|_| true).await;
    let change = || {
        if home.exists() {
            fs::write(home.join("nothing.txt"), "something\n").unwrap();
            fs::write(home.join("drafts/late.txt"), "late\n").unwrap();
            fs::remove_file(home.join("picture.bin")).unwrap();
            last = files(&home);
        }
    };
    let mut near = near.crash_while(change).await;
    assert_eq!(near.settled(thread).await["status"], "moved");
    assert_eq!((has(&near, id).await, has(&far, id).await), (false, true));
    assert_eq!(files(&brain(&far, id).await), last);
}

#[tokio::test]
async fn a_mochi_at_work_goes_once_it_rests() {
    let (mut near, mut far, id, thread) = pair(false, false).await.unwrap();
    let there = json!({ "agentId": id, "machine": far.id });
    let plan = json!({ "threadId": thread, "name": "Inbox", "prompt": "Look.", "filter": "all" });
    near.core.ask::<ProposePlan>(plan).await;
    let shown = near.core.ask::<moves::PreviewMochi>(there.clone()).await;
    assert_eq!((shown.brain.files, shown.brain.open_items, shown.problem), (200, 2, None));
    assert_eq!((shown.left.mailboxes, shown.left.decisions), (1, 1), "a card of a mochi keeps it nowhere");
    #[cfg(unix)]
    {
        let link = brain(&near, id).await.join("notebooks/linked");
        std::os::unix::fs::symlink("/", &link).unwrap();
        let why = near.core.ask::<moves::PreviewMochi>(there.clone()).await.problem.unwrap();
        assert!(why.contains("linked is a link"), "{why}");
        fs::remove_file(link).unwrap();
    }
    let busy = near.core.prompt(thread, "/ask Which paper?").await.id;
    let why = near.core.refused::<moves::MoveMochi>(there.clone()).await;
    assert!(why.message.contains("Ada has a turn running"), "{}", why.message);
    assert_eq!(why.data.unwrap()["reason"], "turn-in-flight");
    near.core.ask::<moves::QueueMochi>(there.clone()).await;
    let leaving = |status: &Status| status.leaving.clone().map(|leaving| leaving.machine);
    assert_eq!(snapshot(&near.core).await.status.iter().find_map(leaving), Some(far.id.clone()));
    let now = json!({ "routineId": snapshot(&near.core).await.routines[0].id, "requestId": "now" });
    assert_eq!(near.core.refused::<routines::Run>(now).await.data.unwrap()["reason"], "moving");
    assert!(near.core.ask::<moves::CancelMochi>(json!({ "agentId": id })).await.cancelled);
    assert_eq!(snapshot(&near.core).await.status.iter().find_map(leaving), None);
    near.core.ask::<moves::QueueMochi>(there).await;
    near.core.ask::<turns::Stop>(json!({ "threadId": thread, "expectedTurnId": busy })).await;
    let moved = near.settled(thread).await;
    assert_eq!(moved["status"], "moved", "{moved}");
    assert_eq!((has(&near, id).await, has(&far, id).await), (false, true));
    let mailboxes = [snapshot(&near.core).await.mailboxes, snapshot(&far.core).await.mailboxes].concat();
    assert!(mailboxes.is_empty(), "its person agrees anew there: {mailboxes:?}");
    let told = told(&mut far, moved["thread"]["threadId"].as_str().unwrap().parse().unwrap()).await;
    assert!(told.contains("1 mailbox and 1 decision card") && told.contains("Set up again here"), "{told}");
}

/// The machine it is to go to is off once it rests: it says so once, and goes as soon as that one is back.
#[tokio::test]
async fn a_mochi_waits_for_a_machine_that_is_off() {
    let (mut near, Machine { folder, core, id: there, .. }, id, thread) = pair(false, false).await.unwrap();
    core.stop().await;
    near.core.ask::<moves::QueueMochi>(json!({ "agentId": id, "machine": there })).await;
    soon("it says so", async || near.core.last_words(thread).await.starts_with("Not moved yet: ")).await;
    let status = snapshot(&near.core).await.status;
    assert_eq!(status.iter().find_map(|it| it.leaving.clone()).unwrap().machine, there, "it still goes");

    let far = Core::start(&folder).await;
    assert_eq!(near.settled(thread).await["status"], "moved");
    assert!(!has(&near, id).await && snapshot(&far).await.profiles.iter().any(|profile| profile.id == id));
    let said = near.core.messages(thread).await;
    assert_eq!(said.iter().filter(|said| json!(said.parts).to_string().contains("Not moved yet")).count(), 1);
    far.stop().await;
}

/// What was being asked when a core ended can be asked of it again, and the interface knows that by a word.
#[tokio::test]
async fn a_mochi_on_its_way_goes_nowhere_else_meanwhile() {
    let (near, far, id, thread) = pair(false, false).await.unwrap();
    let journal = near.folder.journal();
    let attic = json!({ "coreId": "core_attic", "machine": "attic", "projectId": "", "project": "" });
    let state = json!({ "status": "confirming", "target": attic, "reason": "" }).to_string();
    let set = "UPDATE threads SET data = json_set(data, '$.machineMove', json(?1)) WHERE id = ?2";
    let near = near.crash_while(|| assert_eq!(journal.execute(set, (state, thread.to_string())).unwrap(), 1)).await;
    let why = near.core.refused::<moves::MoveMochi>(json!({ "agentId": id, "machine": far.id })).await;
    assert!(why.message.contains("is moving to attic"), "{}", why.message);
    assert_eq!(why.data.unwrap()["reason"], "moving");
}
