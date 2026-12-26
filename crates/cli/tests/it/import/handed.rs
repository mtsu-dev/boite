//! What the core before this one cut itself as it left for this one, or had no time to count.

use super::{
    ACCOUNT, Before,
    next::{MINUTE, all_here, turns, until},
    text,
    work::started_a_run,
};
use crate::core::{Core, Folder, soon};
use api::{
    ThreadId, Time, TurnId, council, talk,
    team::{self, PauseOrigin},
    threads::{self, ThreadParams},
    turns::{Start, Turn, TurnStatus},
    workflows::{self, Run, RunStatus},
};
use rusqlite::params;
use serde_json::json;

const DAY: i64 = 24 * 60 * MINUTE;
/// Longer than work goes on after by itself.
pub(super) const LONG: i64 = 8 * DAY;
const COUNCIL: &str = "cnl_00000000000000000001";

/// Whether a page has something with these words to show in place of a prompt.
pub(super) async fn shows(core: &Core, thread: ThreadId, label: &str) -> bool {
    json!(core.messages(thread).await).to_string().contains(&format!("\"displayText\":\"{label}\""))
}

/// Whether a conversation went on after the turn that was cut, and is done.
fn went_on(turns: &[Turn]) -> bool {
    turns.len() == 2 && turns[1].status == TurnStatus::Done
}

impl Before {
    /// What an agent said in a turn.
    fn answered(&self, thread: ThreadId, turn: TurnId, words: &str) {
        let sql = "INSERT INTO messages VALUES ('msg_9' || substr(?2, 6), ?1, ?2, 'assistant', ?3, 'complete', ?4)";
        let said = params![thread.to_string(), turn.to_string(), text(words).to_string(), Time::now()];
        self.db.execute(sql, said).unwrap();
    }

    /// A conversation, and one that works for it.
    fn family(&self) -> (ThreadId, ThreadId) {
        let (parent, child) = (self.thread(1, 900), self.thread(2, 800));
        self.set(child, &format!("parent_thread_id = '{parent}'"));
        (parent, child)
    }

    /// A subagent whose turn it cut. It names those apart from all others.
    fn cut_a_subagent(&self) -> (ThreadId, ThreadId, TurnId) {
        let (parent, child) = self.family();
        let sql = "INSERT INTO delegated_agents VALUES (?1, ?2, 'own', 'build it')";
        self.db.execute(sql, [child.to_string(), parent.to_string()]).unwrap();
        let cut = self.turn(child, 1, "stopped", "build it");
        let own = json!({ "id": "own", "name": "Own", "providerId": "echo", "accountId": ACCOUNT, "model": "default",
            "effort": null });
        let config = json!({ "enabled": true, "paused": false, "anyModel": false, "profiles": [own] });
        self.keep(&format!("delegation:{parent}"), &config);
        self.keep("delegation-restart-cut", &json!([{ "childId": child, "turnId": cut }]));
        (parent, child, cut)
    }

    /// A council in its first round, which `members` have yet to answer.
    fn convened(&self, parent: ThreadId, members: &[ThreadId]) {
        let salon = self.thread(9, 700);
        self.set(salon, &format!("debate_id = '{COUNCIL}'"));
        let seat = |(at, member): (usize, &ThreadId)| {
            self.set(*member, &format!("parent_thread_id = '{parent}'"));
            let sql = "INSERT INTO debate_children VALUES (?1, ?2)";
            self.db.execute(sql, [member.to_string(), COUNCIL.into()]).unwrap();
            json!({ "id": format!("p{at}"), "name": format!("Model {at}"), "handle": format!("Model{at}"),
                "providerId": "echo", "model": "default", "effort": null, "threadId": member, "readOnly": "native",
                "absent": [], "pending": true, "scores": [] })
        };
        let seats = members.iter().enumerate().map(seat).collect::<Vec<_>>();
        let whole = json!({ "id": COUNCIL, "request": "Is it good?", "parentThreadId": parent, "salonThreadId": salon,
            "round": 1, "roundsDone": 0, "status": "running", "members": seats, "timeoutMinutes": 30, "note": null,
            "delivered": false, "roundDeadline": Time::now().0 + 28 * MINUTE, "warnings": [], "createdAt": 1,
            "updatedAt": 1, "finishedAt": null, "version": 7, "internal": { "options": {} } });
        let sql = "INSERT INTO debates VALUES (?1, ?2, ?3, 1)";
        self.db.execute(sql, params![COUNCIL, parent.to_string(), whole.to_string()]).unwrap();
    }
}

