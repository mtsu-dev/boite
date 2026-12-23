//! The contacts of the Boite before this one, with all that is between them and the person of this machine.

use super::{Before, kept::a_mochi, logged, next::all_here};
use crate::{
    core::{Core, Folder, commands, soon},
    talk::said,
};
use api::{
    Empty, Time,
    contacts::{Get, History, Outcome, Stage, Work},
    questions, settings,
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as BASE64_URL};
use rusqlite::params;
use serde_json::{Value, json};

/// Another person, as that Boite kept them. They call this machine, which waits.
pub(super) fn contact(id: &str) -> Value {
    let key = BASE64_URL.encode([7; 32]);
    json!({ "coreId": id, "name": "Bob", "machine": "bobs", "fingerprint": "one two three four five six seven eight",
        "role": "host", "trusted": false, "grants": [], "offers": [], "lastSeenAt": 5, "addedAt": 4, "publicKey": key,
        "box": key })
}

/// What the owners said, what agents asked, and what waits for the Operator or for its owner.
#[tokio::test]
async fn contacts_come_with_all_that_is_between_them() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    std::fs::create_dir_all(folder.path().join("project")).unwrap();
    let (own, work) = (before.thread(1, 900), before.thread(2, 800));
    let turn = before.turn(own, 1, "done", "good morning");
    a_mochi(&before, own);
    let builtin = "UPDATE agent_entities SET data = json_set(data, '$.builtin', 'contacts') WHERE kind = 'profile'";
    before.db.execute(builtin, []).unwrap();
    let (bob, now, project) = ("b".repeat(64), Time::now().0, "prj_00000000000000000001");
    let mut known = contact(&bob);
    known["grants"] = json!([{ "projectId": project, "readThreads": true, "grantedAt": 4 }]);
    before.keep("contacts", &json!([known, { "coreId": 5 }]));
    before.keep("contacts:settings", &json!({ "minTier": 2 }));
    let there = json!({ "coreId": bob, "threadId": "thr_00000000000000000077", "title": "Theirs", "machine": "bobs",
        "resources": "", "status": "idle", "mode": "brief" });
    let asked = json!({ "id": "asked", "direction": "in", "coreId": bob, "contact": "Bob", "want": "talk",
        "stage": "owner", "from": there, "text": "May I ask you something?", "createdAt": now, "status": "pending" });
    before.keep("contacts:requests", &json!([asked]));
    let near = json!({ "threadId": work, "title": "Before 2" });
    let touch = json!({ "id": "touch", "coreId": bob, "contact": "Bob", "local": near, "remote": there,
        "requestId": "older", "createdAt": 5 });
    before.keep("contacts:relations", &json!([touch]));
    let flag = json!({ "id": "flag", "coreId": bob, "contact": "Bob", "kind": "destructive", "reason": "It erases.",
        "at": now, "status": "open" });
    before.keep("contacts:flags", &json!([flag]));

    // The first asks for the Operator, and led to work already. The last asks for it too, and nobody told it.
    let tables =
        "CREATE TABLE contact_messages (seq INTEGER PRIMARY KEY, peer, id, direction, text, at, status, unread,
          chat);
        CREATE TABLE contact_chat_wakes (seq INTEGER PRIMARY KEY);
        CREATE TABLE contact_chat_work (seq INTEGER PRIMARY KEY, outcome, project, brief, threadId);
        CREATE TABLE pending_questions (id TEXT, thread_id TEXT, payload TEXT);
        INSERT INTO contact_chat_wakes VALUES (4), (9);";
    before.db.execute_batch(tables).unwrap();
    let said = [
        ("in", "Mend the shed", 0, Some("mention")),
        ("out", "It is mended", 0, Some("human")),
        ("in", "This is between us", 1, None),
        ("in", "When is it dry?", 1, Some("mention")),
    ];
    for (seq, (direction, text, unread, chat)) in (1..).zip(said) {
        let sql = "INSERT INTO contact_messages VALUES (?1, ?2, 'm' || ?1, ?3, ?4, ?5, 'delivered', ?6, ?7)";
        before.db.execute(sql, params![seq, bob, direction, text, now, unread, chat]).unwrap();
    }
    let sql = "INSERT INTO contact_chat_work VALUES (1, 'started', ?1, 'Mend it.', ?2)";
    before.db.execute(sql, [project, &work.to_string()]).unwrap();
    let options = json!([{ "id": "accept", "label": "Accept" }, { "id": "refuse", "label": "Refuse" }]);
    let card = json!({ "id": format!("qst_{:020}", 1), "threadId": own, "turnId": turn, "text": "Bob asks.",
        "options": options, "allowText": false, "multiple": false, "async": true, "createdAt": now });
    let id = card["id"].as_str().unwrap();
    let part = json!([{ "type": "question", "questionId": id, "text": card["text"], "options": card["options"],
        "allowText": false, "multiple": false, "async": true, "answer": null }]);
    let sql = "INSERT INTO messages VALUES ('msg_00000000000000000009', ?1, ?2, 'assistant', ?3, 'complete', 2)";
    before.db.execute(sql, params![own.to_string(), turn.to_string(), part.to_string()]).unwrap();
    let sql = "INSERT INTO pending_questions VALUES (?1, ?2, ?3)";
    before.db.execute(sql, params![id, own.to_string(), card.to_string()]).unwrap();
    before.keep("contacts:cards", &json!({ id: { "kind": "owner", "requestId": "asked" } }));
    before.left();

    let core = Core::start(&folder).await;
    all_here(&folder).await;
    let state = core.call::<Get>(Empty {}).await;
    let [here] = &state.contacts[..] else { panic!("one of the two can be read: {:?}", state.contacts) };
    let latest = here.latest.as_ref().map(|latest| (&*latest.text, latest.unread));
    assert_eq!((&*here.name, latest, state.settings.min_tier), ("Bob", Some(("When is it dry?", 2)), 2));
    let kept = (&*state.requests[0].id, &*state.relations[0].id, &*state.flags[0].id);
    assert_eq!((kept, state.requests[0].stage), (("asked", "touch", "flag"), Some(Stage::Owner)));
    let talk = core.ask::<History>(json!({ "coreId": bob })).await.messages;
    let texts = talk.iter().map(|message| &*message.text).collect::<Vec<_>>();
    assert_eq!(texts, said.map(|(_, text, ..)| text));

    soon("the Operator hears of it", async || core.was_told(own, "When is it dry?").await == 1).await;
    let again = json!({ "threadId": own, "coreId": bob, "mention": 1, "project": project, "brief": "Mend it." });
    let done = json!(core.ask::<Work>(again).await);
    assert_eq!(done["threadId"], json!(work), "what it led to is not started twice: {done}");
    let answer = json!({ "threadId": own, "questionId": id, "optionIds": ["refuse"] });
    core.ask::<questions::Answer>(answer).await;
    let state = core.call::<Get>(Empty {}).await;
    assert_eq!(state.requests[0].status, Outcome::Refused, "the card was about it");
    core.stop().await;
    assert!(logged(&folder).contains("one of contacts stays there: "));
}

