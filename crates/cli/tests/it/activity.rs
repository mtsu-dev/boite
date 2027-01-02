//! What goes on beside the answers: work left running, a list of tasks, a conversation put aside.

use crate::core::{Core, Folder, shown, soon};
use api::{
    RequestId, Time,
    activity::{Change, ChangeParams, SuggestionChanged, TasksChange, TasksGet, TasksSet},
    messages::Role,
    permissions::{self, Requested},
    questions::{self, Asked},
    talk,
    threads::{BackgroundChanged, Snooze, SnoozeParams, ThreadParams, Updated},
    turns::{Operation, Started, Stop, StopParams, TurnStatus},
};
use serde_json::{Value, json};
use std::time::Duration;

#[tokio::test]
async fn an_agent_goes_on_when_what_it_left_running_ends() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt(thread.id, "/leave 1500 the build\nstarted").await;
    let told = core.hear::<BackgroundChanged>(|_| true).await;
    assert_eq!(told.tasks[0].description, "the build");
    assert_eq!(told.history[0].parent_turn_id, Some(turn.id));
    core.finished(turn.id).await;

    let next = core.hear::<Started>(|Started(next)| next.id != turn.id).await.0;
    assert_eq!(next.execution.operation, Some(Operation::Background));
    assert_eq!(core.finished(next.id).await.status, TurnStatus::Done);
    let messages = core.messages(thread.id).await;
    let [.., asked, _] = &messages[..] else { panic!("{messages:?}") };
    assert_eq!((asked.head.role, asked.head.turn_id), (Role::System, next.id));
    assert_eq!(json!(asked.parts[0])["displayText"], "Background work finished");
    assert_eq!(core.last_words(thread.id).await, "the build");
    let open = core.open(thread.id).await;
    assert_eq!((&open["backgroundWork"], &open["background"]), (&Value::Null, &json!([])));
    assert_eq!(open["backgroundHistory"][0]["state"], "ended");
    core.stop().await;
}

#[tokio::test]
async fn work_lost_with_its_agent_is_said_once() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.turn(thread.id, "/leave 60000 the build\nstarted").await;
    core.stop().await;

    let mut core = Core::reopen(&folder, thread.id).await;
    let lost = "Background work did not finish before the agent process exited: \"the build\".";
    assert_eq!(core.last_words(thread.id).await, lost);
    assert_eq!(core.open(thread.id).await["backgroundHistory"][0]["reason"], "core-restarted");
    // A turn that failed may not have heard of it.
    core.turn(thread.id, "/fail No.").await;
    let told = format!("[Boite: {lost} Check the work before rerunning it.]\n\nfirst");
    for (prompt, answer) in [("first", told), ("second", "second".into())] {
        core.turn(thread.id, prompt).await;
        assert_eq!(core.last_words(thread.id).await, answer);
    }

    // What a person stops is no loss.
    core.turn(thread.id, "/leave 60000 the build\nstarted").await;
    assert_eq!(core.open(thread.id).await["backgroundWork"]["kinds"], json!(["shell"]));
    core.heard();
    assert!(core.call::<Stop>(StopParams { thread_id: thread.id, expected_turn_id: None }).await.stopped);
    core.hear::<Updated>(|updated| shown(updated).background_work.is_none()).await;
    assert_eq!(core.last_words(thread.id).await, "started");
    core.stop().await;
}

#[tokio::test]
async fn an_agent_is_woken_when_it_asked_to_be() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.turn(thread.id, "/wake 600 look again").await;
    assert_eq!(core.open(thread.id).await["wake"]["prompt"], "look again");
    core.stop().await;
    folder.journal().execute("UPDATE timers SET at = 0", []).unwrap();
    folder.journal().execute("UPDATE threads SET data = json_set(data, '$.wake.at', 0)", []).unwrap();
    let core = Core::reopen(&folder, thread.id).await;
    let open = core.open(thread.id).await;
    assert_eq!(open["wake"], Value::Null);
    assert_eq!(open["turns"][1]["execution"]["operation"], "background");
    core.stop().await;
}

/// What ends beside it has the agent begin a turn too, and a turn may be at work when it comes due.
#[tokio::test]
async fn a_wake_waits_for_its_own_time() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let first = core.prompt(thread, "/wake 600 look again\n/leave 1500 the build\nstarted").await;
    core.finished(first.id).await;
    let next = core.hear::<Started>(|Started(next)| next.id != first.id).await.0;
    core.finished(next.id).await;
    assert_eq!(core.last_words(thread).await, "the build");
    assert_eq!(core.open(thread).await["wake"]["prompt"], "look again");

    let planned = || {
        let wakes = "SELECT count(*) FROM timers WHERE what LIKE '{\"Wake\"%'";
        folder.journal().query_row(wakes, [], |row| row.get::<_, u32>(0)).unwrap()
    };
    let turn = core.prompt(thread, "/wake 1 look closer\n/ask Which one?").await;
    let asked = core.hear::<Asked>(|_| true).await.0;
    soon("it is due", async || planned() == 0).await;
    core.reply(&asked, "That one").await;
    core.finished(turn.id).await;
    let open = core.open(thread).await;
    let turns = open["turns"].as_array().unwrap().len();
    assert_eq!((&open["wake"]["prompt"], turns, planned()), (&json!("look closer"), 3, 1), "its agent may wake first");
    core.stop().await;
}