impl Core {
    async fn first_run(&self, parent: ThreadId) -> Run {
        self.call::<workflows::List>(ThreadParams { thread_id: parent }).await.remove(0)
    }

    async fn council_of(&self, id: &str) -> council::Council {
        self.call::<council::Get>(council::CouncilParams { council_id: id.into() }).await.council
    }
}

/// The time in front of a card is none of its work, and neither is the time until this core came.
#[tokio::test]
async fn a_turn_that_was_cut_keeps_what_it_stood_on_a_person() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let newer = "ALTER TABLE turns ADD COLUMN waited; ALTER TABLE turns ADD COLUMN waiting_since";
    before.db.execute_batch(newer).unwrap();
    let (cut, crashed) = (before.thread(1, 900), before.thread(2, 800));
    let was = before.turn(cut, 1, "stopped", "what was cut");
    before.turn(crashed, 2, "running", "what was under way");
    let sql = "UPDATE turns SET started_at = started_at - 40 * ?1, waited = 30 * ?1,
        waiting_since = iif(status = 'running', started_at - 5 * ?1, NULL)";
    before.db.execute(sql, [MINUTE]).unwrap();
    let sql = "SELECT finished_at FROM turns WHERE id = ?1";
    let left_at = before.db.query_row(sql, [was.to_string()], |row| row.get(0)).unwrap();
    let cuts = json!([{ "turnId": was, "threadId": cut, "was": "running" }]);
    before.keep("restart-handoff", &json!({ "at": Time::now(), "turns": cuts }));
    before.left();
    let core = Core::start(&folder).await;
    let all = until(&core, cut, "it goes on", went_on).await;
    let minutes = |count: i64| (count * MINUTE) as u64;
    assert_eq!((all[0].waited, all[0].finished_at), (Some(minutes(30)), Some(Time(left_at))));
    assert_eq!(all[1].waited, None, "nobody was asked again");
    // That card was still open: it is over now, a minute after that Boite was.
    let waited = until(&core, crashed, "it goes on as well", went_on).await[0].waited.unwrap();
    assert!((minutes(36)..minutes(38)).contains(&waited), "{waited}");
    core.stop().await;
}

/// What that Boite had planned is done after the same thing, and counted on from there.
#[tokio::test]
async fn what_was_to_go_on_says_after_what() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    before.db.execute_batch("CREATE TABLE background_observations (thread_id, payload)").unwrap();
    let [waits, failed, compacted, lost] = [1, 2, 3, 4].map(|number| before.thread(number, 900 - number));
    let left = [
        (waits, "error", "error", 1, DAY),
        (failed, "error", "error", 0, 0),
        (compacted, "compaction", "done", 0, 0),
        (lost, "background", "done", 0, 0),
    ];
    let mut plans = json!({});
    for (number, (thread, reason, status, streak, wait)) in (1..).zip(left) {
        let turn = before.turn(thread, number, status, if thread == failed { "/fail Out of luck" } else { "do it" });
        let plan = json!({ "reason": reason, "turnId": turn, "at": Time::now().0 + wait, "prompt": "go on" });
        plans[thread.to_string()] = json!({ "plan": plan, "streak": streak });
        let record = json!({ "id": "tests", "kind": "shell", "description": "the tests", "toolId": null, "startedAt": 5,
            "threadId": thread, "providerId": "echo", "sessionGeneration": 0, "parentTurnId": turn,
            "checkpointTurnId": turn, "state": "cancelled", "observedAt": 7, "finishedAt": 7,
            "reason": "core-restarted" });
        let sql = "INSERT INTO background_observations VALUES (?1, ?2)";
        before.db.execute(sql, params![thread.to_string(), record.to_string()]).unwrap();
    }
    before.db.execute("UPDATE turns SET error = 'No luck' WHERE status = 'error'", []).unwrap();
    before.keep("resumes", &plans);
    before.left();
    let core = Core::start(&folder).await;
    let planned = async |thread| core.row(thread).await.retry.map(|retry| (retry.attempt, retry.attempts));
    soon("it is to go on", async || planned(waits).await == Some((2, 2))).await;
    soon("it fails again", async || planned(failed).await == Some((2, 2))).await;
    assert!(shows(&core, failed, "Resumed after an error").await);
    let lead = "Your previous turn ended on an error before it finished: No luck";
    assert_eq!((core.was_told(failed, lead).await, core.was_told(failed, "/fail Out of luck").await), (1, 2));
    until(&core, compacted, "it answers after all", went_on).await;
    assert!(shows(&core, compacted, "Resumed after a compaction").await);
    until(&core, lost, "it looks at its work", went_on).await;
    let lead = "Background work you started (the tests) ended without waking you: Boite or the PC restarted.";
    assert_eq!(core.was_told(lost, lead).await, 1);
    core.stop().await;
}

