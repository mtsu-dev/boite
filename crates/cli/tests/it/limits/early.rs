//! A conversation goes on as soon as a reading says that its plan is back, before the time its provider gave.

use super::{Machine, claude};
use crate::{
    core::{Core, Folder, soon},
    turns::turns,
};
use api::{
    AccountId, ThreadId, Time, gateway, team,
    threads::{self, Thread},
    turns::{CancelRetry, Operation, Resume, TurnStatus},
};
use serde_json::{Value, json};

const HOUR: i64 = 3_600_000;
const MINUTE: i64 = 60_000;

async fn resumed(core: &Core, thread: ThreadId) -> usize {
    let all = turns(core, thread).await;
    all.iter().filter(|turn| turn.execution.operation == Some(Operation::Resume)).count()
}

/// A conversation that waits for the plan of Claude, which is used up until 2099.
async fn waits_for_claude(machine: &Machine, core: &mut Core) -> ThreadId {
    let thread = core.thread(&machine.folder).await.id;
    core.turn(thread, "/limit 3600000").await;
    let account = core.account("claude").await.unwrap().id;
    core.ask::<threads::Update>(json!({ "threadId": thread, "accountId": account })).await;
    let is_planned = async || core.row(thread).await.retry.is_some_and(|retry| retry.resets_at.is_some());
    soon("it waits for the other plan", is_planned).await;
    thread
}

/// When the core looks again by itself at the plan of an account, or of the gateway.
fn looks_at(folder: &Folder, payer: Option<AccountId>) -> Option<i64> {
    let what = json!({ "Plans": payer }).to_string();
    folder.journal().query_row("SELECT at FROM timers WHERE what = ?1", [what], |row| row.get(0)).ok()
}

/// The time to look again comes.
const DUE: &str = "UPDATE timers SET at = 1 WHERE what LIKE '%Plans%'";
/// The core was one that looked at no plan by itself.
const OLDER: &str = "DELETE FROM timers WHERE what LIKE '%Plans%'";

/// Nobody asked for long, and another core starts.
async fn a_while_later(machine: &Machine, core: Core, timers: &str) -> Core {
    core.stop().await;
    machine.age();
    machine.web.calls();
    machine.folder.journal().execute(timers, []).unwrap();
    machine.core().await
}

/// Waits until the core has kept an answer that it asked for.
async fn is_read(machine: &Machine) {
    let sql = "SELECT max(data ->> '$.asked') FROM documents WHERE id LIKE 'limits/%' OR id = 'gateway.quotas'";
    let asked = || machine.folder.journal().query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
    soon("the plan is read", async || asked() > 1).await;
}

#[tokio::test]
async fn the_core_looks_while_somebody_waits_and_goes_on_once_the_plan_is_back() {
    let machine = Machine::new().await;
    machine.web.give("/api/oauth/usage", 200, claude(100.0));
    let mut core = machine.core().await;
    let waiting = [waits_for_claude(&machine, &mut core).await, waits_for_claude(&machine, &mut core).await];
    let claude_account = core.account("claude").await.unwrap().id;
    let first = core.row(core.thread(&machine.folder).await.id).await.account_id;
    assert!(looks_at(&machine.folder, Some(first)).is_some(), "the account that they waited for before has its own");
    let mut planned = vec![];
    for thread in waiting {
        planned.push(core.row(thread).await.retry.unwrap());
    }

    let window = |used: f64, until: &str| json!({ "utilization": used, "resets_at": until });
    let (soon_back, late) = ("2098-12-22T10:00:00Z", "2099-01-01T00:00:00Z");
    for (status, said, why) in [
        (200, claude(100.0), "it is still used up"),
        (500, json!({}), "a failure proves nothing"),
        (200, json!({}), "nor does an answer without a word of it"),
        (200, json!({ "five_hour": window(3.0, soon_back) }), "nor one that leaves the spent window out"),
        (
            200,
            json!({ "five_hour": window(100.0, soon_back), "seven_day": window(0.0, late) }),
            "another window is used up",
        ),
    ] {
        machine.web.give("/api/oauth/usage", status, said);
        core = a_while_later(&machine, core, DUE).await;
        is_read(&machine).await;
        assert_eq!(machine.asked("usage"), 1, "{why}: one question for both");
        for (thread, planned) in waiting.into_iter().zip(&planned) {
            assert_eq!(core.row(thread).await.retry.as_ref(), Some(planned), "{why}");
        }
        let next = looks_at(&machine.folder, Some(claude_account)).expect("somebody still waits") - Time::now().0;
        assert!((14 * MINUTE..=15 * MINUTE).contains(&next), "{why}: {next}");
    }

    machine.web.give("/api/oauth/usage", 200, claude(50.0));
    core = a_while_later(&machine, core, OLDER).await;
    soon("one of them goes on", async || resumed(&core, waiting[0]).await + resumed(&core, waiting[1]).await == 1)
        .await;
    let after = if resumed(&core, waiting[0]).await == 0 { waiting[0] } else { waiting[1] };
    let started = turns(&core, if after == waiting[0] { waiting[1] } else { waiting[0] }).await.pop().unwrap();
    let next = core.row(after).await.retry.expect("the other one comes after").at;
    let apart = next.0 - started.queued_at.0;
    assert!((4_000..HOUR).contains(&apart), "5 s apart, and long before 2099: {apart}");

    // Nobody waits any more: nothing is asked.
    core.ask::<CancelRetry>(json!({ "threadId": after })).await;
    core = a_while_later(&machine, core, DUE).await;
    soon("nobody looks", async || looks_at(&machine.folder, Some(claude_account)).is_none()).await;
    assert_eq!((machine.asked("usage"), resumed(&core, after).await), (0, 0));
    core.stop().await;
}

