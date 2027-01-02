//! How long Boite may have been away for what that cut to go on by itself: as the person said, whatever was under way.
//! No test waits for the hours: they are taken off what the journal says.

use crate::{
    core::{Core, Folder, soon},
    team::{alone, spawn},
};
use api::{
    ThreadId, Time,
    activity::SetActivity,
    messages::{PartChanged, Role},
    team::{self, PauseOrigin},
    threads::Thread,
    turns::{Operation, Stop, StopParams, Turn, TurnStatus},
    workflows::{self, Run, RunStatus},
};
use serde_json::{Value, json};

const HOUR: i64 = 3_600_000;
const LONG: &str = "/slow 60000\nfar away";

/// A machine that lost its power so long ago, and has it again.
async fn off(core: Core, folder: &Folder, ago: i64) -> Core {
    core.crash().await;
    folder.goes_down();
    let sql = format!(
        "UPDATE turns SET data = json_set(data, '$.queuedAt', data ->> 'queuedAt' - {ago});
         UPDATE turns SET data = json_set(data, '$.startedAt', data ->> 'startedAt' - {ago})
          WHERE data ->> 'startedAt' IS NOT NULL;
         UPDATE runs SET data = json_set(data, '$.seen', data ->> 'seen' - {ago});
         UPDATE workflows SET data = json_set(data, '$.updatedAt', data ->> 'updatedAt' - {ago});
         UPDATE threads SET data = json_set(data, '$.retry.at', data ->> '$.retry.at' - {ago})
          WHERE data ->> '$.retry.at' IS NOT NULL;
         UPDATE timers SET at = at - {ago}"
    );
    folder.journal().execute_batch(&sql).unwrap();
    alone(folder).await
}

async fn open(core: &Core, thread: ThreadId) -> (Thread, Vec<Turn>) {
    let turns = core.open(thread).await["turns"].clone();
    (core.row(thread).await, serde_json::from_value(turns).unwrap())
}

/// Whether another turn takes up the one that was cut. If not, a person can say so.
async fn goes_on(core: &Core, thread: ThreadId) -> bool {
    let (row, turns) = open(core, thread).await;
    match &turns[..] {
        [cut] => {
            assert_eq!((cut.status, row.retry), (TurnStatus::Error, None));
            assert!(row.recovery.is_some(), "it has its button");
            false
        }
        // A goal may have gone further by the time a slow machine is asked.
        [_, next, ..] => {
            assert_eq!(next.execution.operation, Some(Operation::Resume));
            true
        }
        _ => panic!("{turns:?}"),
    }
}

/// On either side of six hours, which is longer than anybody waits unless they said so.
async fn six_hours(folder: &Folder) -> Core {
    let core = alone(folder).await;
    core.set(json!({ "resumeAfterAbsence": "six-hours" })).await;
    core
}

const SIDES: [(i64, bool); 2] = [(5, true), (7, false)];

#[tokio::test]
async fn a_turn_that_was_cut_goes_on_for_as_long_as_the_person_said() {
    let limits = [
        ("never", 0, false),
        ("hour", HOUR - HOUR / 10, true),
        ("hour", HOUR, false),
        ("six-hours", 5 * HOUR, true),
        ("six-hours", 6 * HOUR, false),
        ("day", 23 * HOUR, true),
        ("day", 24 * HOUR, false),
        ("week", 167 * HOUR, true),
        ("week", 168 * HOUR, false),
        ("always", 24 * 365 * HOUR, true),
    ];
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    for (longest, ago, expected) in limits {
        core.set(json!({ "resumeAfterAbsence": longest })).await;
        let thread = core.thread(&folder).await.id;
        core.prompt(thread, LONG).await;
        core.hear::<PartChanged>(|part| part.thread_id == thread).await;
        core = off(core, &folder, ago).await;
        assert_eq!(goes_on(&core, thread).await, expected, "{longest}, {ago} ms");
        core.ask::<Stop>(json!({ "threadId": thread })).await;
    }
    core.stop().await;
}

