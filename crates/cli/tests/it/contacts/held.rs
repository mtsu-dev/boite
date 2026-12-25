//! What a contact wrote, until its owner says that it is fine, and what an agent does with contacts from a terminal.

use super::{Person, letters::Desk, meet, shared::associate};
use crate::{
    core::{commands, holds},
    group::AsItIs,
    talk::said,
    team::spawn,
};
use api::{
    branches::Fork,
    contacts::{Decide, DecideMail, Update},
    designs, desktop,
    logs::{Query, Read as ReadLog},
    messages::Role,
    talk,
    threads::{self, TrustContactHistory},
    turns,
};
use serde_json::{Value, json};

/// Ada, whose project is open to Bob, and Bob.
async fn at_work() -> (Desk, Desk) {
    let mut guest = Person::new("Bob").await;
    let (host, [host_id, guest_id]) = meet(Person::new("Ada").await, &mut guest).await;
    let ada = Desk::new(host, &host_id, "I paint the shed").await;
    let mut bob = Desk::new(guest, &guest_id, "I buy the paint").await;
    ada.open(&bob, false).await;
    bob.until(|state| state["contacts"][0]["offers"][0]["name"] == "project").await;
    (ada, bob)
}

/// The conversation of one as its app shows it, once its agent does nothing.
async fn at_rest(of: &mut Desk) -> Value {
    loop {
        let row = of.core().ask::<AsItIs<threads::Get>>(json!({ "threadId": of.thread })).await;
        if row["status"] == "idle" {
            return row;
        }
        of.person.core.hear::<threads::Updated>(|_| true).await;
    }
}

fn held(row: &Value) -> (&Value, &Value) {
    (&row["contactHold"], &row["contactToolsHeld"])
}

#[tokio::test]
async fn what_a_contact_wrote_waits_for_the_owner() {
    let (mut ada, mut bob) = at_work().await;
    let by_bob = json!({ "contacts": ["Bob"] });

    // An agent without tools reads it, and her apps hear whose words are in there.
    let sent = bob.send(&ada, "An ordinary note").await;
    let told = ada.person.core.hear::<threads::Updated>(|row| json!(row)["contactToolsHeld"] == true).await;
    assert_eq!(held(&json!(told)), (&by_bob, &json!(true)));
    assert_eq!(bob.became(&sent).await["status"], "delivered");
    assert_eq!(held(&at_rest(&mut ada).await), (&by_bob, &json!(true)));
    let thread = ada.thread;
    let told = said(&mut ada.person.core, thread, &commands(["browser status"])).await;
    holds(&told, &["browser.command: this conversation is handling contact instructions"]);
    let why = Query { search: Some("contacts.tool-refused".into()), ..Query::default() };
    let logged = ada.core().call::<ReadLog>(why).await;
    let [line] = &logged[..] else { panic!("one line: {logged:?}") };
    assert_eq!(line.line.thread_id, Some(thread));
    assert!(line.line.message.contains(sent["id"].as_str().unwrap()), "{}", line.line.message);

    // A copy of the conversation has his words in it too.
    let last = ada.core().said_by(Role::Assistant, thread).await[0];
    let copy = ada.core().ask::<Fork>(json!({ "threadId": thread, "messageId": last })).await.read().unwrap().id;
    let shown = ada.core().ask::<AsItIs<threads::Get>>(json!({ "threadId": copy })).await;
    assert_eq!(held(&shown), (&by_bob, &json!(true)));
    let told = said(&mut ada.person.core, copy, &commands(["browser status"])).await;
    holds(&told, &["browser.command: this conversation is handling contact instructions"]);

    // With one that has tools nothing goes on there, before she says that it is fine.
    let mode = json!({ "threadId": ada.thread, "permissionMode": "bypassPermissions" });
    ada.core().ask::<threads::Update>(mode).await;
    let work = json!({ "threadId": ada.thread, "prompt": "Paint the door" });
    let refused = ada.core().refused::<turns::Start>(work).await;
    assert!(refused.message.starts_with("shared file policy: "), "{}", refused.message);
    let refused = ada.core().refused::<designs::List>(json!(ada.at())).await;
    assert!(refused.message.starts_with("shared file policy: "), "{}", refused.message);
    ada.core().call::<TrustContactHistory>(ada.at()).await;
    assert_eq!(ada.core().call::<designs::List>(ada.at()).await.len(), 0);
    assert_eq!(held(&at_rest(&mut ada).await), (&Value::Null, &json!(false)));
    ada.person.core.turn(thread, "Paint the door").await;

    // What comes now waits for her. One that she refuses goes back, and is decided once.
    let sent = bob.send(&ada, "Another note").await;
    let waits = |text: &'static str| move |state: &Value| state["mail"][0]["text"] == text;
    let state = ada.until(waits("Another note")).await;
    assert_eq!(held(&at_rest(&mut ada).await), (&Value::Null, &json!(false)));
    // Her agent can look at it all the same, so the next turn does without her tools.
    let look = [format!("threads log {}/{}", bob.id, bob.thread), "browser status".into()];
    let told = said(&mut ada.person.core, thread, &commands(look)).await;
    holds(&told, &["Another note", "browser.command: this conversation is handling contact instructions"]);
    // One of her own agents does not wait behind it.
    let near = ada.person.core.thread(&ada.person.folder).await.id;
    let to = json!({ "coreId": "local", "threadId": ada.thread });
    let own = json!({ "threadId": near, "to": to, "text": "The door is wet", "replyTo": null, "requestId": "near" });
    ada.core().ask::<AsItIs<talk::Send>>(own).await;
    ada.hears("The door is wet").await;
    let no = json!({ "id": state["mail"][0]["id"], "accept": false });
    ada.core().ask::<DecideMail>(no.clone()).await;
    let back = bob.became(&sent).await;
    assert_eq!((&back["status"], &back["error"]), (&json!("rejected"), &json!("Refused by the owner")));
    let again = ada.core().refused::<DecideMail>(no).await;
    assert_eq!(again.message, "id: expected a contact letter waiting for the owner");

    // She trusts him: what waits is read, and what comes later does not wait.
    let sent = bob.send(&ada, "A third note").await;
    ada.until(waits("A third note")).await;
    ada.core().ask::<AsItIs<Update>>(json!({ "coreId": bob.id, "trusted": true })).await;
    assert_eq!(bob.became(&sent).await["status"], "delivered");
    let sent = bob.send(&ada, "A fourth note").await;
    ada.hears("A fourth note").await;
    assert_eq!(bob.became(&sent).await["status"], "delivered");
    assert_eq!(ada.state().await["mail"], json!([]));

    // Her tools stay hers, also after her Boite was off.
    assert_eq!(held(&at_rest(&mut ada).await), (&Value::Null, &json!(true)));
    ada.person = ada.person.away(async {}).await;
    assert_eq!(held(&at_rest(&mut ada).await), (&Value::Null, &json!(true)));
}

