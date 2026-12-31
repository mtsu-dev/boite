//! What a person does in the Boite before this one, when they go back to it for a while, is what they did last.

use super::{
    ACCOUNT, Before,
    next::{MINUTE, all_here},
};
use crate::{
    core::{Core, Folder},
    devices::hex,
};
use api::{Empty, Time, accounts, devices, incidents, projects, settings, todos};
use client::Client;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

const HERE: &str = "prj_00000000000000000001";

impl Before {
    /// Opened again as somebody went back to it. A setting that changes there leaves no event.
    pub(super) fn reopened(folder: &Folder) -> Self {
        let folder = folder.data();
        let db = Connection::open(folder.join("journal.db")).unwrap();
        Self { folder, db }
    }

    fn pair(&self, number: i64) {
        let sql = "INSERT INTO sessions VALUES (?1, ?2, 'Phone', '1', 1, 2, 'device')";
        self.db.execute(sql, params![session(number), hex(token(number).as_bytes())]).unwrap();
    }

    pub(super) fn change(&self, key: &str, value: &Value) {
        self.db.execute("REPLACE INTO settings VALUES (?1, ?2)", params![key, value.to_string()]).unwrap();
    }

    /// It ran again, whether or not anybody changed something.
    pub(super) fn ran(&self) {
        let sql = "INSERT INTO events (ts, type, version, payload) VALUES (?1, 'x', 1, '{}')";
        self.db.execute(sql, [Time::now().0 - MINUTE]).unwrap();
    }

    fn project(&self, number: i64, name: &str) {
        let sql = "INSERT INTO projects VALUES (?1, ?2, '/' || ?2, 1, 0, NULL, NULL)";
        self.db.execute(sql, params![project(number), name]).unwrap();
    }
}

fn session(number: i64) -> String {
    format!("ses_{number:020}")
}

fn token(number: i64) -> String {
    format!("the token of phone {number}")
}

fn project(number: i64) -> String {
    format!("prj_{number:020}")
}

/// Which of the first four phones are let in.
async fn phones(core: &Core) -> Vec<i64> {
    let mut let_in = vec![];
    for number in 1..=4 {
        if Client::connect(&core.url, &token(number), "phone").await.is_ok() {
            let_in.push(number);
        }
    }
    let_in
}

/// One that was lost is removed where the person is, and must not come in here again.
#[tokio::test]
async fn a_phone_that_was_removed_there_is_refused_here() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    before.thread(1, 900);
    (1..=3).for_each(|number| before.pair(number));
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    assert_eq!(phones(&core).await, [1, 2, 3]);
    core.ask::<devices::Revoke>(json!({ "sessionId": session(2) })).await;
    core.stop().await;

    let before = Before::reopened(&folder);
    before.db.execute("DELETE FROM sessions WHERE id = ?1", [session(1)]).unwrap();
    before.pair(4);
    before.left();
    let core = Core::start(&folder).await;
    assert_eq!(phones(&core).await, [3, 4], "and one that was removed here stays out");
    core.stop().await;
}

