//! What the agents of the Boite before this one had going when it ended, and what they knew.

use super::{
    ACCOUNT, Before,
    kept::a_mochi,
    logged,
    next::{all_here, turns, until},
};
use crate::{
    core::{Core, Folder, holds},
    providers::describe,
    team::spawn_with,
};
use api::{Empty, MessageId, ThreadId, Time, TurnId, accounts, mochis::Configure, turns::TurnStatus};
use rusqlite::params;
use serde_json::{Value, json};
use std::fs;

const LOST: &str = "Background work did not finish before the agent process exited: \"the build\".";
const SINCE: &str = "It then went on with another agent";
const SUMMED: &str = "Your context was compacted ahead of time";

/// Its work ended with that Boite, and nobody told it. What it had yet to be told of is said with the next prompt, once.
#[tokio::test]
async fn an_agent_hears_of_the_work_it_left_running() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let [left, lost, away] = [1, 2, 3].map(|number| before.thread(number, 900 - number));
    before.db.execute_batch("CREATE TABLE background_observations (thread_id, payload)").unwrap();
    for (number, thread) in (1..).zip([left, lost, away]) {
        let turn = before.turn(thread, number, "done", "do it");
        for (state, at) in [("running", 7), ("completed", 6)].into_iter().filter(|_| thread != lost) {
            let is_over = state != "running";
            let record = json!({ "id": state, "kind": "shell", "description": "the tests", "toolId": null,
                "startedAt": 5, "threadId": thread, "providerId": "echo", "sessionGeneration": 0, "parentTurnId": turn,
                "checkpointTurnId": turn, "state": state, "observedAt": at, "finishedAt": is_over.then_some(at),
                "reason": is_over.then_some("provider-reported") });
            let sql = "INSERT INTO background_observations VALUES (?1, ?2)";
            before.db.execute(sql, params![thread.to_string(), record.to_string()]).unwrap();
        }
    }
    before.set(away, "archived = 1");
    let shown = json!({ "id": format!("msg_{:020}", 2), "line": LOST });
    let batches = json!([shown, { "id": format!("msg_{:020}", 77), "line": "So did the tests." }, { "line": 5 }]);
    before.keep(&format!("background-loss:{lost}"), &batches);
    before.left();

    let mut core = Core::start(&folder).await;
    all_here(&folder).await;
    let is_over =
        |turns: &[_]| turns.len() == 2 && turns.iter().all(|turn: &api::turns::Turn| turn.finished_at.is_some());
    until(&core, left, "another agent looks at it", is_over).await;
    let why = "Background work you started (the tests) ended without waking you: Boite or the PC restarted.";
    assert_eq!(core.was_told(left, why).await, 1);
    let ends = async |thread| {
        let history = core.open(thread).await["backgroundHistory"].take();
        history.as_array().unwrap().iter().map(|one| json!([one["state"], one["reason"]])).collect::<Vec<_>>()
    };
    let completed = json!(["completed", "provider-reported"]);
    assert_eq!(ends(left).await, [completed.clone(), json!(["cancelled", "core-restarted"])]);
    assert_eq!(ends(away).await, [completed, json!(["cancelled", "session-ended"])]);
    assert_eq!(turns(&core, away).await.len(), 1);

    let told = core.answer(lost, "and now").await;
    let owed = format!("[Boite: {LOST} Check the work before rerunning it.]");
    holds(&told, &[&owed, "[Boite: So did the tests. Check the work before rerunning it.]", "and now"]);
    assert_eq!(core.answer(lost, "once more").await, "once more");
    core.stop().await;
    assert!(logged(&folder).contains(&format!("the lost background work of {lost} stays there: ")));
}