#[tokio::test]
async fn a_prompt_that_waited_goes_after_as_long() {
    for (hours, expected) in SIDES {
        let folder = Folder::new();
        let mut core = six_hours(&folder).await;
        let thread = core.thread(&folder).await.id;
        let turn = core.turn(thread, "still wanted").await.id;
        // As if its agent had been held for an update when the power went.
        let waits =
            "UPDATE turns SET data = json_remove(json_set(data, '$.status', 'queued'), '$.startedAt', '$.finishedAt');
             DELETE FROM runs";
        folder.journal().execute_batch(waits).unwrap();
        let wake = json!({ "at": Time::now().0 + 1000 * HOUR, "prompt": "later", "reason": null, "turnId": turn });
        let wakes = format!("UPDATE threads SET data = json_set(data, '$.wake', json('{wake}'))");
        folder.journal().execute_batch(&wakes).unwrap();
        let core = off(core, &folder, hours * HOUR).await;
        if expected {
            let done = async || open(&core, thread).await.1[0].status == TurnStatus::Done;
            soon("it is answered", done).await;
        } else {
            let is_held = |turn: &Turn| (turn.status, turn.queue_hold.is_some()) == (TurnStatus::Queued, true);
            let (row, turns) = open(&core, thread).await;
            assert!(is_held(&turns[0]) && row.wake.is_some(), "{turns:?}");
            // Stopping what goes on there leaves it to the person, unless it is the one that is named.
            assert!(core.call::<Stop>(StopParams { thread_id: thread, expected_turn_id: None }).await.stopped);
            let (row, turns) = open(&core, thread).await;
            assert!(is_held(&turns[0]) && row.wake.is_none(), "{turns:?}");
            assert!(core.call::<Stop>(StopParams { thread_id: thread, expected_turn_id: Some(turn) }).await.stopped);
            assert_eq!(open(&core, thread).await.1[0].status, TurnStatus::Stopped);
        }
        core.stop().await;
    }
}

#[tokio::test]
async fn a_team_goes_on_after_as_long() {
    for (hours, expected) in SIDES {
        let folder = Folder::new();
        let mut core = six_hours(&folder).await;
        let parent = core.thread(&folder).await.id;
        let child = spawn(&core, parent, LONG).await;
        core.hear::<PartChanged>(|part| part.thread_id == child).await;
        let core = off(core, &folder, hours * HOUR).await;
        assert_eq!(goes_on(&core, child).await, expected);
        let config = core.ask::<team::Get>(json!({ "threadId": parent })).await.config;
        assert_eq!((config.paused, config.paused_by), (!expected, (!expected).then_some(PauseOrigin::Restart)));
        core.stop().await;
    }
}

/// An update cuts no agent, however soon the person wants nothing to go on by itself.
#[tokio::test]
async fn a_team_at_work_goes_on_through_an_update_whatever_the_limit() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    core.set(json!({ "resumeAfterAbsence": "never" })).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn(&core, parent, LONG).await;
    core.hear::<PartChanged>(|part| part.thread_id == child).await;
    core.hand_over().await;

    let core = alone(&folder).await;
    let (_, turns) = open(&core, child).await;
    assert_eq!((turns.len(), turns[0].status), (1, TurnStatus::Running));
    let config = core.ask::<team::Get>(json!({ "threadId": parent })).await.config;
    assert_eq!((config.paused, config.paused_by), (false, None));
    core.stop().await;
}

#[tokio::test]
async fn a_run_of_a_workflow_goes_on_after_as_long() {
    for (hours, expected) in SIDES {
        let folder = Folder::new();
        let mut core = six_hours(&folder).await;
        let thread = core.thread(&folder).await.id;
        let plan = json!({ "name": "Test", "steps": [{ "id": "a", "task": LONG }] });
        let run = core.ask::<workflows::Start>(json!({ "threadId": thread, "plan": plan, "requestId": "1" })).await;
        let get = json!({ "threadId": thread, "runId": run.id });
        let step = async |core: &Core| {
            let now: Run = core.ask::<workflows::Get>(get.clone()).await;
            now.nodes[0].instances.first().and_then(|one| one.thread_id)
        };
        soon("the step has a conversation", async || step(&core).await.is_some()).await;
        let step = step(&core).await.unwrap();
        core.subscribe(step).await;
        soon("its agent speaks", async || !core.messages(step).await.is_empty()).await;
        let agent = "SELECT count(*) FROM runs WHERE data ->> 'read' > 0";
        soon("it is under way", async || folder.journal().query_row(agent, [], |row| row.get(0)) == Ok(1)).await;
        core = off(core, &folder, hours * HOUR).await;
        let now = core.ask::<workflows::Get>(get.clone()).await;
        // The answer that goes on is short: a slow machine may be asked once it has ended.
        let is_paused = match (now.status, now.paused_by) {
            (RunStatus::Running | RunStatus::Done, None) => false,
            (RunStatus::Paused, Some(PauseOrigin::Restart)) => true,
            other => panic!("{other:?}"),
        };
        assert_eq!(is_paused, !expected);
        core.stop().await;
    }
}

