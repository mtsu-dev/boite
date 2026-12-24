//! What was going on there does not go on by itself.

use super::{ACCOUNT, Before, text};
use crate::core::Folder;
use api::{
    ThreadId, Time,
    activity::CourseStatus,
    composer::{self, Key, Section},
    council,
    letters::LetterStatus,
    team,
    usage::{History, HistoryParams},
    workflows::{self, RunStatus, StepStatus},
};

use rusqlite::params;
use serde_json::{Value, json};

#[tokio::test]
async fn a_council_comes_in_with_what_was_said_and_its_round_is_over() {
    let folder = Folder::new();
    let before = Before::new(&folder);
    let (parent, member) = (before.thread(1, 900), before.thread(2, 800));
    before.set(member, &format!("parent_thread_id = '{parent}'"));
    let convene = |id: &str, number, status: &str| {
        let salon = before.thread(number, 700);
        before.set(salon, &format!("debate_id = '{id}'"));
        let seat = json!({ "id": "p1", "name": "One", "handle": "One", "providerId": "echo", "model": "default",
            "effort": null, "threadId": member, "readOnly": "native", "absent": [], "pending": status == "running",
            "scores": [8.5] });
        let whole = json!({ "id": id, "request": "Is it good?", "parentThreadId": parent, "salonThreadId": salon,
            "round": 1, "roundsDone": 1, "status": status, "members": [seat], "timeoutMinutes": 30, "note": null,
            "delivered": status != "running", "roundDeadline": 1, "warnings": [], "createdAt": number, "updatedAt": 1,
            "finishedAt": null, "version": 7, "internal": { "options": {} } });
        let sql = "INSERT INTO debates VALUES (?1, ?2, ?3, ?4)";
        before.db.execute(sql, params![id, parent.to_string(), whole.to_string(), number]).unwrap();
        for (seq, author) in [(1, "p1"), (2, "owner")] {
            let sql = "INSERT INTO debate_posts VALUES (?1, ?2, ?1 || ?2, 1, ?3, 'said', NULL, NULL, 1)";
            before.db.execute(sql, params![id, seq, author]).unwrap();
        }
        salon
    };
    let (open, cut) = ("cnl_00000000000000000001", "cnl_00000000000000000002");
    convene(open, 3, "waiting");
    let last = convene(cut, 4, "running");
    before.db.execute("INSERT INTO debate_children VALUES (?1, ?2)", params![member.to_string(), cut]).unwrap();

    before.taken_over(&folder, last).await.stop().await;
    before.set(parent, "updated_at = updated_at + 1000");
    let last = before.thread(5, 1);
    let core = before.taken_over(&folder, last).await;
    let get = |id: &str| core.call::<council::Get>(council::CouncilParams { council_id: id.into() });
    let (open, cut) = (get(open).await, get(cut).await);
    assert_eq!(open.council.status, council::Status::Waiting, "its members can be asked again");
    assert_eq!(open.posts.iter().map(|post| (post.seq, &*post.author)).collect::<Vec<_>>(), [(1, "p1"), (2, "owner")]);
    assert_eq!((cut.council.status, cut.council.members[0].pending), (council::Status::Stopped, false));
    assert_eq!((cut.posts.len(), &*cut.posts[2].author), (3, "system"), "it says why, once");

    let threads = core.threads().await;
    let salon = threads.iter().find(|thread| thread.id == cut.council.salon_thread_id).unwrap();
    assert_eq!((salon.council_id, salon.parent_thread_id), (Some(cut.council.id), Some(parent)));
    let team = core.call::<team::Get>(api::threads::ThreadParams { thread_id: parent }).await;
    assert!(team.agents.is_empty(), "who sits on a council is on the council's own page");
    core.stop().await;
}