/// An account that a conversation comes back to knows it until it left. A session that was made shorter while its
/// conversation went on knows it until then, which may be in the middle of an answer.
#[tokio::test]
async fn an_agent_is_told_what_it_missed_there() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let second = folder.path().join("second");
    fs::create_dir(&second).unwrap();
    let other = "acc_00000000000000000002";
    let sql = "INSERT INTO accounts VALUES (?1, 'echo', 'Second', ?2, 'ok', NULL, 2)";
    before.db.execute(sql, [other, &second.to_string_lossy()]).unwrap();
    let [moved, after, inside, begun, away] = [1, 2, 3, 4, 5].map(|number| {
        let thread = before.thread(number, 900 - number);
        before.set(thread, "session_id = 'now', session_generation = 1");
        let said = [(0, "blue widgets"), (1, "red ones")];
        (thread, said.map(|(at, what)| answered(&before, thread, 2 * number + at, what)))
    });
    let (thread, [first, _]) = moved;
    let saved = json!({ "providerId": "echo", "sessionId": "first", "resumeAt": null, "cwd": "/", "generations": [0],
        "after": { "turnId": first.0, "afterPart": null }, "context": { "tokens": 1200, "window": null, "at": 1 },
        "model": null, "savedAt": Time::now() });
    before.keep(&format!("account-sessions:{thread}"), &json!({ "saved": { other: saved, "nobody": 5 } }));
    for ((thread, turns), at, is_inside) in [(after, 0, false), (inside, 1, true), (begun, 0, true), (away, 1, true)] {
        let (turn, answer) = turns[at];
        let mut tail = json!({ "generation": 1, "after": turn });
        if is_inside {
            tail["afterPart"] = json!({ "messageId": answer, "partIndex": 1 });
        }
        before.keep(&format!("compaction-tail:{thread}"), &tail);
    }
    before.left();

    let mut core = Core::start(&folder).await;
    all_here(&folder).await;
    let accounts = core.call::<accounts::List>(Empty {}).await;
    let second = accounts.iter().find(|account| account.label == "Second").expect("it is another account").id;
    let back = core.change(thread, json!({ "accountId": second, "requireSavedSession": true })).await;
    assert_eq!((back.session_id.as_deref(), back.context.map(|context| context.tokens)), (Some("first"), Some(1200)));
    for account in [json!(second), json!(ACCOUNT)] {
        core.change(away.0, json!({ "accountId": account })).await;
    }
    let red: &[&str] = &["User: red ones", "some red ones", "all red ones"];
    let blue: &[&str] = &["User: blue widgets", "some blue widgets"];
    let since_blue: &[&str] = &["all blue widgets", red[0], red[1], red[2]];
    let until_red: &[&str] = &["blue widgets", red[0], red[1]];
    for ((thread, _), why, told_of, knows) in [
        (moved, SINCE, red, &until_red[..1]),
        (after, SUMMED, red, &until_red[..1]),
        (inside, SUMMED, &red[2..], until_red),
        (begun, SUMMED, since_blue, blue),
        (away, SINCE, red, &until_red[..1]),
    ] {
        let told = core.answer(thread, "and now").await;
        holds(&told, &[&[why], told_of, &["and now"]].concat());
        assert!(!knows.iter().any(|known| told.contains(known)), "it knows that: {told}");
        assert_eq!(core.answer(thread, "once more").await, "once more");
    }
    assert!(turns(&core, thread).await.iter().all(|turn| turn.status == TurnStatus::Done));
    core.stop().await;
    assert!(logged(&folder).contains(&format!("a session of {thread} with another account stays there: ")));
}

/// A turn and its answer, which has two parts.
fn answered(before: &Before, thread: ThreadId, number: i64, what: &str) -> (TurnId, MessageId) {
    let (turn, answer) = (before.turn(thread, number, "done", what), format!("msg_1{number:019}"));
    let parts = ["some", "all"].map(|how| json!({ "type": "text", "text": format!("{how} {what}") }));
    let sql = "INSERT INTO messages VALUES (?1, ?2, ?3, 'assistant', ?4, 'complete', 5)";
    let row = params![answer, thread.to_string(), turn.to_string(), json!(parts).to_string()];
    before.db.execute(sql, row).unwrap();
    (turn, answer.parse().unwrap())
}

/// A person still reads which programs were ended for their memory, and the agent hears of the one that it had yet to.
#[tokio::test]
async fn what_was_ended_for_its_memory_stays_known() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let thread = before.thread(1, 900);
    before.turn(thread, 1, "done", "do it");
    let anchor = json!({ "messageId": format!("msg_{:020}", 2), "partIndex": 1 });
    let ended = json!({ "threadId": thread, "pid": 7, "exe": "make", "bytes": 5, "state": "critical", "at": 5,
        "anchor": anchor, "kind": "killed", "reason": "machine", "limitBytes": 9 });
    // That Boite held to a share of the memory, down to a fraction of a byte.
    let mut told = ended.clone();
    told["limitBytes"] = json!(9.6);
    for payload in [&told, &json!({ "at": 6 })] {
        let sql = "INSERT INTO events (thread_id, ts, type, version, payload) VALUES (?1, 5, 'thread.memory', 1, ?2)";
        before.db.execute(sql, params![thread.to_string(), payload.to_string()]).unwrap();
    }
    before.keep(&format!("memory-notices:{thread}"), &json!([{ "id": "mem_1", "text": "Boite stopped make." }]));
    before.left();

    let mut core = Core::start(&folder).await;
    all_here(&folder).await;
    assert_eq!(core.open(thread).await["memoryEvents"], json!([ended]));
    holds(&core.answer(thread, "and now").await, &["Boite stopped make.", "and now"]);
    assert_eq!(core.answer(thread, "once more").await, "once more");
    core.stop().await;
    assert!(logged(&folder).contains(&format!("a program of {thread} that was ended stays there: ")));
}

