//! What becomes of a child between its turns, and when its parent hears of it.

use crate::{
    core::{Core, Folder, holds, repository, shown, slow_look, soon, words},
    team::{alone, spawn, spawn_with},
};
use api::{
    ThreadId, Time, council,
    letters::LetterStatus,
    messages::{PartChanged, Role},
    permissions::{Requested, Resolved},
    questions::{Answered, Asked},
    talk,
    team::{self, Settlement, Team},
    threads::{self, BackgroundWait, SubscribeParams, ThreadStatus, Updated},
    turns::{self, Finished, Operation, TurnStatus},
};
use serde_json::json;
use std::{fs, path::Path};

/// As if the core had left before it put a conversation away.
const OPEN: &str =
    "UPDATE threads SET data = json_remove(json_set(data, '$.archived', json('false')), '$.archivedAt', '$.doneAt')
    WHERE id = ?1";

async fn team_of(core: &Core, parent: ThreadId) -> Team {
    core.ask::<team::Get>(json!({ "threadId": parent })).await
}

/// The parent has read what its child found, and the child is put away.
async fn put_away(core: &mut Core, child: ThreadId) {
    let row = shown(&core.hear::<Updated>(|event| shown(event).id == child && shown(event).archived).await);
    assert!(row.done_at.is_some(), "as done, not as thrown away");
}

#[tokio::test]
async fn a_child_whose_result_was_read_is_put_away_until_somebody_writes_to_it() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn(&core, parent, "the lint is clean").await;
    put_away(&mut core, child).await;
    assert_eq!(team_of(&core, parent).await.agents.len(), 1, "the team still names it");
    assert!(core.open(parent).await["archived"] == false);

    // Its parent has more for it.
    let more = json!({ "threadId": parent, "toThreadId": child, "text": "and the tests?", "requestId": "more" });
    core.ask::<team::Send>(more).await;
    assert!(!core.row(child).await.archived);
    put_away(&mut core, child).await;
    holds(&core.last_words(child).await, &["and the tests?"]);

    // So has its owner, whose words it answers before it goes again.
    let turn = core.prompt(child, "and the docs?").await;
    assert!(!core.row(child).await.archived);
    core.done(turn.id).await;
    put_away(&mut core, child).await;

    // Brought back by hand, it stays.
    core.ask::<threads::Archive>(json!({ "threadId": child, "archived": false })).await;
    core.turn(parent, "go on").await;
    assert!(!core.row(child).await.archived);
    core.stop().await;
    let core = Core::start(&folder).await;
    assert!(!core.row(child).await.archived);
}

#[tokio::test]
async fn a_child_that_the_last_core_left_open_is_put_away_by_the_next() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn(&core, parent, "the lint is clean").await;
    put_away(&mut core, child).await;
    core.stop().await;
    assert_eq!(folder.journal().execute(OPEN, [child.to_string()]).unwrap(), 1);

    let core = Core::start(&folder).await;
    soon("the child is put away", async || core.row(child).await.archived).await;
    core.stop().await;
}

#[tokio::test]
async fn a_child_that_was_stopped_or_failed_stays_with_its_parent() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let failed = spawn(&core, parent, "/fail no such tool").await;
    core.hear::<Finished>(|event| event.0.thread_id == parent).await;
    let stopped = spawn(&core, parent, "/allow rest").await;
    core.hear::<Requested>(|_| true).await;
    core.ask::<team::StopTeam>(json!({ "threadId": parent, "agentId": stopped })).await;
    core.hear::<Finished>(|event| event.0.thread_id == parent).await;
    for child in [failed, stopped] {
        assert!(!core.row(child).await.archived);
    }
    let ways = team_of(&core, parent).await;
    assert!(!ways.config.paused, "one child is not the team");
    // The letters of others do not start one that was stopped, those of its parent do.
    let is_paused = async |core: &Core| core.ask::<talk::Get>(json!({ "threadId": stopped })).await.config.paused;
    assert!(is_paused(&core).await);
    let on = json!({ "threadId": parent, "toThreadId": stopped, "text": "carry on", "requestId": "on" });
    core.ask::<team::Send>(on).await;
    assert!(!is_paused(&core).await);
    put_away(&mut core, stopped).await;
}

