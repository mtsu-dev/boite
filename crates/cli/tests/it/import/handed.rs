//! What the core before this one cut itself as it left for this one, or had no time to count.

use super::{
    ACCOUNT, Before,
    next::{MINUTE, all_here, turns, until},
    text,
    work::started_a_run,
};
use crate::core::{Core, Folder, soon};
use api::{
    ThreadId, Time, TurnId, council,
    team::{self, PauseOrigin},
    threads::{self, ThreadParams},
    turns::{Start, Turn, TurnStatus},
    workflows::{self, Run, RunStatus},
};
use rusqlite::params;
use serde_json::json;

const DAY: i64 = 24 * 60 * MINUTE;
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
    before.keep("restart-handoff", &json!({ "at": Time::now().0 - DAY, "turns": [] }));
    before.ended(DAY);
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
    before.ended(DAY);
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