/// Before there were councils there were debates, whose pages a person can still open.
#[tokio::test]
async fn a_debate_of_long_ago_can_still_be_read() {
    let folder = Folder::new();
    let before = Before::new(&folder);
    let (parent, member) = (before.thread(1, 900), before.thread(2, 800));
    before.set(member, &format!("parent_thread_id = '{parent}'"));
    let hold = |id: &str, number, status: &str| {
        let salon = before.thread(number, 700);
        before.set(salon, &format!("debate_id = '{id}'"));
        let seat = json!({ "id": "p1", "name": "One", "handle": "One", "providerId": "echo", "model": "default",
            "effort": null, "angle": "The cost", "threadId": member, "readOnly": "native", "absent": [2],
            "pending": status == "running" });
        let whole = json!({ "id": id, "topic": "Is it good?", "parentThreadId": parent, "salonThreadId": salon,
            "rounds": 3, "round": 2, "status": status, "participants": [seat], "summarizer": null, "summary": "It is.",
            "timeoutMinutes": 30, "note": null, "delivered": status == "done", "roundDeadline": null, "warnings": [],
            "createdAt": number, "updatedAt": 1, "finishedAt": null, "version": 7 });
        let sql = "INSERT INTO debates VALUES (?1, ?2, ?3, ?4)";
        before.db.execute(sql, params![id, parent.to_string(), whole.to_string(), number]).unwrap();
        for (seq, author) in [(1, "p1"), (2, "summary")] {
            let sql = "INSERT INTO debate_posts VALUES (?1, ?2, ?1 || ?2, 1, ?3, 'said', NULL, NULL, 1)";
            before.db.execute(sql, params![id, seq, author]).unwrap();
        }
        salon
    };
    let (over, cut) = ("dbt_00000000000000000001", "dbt_00000000000000000002");
    let salon = hold(over, 3, "done");
    let last = hold(cut, 4, "running");
    before.db.execute("INSERT INTO debate_children VALUES (?1, ?2)", params![member.to_string(), over]).unwrap();
    before.say(parent, 1, "assistant", &json!([{ "type": "debate", "debateId": over, "topic": "Is it good?" }]));

    let core = before.taken_over(&folder, last).await;
    let get = |id: &str| core.call::<council::Get>(council::CouncilParams { council_id: id.into() });
    let (over, cut) = (get(over).await, get(cut).await);
    let shown = json!(over.council);
    assert_eq!(
        (&shown["request"], &shown["legacy"], &shown["status"]),
        (&json!("Is it good?"), &json!(true), &json!("done"))
    );
    assert_eq!((over.council.members[0].name.as_str(), over.council.rounds_done), ("One", 2));
    assert_eq!(over.posts.iter().map(|post| &*post.author).collect::<Vec<_>>(), ["p1", "summary"]);
    let why = core.refused::<council::Table>(json!({ "councilId": over.council.id })).await.message;
    assert!(why.contains("has no scores"), "{why}");
    assert_eq!((cut.council.status, cut.posts.len()), (council::Status::Stopped, 3));

    let threads = core.threads().await;
    let page = threads.iter().find(|thread| thread.id == salon).expect("its page is on the list");
    assert_eq!((page.council_id, page.parent_thread_id), (Some(over.council.id), Some(parent)));
    let card = json!(core.messages(parent).await).to_string();
    assert!(card.contains(&format!("\"debateId\":\"{}\"", over.council.id)), "{card}");
    let team = core.call::<team::Get>(api::threads::ThreadParams { thread_id: parent }).await;
    assert!(team.agents.is_empty(), "who took part is on its own page");
    core.stop().await;
}

#[tokio::test]
async fn a_child_on_another_machine_and_its_parent_still_know_each_other() {
    let folder = Folder::new();
    let before = Before::new(&folder);
    let (parent, guest) = (before.thread(1, 2), before.thread(2, 1));
    let child: ThreadId = "thr_00000000000000000009".parse().unwrap();
    let mut row = json!({ "id": child, "status": "running", "runningSince": 5, "title": "There", "createdAt": 5 });
    let turn = json!({ "id": "trn_00000000000000000009", "threadId": child, "status": "running", "queuedAt": 5,
        "startedAt": 5, "finishedAt": null, "usage": null, "error": null, "execution": { "providerId": "echo",
        "accountId": "acc_00000000000000000001", "model": null, "effort": null, "permissionMode": "default",
        "sessionId": null, "sessionGeneration": 0, "selectionVersion": 0 } });
    let shape = json!({ "projectId": null, "parentThreadId": null, "titleSource": "user", "providerId": "echo",
        "accountId": "acc_00000000000000000001", "model": null, "effort": null, "permissionMode": "default", "cwd": "/",
        "branch": null, "sessionId": null, "context": null, "unread": false, "archived": false, "pinned": false,
        "updatedAt": 5 });
    row.as_object_mut().unwrap().extend(shape.as_object().unwrap().clone());
    let state = json!({ "thread": row, "lastTurn": turn, "result": null, "reportsWatchChanges": true });
    let there = |more: Value| {
        let mut there = json!({ "coreId": "c".repeat(64), "machine": "Attic", "requestId": "one", "fingerprint": "f",
            "at": 5, "title": "There", "project": "shed", "projectId": "prj_00000000000000000009" });
        there.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        there
    };
    let known = there(json!({ "childId": child, "task": "paint", "profileId": "conversation", "state": state,
        "createdAt": 4 }));
    let unseen = there(json!({ "childId": null, "requestId": "two", "task": "dry", "profileId": "conversation",
        "state": null, "createdAt": 4 }));
    before.keep(&format!("remote-delegates:{parent}"), &json!([known, unseen]));
    before.keep(&format!("remote-parent:{guest}"), &there(json!({ "parentId": child, "stop": 3 })));

    let core = before.taken_over(&folder, guest).await;
    let team = core.call::<team::Get>(api::threads::ThreadParams { thread_id: parent }).await;
    let [found] = &team.agents[..] else { panic!("{:?}", team.agents) };
    assert_eq!((&*found.task, &*found.machine.as_ref().unwrap().name), ("paint", "Attic"));
    let last = found.last_turn.as_ref().unwrap();
    assert!(last.error.as_ref().unwrap().starts_with("This was under way in the Boite before this one"));
    let more = json!({ "threadId": guest, "task": "more", "requestId": "3" });
    let why = core.refused::<team::Spawn>(more).await;
    assert!(why.message.contains("one level"), "{}", why.message);
    core.stop().await;
}