#[tokio::test]
async fn what_waits_for_a_parent_that_failed_joins_its_next_prompt() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn(&core, parent, "/allow rest\nthe port is 8080").await;
    let asked = core.hear::<Requested>(|_| true).await.0;
    core.turn(parent, "/fail out of credit").await;
    core.allow(asked.id).await;
    core.hear::<Finished>(|event| event.0.thread_id == child).await;
    let team = team_of(&core, parent).await;
    assert_eq!((team.settlement, team.messages[0].status), (Settlement::Settled, LetterStatus::Received));
    assert_eq!(core.row(parent).await.status, ThreadStatus::Error, "nothing wakes it for the same failure");

    let turn = core.turn(parent, "try again").await;
    assert_eq!(turn.execution.operation, None);
    holds(&core.last_words(parent).await, &["try again", "the port is 8080"]);
    let team = team_of(&core, parent).await;
    assert_eq!(team.messages[0].status, LetterStatus::Delivered);
    let messages = core.messages(parent).await;
    let read: Vec<_> = messages.iter().filter(|message| message.head.role == Role::System).collect();
    assert_eq!(read.iter().map(|message| message.head.turn_id).collect::<Vec<_>>(), [turn.id], "once, in that turn");
}

#[tokio::test]
async fn a_result_waits_for_the_others_five_minutes_at_most() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let slow = spawn(&core, parent, "/allow rest").await;
    core.hear::<Requested>(|_| true).await;
    let quick = spawn(&core, parent, "the quick one").await;
    core.hear::<Finished>(|event| event.0.thread_id == quick).await;
    let team = team_of(&core, parent).await;
    let why = team.messages[0].error.as_deref();
    assert_eq!(why, Some("Held until the other subagents finish, 5 min at most"));
    assert!(core.messages(parent).await.is_empty());
    core.crash().await;

    let journal = folder.journal();
    journal
        .execute("UPDATE letters SET data = json_set(data, '$.createdAt', data ->> 'createdAt' - 300000)", [])
        .unwrap();
    journal.execute("UPDATE timers SET at = 0", []).unwrap();
    let mut core = Core::start(&folder).await;
    core.subscribe(parent).await;
    if core.row(parent).await.status != ThreadStatus::Idle || core.messages(parent).await.is_empty() {
        core.hear::<Finished>(|event| event.0.thread_id == parent).await;
    }
    let team = team_of(&core, parent).await;
    assert_eq!((team.messages[0].status, team.messages[0].error.as_deref()), (LetterStatus::Delivered, None));
    let said = core.messages(parent).await;
    assert_eq!(said.iter().filter(|message| message.head.role == Role::System).count(), 1);
    assert!(!core.row(slow).await.archived, "it still works");
}

/// Its own result comes a moment later, once what became of its worktree is known.
#[tokio::test]
async fn a_result_waits_for_one_whose_worktree_is_looked_at() {
    let folder = Folder::new();
    let project = repository(&folder);
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let apart = spawn_with(&core, parent, "/ask Which?\nthe one apart", json!({ "worktree": true })).await;
    let asked = core.hear::<Asked>(|_| true).await.0;
    let read = core.hear::<Finished>(|event| event.0.thread_id == parent).await.0;
    let seen = slow_look(&project, Path::new(&core.row(apart).await.cwd));
    core.reply(&asked, "Blue").await;
    core.hear::<Finished>(|event| event.0.thread_id == apart).await;
    let quick = spawn(&core, parent, "the quick one").await;
    core.hear::<Finished>(|event| event.0.thread_id == quick).await;
    let letters = team_of(&core, parent).await.messages;
    let held = letters.iter().find(|letter| letter.from.thread_id == quick).unwrap();
    assert_eq!(held.error.as_deref(), Some("Held until the other subagents finish, 5 min at most"));

    fs::write(seen, "").unwrap();
    let both = core.hear::<Finished>(|event| event.0.thread_id == parent && event.0.id != read.id).await.0;
    let said = core.messages(parent).await;
    let said: String =
        said.iter().filter(|message| message.head.turn_id == both.id).map(|message| words(&message.parts)).collect();
    holds(&said, &["the quick one", "the one apart"]);
}

