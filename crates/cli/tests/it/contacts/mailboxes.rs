//! An owner has two machines, and a contact at one of them. The agents of the other write to it too, though nothing of
//! theirs is open to it. Each of the three also runs the Boite of before.

use super::{
    Person,
    letters::Desk,
    meet,
    relay::{hears_of, list, send},
};
use crate::group::{AsItIs, join};
use api::{
    contacts::{Remove, Update, Updated},
    talk::{self, People, Read, Search},
};
use serde_json::{Value, json};

/// Where the answer to a letter goes, as whoever got it is told.
async fn sender(of: &Desk, text: &str) -> Value {
    let talk = of.core().call::<AsItIs<talk::Get>>(of.at()).await;
    let letter = talk["messages"].as_array().unwrap().iter().find(|it| it["text"] == text).unwrap();
    json!({ "coreId": letter["from"]["coreId"], "threadId": letter["from"]["threadId"] })
}

/// How a letter stands for whoever wrote it.
async fn standing(of: &Desk, letter: &Value) -> Value {
    let talk = of.core().call::<AsItIs<talk::Get>>(of.at()).await;
    let found = talk["messages"].as_array().unwrap().iter().find(|it| it["id"] == letter["id"]).unwrap();
    found["status"].clone()
}

/// Ada is linked to Bob, who opens something to her. Her machine in the barn is not, and he sees nothing of it.
async fn three(host: Person, mut barn: Person, mut guest: Person) -> [Desk; 3] {
    let (mut host, [host_id, guest_id]) = meet(host, &mut guest).await;
    let barn_id = barn.id().await;
    join(&mut host.core, &mut barn.core).await;
    barn.core.set(json!({ "contacts": true })).await;
    let mut ada = Desk::new(host, &host_id, "I count the nails").await;
    let mut barn = Desk::new(barn, &barn_id, "I paint the shed").await;
    let bob = Desk::new(guest, &guest_id, "I buy the paint").await;
    bob.open(&ada, true).await;
    ada.until(|state| state["contacts"][0]["offers"][0]["name"] == "project").await;
    hears_of(&mut barn, &bob).await;
    // It may hear of him before it hears what he opens.
    while barn.core().call::<AsItIs<People>>(barn.at()).await[0]["projects"] != json!(["project"]) {
        barn.person.core.hear::<Updated>(|_| true).await;
    }
    [ada, barn, bob]
}

async fn write_from_the_barn(host: Person, barn: Person, guest: Person) {
    let [ada, mut barn, mut bob] = three(host, barn, guest).await;
    // What he opens to her, her agents in the barn see as those beside her do.
    let people = barn.core().call::<AsItIs<People>>(barn.at()).await;
    assert_eq!((&people[0]["name"], &people[0]["projects"]), (&json!("Bob"), &json!(["project"])), "{people}");
    let to = json!({ "coreId": bob.id, "threadId": bob.thread });
    let read = barn.core().ask::<AsItIs<Read>>(json!({ "threadId": barn.thread, "target": to })).await;
    assert_eq!(read["entries"][0]["text"], "I buy the paint");
    let found = barn.core().ask::<AsItIs<Search>>(json!({ "threadId": barn.thread, "query": "buy paint" })).await;
    assert_eq!((&found["matches"][0]["threadId"], &found["unavailable"]), (&json!(bob.thread), &json!([])));

    // Bob reads that Ada writes, and answers there. Her agent in the barn gets it.
    let sent = send(&barn, &to, "Is there any blue left?").await;
    let heard = bob.hears("Is there any blue left?").await;
    assert!(heard.contains("CONTACT") && heard.contains("Ada") && !heard.contains("Barn"), "{heard}");
    let sent = barn.became(&sent).await;
    assert_eq!((&sent["status"], &sent["contact"]["name"]), (&json!("delivered"), &json!("Bob")));
    let back = sender(&bob, "Is there any blue left?").await;
    assert_eq!(back["coreId"], json!(ada.id));
    assert!(back["threadId"].as_str().unwrap().starts_with("cmb_"), "{back}");
    assert_eq!(list(&bob).await["agents"], json!([]), "he still sees nobody there");
    let sent = send(&bob, &back, "Two pots").await;
    let heard = barn.hears("Two pots").await;
    assert!(heard.contains("CONTACT") && heard.contains("Bob"), "{heard}");
    assert_eq!(bob.became(&sent).await["status"], "delivered");
    assert_eq!(sender(&barn, "Two pots").await, to);

    // What he writes while the barn is dark waits.
    let mut late = Value::Null;
    barn.person = barn.person.away(async { late = send(&bob, &back, "And a brush").await }).await;
    barn.hears("And a brush").await;
    assert_eq!(bob.became(&late).await["status"], "delivered");
    // The next letter comes from where the first did.
    let sent = send(&barn, &to, "Keep them for me").await;
    bob.hears("Keep them for me").await;
    assert_eq!(barn.became(&sent).await["status"], "delivered");
    assert_eq!(sender(&bob, "Keep them for me").await, back);

    // Once Ada has no such contact any more, the barn has none either.
    ada.core().ask::<AsItIs<Remove>>(json!({ "coreId": bob.id })).await;
    while barn.core().call::<AsItIs<People>>(barn.at()).await != json!([]) {
        barn.person.core.hear::<Updated>(|_| true).await;
    }
    let left = list(&barn).await;
    assert!(left["agents"].as_array().unwrap().iter().all(|one| one["coreId"] != json!(bob.id)), "{left}");
}

