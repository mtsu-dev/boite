//! What waited for the agents of the Boite before this one: letters of each origin, what a person answered, and what they
//! had yet to say to whoever started them.

use super::{
    ACCOUNT, Before,
    kept::a_mochi,
    logged,
    next::{MINUTE, all_here, turns, until},
    people::contact,
};
use crate::{
    core::{Core, Folder, PIXEL, soon, words},
    group::AsItIs,
};
use api::{
    Empty, ThreadId, Time, accounts,
    letters::LetterStatus,
    messages::Part,
    talk, threads,
    turns::{HoldReason, TurnStatus},
    wakes,
};
use rusqlite::params;
use serde_json::{Value, json};

/// Those of a contact, of a mochi that looks after a project and of one that had no conversation yet wait with the
/// others. Each is told once, and what cannot be read is said.
#[tokio::test]
async fn letters_of_every_origin_reach_their_reader() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let [reader, writer, own] = [1, 2, 3].map(|number| before.thread(number, 900 - number));
    before.turn(reader, 1, "done", "good morning");
    a_mochi(&before, own);
    let table =
        "CREATE TABLE coordination_letters (id, thread_id, direction, status, created_at, request_id, fingerprint,
        data)";
    before.db.execute_batch(table).unwrap();
    let (far, now) = ("f".repeat(64), Time::now().0);
    let write = |id: &str, status: &str, change: &[(&str, Value)]| {
        let from = json!({ "coreId": "local", "threadId": writer, "title": "The writer", "machine": "", "resources": "",
            "status": "idle", "mode": "brief" });
        let mut letter = json!({ "id": id, "from": from, "to": { "coreId": "local", "threadId": reader }, "toTitle": "",
            "toMachine": "", "text": format!("the letter {id}"), "replyTo": null, "createdAt": now,
            "expiresAt": now + 60 * MINUTE, "status": status, "error": null });
        for (name, value) in change {
            match name.split_once('.') {
                Some((of, name)) => letter[of][name] = value.clone(),
                None => letter[name] = value.clone(),
            }
        }
        let sql = "INSERT INTO coordination_letters VALUES (?1, ?2, 'in', ?3, ?4, NULL, NULL, ?5)";
        before.db.execute(sql, params![id, reader.to_string(), status, now, letter.to_string()]).unwrap();
    };
    let (mut bob, contact) = (contact(&far), ("origin", json!("contact")));
    bob["trusted"] = json!(true);
    before.keep("contacts", &json!([bob]));
    // What a contact answers is about a request that is still known, and so is what that Boite said of one by itself.
    let asker = json!({ "coreId": "local", "threadId": reader, "title": "Before 1", "machine": "", "resources": "",
        "status": "idle", "mode": "brief" });
    let refused = |id: &str, own_end: bool| {
        json!({ "id": id, "direction": "out", "coreId": far, "contact": "Bob", "want": "talk", "from": asker,
            "text": "May I?", "createdAt": now, "status": "refused", "decidedAt": now, "ownEnd": own_end })
    };
    before.keep("contacts:requests", &json!([refused("a-request", false), refused("other-request", true)]));
    let request = |id: &str| [("from.coreId", json!(far)), ("from.threadId", json!(id))];
    let who = ("contact", json!({ "coreId": far, "name": "Bob" }));
    write("agent", "received", &[]);
    write("contact", "received", &[&request("a-request")[..], &[contact.clone(), who]].concat());
    write("own", "received", &[&request("other-request")[..], &[contact]].concat());
    // Only a mochi writes as one. That of another machine names no conversation, and is heard once that machine is.
    let resident = [("origin", json!("resident")), ("from.threadId", json!(own))];
    write("resident", "received", &resident);
    write("read", "delivered", &resident);
    write("nowhere", "received", &[&resident[..1], &[("from.coreId", json!(far)), request("")[1].clone()]].concat());
    write("odd", "received", &[("text", Value::Null)]);
    before.left();

    let core = Core::start(&folder).await;
    all_here(&folder).await;
    for id in ["agent", "contact", "own", "resident"] {
        let letter = format!("the letter {id}");
        soon("it is told", async || core.was_told(reader, &letter).await == 1).await;
    }
    let seen = async || core.ask::<talk::Get>(json!({ "threadId": reader })).await.messages;
    let waits = |seen: &talk::Seen| seen.letter.status != LetterStatus::Delivered;
    soon("each was read", async || seen().await.iter().filter(|seen| waits(seen)).count() == 1).await;
    let (all, waiting) = (seen().await.len(), seen().await.into_iter().find(waits).unwrap().letter);
    assert_eq!((all, waiting.text.as_str(), waiting.status), (6, "the letter nowhere", LetterStatus::Received));
    assert_eq!(core.was_told(reader, "the letter read").await, 0, "its agent had it there");
    core.stop().await;
    assert!(logged(&folder).contains(&format!("a letter of {reader} stays there: ")));
}