#[tokio::test]
async fn a_result_does_not_wait_for_one_whose_plan_is_used_up() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let slow = spawn(&core, parent, "/allow rest\n/limit 3600000").await;
    let asked = core.hear::<Requested>(|_| true).await.0.id;
    let one = async |core: &mut Core, task: &str| {
        let quick = spawn(core, parent, task).await;
        core.hear::<Finished>(|event| event.0.thread_id == quick).await;
        quick
    };
    let first = one(&mut core, "the first one").await;
    assert!(core.messages(parent).await.is_empty(), "the slow one may still write soon");
    core.allow(asked).await;
    core.hear::<Finished>(|event| event.0.thread_id == parent).await;
    assert!(core.row(slow).await.retry.is_some(), "it goes on in an hour");
    let second = one(&mut core, "the second one").await;
    core.hear::<Finished>(|event| event.0.thread_id == parent).await;
    let said = team_of(&core, parent).await.messages;
    let from = said.iter().map(|letter| (letter.from.thread_id.thread(), letter.status)).collect::<Vec<_>>();
    assert_eq!(from, [first, second].map(|child| (Some(child), LetterStatus::Delivered)));
}

#[tokio::test]
async fn a_team_names_the_agents_that_run_inside_its_own() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    core.turn(parent, "/tool all is read").await;
    core.stop().await;
    // As an agent that has some of its own says it.
    let call = json!({
        "$.name": "Task", "$.input": { "description": "Reader", "prompt": "Read the docs", "model": "small" },
    });
    let journal = folder.journal();
    for (path, value) in call.as_object().unwrap() {
        let sql = "UPDATE parts SET head = json_set(head, ?1, json(?2)) WHERE head ->> 'type' = 'tool'";
        assert_eq!(journal.execute(sql, (path, value.to_string())).unwrap(), 1);
    }
    let core = Core::start(&folder).await;
    let one = json!(team_of(&core, parent).await)["nativeAgents"][0].clone();
    for (field, expected) in [
        ("name", "Reader"),
        ("task", "Read the docs"),
        ("model", "small"),
        ("status", "done"),
        ("result", "all is read"),
    ] {
        assert_eq!(one[field], expected, "{field} of {one}");
    }
}

#[tokio::test]
async fn a_stop_where_no_child_works_pauses_nobody() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    core.ask::<turns::Stop>(json!({ "threadId": parent })).await;
    assert!(!team_of(&core, parent).await.config.paused);
    let child = spawn(&core, parent, "all is done").await;
    let turn = core.hear::<Finished>(|event| event.0.thread_id == parent).await.0;
    assert_eq!(turn.execution.operation, Some(Operation::Delegation));
    put_away(&mut core, child).await;
    core.ask::<turns::Stop>(json!({ "threadId": parent })).await;
    assert!(!team_of(&core, parent).await.config.paused);

    // A parent put away takes its team with it, which waits for a word once both are back.
    let child = spawn(&core, parent, "/allow rest").await;
    core.hear::<Requested>(|_| true).await;
    core.ask::<threads::Archive>(json!({ "threadId": parent })).await;
    core.hear::<Finished>(|event| event.0.thread_id == child).await;
    core.ask::<threads::Archive>(json!({ "threadId": parent, "archived": false })).await;
    assert!(team_of(&core, parent).await.config.paused);
}