#[tokio::test]
async fn a_subagent_goes_on_and_its_parent_hears_of_it() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let (parent, child, cut) = before.cut_a_subagent();
    before.keep("restart-handoff", &json!({ "at": Time::now(), "turns": [] }));
    before.left();
    let core = Core::start(&folder).await;
    let all = until(&core, child, "the subagent goes on", went_on).await;
    assert_eq!((all[0].id, all[0].status, &all[0].error), (cut, TurnStatus::Stopped, &None));
    assert!(shows(&core, child, "Resumed after a restart").await);
    until(&core, parent, "its parent hears of it", |turns| !turns.is_empty()).await;
    core.stop().await;
}

#[tokio::test]
async fn after_a_long_absence_a_subagent_waits_with_its_team() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let (parent, child, _) = before.cut_a_subagent();
    before.keep("restart-handoff", &json!({ "at": Time::now().0 - LONG, "turns": [] }));
    before.ended(LONG);
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    assert_eq!(turns(&core, child).await.len(), 1, "nobody asked for more");
    let config = core.call::<team::Get>(ThreadParams { thread_id: parent }).await.config;
    assert_eq!((config.paused, config.paused_by), (true, Some(PauseOrigin::Restart)));
    core.stop().await;
}

/// It says in its row of the run that a step was cut, and nowhere else.
#[tokio::test]
async fn a_step_that_was_cut_is_worked_on_again() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let (parent, child) = before.family();
    started_a_run(&before, parent, child);
    let sql = "UPDATE workflow_runs SET data = json_set(data, '$.nodes[0].instances[0].status', 'waiting',
        '$.nodes[0].instances[0].error', 'Interrupted by a core restart')";
    before.db.execute(sql, []).unwrap();
    before.turn(child, 1, "stopped", "build it");
    before.keep("restart-handoff", &json!({ "at": Time::now(), "turns": [] }));
    before.left();
    let core = Core::start(&folder).await;
    soon("the run ends", async || core.first_run(parent).await.status == RunStatus::Done).await;
    assert_eq!(core.first_run(parent).await.nodes[0].instances[0].thread_id, Some(child), "by the same agent");
    core.stop().await;
}

#[tokio::test]
async fn a_step_that_was_done_counts() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let (parent, child) = before.family();
    started_a_run(&before, parent, child);
    let turn = before.turn(child, 1, "done", "build it");
    before.answered(child, turn, "it is built");
    before.left();
    let core = Core::start(&folder).await;
    soon("the run ends", async || core.first_run(parent).await.status == RunStatus::Done).await;
    assert_eq!(turns(&core, child).await.len(), 1, "it is not asked twice");
    core.stop().await;
}

