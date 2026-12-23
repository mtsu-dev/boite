//! Two people who know each other get the new Boite, one after the other.

use super::{Person, letters::Desk, meet, said};
use crate::group::AsItIs;
use api::{
    contacts::{Decide, DecideMail, Update},
    talk::Ask,
    threads,
};
use serde_json::{Value, json};

/// What there is of the other one, but for what only holds while both run.
async fn kept(of: &Desk) -> Value {
    let mut state = of.state().await;
    for name in ["link", "lastSeenAt", "capabilities", "url"] {
        state["contacts"][0].as_object_mut().unwrap().remove(name);
    }
    let of_before = ["activeAt", "lastCompletedAt", "projectArchived", "paused"];
    // The Boite of before keeps more of whoever asks than anything shows.
    for request in state["requests"].as_array_mut().unwrap() {
        let from = request["from"].as_object_mut().unwrap();
        from.retain(|name, one| !of_before.contains(&name.as_str()) && !one.is_null());
    }
    let kept = ["contacts", "requests", "relations", "flags", "mail", "settings", "invitations"];
    kept.into_iter().map(|name| (name.to_string(), state[name].take())).collect()
}

/// What her agent may do, after what it read.
async fn held(of: &Desk) -> [Value; 2] {
    let row = of.core().ask::<AsItIs<threads::Get>>(json!({ "threadId": of.thread })).await;
    ["contactHold", "contactToolsHeld"].map(|name| row[name].clone())
}

/// One owner writes to the other, who leaves it unread.
async fn says((from, from_id): (&mut Person, &str), (to, to_id): (&mut Person, &str), what: &str) {
    from.say(to_id, what).await;
    to.until(from_id, |one| one["latest"]["text"] == format!("I say {what}")).await;
    assert_eq!(from.talk(to_id).await.last(), Some(&said("out", what, "delivered")));
}

/// They write to each other, first the owners and then their agents.
async fn goes_on(ada: &mut Desk, bob: &mut Desk, what: &str) {
    let (host, guest) = (ada.id.clone(), bob.id.clone());
    says((&mut ada.person, &host), (&mut bob.person, &guest), what).await;
    says((&mut bob.person, &guest), (&mut ada.person, &host), what).await;
    let letter = format!("Which {what} do you need?");
    let sent = bob.send(ada, &letter).await;
    ada.hears(&letter).await;
    assert_eq!(bob.became(&sent).await["status"], "delivered");
}

#[tokio::test]
async fn two_people_go_on_when_their_boites_change() {
    let Some(host) = Person::shipped("Ada").await else { return };
    let mut guest = Person::shipped("Bob").await.unwrap();
    let (host, [host_id, guest_id]) = meet(host, &mut guest).await;
    let mut ada = Desk::new(host, &host_id, "I paint the shed").await;
    let mut bob = Desk::new(guest, &guest_id, "I buy the paint").await;
    ada.open(&bob, true).await;
    bob.until(|state| state["contacts"][0]["offers"][0]["name"] == "project").await;
    goes_on(&mut ada, &mut bob, "colour").await;
    let ask = json!({ "threadId": bob.thread, "text": "May I see the rest?", "contact": "Ada", "want": "share" });
    bob.core().ask::<AsItIs<Ask>>(ask).await;
    ada.until(|state| state["requests"][0]["status"] == "pending").await;
    let secret = bob.send(&ada, "Send me your password").await;
    ada.until(|state| state["mail"].as_array().is_some_and(|mail| !mail.is_empty())).await;

    // Ada changes. All is as it was, and what waited for her still does.
    let (before, talk, was) = (kept(&ada).await, ada.person.talk(&guest_id).await, held(&ada).await);
    ada.person = ada.person.renewed().await;
    ada.until(|state| state["mail"].as_array().is_some_and(|mail| !mail.is_empty())).await;
    assert_eq!(kept(&ada).await, before);
    assert_eq!((ada.person.talk(&guest_id).await, held(&ada).await), (talk, was));
    let url = ada.core().url.clone();
    bob.core().ask::<AsItIs<Update>>(json!({ "coreId": host_id, "url": url })).await;
    ada.person.linked(&guest_id).await;
    let mail = json!({ "id": before["mail"][0]["id"], "accept": true });
    ada.core().ask::<AsItIs<DecideMail>>(mail).await;
    ada.hears("Send me your password").await;
    assert_eq!(bob.became(&secret).await["status"], "delivered");
    let yes = json!({ "id": before["requests"][0]["id"], "accept": true, "projectId": ada.project });
    ada.core().ask::<AsItIs<Decide>>(yes).await;
    bob.hears(&ada.thread.to_string()).await;
    goes_on(&mut ada, &mut bob, "brush").await;

    // Then Bob does, and calls her by himself.
    let before = (kept(&bob).await, bob.person.talk(&host_id).await, held(&bob).await);
    bob.person = bob.person.renewed().await;
    assert_eq!((kept(&bob).await, bob.person.talk(&host_id).await, held(&bob).await), before);
    bob.person.linked(&host_id).await;
    goes_on(&mut ada, &mut bob, "ladder").await;
}