/// Whoever stops a child: what its parent wrote to it before that does not start it again.
#[tokio::test]
async fn a_child_that_is_stopped_does_not_go_on_for_what_it_did_not_read() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    for is_owner in [false, true] {
        let child = spawn(&core, parent, &format!("/alone\n/allow rest {is_owner}")).await;
        core.hear::<Requested>(|event| event.0.thread_id == child).await;
        let more = json!({ "threadId": parent, "toThreadId": child, "text": "and the tests?",
                           "requestId": format!("more {is_owner}") });
        let sent = core.ask::<team::Send>(more).await;
        assert_eq!(sent.status, LetterStatus::Received);
        if is_owner {
            core.ask::<turns::Stop>(json!({ "threadId": child })).await;
        } else {
            core.ask::<team::StopTeam>(json!({ "threadId": parent, "agentId": child })).await;
        }
        let cut = core.hear::<Finished>(|event| event.0.thread_id == child).await.0;
        assert_eq!((cut.status, core.row(child).await.status), (TurnStatus::Stopped, ThreadStatus::Idle));
        let letters = team_of(&core, parent).await.messages;
        let letter = letters.iter().find(|letter| letter.id == sent.id).unwrap();
        assert_eq!((letter.status, letter.error.as_deref()), (LetterStatus::Rejected, Some("Agent stopped")));
    }
}

#[tokio::test]
async fn whoever_stops_a_team_hears_no_more_of_it() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    spawn(&core, parent, "/say [sleep:60000]").await;
    let on_news = core.hear::<turns::Started>(|event| event.0.thread_id == parent).await.0.id;
    assert_eq!(core.ask::<team::StopTeam>(json!({ "threadId": parent })).await.stopped, 1);
    let turn = core.finished(on_news).await;
    assert_eq!((turn.execution.operation, turn.status), (Some(Operation::Delegation), TurnStatus::Stopped));
    assert!(team_of(&core, parent).await.config.paused);

    // Nor when a crash cut what it was at, and it goes on with that.
    core.ask::<team::ResumeTeam>(json!({ "threadId": parent })).await;
    spawn(&core, parent, "/say [sleep:60001]").await;
    core.hear::<turns::Started>(|event| event.0.thread_id == parent).await;
    core.hear::<PartChanged>(|event| event.thread_id == parent).await;
    core.crash().await;
    folder.goes_down();
    let mut core = Core::reopen(&folder, parent).await;
    let again = crate::turns::turns(&core, parent).await.pop().unwrap().id;
    core.ask::<team::StopTeam>(json!({ "threadId": parent })).await;
    let turn = core.finished(again).await;
    assert_eq!((turn.execution.operation, turn.status), (Some(Operation::Resume), TurnStatus::Stopped));
    assert!(team_of(&core, parent).await.config.paused);
    core.stop().await;
}

#[tokio::test]
async fn a_child_goes_on_though_its_stop_is_still_on_its_way() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn(&core, parent, "/allow rest\nall is done").await;
    core.hear::<Requested>(|_| true).await;
    core.ask::<team::StopTeam>(json!({ "threadId": parent })).await;
    let resumed = core.ask::<team::ResumeTeam>(json!({ "threadId": parent })).await;
    assert_eq!((resumed.unpaused, resumed.agents), (true, vec![child]));
    let cut = core.hear::<Finished>(|event| event.0.thread_id == child).await.0;
    assert_eq!(cut.status, TurnStatus::Stopped);
    let next = core.hear::<Finished>(|event| event.0.thread_id == child).await.0;
    assert_eq!((next.status, next.execution.operation), (TurnStatus::Done, Some(Operation::Resume)));
}

#[tokio::test]
async fn a_team_that_goes_on_takes_a_child_along_that_failed() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn(&core, parent, "/fail out of credit").await;
    core.hear::<Finished>(|event| event.0.thread_id == parent).await;
    // Making room in its conversation says nothing of its task.
    let compacted = core.ask::<threads::Compact>(json!({ "threadId": child })).await;
    core.finished(compacted.id).await;
    let shown = team_of(&core, parent).await.agents.remove(0);
    assert_eq!(shown.last_turn.map(|turn| turn.status), Some(TurnStatus::Error));
    assert!(shown.result.is_some_and(|said| said.starts_with("You are a Boite subagent of ")));
    let team = json!({ "threadId": parent });
    assert_eq!(core.ask::<team::ResumeTeam>(team.clone()).await.agents, [child]);
    let next = core.hear::<Finished>(|event| event.0.thread_id == child).await.0;
    assert_eq!((next.status, next.execution.operation), (TurnStatus::Done, Some(Operation::Resume)));
    holds(&core.last_words(child).await, &["your last turn stopped (it ended error: out of credit)"]);
    assert!(core.ask::<team::ResumeTeam>(team).await.agents.is_empty(), "it is done now");
}