/// It goes to the agent now, or waits for them if they closed that Boite.
#[tokio::test]
async fn what_a_person_answered_reaches_the_agent() {
    for is_closed in [false, true] {
        let folder = Folder::new();
        let before = Before::in_place(&folder);
        let thread = before.thread(1, 900);
        before.turn(thread, 1, "done", "do it");
        before.keep(&format!("deferred-answers:{thread}"), &json!({ "held": ["Which one? Red.", "And then? Blue."] }));
        if is_closed {
            before.keep("auto-continue-stopped", &json!(Time::now()));
        }
        before.left();

        let core = Core::start(&folder).await;
        let all = until(&core, thread, "it is a prompt", |turns| turns.len() == 2).await;
        if is_closed {
            let hold = all[1].queue_hold.as_ref().map(|hold| hold.reason);
            assert!(matches!((all[1].status, hold), (TurnStatus::Queued, Some(HoldReason::CoreRestarted))), "{all:?}");
        } else {
            until(&core, thread, "it is said", |turns| turns[1].status == TurnStatus::Done).await;
        }
        assert_eq!(core.was_told(thread, "Which one? Red.\n\nAnd then? Blue.").await, 1);
        core.stop().await;
    }
}

/// Once each, whether its first answer was on its way when that Boite ended or had come.
#[tokio::test]
async fn whoever_started_a_conversation_hears_its_first_answer() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let [starter, late, told] = [1, 2, 3].map(|number| before.thread(number, 900 - number));
    for (number, thread) in (1..).zip([starter, late, told]) {
        before.turn(thread, number, "done", "do it");
    }
    let origin = json!({ "threadId": starter, "title": "Before 1", "projectId": null, "project": null });
    let pending = json!({ "turnId": format!("trn_{:020}", 2), "text": "It is mended." });
    before.keep(&format!("spawn-origin:{late}"), &json!({ "origin": origin, "reported": false, "pending": pending }));
    before.keep(&format!("spawn-origin:{told}"), &json!({ "origin": origin, "reported": true }));
    before.left();

    let mut core = Core::start(&folder).await;
    soon("the answer comes", async || core.was_told(starter, "It is mended.").await == 1).await;
    all_here(&folder).await;
    for thread in [late, told] {
        core.turn(thread, "/say Now it is better.").await;
    }
    let sent = "SELECT count(*) FROM letters";
    assert_eq!(folder.journal().query_row(sent, [], |row| row.get::<_, i64>(0)).unwrap(), 1, "only the first one");
    core.stop().await;
}

/// How the last turn ended is what a person sees of a conversation, and since when they did not look.
#[tokio::test]
async fn a_conversation_says_what_its_person_has_yet_to_read() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let (unread, read) = (before.thread(1, 900), before.thread(2, 800));
    let newer = "ALTER TABLE threads ADD COLUMN first_unread_message_id; ALTER TABLE threads ADD COLUMN prompt_cache;
        ALTER TABLE threads ADD COLUMN interruption_read_at; ALTER TABLE turns ADD COLUMN waited";
    before.db.execute_batch(newer).unwrap();
    for (number, thread) in [(1, unread), (2, read)] {
        before.turn(thread, number, "done", "do it");
        before.set(thread, &format!("first_unread_message_id = 'msg_{number:020}', interruption_read_at = 7"));
    }
    before.set(read, "unread = 0");
    let cache = json!({ "at": 8, "ttlSeconds": 300, "source": "reported", "readTokens": 40, "model": null,
        "accountId": ACCOUNT });
    before.set(unread, &format!("prompt_cache = '{cache}'"));
    before.db.execute("UPDATE turns SET waited = 5 WHERE thread_id = ?1", [unread.to_string()]).unwrap();
    before.left();

    let core = Core::start(&folder).await;
    all_here(&folder).await;
    let row = async |thread: ThreadId| core.ask::<AsItIs<threads::Get>>(json!({ "threadId": thread })).await;
    let (seen, other) = (row(unread).await, row(read).await);
    assert_eq!(json!([seen["firstUnreadMessageId"], seen["promptCache"]]), json!([format!("msg_{:020}", 1), cache]));
    assert_eq!(json!([seen["interruptionReadAt"], other["firstUnreadMessageId"]]), json!([7, null]));
    assert_eq!(json!(turns(&core, unread).await[0])["waited"], 5);
    core.stop().await;
}