/// A model may have another name today than when it was chosen.
#[tokio::test]
async fn an_older_name_of_a_model_still_means_it() {
    let folder = Folder::new();
    let levels = json!({ "levels": [{ "id": "low", "label": "Low" }, { "id": "high", "label": "High" }],
        "default": "low" });
    let models = json!([
        { "id": "tiny", "name": "Tiny", "default": true },
        { "id": "broad", "name": "Broad", "effort": levels, "aliases": [{ "id": "painter/broad" }] },
    ]);
    let boite = json!([{ "kind": "file", "value": env!("CARGO_BIN_EXE_boite") }]);
    describe(&folder, "painter", boite, json!({ "models": models }));
    let before = Before::in_place(&folder);
    let account = "acc_00000000000000000002";
    let sql = "INSERT INTO accounts VALUES (?1, 'painter', 'Default', NULL, 'ok', NULL, 2)";
    before.db.execute(sql, [account]).unwrap();
    let [asks, own] = [1, 2].map(|number| before.thread(number, 900 - number));
    let mochi = a_mochi(&before, own);
    for (table, column) in [("agent_entities", "data"), ("settings", "value")] {
        let sql = format!(
            "UPDATE {table} SET {column} = replace(replace(replace({column}, '\"echo\"', '\"painter\"'),
             '\"model\":\"default\"', '\"model\":\"painter/broad\"'), '{ACCOUNT}', '{account}')"
        );
        before.db.execute(&sql, []).unwrap();
    }
    for thread in [asks, own] {
        before.set(thread, &format!("provider_id = 'painter', account_id = '{account}', model = 'tiny'"));
    }
    before.turn(asks, 1, "done", "first");
    let route = json!({ "providerId": "painter", "accountId": account, "model": "painter/broad", "effort": "high" });
    let with = |more: Value| {
        let mut route = route.clone();
        route.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        route
    };
    let later = json!({ "id": "later", "text": "after that", "attachments": [],
        "choice": with(json!({ "permissionMode": "default" })) });
    let input = json!({ "input": { "text": "", "attachments": [], "queued": [later], "paused": false } });
    before.write("inputs", asks, 5, &input);
    let profile = with(json!({ "id": "own", "name": "Own" }));
    let config = json!({ "enabled": true, "paused": false, "anyModel": false, "profiles": [profile] });
    before.keep(&format!("delegation:{asks}"), &config);
    before.left();

    let core = Core::start(&folder).await;
    all_here(&folder).await;
    let is_over = |turns: &[api::turns::Turn]| turns.len() == 2 && turns[1].finished_at.is_some();
    let sent = until(&core, asks, "what waited is sent", is_over).await.remove(1);
    assert_eq!((sent.status, sent.execution.effort.as_deref()), (TurnStatus::Done, Some("high")), "{:?}", sent.error);
    let named = json!({ "model": "painter/broad", "effort": "high" });
    for (task, named) in [("one", json!({ "profileId": "own" })), ("two", named)] {
        let child = spawn_with(&core, asks, task, named).await;
        let row = core.row(child).await;
        assert_eq!((row.provider_id.as_str(), row.effort.as_deref()), ("painter", Some("high")), "{task}");
    }
    let harder = |config: &mut Value| {
        config["defaultRoute"]["effort"] = json!("high");
        config["allowedRoutes"][0]["effort"] = json!("high");
    };
    let asked = core.settings(mochi.parse().unwrap(), harder).await;
    let selection = core.ask::<Configure>(asked).await.own.selection;
    assert_eq!((selection.model.as_deref(), selection.effort.as_deref()), (Some("broad"), Some("high")));
    core.stop().await;
}
