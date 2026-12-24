//! What the mochis did in the Boite before this one, and what a person changed of them, while they went back to it.

use super::{
    Before,
    kept::{a_mailbox, a_mochi},
    next::{MINUTE, all_here},
};
use crate::{
    core::{Core, Folder, soon},
    mochis::snapshot,
    mochis_mail::google::Google,
    mochis_triggers::send,
};
use api::{ThreadId, Time, mochis::SetLimits, threads};
use serde_json::{Value, json};
use std::fs;

impl Before {
    /// What waits there for a mochi, by its keys.
    fn waits(&self, mochi: &str, facts: &[(&str, &str)]) {
        let fact =
            |(key, text): &(&str, &str)| json!({ "key": key, "text": text, "at": 1, "notBefore": 1, "urgent": true });
        let facts = facts.iter().map(fact).collect::<Vec<_>>();
        self.change(&format!("agents:pending:{mochi}"), &json!({ "facts": facts, "events": [] }));
    }

    /// How far a mailbox was read a moment ago, and what of it waits for a trigger.
    fn read(&self, mailbox: &str, trigger: &str, seen: &[&str], waits: &[&str]) {
        let now = Time::now().0;
        let seen = seen.iter().map(|id| ((*id).to_string(), json!(now))).collect::<serde_json::Map<_, _>>();
        let read = json!({ "since": now - 60 * MINUTE, "checkedAt": now, "fullAt": now, "idleSince": null, "seen": seen,
            "queues": { trigger: waits }, "sorted": {} });
        self.change(&format!("agents:mail-state:{mailbox}"), &read);
    }

    /// Changes one field of a record of a mochi, whose versions count on.
    pub(super) fn edit(&self, id: &str, field: &str, value: Value) {
        let sql = "UPDATE agent_entities SET data = json_set(data, '$.' || ?2, json(?3), '$.revision', revision + 1),
            revision = revision + 1 WHERE id = ?1";
        assert_eq!(self.db.execute(sql, [id, field, &value.to_string()]).unwrap(), 1, "{id}");
    }
}

pub(super) fn hourly(mochi: &str, next_at: i64) -> Value {
    json!({ "agentId": mochi, "name": "Ink", "prompt": "Look at the ink.", "enabled": true, "nextAt": next_at,
        "schedule": { "kind": "interval", "everyMinutes": 60 }, "lastTurnId": null, "lastScheduledAt": null,
        "check": null })
}

/// How often a conversation was told each of these.
async fn told<const MANY: usize>(core: &Core, thread: ThreadId, what: [&str; MANY]) -> [usize; MANY] {
    let mut told = [0; MANY];
    for (told, what) in told.iter_mut().zip(what) {
        *told = core.was_told(thread, what).await;
    }
    told
}

/// A person goes back for some days. Its mail was read there, its routine ran there and it was told what waited, and
/// nothing else of it changed.
#[tokio::test]
async fn what_a_mochi_did_there_it_does_not_do_again() {
    let (google, folder) = (Google::open().await, Folder::new());
    let before = Before::in_place(&folder);
    let own = before.thread(1, 900);
    let id = a_mochi(&before, own);
    let [mailbox, trigger] = a_mailbox(&before, &id);
    before.read(&mailbox, &trigger, &[], &[]);
    let routine = format!("agt_routine_{:020}", 1);
    before.entity("routine", &routine, hourly(&id, Time::now().0 + 60 * MINUTE));
    before.left();
    let core = google.core(&folder).await;
    soon("what waited is told", async || core.was_told(own, "The printer was mended.").await == 1).await;
    google.comes("It came here", json!({ "id": "here" }));
    soon("the mail is told", async || core.was_told(own, "It came here").await == 1).await;
    core.stop().await;

    // The hour is over, and the routine ran there.
    let past = Time::now().0 - 1;
    let sql = format!(
        "UPDATE routines SET data = json_set(data, '$.nextAt', {past});
         UPDATE timers SET at = {past} WHERE what LIKE '%Routine%'"
    );
    folder.journal().execute_batch(&sql).unwrap();
    google.comes("It was told there", json!({ "id": "there" }));
    google.comes("It waits there", json!({ "id": "waits" }));
    let before = Before::reopened(&folder);
    before.read(&mailbox, &trigger, &["there", "waits"], &["waits"]);
    before.edit(&routine, "nextAt", json!(past + 60 * MINUTE));
    before.waits(&id, &[("turn:2", "The lamp was mended.")]);
    before.left();
    for round in 1..=2 {
        let core = google.core(&folder).await;
        soon("the mail that waits is told", async || core.was_told(own, "It waits there").await == 1).await;
        soon("so is what happened there", async || core.was_told(own, "The lamp was mended.").await == 1).await;
        google.goes_by().await;
        let what = ["It was told there", "It came here", "Look at the ink.", "The printer was mended."];
        assert_eq!(told(&core, own, what).await, [0, 1, 0, 1], "the {round}. time");
        assert_eq!(told(&core, own, ["It waits there", "The lamp was mended."]).await, [1, 1], "the {round}. time");
        core.stop().await;
        Before::reopened(&folder).ran();
    }
}