/// Its own login that a person took out does not come back, one that was refused is known, and so is what they were told
/// of their limits.
#[tokio::test]
async fn what_was_known_of_the_logins_is_known() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    before.thread(1, 900);
    before.db.execute("DELETE FROM threads", []).unwrap();
    before.db.execute("UPDATE accounts SET provider_id = 'codex', isolation_dir = '/logins/other'", []).unwrap();
    before.keep("account-default-removed:echo", &json!(true));
    before.keep(&format!("account-auth-rejected:{ACCOUNT}"), &json!(true));
    before.keep("quota-alerts", &json!({ ACCOUNT: { "weekly": [10, 50] } }));
    before.keep("quota-alerts.fired", &json!({ format!("{ACCOUNT}\nseven_day\n50"): { "resetsAt": 99, "at": 9 } }));
    before.left();

    let core = Core::start(&folder).await;
    let accounts = core.call::<accounts::List>(Empty {}).await;
    assert!(accounts.iter().all(|account| account.provider_id != "echo"), "it stays out: {accounts:?}");
    let journal = folder.journal();
    let kept = |name: &str| {
        let sql = "SELECT data FROM documents WHERE id = ?1";
        serde_json::from_str::<Value>(&journal.query_row(sql, [name], |row| row.get::<_, String>(0)).unwrap()).unwrap()
    };
    assert_eq!(kept("accounts.refused"), json!([ACCOUNT]));
    let told = json!({ ACCOUNT: { "set": { "weekly": [50, 10] }, "told": { "seven_day": [50, 99] } } });
    assert_eq!(kept("limits.alerts"), told);
    core.stop().await;
}

/// What a loop was given goes with its first turn, which had not begun, and that runs on what it was written for.
#[tokio::test]
async fn what_goes_with_a_loop_waits_for_its_first_turn() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let thread = before.thread(1, 900);
    before.turn(thread, 1, "done", "good morning");
    let course = json!({ "status": "active", "iterations": 0, "error": null, "prompt": "water it",
        "intervalMs": 60 * MINUTE, "maxIterations": 1, "nextRunAt": Time::now().0 - 1, "history": [] });
    let activity = json!({ "goal": null, "loop": course, "tasks": [], "tasksDismissed": false });
    before.keep(&format!("activity:{thread}"), &activity);
    let file = |name: &str, data: &str| json!({ "kind": "image", "mimeType": "image/png", "data": data, "name": name });
    let files = json!([file("plant.png", PIXEL), file("lost.png", "upload:nowhere:lost.png")]);
    before.keep(&format!("activity-input:{thread}"), &json!({ "loop": files }));
    let choice = json!({ "providerId": "echo", "accountId": ACCOUNT, "permissionMode": "default", "model": null,
        "effort": "low", "speed": null });
    before.keep(&format!("activity-choice:{thread}"), &json!({ "loop": choice }));
    before.left();

    let core = Core::start(&folder).await;
    until(&core, thread, "it ran once", |turns| turns.len() == 2 && turns[1].finished_at.is_some()).await;
    assert_eq!(turns(&core, thread).await[1].execution.effort.as_deref(), Some("low"));
    let said = core.messages(thread).await;
    let asked = said.iter().find(|said| words(&said.parts).contains("water it")).unwrap();
    let images = asked.parts.iter().filter(|part| matches!(part.read(), Ok(Part::Image(_)))).count();
    assert_eq!(images, 1, "{:?}", asked.parts);
    core.stop().await;
    assert!(logged(&folder).contains(&format!("a file for the goal or the loop of {thread} stays there: ")));
}