/// A run of one step, which `child` works on.
pub(super) fn started_a_run(before: &Before, parent: ThreadId, child: ThreadId) {
    let run = "wfr_00000000000000000001";
    let step = json!({ "id": "build", "task": "build it" });
    let one = json!({ "key": "build", "index": null, "label": "", "threadId": child, "providerId": null, "model": null,
        "effort": null, "contextMode": null, "usage": null, "status": "running", "attempts": 1, "task": null,
        "result": null, "output": null, "error": null, "startedAt": 1, "finishedAt": null });
    let node = json!({ "id": "build", "title": "build", "profileId": null, "after": [], "forEach": null,
        "status": "running", "instances": [one], "error": null, "startedAt": 1, "finishedAt": null });
    let nothing = json!({ "inputTokens": 0, "outputTokens": 0, "cacheReadTokens": 0, "cacheWriteTokens": 0,
        "costUsdEquivalent": null });
    let whole = json!({ "id": run, "rootThreadId": parent, "name": "Ship", "status": "running",
        "plan": { "name": "Ship", "steps": [step] }, "nodes": [node], "limits": { "maxConcurrent": 4, "maxSteps": 40 },
        "error": null, "launchedBy": "agent", "templateId": null, "delivered": false, "usage": nothing, "createdAt": 1,
        "updatedAt": 1, "finishedAt": null });
    before
        .db
        .execute(
            "INSERT INTO workflow_runs VALUES (?1, ?2, 'running', ?3)",
            params![run, parent.to_string(), whole.to_string()],
        )
        .unwrap();
    before.db.execute("INSERT INTO workflow_steps VALUES (?1, ?2, 'build')", params![child.to_string(), run]).unwrap();
}

/// The conversations of a team, how it is allowed to grow, and two letters: gives the one that was asked for by hand.
fn led_a_team(before: &Before, parent: ThreadId, child: ThreadId) -> ThreadId {
    let sql = "INSERT INTO delegated_agents VALUES (?1, ?2, 'default', 'build it')";
    let spawned = before.thread(5, 850);
    before.set(spawned, &format!("parent_thread_id = '{parent}'"));
    before.db.execute(sql, params![spawned.to_string(), parent.to_string()]).unwrap();
    before.keep(&format!("delegation-worktree:{spawned}"), &json!({ "state": "kept", "commits": 2, "dirty": true }));
    let config = json!({ "enabled": true, "paused": false, "anyModel": false, "profiles": [{ "id": "own", "name": "Own",
        "providerId": "echo", "accountId": ACCOUNT, "model": "default", "effort": null }] });
    before.keep(&format!("delegation:{parent}"), &config);
    let letter = |id: &str, status: &str| {
        let from = json!({ "coreId": "local", "threadId": child, "title": "", "machine": "", "resources": "",
            "status": "idle", "mode": "team" });
        let data = json!({ "id": id, "origin": "result", "from": from, "toTitle": "", "toMachine": "", "text": "done",
            "to": { "coreId": "local", "threadId": parent }, "replyTo": null, "createdAt": 1, "status": status,
            "expiresAt": 9_007_199_254_740_991_i64, "error": null });
        let sql = "INSERT INTO delegation_messages VALUES (?1, ?2, ?3, ?4, ?5)";
        before.db.execute(sql, params![id, parent.to_string(), status, id.len() as i64, data.to_string()]).unwrap();
    };
    letter("one", "uncertain");
    letter("other", "queued");
    before
        .db
        .execute("INSERT INTO delegation_messages VALUES ('bad', ?1, 'queued', 9, '{}')", [parent.to_string()])
        .unwrap();
    spawned
}