#[tokio::test]
async fn what_was_read_of_a_shared_project_stays_its_own() {
    let (mut ada, mut bob) = at_work().await;
    let child = spawn(ada.core(), ada.thread, "Count the nails").await;
    bob.send(&ada, "An ordinary note").await;
    ada.hears("An ordinary note").await;
    let id = associate(&mut ada, &mut bob).await;
    let sent = bob.send(&ada, "Which blue is it?").await;
    assert_eq!(sent["sharedProjectId"], id);
    ada.hears("Which blue is it?").await;

    // Only the first of them asks for her word, and that word says nothing of the project.
    assert_eq!(held(&at_rest(&mut ada).await), (&json!({ "contacts": ["Bob"] }), &json!(true)));
    ada.core().call::<TrustContactHistory>(ada.at()).await;
    assert_eq!(held(&at_rest(&mut ada).await), (&Value::Null, &json!(false)));

    // So it is for who works for that conversation, and after her Boite was off.
    for is_back in [false, true] {
        if is_back {
            ada.person = ada.person.away(async {}).await;
        }
        for thread in [ada.thread, child] {
            // The one it works for hears what became of it.
            ada.core().rests(thread).await;
            let told = said(&mut ada.person.core, thread, &commands(["browser status"])).await;
            holds(&told, &["shared file policy: this tool has no enforceable shared execution boundary"]);
            let refused = ada.core().refused::<desktop::Start>(json!({ "threadId": thread })).await;
            assert!(refused.message.contains("runs under execution protection"), "{}", refused.message);
        }
    }
}

#[tokio::test]
async fn an_agent_reads_its_contacts_and_asks_one_from_a_terminal() {
    let (mut ada, mut bob) = at_work().await;
    let thread = bob.thread;
    let told = said(&mut bob.person.core, thread, &commands(["threads contacts"])).await;
    holds(&told, &["Ada  (connected, opened to you: project)", "Ask with boite threads ask <what you need>"]);

    let both = commands(["threads ask --new --share May I see it?", "threads ask --to Ada May I see it?"]);
    let told = said(&mut bob.person.core, thread, &both).await;
    holds(&told, &["--new and --share exclude each other", "--to: expected <contact>/<thread-id>, got Ada"]);

    let ask = commands(["threads ask --contact Ada --share May I see the shed?"]);
    let told = said(&mut bob.person.core, thread, &ask).await;
    holds(
        &told,
        &[
            " for Ada: pending",
            "Sent to Ada's Operator, which asks its owner to open a project",
            "The answer comes back to this",
        ],
    );
    let state = ada.until(|state| state["requests"][0]["status"] == "pending").await;
    assert_eq!(state["requests"][0]["text"], "May I see the shed?");
    let yes = json!({ "id": state["requests"][0]["id"], "accept": true, "projectId": ada.project });
    ada.core().ask::<AsItIs<Decide>>(yes).await;
    bob.hears(&ada.thread.to_string()).await;
}