#[tokio::test]
async fn a_round_goes_on_with_those_who_did_not_answer() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let (parent, answered, cut) = (before.thread(1, 900), before.thread(2, 800), before.thread(3, 800));
    before.convened(parent, &[answered, cut]);
    let turn = before.turn(answered, 1, "done", "Is it good?");
    before.answered(answered, turn, "It is good.");
    before.turn(cut, 2, "stopped", "Is it good?");
    before.keep("restart-handoff", &json!({ "at": Time::now(), "turns": [] }));
    before.left();
    let core = Core::start(&folder).await;
    until(&core, parent, "whoever asked hears of it", |turns| !turns.is_empty()).await;
    let council = core.council_of(COUNCIL).await;
    assert_eq!((council.status, council.rounds_done), (council::Status::Waiting, 1));
    assert!(council.members.iter().all(|member| member.absent.is_empty()), "both answered: {:?}", council.members);
    assert_eq!((turns(&core, answered).await.len(), turns(&core, cut).await.len()), (1, 2));
    assert!(shows(&core, cut, "Council round 1").await);
    core.stop().await;
}

#[tokio::test]
async fn after_a_long_absence_a_round_is_over() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let (parent, member) = before.family();
    before.convened(parent, &[member]);
    before.turn(member, 1, "running", "Is it good?");
    before.ended(LONG);
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    let council = core.council_of(COUNCIL).await;
    assert_eq!((council.status, council.members[0].pending), (council::Status::Stopped, false));
    assert_eq!(turns(&core, member).await.len(), 1);
    let config = core.call::<team::Get>(ThreadParams { thread_id: parent }).await.config;
    assert!(!config.paused, "there is nothing to let go on");
    core.stop().await;
}

/// The Boite of today, where it is installed, leaves in the middle of every kind of work.
#[tokio::test]
async fn all_that_an_update_cut_goes_on() {
    let folder = Folder::new();
    let Some(core) = Core::shipped(&folder).await else { return };
    let first = core.thread(&folder).await;
    let new = json!({ "projectId": first.project_id, "providerId": "echo", "accountId": first.account_id });
    let [parent, lead, chair] = [
        core.ask::<threads::Create>(new.clone()).await,
        core.ask::<threads::Create>(new.clone()).await,
        core.ask::<threads::Create>(new).await,
    ]
    .map(|thread| thread.read().unwrap().id);
    // Its test agent and ours do as the brackets say.
    core.ask::<Start>(json!({ "threadId": first.id, "prompt": "[sleep:20000] alone" })).await;
    let task = json!({ "threadId": parent, "task": "[sleep:20000] help", "requestId": "one" });
    let child = core.ask::<team::Spawn>(task).await.thread.read().unwrap().id;
    let plan = json!({ "name": "Ship", "steps": [{ "id": "build", "task": "[sleep:20000] build" }] });
    core.ask::<workflows::Start>(json!({ "threadId": lead, "requestId": "two", "plan": plan })).await;
    let asked = json!({ "threadId": chair, "request": "[sleep:20000] Is it good?",
        "models": ["echo/echo:low", "echo/echo:high"] });
    let council = core.ask::<council::Start>(asked).await;
    let members = council.members.iter().map(|member| member.thread_id.unwrap()).collect::<Vec<_>>();
    let step = async |core: &Core| core.first_run(lead).await.nodes[0].instances[0].thread_id;
    soon("the step has its agent", async || step(&core).await.is_some()).await;
    let step = step(&core).await.unwrap();
    for thread in [first.id, child, step].into_iter().chain(members.clone()) {
        until(&core, thread, "it is at work", |turns| turns.len() == 1 && turns[0].status == TurnStatus::Running).await;
    }
    core.hand_over().await;

    let core = Core::start(&folder).await;
    for thread in [first.id, child] {
        let all = until(&core, thread, "it goes on", went_on).await;
        assert_eq!((all[0].status, &all[0].error), (TurnStatus::Stopped, &None));
        assert!(shows(&core, thread, "Resumed after a restart").await);
    }
    until(&core, parent, "the parent hears of its subagent", |turns| !turns.is_empty()).await;
    soon("the run ends", async || core.first_run(lead).await.status == RunStatus::Done).await;
    assert_eq!(core.first_run(lead).await.nodes[0].instances[0].thread_id, Some(step), "by the same agent");
    let id = council.id.to_string();
    soon("the round ends", async || core.council_of(&id).await.status == council::Status::Waiting).await;
    let council = core.council_of(&id).await;
    assert!(council.members.iter().all(|member| member.absent.is_empty()), "both answered: {:?}", council.members);
    for thread in members {
        assert_eq!(turns(&core, thread).await.len(), 2, "asked once more");
    }
    core.stop().await;
}