#[tokio::test]
async fn a_plan_that_comes_and_goes_is_believed_three_times() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (waits, works) = (core.thread(&folder).await.id, core.thread(&folder).await.id);
    core.turn(waits, "/limit 3600000").await;
    for tries in 1..=3 {
        core.turn(works, "/used 100").await;
        core.turn(works, "/used 40").await;
        soon("it goes on before the hour", async || resumed(&core, waits).await == tries).await;
        let turn = turns(&core, waits).await.pop().unwrap();
        soon("it is refused again", async || core.row(waits).await.retry.is_some()).await;
        assert_eq!(turns(&core, waits).await.pop().unwrap().id, turn.id);
        // How often it did outlives the core.
        core.stop().await;
        core = Core::start(&folder).await;
    }
    let planned = core.row(waits).await.retry.unwrap();
    assert!(planned.resets_at.unwrap().0 > Time::now().0 + HOUR / 2);
    assert_eq!((planned.attempt, planned.at.0 - planned.resets_at.unwrap().0), (1, MINUTE));
    core.turn(works, "/used 100").await;
    core.turn(works, "/used 40").await;
    assert_eq!(core.row(waits).await.retry, Some(planned), "it waits for its hour from here on");

    // Whoever let it be, or turned this off, has the last word.
    let (stopped, off) = (core.thread(&folder).await.id, core.thread(&folder).await.id);
    for thread in [stopped, off] {
        core.turn(thread, "/limit 3600000").await;
    }
    core.turn(works, "/used 100").await;
    core.ask::<CancelRetry>(json!({ "threadId": stopped })).await;
    core.set(json!({ "autoResumeLimitedThreads": false })).await;
    core.turn(works, "/used 40").await;
    for thread in [stopped, off] {
        assert_eq!((core.row(thread).await.retry, resumed(&core, thread).await), (None, 0));
    }
    core.stop().await;
}

/// The provider refuses it all the same, and says no more when the plan is back: what it said first still counts.
#[tokio::test]
async fn a_try_that_was_too_early_leaves_the_hour_that_was_told() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (waits, works) = (core.thread(&folder).await.id, core.thread(&folder).await.id);
    core.turn(waits, "/limit 3600000").await;
    let told = core.row(waits).await.retry.unwrap();
    core.stop().await;
    let past = "UPDATE parts SET head = replace(head, '/limit 3600000', '/limit -1000')";
    assert!(folder.journal().execute(past, []).unwrap() > 0);
    core = Core::start(&folder).await;
    core.turn(works, "/used 100").await;
    core.turn(works, "/used 40").await;
    soon("it goes on before the hour", async || resumed(&core, waits).await == 1).await;
    let is_planned = |row: &Thread| row.retry.as_ref().is_some_and(|retry| retry.resets_at.is_some());
    soon("it waits again", async || is_planned(&core.row(waits).await)).await;
    assert_eq!(turns(&core, waits).await.pop().unwrap().status, TurnStatus::Error);
    let again = core.row(waits).await.retry.unwrap();
    assert_eq!((again.at, again.resets_at, again.attempt), (told.at, told.resets_at, 1));

    // That hour comes while another early try is refused: it is the one that the provider still says, and the tries
    // that follow a reset begin.
    core.stop().await;
    let passed = Time::now().0 - 1000;
    let sql = format!(
        "UPDATE documents SET data = json_set(data, '$.ahead.reset', {passed}) WHERE id = 'trouble/{waits}';
         UPDATE threads SET data = json_set(data, '$.retry.resetsAt', NULL) WHERE id = '{waits}';
         UPDATE timers SET at = 1 WHERE what LIKE '%Retry%'"
    );
    folder.journal().execute_batch(&sql).unwrap();
    core = Core::start(&folder).await;
    soon("it is refused once more", async || resumed(&core, waits).await == 2 && is_planned(&core.row(waits).await))
        .await;
    let refused = turns(&core, waits).await.pop().unwrap();
    let retry = core.row(waits).await.retry.unwrap();
    assert_eq!((retry.attempt, retry.resets_at), (2, Some(Time(passed))));
    assert_eq!(retry.at.0 - refused.finished_at.unwrap().0, 2 * MINUTE);

    // Those tries are over, and a later reset that it did not wait for still comes.
    core.stop().await;
    let later = Time::now().0 + HOUR;
    let sql = format!(
        "UPDATE documents SET data = json_set(data, '$.ahead.reset', {later}, '$.limit_tries', 3)
          WHERE id = 'trouble/{waits}';
         UPDATE timers SET at = 1 WHERE what LIKE '%Retry%'"
    );
    folder.journal().execute_batch(&sql).unwrap();
    core = Core::start(&folder).await;
    soon("it is refused again", async || resumed(&core, waits).await == 3 && is_planned(&core.row(waits).await)).await;
    let retry = core.row(waits).await.retry.unwrap();
    assert_eq!((retry.attempt, retry.resets_at), (1, Some(Time(later))));
    core.stop().await;
}