/// What was spent in a conversation that is gone, in the journal still or not.
fn spent(before: &Before) {
    let deleted = before.thread(3, 700);
    before.say(deleted, 7, "user", &text("a word that nobody wants back"));
    before.db.execute("INSERT INTO thread_deletions VALUES (?1)", [deleted.to_string()]).unwrap();
    let used =
        json!({ "inputTokens": 100, "outputTokens": 5, "cacheReadTokens": 60, "cacheWriteTokens": 0 }).to_string();
    before.db.execute("UPDATE turns SET finished_at = 7, usage = ?1 WHERE id LIKE '%7'", [&used]).unwrap();
    before.db.execute("INSERT INTO removed_turn_usage VALUES (8, 'codex', 'a-model', ?1, 1)", [&used]).unwrap();
}

#[tokio::test]
async fn nothing_goes_on_by_itself() {
    let folder = Folder::new();
    let before = Before::new(&folder);
    std::fs::write(before.folder.join("coordination-key.pem"), "-----BEGIN\ntorn\n").unwrap();
    let (parent, child) = (before.thread(1, 900), before.thread(2, 800));
    before.set(child, &format!("parent_thread_id = '{parent}'"));
    before.say(child, 1, "user", &text("whole"));
    let torn = before.say(child, 2, "assistant", &json!([]));
    before.db.execute("UPDATE messages SET parts = '[{' WHERE id = ?1", [torn.to_string()]).unwrap();
    let course = json!({ "status": "active", "iterations": 1, "error": null });
    let mut again = json!({ "prompt": "again", "intervalMs": 1, "maxIterations": null, "nextRunAt": 1,
        "history": [{ "iteration": 1, "turnId": "trn_00000000000000000009", "status": "running", "summary": "",
            "startedAt": 1, "finishedAt": null }] });
    again.as_object_mut().unwrap().extend(course.as_object().unwrap().clone());
    before.keep(
        &format!("activity:{child}"),
        &json!({ "goal": null, "loop": again, "tasks": [], "tasksDismissed": false }),
    );

    let sql = "INSERT INTO composer_assets VALUES ('digest', ?1)";
    let file = json!({ "kind": "file", "mimeType": "text/plain", "data": "YSBmaWxl", "name": "note.txt" });
    before.db.execute(sql, [file.to_string()]).unwrap();
    let named = json!([{ "kind": "file", "mimeType": "text/plain", "name": "note.txt", "assetId": "digest" }]);
    let waits = json!([{ "id": "waits", "text": "later", "attachments": named }]);
    let written = |text: &str, queued: &Value| {
        json!({ "input": { "text": text, "attachments": [], "queued": queued, "paused": false },
            "draft": { "projectId": "prj_00000000000000000001", "worktree": false } })
    };
    before.write("inputs", parent, 5, &written("half a thought", &waits));
    before.write("inputs", child, 5, &written("first", &json!([])));
    before.write("drafts", "draft", 5, &written("", &waits));

    started_a_run(&before, parent, child);
    let spawned = led_a_team(&before, parent, child);
    spent(&before);

    before.taken_over(&folder, child).await.stop().await;
    // The second core finds all of it as a crash would leave it.
    let mut core = before.taken_over(&folder, child).await;
    let running = "SELECT count(*) FROM turns WHERE status IN ('queued', 'running')";
    let idle = |folder: &Folder| folder.journal().query_row(running, [], |row| row.get::<_, i64>(0)).unwrap() == 0;
    assert!(idle(&folder));
    assert_eq!(core.last_words(child).await, "whole", "it comes without the message that nobody can read");
    let shown = core.open(child).await;
    let it = &shown["activity"]["loop"];
    assert_eq!(
        (&it["status"], &it["nextRunAt"], &it["history"][0]["status"]),
        (&json!("paused"), &json!(null), &json!("stopped"))
    );
    assert!(it["error"].as_str().unwrap().contains("before this one"), "it says why");
    let row = core.threads().await.into_iter().find(|thread| thread.id == child).unwrap();
    assert_eq!(row.activity_controls.unwrap().r#loop, Some(CourseStatus::Paused));

    let runs = core.call::<workflows::List>(api::threads::ThreadParams { thread_id: parent }).await;
    assert_eq!(
        (runs.len(), runs[0].status, runs[0].nodes[0].instances[0].status),
        (1, RunStatus::Stopped, StepStatus::Stopped)
    );
    let seen = core.call::<team::Get>(api::threads::ThreadParams { thread_id: parent }).await;
    let agents = seen
        .agents
        .iter()
        .map(|agent| (agent.thread.read().unwrap().id, &*agent.task, &*agent.profile_id))
        .collect::<Vec<_>>();
    assert_eq!(agents, [(spawned, "build it", "default")], "a step is seen in its run");
    assert_eq!(runs[0].nodes[0].instances[0].thread_id, Some(child));
    assert_eq!((seen.config.any_model, seen.config.profiles.len()), (Some(false), 1));
    let letters = seen.messages.iter().map(|letter| (&*letter.id, letter.status)).collect::<Vec<_>>();
    assert_eq!(letters, [("one", LetterStatus::Uncertain), ("other", LetterStatus::Expired)]);

    let find = |section, id: String| core.call::<composer::Get>(Key { section, id });
    for (section, id) in [(Section::Inputs, parent.to_string()), (Section::Drafts, "draft".into())] {
        let input = find(section, id).await.value.unwrap().input;
        assert!(input.paused && input.queued[0].text == "later", "it waits for a person");
        let asset_id = input.queued[0].attachments[0].asset_id.clone();
        assert_eq!(core.call::<composer::AssetGet>(composer::Asset { asset_id }).await.data, "YSBmaWxl");
    }
    let asked = HistoryParams { edges: vec![Time(1), Time(9)], provider_id: None, project_id: None };
    let past = core.call::<History>(asked).await;
    assert_eq!(past.incognito.input_tokens, 40, "that Boite could not say whether it was incognito");
    let past = past.rows;
    let codex = past.iter().find(|row| row.provider_id == "codex").unwrap();
    assert_eq!((codex.turns, codex.usage.input_tokens), (1, 40), "what the cache gave is not counted twice");
    assert_eq!(past.iter().map(|row| row.reported).sum::<u64>(), 2, "each of them once");

    // One box went on here, the other there.
    let here =
        json!({ "section": "inputs", "id": parent, "expectedRevision": 5, "value": written("mine", &json!([])) });
    core.ask::<composer::Put>(here).await;
    core.stop().await;
    before.write("inputs", parent, 6, &written("theirs", &json!([])));
    before.write("inputs", child, 6, &written("theirs", &json!([])));
    let last = before.thread(4, 1);
    core = before.taken_over(&folder, last).await;
    for (thread, text) in [(parent, "mine"), (child, "theirs")] {
        let key = Key { section: Section::Inputs, id: thread.to_string() };
        assert_eq!(core.call::<composer::Get>(key).await.value.unwrap().input.text, text);
    }
    assert!(idle(&folder));
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_that_left_leads_where_it_went() {
    let folder = Folder::new();
    let before = Before::new(&folder);
    let (gone, going, came) = (before.thread(1, 900), before.thread(2, 800), before.thread(3, 700));
    let target = json!({ "coreId": "core_far", "machine": "Far", "projectId": "prj_far", "project": "here" });
    let link = json!({ "threadId": "thr_far", "title": "Before 1", "projectId": "prj_far", "project": "here",
        "machine": "Far" });
    let left = json!({ "status": "moved", "target": target, "thread": link });
    before.keep(&format!("thread-machine-out:{gone}"), &json!({ "id": "tm_1", "view": left }));
    let asked = json!({ "status": "confirming", "target": target, "reason": "it is off" });
    before.keep(&format!("thread-machine-out:{going}"), &json!({ "id": "tm_2", "view": asked }));
    let end = |name: &str| json!({ "projectId": "prj", "name": name, "cwd": "/" });
    let note = json!({ "from": end("Far"), "to": end("here"), "note": "You came from Far.\n\n", "at": 1 });
    before.keep(&format!("move-note:{came}"), &note);
    let core = before.taken_over(&folder, came).await;
    let rows = core.threads().await;
    let row = |id: ThreadId| json!(rows.iter().find(|row| row.id == id).unwrap());
    assert_eq!(row(gone)["machineMove"], left);
    assert_eq!(row(going)["machineMove"]["status"], "failed");
    assert_eq!(row(came)["moveNote"], note);
    core.stop().await;
}