/// All mochis pause, so it is told nothing here. It is there, where they go on, and the pause here ends later.
#[tokio::test]
async fn what_waited_here_and_was_told_there_is_no_news() {
    let (google, folder) = (Google::open().await, Folder::new());
    let before = Before::in_place(&folder);
    let own = before.thread(1, 900);
    let id = a_mochi(&before, own);
    let [mailbox, trigger] = a_mailbox(&before, &id);
    before.read(&mailbox, &trigger, &["first", "second"], &["first", "second"]);
    before.waits(&id, &[("turn:1", "The printer was mended."), ("turn:2", "The lamp was mended.")]);
    google.comes("The first mail", json!({ "id": "first" }));
    google.comes("The second mail", json!({ "id": "second" }));
    before.keep("agents:limits", &json!({ "paused": true, "backgroundConcurrency": 2 }));
    before.left();
    let core = google.core(&folder).await;
    google.goes_by().await;
    core.stop().await;

    let before = Before::reopened(&folder);
    before.read(&mailbox, &trigger, &["first", "second"], &["second"]);
    before.waits(&id, &[("turn:2", "The lamp was mended.")]);
    before.left();
    let core = google.core(&folder).await;
    core.ask::<SetLimits>(json!({ "paused": false })).await;
    soon("the other one is told", async || core.was_told(own, "The lamp was mended.").await == 1).await;
    google.comes("The third mail", json!({ "id": "third" }));
    soon("and so are the mails", async || core.was_told(own, "The third mail").await == 1).await;
    let what = ["The printer was mended.", "The first mail", "The second mail"];
    assert_eq!(told(&core, own, what).await, [0, 0, 1]);
    core.stop().await;
}

/// A service that sends again what woke a mochi there, and an agent that went on there by itself.
#[tokio::test]
async fn what_woke_an_agent_there_does_not_wake_it_here() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    before.db.execute_batch("CREATE TABLE agent_requests (actor, request_id, created_at)").unwrap();
    let (own, other) = (before.thread(1, 900), before.thread(2, 800));
    let id = a_mochi(&before, own);
    let [hook, rests] = [1, 2].map(|number| format!("agt_trigger_{number:020}"));
    for hook in [&hook, &rests] {
        let value = json!({ "agentId": id, "name": "Door", "prompt": "Somebody rang.", "enabled": true,
            "cooldownSeconds": 3600, "source": { "kind": "webhook" }, "hasSecret": true, "lastFiredAt": null,
            "webhookPath": format!("/hooks/mochi/{hook}") });
        before.entity("trigger", hook, value);
    }
    let opens = json!({ hook.as_str(): "a secret of a webhook", rests.as_str(): "a secret of a webhook" });
    fs::write(folder.data().join("mochi-trigger-secrets.json"), opens.to_string()).unwrap();
    let wake = json!({ "at": Time::now().0 + 60 * MINUTE, "prompt": "Look again.", "reason": null,
        "turnId": format!("trn_{:020}", 1) });
    before.keep("scheduled-wakes", &json!({ other.to_string(): { "toolId": "one", "wake": wake } }));
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    core.ask::<threads::Update>(json!({ "threadId": other, "title": "Named here" })).await;
    let woken = async |core: &Core| core.threads().await.into_iter().find(|one| one.id == other).unwrap().wake;
    assert!(woken(&core).await.is_some(), "it is to go on");
    core.stop().await;

    let before = Before::reopened(&folder);
    let delivery = crate::devices::hex(json!([hook, "one"]).to_string().as_bytes());
    let sql = "INSERT INTO agent_requests VALUES ('trigger-webhook-delivery', ?1, 1)";
    before.db.execute(sql, [delivery]).unwrap();
    before.edit(&rests, "lastFiredAt", json!(Time::now().0 - MINUTE));
    before.edit(&rests, "lastOutcomeAt", json!(Time::now().0 - MINUTE));
    before.edit(&rests, "lastOutcome", json!("fired"));
    before.change("scheduled-wakes", &json!({ other.to_string(): { "toolId": "one" } }));
    before.left();
    let core = Core::start(&folder).await;
    assert!(woken(&core).await.is_none(), "it went on there");
    let shown = snapshot(&core).await;
    let trigger = |id: &str| shown.triggers.iter().find(|one| one.id.to_string() == id).unwrap();
    let open = "Authorization: Bearer a secret of a webhook";
    assert_eq!(send(&core, trigger(&hook), &[open, "Idempotency-Key: one"], "{}").0, 409, "it woke it there");
    assert_eq!(send(&core, trigger(&hook), &[open, "Idempotency-Key: two"], "{}").0, 202);
    assert_eq!(send(&core, trigger(&rests), &[open], "{}").0, 429, "it rests from when it woke it there");
    core.stop().await;
}