/// A restart there, a letter that could not wake its agent and a turn that its update cut each left a pause that nobody
/// chose. Letters reach those conversations, and their agents may write.
#[tokio::test]
async fn only_what_a_person_held_back_stays_so() {
    for says_whose in [false, true] {
        let folder = Folder::new();
        let before = Before::in_place(&folder);
        before.db.execute_batch("ALTER TABLE turns ADD COLUMN stop_requested NOT NULL DEFAULT 0").unwrap();
        let all = [1, 2, 3, 4, 5, 6, 7].map(|number| before.thread(number, 900 - number));
        let [restarted, older, failed, cut, stopped, long_ago, paused] = all;
        let whys = [json!("restart"), json!(true), json!("failure"), json!("stop"), json!("stop"), json!("stop")];
        for (number, thread) in (1..).zip(all) {
            before.turn(thread, number, "stopped", "do it");
            let talk = json!({ "mode": "brief", "resources": "", "remote": false, "paused": true });
            before.keep(&format!("coordination:{thread}"), &talk);
        }
        for (thread, why) in all.iter().zip(&whys) {
            before.keep(&format!("coordination-autopause:{thread}"), why);
        }
        let now = Time::now();
        let sql = "UPDATE turns SET finished_at = ?1, stop_requested = thread_id = ?2";
        before.db.execute(sql, params![now, stopped.to_string()]).unwrap();
        let sql = "UPDATE turns SET finished_at = ?1 WHERE thread_id = ?2";
        before.db.execute(sql, params![now.0 - DAY, long_ago.to_string()]).unwrap();
        let mut left = json!({ "at": now, "turns": [] });
        if says_whose {
            left["stopsAreUsers"] = json!(true);
        }
        before.keep("restart-handoff", &left);
        before.left();

        let core = Core::start(&folder).await;
        all_here(&folder).await;
        for (thread, is_held, is_own) in [
            (restarted, false, false),
            (older, false, false),
            (failed, false, false),
            (cut, says_whose, says_whose),
            (stopped, true, true),
            (long_ago, true, true),
            (paused, true, false),
        ] {
            let seen = core.ask::<talk::Get>(json!({ "threadId": thread })).await;
            assert_eq!((seen.config.paused, seen.auto_paused), (is_held, is_own), "{thread} {says_whose}");
        }
        core.stop().await;
    }
}

/// The Boites of before schema 55 kept a stop that a person pressed apart, and only until its turn was over.
#[tokio::test]
async fn a_person_s_stop_counts_wherever_it_was_kept() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let [stopping, stopped] = [1, 2].map(|number| before.thread(number, 900 - number));
    let turn = before.turn(stopping, 1, "running", "never mind");
    before.keep(&format!("turn-user-stop:{turn}"), &json!(true));
    before.turn(stopped, 2, "stopped", "never mind");
    let now = Time::now();
    before.db.execute("UPDATE turns SET finished_at = ?1 WHERE status = 'stopped'", [now]).unwrap();
    before.keep(
        &format!("coordination:{stopped}"),
        &json!({ "mode": "brief", "resources": "", "remote": false, "paused": true }),
    );
    before.keep(&format!("coordination-autopause:{stopped}"), &json!("stop"));
    before.keep("restart-handoff", &json!({ "at": now, "turns": [] }));
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    let left = turns(&core, stopping).await;
    assert_eq!(left.iter().map(|turn| turn.status).collect::<Vec<_>>(), [TurnStatus::Stopped]);
    let seen = core.ask::<talk::Get>(json!({ "threadId": stopped })).await;
    assert_eq!((seen.config.paused, seen.auto_paused), (true, true));
    core.stop().await;
}