/// The plan was used up in the wait before, which a person ended: that says nothing of what is refused now.
#[tokio::test]
async fn each_wait_needs_a_reading_of_its_own() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (waits, works) = (core.thread(&folder).await.id, core.thread(&folder).await.id);
    core.turn(waits, "/used 40\n/limit 3600000").await;
    core.turn(works, "/used 100").await;
    let turn = turns(&core, waits).await.pop().unwrap();
    let resumed_by_hand = core.ask::<Resume>(json!({ "threadId": waits, "turnId": turn.id })).await;
    assert_eq!(core.finished_since(&resumed_by_hand).await.status, TurnStatus::Error);
    let planned = core.row(waits).await.retry.expect("it waits again");
    assert_eq!((planned.resets_at.is_some(), resumed(&core, waits).await), (true, 1));
    core.stop().await;
}

/// A person can lift a pause before the reset comes, so it costs the conversation nothing that it waits for.
#[tokio::test]
async fn a_conversation_that_is_paused_keeps_its_hour() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (waits, works) = (core.thread(&folder).await.id, core.thread(&folder).await.id);
    core.turn(waits, "/limit 3600000").await;
    let planned = core.row(waits).await.retry;
    let paused = |paused: bool| {
        let config = json!({ "enabled": true, "paused": paused, "profiles": [], "anyModel": false });
        json!({ "threadId": waits, "config": config })
    };
    core.ask::<team::Configure>(paused(true)).await;
    core.turn(works, "/used 100").await;
    core.turn(works, "/used 40").await;
    assert_eq!((core.row(waits).await.retry, resumed(&core, waits).await), (planned, 0));
    core.ask::<team::Configure>(paused(false)).await;
    core.turn(works, "/used 41").await;
    soon("it goes on", async || resumed(&core, waits).await == 1).await;
    core.stop().await;
}

/// What is known of a plan cannot be read. The turn that it refused ends all the same, and waits for its hour.
#[tokio::test]
async fn a_reading_that_is_broken_costs_no_turn_its_end() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let broken = (format!("limits/{}", thread.account_id), json!({ "limits": "?" }).to_string());
    folder.journal().execute("INSERT OR REPLACE INTO documents (id, data) VALUES (?1, ?2)", broken).unwrap();
    assert_eq!(core.turn(thread.id, "/limit 3600000").await.status, TurnStatus::Error);
    let retry = core.row(thread.id).await.retry.expect("it waits for its hour");
    assert_eq!((retry.attempt, retry.at.0 - retry.resets_at.unwrap().0), (1, MINUTE));
    core.stop().await;
}

#[tokio::test]
async fn the_accounts_of_a_gateway_are_looked_at_too() {
    let machine = Machine::new().await;
    let pools = |used: f64| -> Value {
        json!({ "updated_at": "2026-12-22T00:00:00Z", "providers": [{ "provider": "claude", "name": "Claude", "display": "accounts",
            "entries": [{ "id": "a", "label": "Work", "plan": "max", "accounts": 1, "status": "ready", "error": null,
                "updated_at": "2026-12-22T00:00:00Z", "credits": [],
                "windows": [{ "id": "seven_day", "label": "Weekly", "used_percent": used, "reset_at": "2099-01-01T00:00:00Z", "primary": true }] }] }] })
    };
    machine.web.give("/v1/quotas", 200, pools(100.0));
    let mut core = machine.core().await;
    let proxy = json!({ "enabled": true, "kind": "douane", "baseUrl": "http://gateway.example/v1", "dashboardUrl": "http://gateway.example" });
    core.ask::<gateway::Configure>(json!({ "subscriptionProxy": proxy, "key": "key-of-the-test" })).await;
    let waits = waits_for_claude(&machine, &mut core).await;

    machine.web.give("/v1/quotas", 200, pools(40.0));
    core = a_while_later(&machine, core, DUE).await;
    soon("it goes on", async || resumed(&core, waits).await == 1).await;
    assert_eq!((machine.asked("/v1/quotas"), machine.asked("oauth")), (1, 0));
    core.stop().await;
}