/// A loop that somebody pauses would go on otherwise, each time that its agent sleeps.
#[tokio::test]
async fn nothing_wakes_a_conversation_that_is_paused() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let set = |paused: bool| {
        let config = json!({ "mode": "brief", "resources": "", "remote": false, "paused": paused });
        json!({ "threadId": thread, "config": config })
    };
    core.turn(thread, "/wake 600 look again").await;
    core.ask::<talk::Configure>(set(true)).await;
    assert_eq!(core.open(thread).await["wake"], Value::Null);
    core.turn(thread, "/wake 600 look again").await;
    assert_eq!(core.open(thread).await["wake"], Value::Null);
    core.ask::<talk::Configure>(set(false)).await;
    assert_eq!(core.open(thread).await["wake"], Value::Null, "what is over does not come back");
    core.stop().await;
}

#[tokio::test]
async fn a_list_is_kept_by_the_agent_and_by_its_tools() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.turn(thread.id, "/tasks read; write\n/suggest Run the tests").await;
    let change = |change| ChangeParams { thread_id: thread.id, change };
    core.call::<TasksChange>(change(Change::Add { text: "check".into() })).await;
    core.call::<TasksChange>(change(Change::Remove { id: "2".into() })).await;
    let done = core.call::<TasksChange>(change(Change::Done { id: "t3".into() })).await;
    assert_eq!(done.tasks.iter().map(|task| &*task.id).collect::<Vec<_>>(), ["t1", "t3"]);
    assert!(!done.tasks_dismissed);
    // Another list takes its place whole or not at all.
    let task = |id: &str| json!({ "id": id, "text": "more", "status": "pending" });
    for (tasks, said) in [(vec![task("t1"); 201], "at most 200 tasks, got 201"), (vec![task("")], "task 0 needs an id")]
    {
        let refused = core.refused::<TasksSet>(json!({ "threadId": thread.id, "tasks": tasks })).await;
        assert!(refused.message.contains(said), "{}", refused.message);
    }

    // Each look at the list gives all of it again.
    let long =
        json!({ "threadId": thread.id, "tasks": [{ "id": "a", "text": "é".repeat(2001), "status": "pending" }] });
    let refused = core.refused::<TasksSet>(long).await.message;
    assert_eq!(refused, "a task is at most 2000 characters, task a has 2001");
    let add = |length| json!({ "threadId": thread.id, "action": "add", "text": "é".repeat(length) });
    let refused = core.refused::<TasksChange>(add(2001)).await;
    assert_eq!(refused.message, "A task is at most 2000 characters, this one is 2001.");
    assert_eq!(refused.data.unwrap()["says"], "task-long");
    assert_eq!(core.ask::<TasksChange>(add(2000)).await.tasks.len(), 3);
    core.call::<TasksChange>(change(Change::Remove { id: "4".into() })).await;

    core.turn(thread.id, "something else").await;
    assert_eq!(core.open(thread.id).await["activity"]["tasksDismissed"], true);
    assert_eq!(core.call::<TasksGet>(ThreadParams { thread_id: thread.id }).await.len(), 2);
    // What its agent lists by itself is cut, since nobody is there to write it again.
    core.turn(thread.id, &format!("/tasks {}", "é".repeat(2001))).await;
    let kept = core.call::<TasksGet>(ThreadParams { thread_id: thread.id }).await;
    assert_eq!(kept.iter().map(|task| task.text.chars().count()).collect::<Vec<_>>(), [2000]);
    core.stop().await;
}

#[tokio::test]
async fn a_suggestion_lasts_until_something_is_said() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt(thread.id, "/suggest Run the tests\nwritten").await;
    let told = core.hear::<SuggestionChanged>(|_| true).await.suggestion.unwrap();
    assert_eq!((told.turn_id, &*told.text), (turn.id, "Run the tests"));
    core.finished(turn.id).await;
    assert_eq!(core.open(thread.id).await["suggestion"]["text"], "Run the tests");
    core.prompt(thread.id, "no").await;
    assert!(core.hear::<SuggestionChanged>(|_| true).await.suggestion.is_none());
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_put_aside_comes_back() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let until = Some(Time::now() + Duration::from_secs(3600));
    let snooze = SnoozeParams { thread_id: thread.id, until };
    core.call::<Snooze>(snooze).await;
    assert_eq!(core.open(thread.id).await["snoozedUntil"], json!(until));
    core.prompt(thread.id, "/ask Which one?").await;
    core.hear::<Updated>(|updated| shown(updated).snoozed_until.is_none()).await;

    core.call::<Snooze>(snooze).await;
    core.stop().await;
    folder.journal().execute("UPDATE timers SET at = 0", []).unwrap();
    let core = Core::start(&folder).await;
    let back = core.open(thread.id).await;
    assert_eq!((&back["snoozedUntil"], &back["unread"]), (&Value::Null, &json!(true)));
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_put_aside_comes_back_for_what_waits_for_its_person() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let until = Some(Time::now() + Duration::from_secs(3600));
    let snooze = SnoozeParams { thread_id: id, until };
    let turn = core.prompt(id, "/allow this\n/allow that\n/allow this").await;
    let mut card = core.hear::<Requested>(|_| true).await.0;
    let given = |card: RequestId| json!({ "requestId": card, "decision": "allow", "always": true });
    core.ask::<permissions::Answer>(given(card.id)).await;
    card = core.hear::<Requested>(|_| true).await.0;
    core.call::<Snooze>(snooze).await;
    core.ask::<permissions::Answer>(given(card.id)).await;
    core.finished(turn.id).await;
    assert_eq!(core.row(id).await.snoozed_until, until, "what is allowed for good asks nobody");

    core.ask::<questions::Ask>(json!({ "threadId": id, "text": "Which one?" })).await;
    assert_eq!(core.row(id).await.snoozed_until, None);
    core.stop().await;
}