/// What was so before there was a setting for it stays so. One that a group told of, which this machine left since, is
/// no contact.
#[tokio::test]
async fn what_was_open_before_anybody_was_asked_stays_open() {
    let (bob, barn) = ("b".repeat(64), "c".repeat(64));
    let held = json!({ "coreId": bob, "name": "Bob", "link": "connected", "offers": [], "addedAt": 4, "via": barn,
        "admission": json!(["left", 1, 1]).to_string() });
    let chosen = json!({ "contacts": false, "agentBotCreation": "ask", "coordinationReach": "project" });
    let cases = [
        (json!({}), "contacts", contact(&bob), json!([true, "free", "group"])),
        (json!({}), "contacts:held", held, json!([false, "free", "group"])),
        (chosen, "contacts", contact(&bob), json!([false, "ask", "project"])),
    ];
    for (chosen, name, known, open) in cases {
        let folder = Folder::new();
        let before = Before::in_place(&folder);
        before.thread(1, 900);
        before.keep("settings", &chosen);
        before.keep(name, &json!([known]));
        before.left();
        let core = Core::start(&folder).await;
        let now = json!(core.call::<settings::Get>(Empty {}).await);
        assert_eq!(json!([now["contacts"], now["agentBotCreation"], now["coordinationReach"]]), open, "{name}");
        core.stop().await;
    }
}

/// What a contact asked for is done without the tools of the owner, as there.
#[tokio::test]
async fn who_works_for_a_contact_still_has_no_tools_of_the_owner() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let [own, asked, started, older, plain] = [1, 2, 3, 4, 5].map(|number| before.thread(number, 900 - number));
    let id = a_mochi(&before, own);
    // Nothing wakes it before it is asked.
    before.db.execute("DELETE FROM settings WHERE key = ?1", [format!("agents:pending:{id}")]).unwrap();
    let builtin = "UPDATE agent_entities SET data = json_set(data, '$.builtin', 'contacts') WHERE kind = 'profile'";
    before.db.execute(builtin, []).unwrap();
    let gone = "thr_00000000000000000066";
    for (thread, by, for_contact) in [(asked, gone, true), (started, &*own.to_string(), false), (older, gone, false)] {
        let mut origin = json!({ "origin": { "threadId": by, "title": "The Operator" }, "reported": true });
        if for_contact {
            origin["fromContact"] = json!(true);
        }
        before.keep(&format!("spawn-origin:{thread}"), &origin);
    }
    let ledger = json!([{ "threadId": older, "requestId": "contacts-ask" }, { "threadId": plain, "requestId": "x" }]);
    before.keep(&format!("spawns:{gone}"), &ledger);
    let origin = json!({ "origin": { "threadId": gone, "title": "Another" }, "reported": true });
    before.keep(&format!("spawn-origin:{plain}"), &origin);
    before.left();

    let mut core = Core::start(&folder).await;
    all_here(&folder).await;
    let refused = "browser.command: this conversation is handling contact instructions";
    for thread in [own, asked, started, older, plain] {
        // It read nothing that its owner could say is fine, so no app offers that.
        assert_eq!(core.open(thread).await["contactToolsHeld"], false, "{thread}");
        let told = said(&mut core, thread, &commands(["browser status"])).await;
        assert_eq!(told.contains(refused), thread != plain, "{thread}: {told}");
    }
    core.stop().await;
}