#[tokio::test]
async fn a_goal_and_a_loop_go_on_after_as_long() {
    let goal = json!({ "goal": { "objective": LONG } });
    let it = json!({ "loop": { "prompt": LONG, "intervalMs": 1000 } });
    for (kind, what) in [("goal", goal), ("loop", it)] {
        for (hours, expected) in SIDES {
            let folder = Folder::new();
            let mut core = six_hours(&folder).await;
            let thread = core.thread(&folder).await.id;
            let asked = api::merge(&json!({ "threadId": thread }).to_string(), &what.to_string());
            core.call::<SetActivity>(serde_json::from_str(&asked).unwrap()).await;
            core.hear::<PartChanged>(|_| true).await;
            let core = off(core, &folder, hours * HOUR).await;
            let now: Value = core.open(thread).await["activity"][kind].clone();
            assert_eq!(now["status"], if expected { "active" } else { "paused" }, "{kind}: {now}");
            assert_eq!(goes_on(&core, thread).await, expected, "{kind}");
            core.stop().await;
        }
    }
}

/// The error came first, and the power went before the minute was over that it waits.
#[tokio::test]
async fn what_was_planned_after_an_error_is_tried_after_as_long() {
    for (hours, expected) in SIDES {
        let folder = Folder::new();
        let mut core = six_hours(&folder).await;
        let thread = core.thread(&folder).await.id;
        core.turn(thread, "/fail Out of luck").await;
        soon("it plans to go on", async || core.row(thread).await.retry.is_some()).await;
        let core = off(core, &folder, hours * HOUR).await;
        assert_eq!(goes_on(&core, thread).await, expected);
        core.stop().await;
    }
}

/// A machine with no process left is started again while a prompt waits for one.
#[tokio::test]
async fn a_prompt_that_waited_for_a_process_goes_after_as_long() {
    for (hours, expected) in SIDES {
        let folder = Folder::new();
        let mut core = six_hours(&folder).await;
        let thread = core.thread(&folder).await.id;
        let turn = core.turn(thread, "hello").await.id;
        // As it is when its agent found none: the turn runs, has no agent, and its next try is planned.
        core.crash().await;
        folder.goes_down();
        let at = Time::now().0 - hours * HOUR;
        let retry = json!({ "kind": "capacity", "turnId": turn, "at": at, "attempt": 5, "attempts": 6 });
        let sql = format!(
            "DELETE FROM runs; DELETE FROM commands;
             UPDATE turns SET data = json_remove(json_set(data, '$.status', 'running', '$.startedAt', {at}), '$.finishedAt');
             UPDATE threads SET data = json_set(data, '$.status', 'running', '$.retry', json('{retry}'));
             INSERT OR REPLACE INTO timers (what, at) VALUES (json_object('Retry', '{thread}'), {at});"
        );
        folder.journal().execute_batch(&sql).unwrap();
        core = alone(&folder).await;
        if expected {
            soon("its agent starts", async || open(&core, thread).await.1[0].status == TurnStatus::Done).await;
        } else {
            assert!(!goes_on(&core, thread).await);
        }
        core.stop().await;
    }
}

/// What somebody closed waits for them, however long they let the rest go on.
#[tokio::test]
async fn what_was_closed_stays_closed_whatever_the_limit() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    core.set(json!({ "resumeAfterAbsence": "always" })).await;
    let thread = core.thread(&folder).await.id;
    core.prompt(thread, LONG).await;
    core.hear::<PartChanged>(|_| true).await;
    core.stop().await;
    let core = alone(&folder).await;
    let (row, turns) = open(&core, thread).await;
    assert_eq!((turns.len(), turns[0].status), (1, TurnStatus::Stopped));
    assert!(row.retry.is_none() && row.recovery.is_some());
    core.stop().await;
}

/// Three that come back do not start together: the last agent has its turn two seconds after the first.
#[tokio::test]
async fn those_that_come_back_start_one_after_the_other() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let mut threads = vec![];
    for _ in 0..3 {
        let thread = core.thread(&folder).await.id;
        core.prompt(thread, LONG).await;
        core.hear::<PartChanged>(|part| part.thread_id == thread).await;
        threads.push(thread);
    }
    let before = Time::now();
    let core = off(core, &folder, 0).await;
    let mut heard = vec![];
    for thread in threads {
        let answer = async || {
            let last = core.messages(thread).await.pop().filter(|said| said.head.role == Role::Assistant);
            last.map(|said| (said.head.turn_id, said.head.created_at.0))
        };
        let next = open(&core, thread).await.1[1].id;
        soon("it goes on", async || answer().await.is_some_and(|(turn, _)| turn == next)).await;
        heard.push(answer().await.unwrap().1);
    }
    let last = heard.into_iter().max().unwrap();
    assert!(last - before.0 >= 2000, "the third waited for its place: {} ms", last - before.0);
    core.stop().await;
}