#[tokio::test]
async fn what_was_changed_there_comes_and_the_rest_stays_as_it_is_here() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let thread = before.thread(1, 900);
    let card = |id: &str, text: &str| {
        json!({ "id": id, "projectId": HERE, "text": text, "status": "open", "threadId": thread, "goalThreadId": null,
            "createdAt": 1, "updatedAt": 1 })
    };
    let owner = json!({ "kind": "owner", "label": "Owner", "threadId": null, "model": null });
    let incident = |id: i64, at: i64, title: &str| {
        json!({ "id": id, "projectId": HERE, "threadId": thread, "title": title, "body": "", "status": "open",
            "priority": "P1", "tags": [], "machine": "here", "reporter": owner, "assignee": null, "resolution": null,
            "reports": 1, "createdAt": at, "updatedAt": at, "resolvedAt": null,
            "history": [{ "at": at, "actor": owner, "action": "created", "to": "P1" }] })
    };
    let (cards, incidents) = (format!("todos:{HERE}"), format!("incidents:{HERE}"));
    before.keep("settings", &json!({ "asyncQuestions": false, "quotaOrder": [ACCOUNT], "incidents": true }));
    before.keep(&cards, &json!([card("a", "left alone"), card("b", "to change"), card("c", "to remove")]));
    // Two of the same moment.
    let known = json!([incident(1, 1, "It broke"), incident(2, 1, "It broke twice")]);
    before.keep(&incidents, &json!({ "next": 3, "incidents": known }));
    before.left();

    let core = Core::start(&folder).await;
    all_here(&folder).await;
    core.ask::<settings::Set>(json!({ "quotaOrder": [] })).await;
    core.ask::<todos::Add>(json!({ "threadId": thread, "text": "of here" })).await;
    let of_here = core.ask::<incidents::Create>(json!({ "threadId": thread, "title": "It broke here" })).await;
    assert_eq!(of_here.incident.id, 3);
    core.stop().await;

    let before = Before::reopened(&folder);
    before.change("settings", &json!({ "asyncQuestions": true, "quotaOrder": [ACCOUNT], "incidents": true }));
    before.change(&cards, &json!([card("d", "of there"), card("a", "left alone"), card("b", "changed")]));
    let known =
        json!([incident(1, 1, "It broke"), incident(2, 1, "It broke for all"), incident(3, 2, "It broke there")]);
    before.change(&incidents, &json!({ "next": 4, "incidents": known }));
    before.left();
    // What was changed there counts once: from then on it is changed here.
    for (round, short) in [(1, true), (2, false)] {
        let core = Core::start(&folder).await;
        let chosen = core.call::<settings::Get>(Empty {}).await;
        assert_eq!(json!([chosen.async_questions, chosen.quota_order]), json!([short, []]), "the {round}. time");
        let mut cards = core.ask::<todos::List>(json!({ "threadId": thread })).await;
        cards.sort_by(|one, other| one.text.cmp(&other.text));
        let cards: Vec<_> = cards.iter().map(|card| card.text.as_str()).collect();
        assert_eq!(cards, ["changed", "left alone", "of here", "of there"]);
        let mut listed = core.ask::<incidents::List>(json!({ "threadId": thread })).await.incidents;
        listed.sort_by_key(|one| one.id);
        let listed: Vec<_> = listed.iter().map(|one| (one.id, one.title.as_str())).collect();
        let known = [(1, "It broke"), (2, "It broke for all"), (3, "It broke here"), (4, "It broke there")];
        assert_eq!(listed, known);
        core.ask::<settings::Set>(json!({ "asyncQuestions": false })).await;
        core.stop().await;
        Before::reopened(&folder).ran();
    }
}

#[tokio::test]
async fn the_projects_and_the_accounts_are_those_that_were_left_there() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let thread = before.thread(1, 900);
    before.project(3, "quiet");
    let add = "INSERT INTO accounts VALUES ('acc_0000000000000000000' || ?1, 'echo', ?2, ?3, 'ok', NULL, 1)";
    before.db.execute(add, params![2, "Second", "/second"]).unwrap();
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    core.ask::<projects::Rename>(json!({ "projectId": project(3), "name": "Named here" })).await;
    core.stop().await;

    let before = Before::reopened(&folder);
    let on_the_list = "UPDATE projects SET removed_at = ?2 WHERE id = ?1";
    before.db.execute(on_the_list, params![HERE, 9]).unwrap();
    before.db.execute(on_the_list, params![project(2), None::<i64>]).unwrap();
    before.project(4, "new");
    let groups = json!([{ "id": "mine", "name": "Ours" }, { "id": "other", "name": "Other" }]);
    before.change("project-categories", &json!({ "categories": groups, "placed": { project(4): "other" } }));
    before.db.execute("DELETE FROM accounts WHERE label = 'Second'", []).unwrap();
    before.db.execute(add, params![3, "Third", "/third"]).unwrap();
    before.db.execute("UPDATE accounts SET label = 'First' WHERE id = ?1", [ACCOUNT]).unwrap();
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    let mut listed = core.call::<projects::List>(Empty {}).await;
    listed.sort_by(|one, other| one.name.cmp(&other.name));
    let listed: Vec<_> = listed.iter().map(|one| (one.name.as_str(), one.category.as_deref())).collect();
    assert_eq!(listed, [("Named here", None), ("gone", None), ("new", Some("other"))]);
    assert_eq!(json!(core.call::<projects::Categories>(Empty {}).await), groups);
    assert!(core.threads().await.iter().all(|one| one.id != thread), "it went with its project");
    let mut accounts = core.call::<accounts::List>(Empty {}).await;
    // Each agent that this machine happens to have brings one of its own.
    accounts.retain(|one| one.provider_id == "echo");
    assert_eq!(accounts.iter().map(|one| one.label.as_str()).collect::<Vec<_>>(), ["First", "Third"]);
    core.stop().await;
}