#[tokio::test]
async fn what_its_owner_asks_a_member_outlives_the_council() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let asked = json!({ "threadId": parent, "request": "Is it good?", "models": ["echo/echo:low", "echo/echo:high"] });
    let council = core.ask::<council::Start>(asked).await;
    core.hear::<Finished>(|event| event.0.thread_id == parent).await;
    let member = council.members[0].thread_id.unwrap();
    core.subscribe(member).await;
    let turn = core.prompt(member, "/hear").await;
    let closed = core.ask::<council::Stop>(json!({ "councilId": council.id })).await;
    assert_eq!(closed.status, council::Status::Done);
    core.steer(&turn, "it is late").await;
    core.done(turn.id).await;
}

#[tokio::test]
async fn a_child_that_reached_its_limit_has_its_result_once_it_went_on() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let mut limited = vec![];
    for task in ["one\n/limit 3600000", "two\n/limit 3600000"] {
        let child = spawn(&core, parent, task).await;
        let end = core.hear::<Finished>(|event| event.0.thread_id == child).await.0;
        assert_eq!(end.status, TurnStatus::Error);
        limited.push(child);
    }
    let [patient, given_up] = limited[..] else { unreachable!() };
    let about = json!({ "threadId": parent, "timeoutMs": 0 });
    let waited = core.ask::<team::Wait>(about).await;
    assert!(waited.timed_out && waited.agents.iter().all(|child| child.result.is_none()));
    assert!(team_of(&core, parent).await.messages.is_empty(), "nobody is told of a limit that ends");

    // Whoever stops one that waits has its failure at once.
    core.ask::<turns::Stop>(json!({ "threadId": given_up })).await;
    let told = team_of(&core, parent).await.messages;
    assert_eq!(told.len(), 1);
    assert!(told[0].text.contains(": error\n"), "{}", told[0].text);

    core.stop().await;
    folder.journal().execute("UPDATE timers SET at = 0", []).unwrap();
    let core = Core::start(&folder).await;
    core.subscribe(patient).await;
    soon("its result", async || team_of(&core, parent).await.messages.len() == 2).await;
    let end = core.messages(patient).await.last().unwrap().head.turn_id;
    let told = team_of(&core, parent).await.messages;
    assert!(told.iter().any(|letter| letter.id == format!("result:{end}")), "the turn it went on in");
}

/// A person meets a subagent where its parent is open. No other window hears what it asks, or raises it.
#[tokio::test]
async fn what_a_child_asks_is_heard_where_its_parent_is_open() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (parent, other) = (core.thread(&folder).await.id, core.thread(&folder).await.id);
    let (window, mut heard) = core.another().await;
    window.call::<threads::Subscribe>(&SubscribeParams { thread_id: other, channels: None }).await.unwrap();

    let child = spawn(&core, parent, "/ask Which port?\n/allow rm -rf target").await;
    let asked = core.hear::<Asked>(|event| event.0.thread_id == child).await.0;
    core.reply(&asked, "8080").await;
    core.hear::<Answered>(|event| event.question_id == asked.id).await;
    let wanted = core.hear::<Requested>(|event| event.0.thread_id == child).await.0;
    core.allow(wanted.id).await;
    core.hear::<Resolved>(|event| event.request_id == wanted.id).await;

    // What its own conversation asks is the first it hears of any.
    core.prompt(other, "/ask Which shed?").await;
    let first = loop {
        let told = heard.next().await.unwrap();
        assert!(!told.is::<Answered>() && !told.is::<Requested>() && !told.is::<Resolved>(), "{}", told.text());
        if told.is::<Asked>() {
            break told.read::<Asked>().unwrap().0;
        }
    };
    assert_eq!((first.thread_id, &*first.text), (other, "Which shed?"));
}