/// Other agents reviewed such a goal, until Boite had that no more.
#[tokio::test]
async fn a_goal_that_was_to_be_reviewed_goes_on_no_more() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let [reviewed, reached] = [1, 2].map(|number| before.thread(number, 900 - number));
    for (number, thread, status) in [(1, reviewed, "active"), (2, reached, "complete")] {
        before.turn(thread, number, "done", "good morning");
        let goal = json!({ "objective": "Paint the shed", "status": status, "iterations": 1, "error": null,
            "review": { "reviewerThreadId": null, "verdicts": [] } });
        let activity = json!({ "goal": goal, "loop": null, "tasks": [], "tasksDismissed": false });
        before.keep(&format!("activity:{thread}"), &activity);
    }
    before.left();

    let core = Core::start(&folder).await;
    let goal = async |thread| core.open(thread).await["activity"]["goal"].take();
    soon("it is here", async || goal(reviewed).await["retired"] == true && goal(reached).await["retired"] == true)
        .await;
    let now = goal(reviewed).await;
    let why = "Reviewed goals were removed. Remove this goal or start a new /goal.";
    assert_eq!((&now["status"], &now["error"]), (&json!("paused"), &json!(why)));
    assert_eq!(goal(reached).await["status"], "complete");
    assert_eq!(core.said(reviewed).await, ["good morning"]);
    core.stop().await;
}

/// A job of BoiteOS that ended while the agent worked. It hears of it once, also when BoiteOS says it again.
#[tokio::test]
async fn an_agent_hears_of_the_jobs_that_ended() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let [thread, away] = [1, 2].map(|number| before.thread(number, 900 - number));
    before.set(away, "archived = 1");
    let ended = json!([{ "job": "j7", "text": "build finished: exit 0", "at": 5 }, { "job": "j8" }]);
    let ended = json!({ "pending": ended, "seen": ["j6", "j7", "j8"] });
    before.keep("job-wakes", &json!({ (thread.to_string()): ended, (away.to_string()): ended }));
    before.left();

    let core = Core::start(&folder).await;
    until(&core, thread, "it hears of it", |turns| turns.len() == 1 && turns[0].finished_at.is_some()).await;
    assert_eq!(core.was_told(thread, "Job j7:\nbuild finished: exit 0").await, 1);
    let again = json!({ "threadId": thread, "job": "j7", "text": "build finished: exit 0" });
    assert_eq!(core.ask::<wakes::JobWake>(again).await, wakes::Outcome::Duplicate);
    all_here(&folder).await;
    assert!(turns(&core, away).await.is_empty(), "nothing is told to one that was put away");
    core.stop().await;
    assert!(logged(&folder).contains(&format!("a job of {thread} that ended stays there: ")));
}

/// Whether it is done, once its pull requests are over: not twice for the same one, and not where a person brought it
/// back. One that nobody asked about yet still has it coming.
#[tokio::test]
async fn an_agent_is_not_asked_again_whether_it_is_done() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let thread = before.thread(1, 900);
    let link = |number: u64| {
        let url = format!("https://github.com/o/r/pull/{number}");
        json!({ "url": url, "repository": "o/r", "number": number, "title": "One", "state": "merged", "draft": false,
            "head": "shed", "base": "main", "headRepository": "o/r", "checkedAt": 5 })
    };
    let links = [1, 2, 3].map(link);
    before.keep(&format!("linked-pull-requests:{thread}"), &json!(links));
    let asked = json!({ "generation": 2, "asked": [links[0]["url"]], "dismissed": [links[1]["url"]],
        "restoredCheckout": { "projectId": null, "cwd": "/", "branch": "shed" } });
    before.keep(&format!("merged-pr-archive:{thread}"), &asked);
    before.left();

    let core = Core::start(&folder).await;
    all_here(&folder).await;
    core.stop().await;
    let kept = "SELECT data FROM documents WHERE id = 'pulls/' || ?1";
    let kept = folder.journal().query_row(kept, [thread.to_string()], |row| row.get::<_, String>(0)).unwrap();
    let kept: Value = serde_json::from_str(&kept).unwrap();
    assert_eq!(kept["asked"], json!([links[0]["url"], links[1]["url"]]));
    assert_eq!(kept["restored"], json!(["/", "shed"]));
}