#[tokio::test]
async fn an_agent_writes_to_a_contact_of_another_machine() {
    write_from_the_barn(Person::new("Ada").await, Person::new("Barn").await, Person::new("Bob").await).await;
}

#[tokio::test]
async fn one_writes_through_a_boite_of_before() {
    let Some(ada) = Person::shipped("Ada").await else { return };
    write_from_the_barn(ada, Person::new("Barn").await, Person::new("Bob").await).await;
}

#[tokio::test]
async fn one_of_a_boite_of_before_writes_through_this_one() {
    let Some(barn) = Person::shipped("Barn").await else { return };
    write_from_the_barn(Person::new("Ada").await, barn, Person::new("Bob").await).await;
}

#[tokio::test]
async fn one_writes_to_a_boite_of_before() {
    let Some(bob) = Person::shipped("Bob").await else { return };
    write_from_the_barn(Person::new("Ada").await, Person::new("Barn").await, bob).await;
}

/// Ada changes while an answer of Bob waits at her machine.
#[tokio::test]
async fn an_answer_that_waits_is_there_after_the_change() {
    let Some(ada) = Person::shipped("Ada").await else { return };
    let [mut ada, mut barn, mut bob] = three(ada, Person::new("Barn").await, Person::new("Bob").await).await;
    let to = json!({ "coreId": bob.id, "threadId": bob.thread });
    send(&barn, &to, "Is there any blue left?").await;
    bob.hears("Is there any blue left?").await;
    let back = sender(&bob, "Is there any blue left?").await;

    barn.core().set(json!({ "contacts": false })).await;
    let sent = send(&bob, &back, "Two pots").await;
    bob.core().subscribe(bob.thread).await;
    while standing(&bob, &sent).await != "received" {
        bob.person.core.hear::<talk::Changed>(|_| true).await;
    }
    ada.person = ada.person.renewed().await;
    let url = ada.core().url.clone();
    bob.core().ask::<AsItIs<Update>>(json!({ "coreId": ada.id, "url": url })).await;
    barn.core().set(json!({ "contacts": true })).await;
    barn.hears("Two pots").await;
    assert_eq!(bob.became(&sent).await["status"], "delivered");
    // The mailbox is the one it was.
    let sent = send(&barn, &to, "I take both").await;
    bob.hears("I take both").await;
    assert_eq!(barn.became(&sent).await["status"], "delivered");
    assert_eq!(sender(&bob, "I take both").await, back);
}