/// Whether a child waits for what it left running, and until when at most.
async fn waits(core: &Core, child: ThreadId) -> Option<Option<Time>> {
    match core.row(child).await.background_wait {
        Some(BackgroundWait::Waiting { until, .. }) => Some(until),
        _ => None,
    }
}

/// The next turn begins before the parent hears of the end of the one that left it running.
#[tokio::test]
async fn work_that_ends_in_the_next_turn_of_a_child_is_waited_for_no_more() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn(&core, parent, "/forget 700 the build\n/ask go on?\nstarted").await;
    let asked = core.hear::<Asked>(|_| true).await.0;
    core.queue_up(child, "[sleep:1500] and the docs?").await;
    core.reply(&asked, "yes").await;
    // The next turn begins before the parent hears of the first, and the build ends under it.
    for _ in 0..2 {
        let ended = core.hear::<Finished>(|event| event.0.thread_id == child).await.0;
        assert_eq!(ended.status, TurnStatus::Done);
    }
    assert_eq!(waits(&core, child).await, None);
    let last = team_of(&core, parent).await.messages.pop().unwrap();
    assert_eq!(last.checkpoint, None, "it is its result: {}", last.text);
    core.stop().await;
}

/// Upkeep is no turn of its task, so nobody looked at what ended under it.
#[tokio::test]
async fn work_that_ends_while_a_child_is_compacted_wakes_it_all_the_same() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn(&core, parent, "/forget 1500 the build\nstarted").await;
    core.hear::<Finished>(|event| event.0.thread_id == child).await;
    assert_eq!(waits(&core, child).await, Some(None));
    core.ask::<threads::Compact>(json!({ "threadId": child })).await;
    let compacted = |event: &Finished| event.0.execution.operation == Some(Operation::Compact);
    core.hear::<Finished>(compacted).await;
    assert!(waits(&core, child).await.is_some_and(|until| until.is_some()), "it is asked if it says nothing by then");
    core.stop().await;
}

#[tokio::test]
async fn a_child_does_not_wait_for_work_that_is_gone_as_the_core_starts() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let cut = spawn(&core, parent, "/leave 600000 the build\nstarted").await;
    core.hear::<Finished>(|event| event.0.thread_id == cut).await;
    let missed = spawn(&core, parent, "it is on its way").await;
    core.hear::<Finished>(|event| event.0.thread_id == missed).await;
    let late = spawn(&core, parent, "all is built").await;
    core.hear::<Finished>(|event| event.0.thread_id == late).await;
    core.crash().await;
    folder.goes_down();
    // The end of what these two waited for was never written: one said more since, and the other did not.
    let journal = folder.journal();
    for (child, since) in [(missed, i64::MAX), (late, 0)] {
        let wait = json!({ "state": "waiting", "for": "the tests", "since": since, "until": null }).to_string();
        let sql = "UPDATE threads SET data = json_set(data, '$.archived', json('false'), '$.backgroundWait', json(?1))
                    WHERE id = ?2";
        assert_eq!(journal.execute(sql, (wait, child.to_string())).unwrap(), 1);
    }
    drop(journal);

    let core = Core::reopen(&folder, parent).await;
    for child in [cut, missed, late] {
        soon("it waits no more", async || waits(&core, child).await.is_none()).await;
    }
    let asked = "Your background work (the tests) completed, but no turn of yours followed it";
    soon("it is asked for its result", async || core.last_words(missed).await.contains(asked)).await;
    let said = core.last_words(late).await;
    assert!(said.ends_with("all is built"), "nobody asks it again: {said}");
    let team = team_of(&core, parent).await;
    let told = |child| team.messages.iter().rfind(|letter| letter.from.thread_id.thread() == Some(child)).unwrap();
    assert!(told(cut).text.contains("interrupted"), "{}", told(cut).text);
    core.stop().await;
}

#[tokio::test]
async fn a_parent_looks_at_a_child_that_works_for_long_while_it_goes_on() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn(&core, parent, "first\n/compact\nhalf of it is there\n/compact\n/allow rest").await;
    core.subscribe(parent).await;
    core.hear::<Finished>(|event| event.0.thread_id == parent).await;
    let team = team_of(&core, parent).await;
    let [told] = &team.messages[..] else { panic!("it is told once: {:?}", team.messages) };
    assert_eq!((told.checkpoint, told.status), (Some(true), LetterStatus::Delivered));
    let steers = format!("boite send {child} ");
    holds(
        &told.text,
        &[
            "still at work after 0 min, its context summed up 2 times",
            "half of it is there",
            "its final result follows",
            &steers,
        ],
    );
    soon("it goes on to what it asks", async || core.row(child).await.status == ThreadStatus::Waiting).await;
    core.stop().await;
}

#[tokio::test]
async fn a_child_whose_context_was_summed_up_once_disturbs_nobody() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    spawn(&core, parent, "/compact\n/say all done").await;
    core.hear::<Finished>(|event| event.0.thread_id == parent).await;
    let team = team_of(&core, parent).await;
    assert_eq!(team.messages.iter().map(|letter| letter.checkpoint).collect::<Vec<_>>(), [None], "its result alone");
    core.stop().await;
}

#[tokio::test]
async fn a_child_that_ended_is_not_said_to_be_at_work_as_a_copy_takes_its_place() {
    let folder = Folder::new();
    let core = alone(&folder).await;
    let rule = json!({ "autoCompact": { "tokens": 80_000, "moments": [] }, "backgroundCompaction": true });
    core.set(rule).await;
    let parent = core.thread(&folder).await.id;
    // While another one works, its parent has not read its result, and it is not put away.
    spawn(&core, parent, "/pause 120000").await;
    let child = spawn(&core, parent, "work\n/compact\nall done\n/context 90000").await;
    soon("the copy takes its place", async || core.row(child).await.session_id.is_some_and(|id| id.contains('~')))
        .await;
    let team = team_of(&core, parent).await;
    let told = team.messages.iter().map(|letter| (letter.checkpoint, letter.status)).collect::<Vec<_>>();
    assert_eq!(told, [(None, LetterStatus::Received)], "its result alone");
    core.stop().await;
}

/// The turn that its parent began with that was cut, and nobody can say whether it read it.
#[tokio::test]
async fn a_child_is_put_away_though_its_parent_may_not_have_read_how_far_it_was() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn(&core, parent, "/compact\n/say half\n/compact\n/pause 1500\n/say all done").await;
    put_away(&mut core, child).await;
    core.stop().await;
    let journal = folder.journal();
    let cut = "UPDATE letters SET data = json_set(data, '$.status', 'uncertain') WHERE id LIKE 'progress:%'";
    assert_eq!(journal.execute(cut, []).unwrap(), 1);
    assert_eq!(journal.execute(OPEN, [child.to_string()]).unwrap(), 1);

    let core = Core::start(&folder).await;
    soon("the child is put away", async || core.row(child).await.archived).await;
    core.stop().await;
}

#[tokio::test]
async fn what_was_told_of_a_child_at_work_is_no_news_once_it_ended() {
    let folder = Folder::new();
    let core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    // While another one works, the parent reads what it is told of them together.
    spawn(&core, parent, "/pause 120000").await;
    spawn(&core, parent, "/compact\n/say half\n/compact\n/say all done").await;
    soon("its result", async || team_of(&core, parent).await.messages.iter().any(|one| one.checkpoint.is_none())).await;
    let team = team_of(&core, parent).await;
    let mut told = team.messages.iter().map(|letter| (letter.checkpoint, letter.status)).collect::<Vec<_>>();
    told.sort_by_key(|(checkpoint, _)| checkpoint.is_none());
    assert_eq!(told, [(Some(true), LetterStatus::Expired), (None, LetterStatus::Received)]);
    core.stop().await;
}
