//! Ada has two machines, and chooses one of them for her mochis. Whoever was linked to the other is linked to that one
//! from then on, and goes on with the agents of both. Whoever moves also runs the Boite of before.

use super::{Person, letters::Desk, network::NAMED, relay::send, said, write};
use crate::{
    core::soon,
    group::{AsItIs, join},
};
use api::{
    contacts::Join,
    group::{HomeParams, SetBotsHome},
    talk::Get,
};
use serde_json::{Value, json};
use std::fs;

/// The first one invites the second.
pub async fn link(host: Person, guest: &mut Person) -> Person {
    for person in [&host, guest] {
        person.core.set(json!({ "contacts": true })).await;
    }
    let (host_id, guest_id) = (host.id().await, guest.id().await);
    let (mut host, link) = host.invite().await;
    guest.core.ask::<AsItIs<Join>>(json!({ "link": link })).await;
    guest.linked(&host_id).await;
    host.linked(&guest_id).await;
    host
}

/// Whether they have this one contact, and it is there.
fn is_home(state: &Value, of: &str) -> bool {
    let contacts = state["contacts"].as_array().unwrap();
    contacts.len() == 1 && contacts[0]["coreId"] == *of && contacts[0]["link"] == "connected"
}

/// Bob either called Ada, or was called.
async fn go_home(mut ada: Person, mut barn: Person, mut bob: Person, is_called: bool) -> [Desk; 3] {
    if is_called {
        bob = link(bob, &mut ada).await;
    } else {
        ada = link(ada, &mut bob).await;
    }
    let [ada_id, barn_id, bob_id] = [ada.id().await, barn.id().await, bob.id().await];
    join(&mut ada.core, &mut barn.core).await;
    barn.core.set(json!({ "contacts": true })).await;
    let mut ada = Desk::new(ada, &ada_id, "I count the nails").await;
    let mut barn = Desk::new(barn, &barn_id, "I paint the shed").await;
    let mut bob = Desk::new(bob, &bob_id, "I buy the paint").await;
    ada.open(&bob, true).await;
    bob.until(|state| state["contacts"][0]["offers"][0]["name"] == "project").await;
    bob.send(&ada, "Is it dry?").await;
    ada.hears("Is it dry?").await;
    ada.send(&bob, "Not yet").await;
    bob.hears("Not yet").await;
    write((&mut bob.person, &bob_id), (&mut ada.person, &ada_id)).await;

    // The Boite of before says nothing to a machine for half a minute that did not hear of its part yet.
    let first = if ada.person.is_shipped { &barn } else { &ada };
    first.core().call::<SetBotsHome>(HomeParams { core_id: Some(barn_id.clone()) }).await;
    let state = bob.until(|state| is_home(state, &barn_id) && state["contacts"][0]["offers"] != json!([])).await;
    let there = &state["contacts"][0];
    assert_eq!((&there["name"], &there["group"]), (&json!("Home"), &json!("Home")), "it is one Boite");
    let state = barn.until(|state| is_home(state, &bob_id)).await;
    let here = &state["contacts"][0];
    assert_eq!((&here["name"], &here["heldBy"]), (&json!("Bob"), &Value::Null));
    assert_eq!((&here["grants"][0]["machine"], &here["fingerprint"]), (&json!(ada_id), &there["fingerprint"]));
    ada.until(|state| state["contacts"] == json!([])).await;
    // What the two owners wrote is where they go on writing.
    assert_eq!(barn.person.talk(&bob_id).await, [said("in", &bob_id, "delivered")]);
    write((&mut barn.person, &barn_id), (&mut bob.person, &bob_id)).await;

    // The conversations are where they were, under the name of the machine that speaks for both.
    let to = json!({ "coreId": barn_id, "threadId": format!("{}~{}", ada.thread, &ada_id[..16]) });
    let sent = send(&bob, &to, "Is it dry now?").await;
    ada.hears("Is it dry now?").await;
    assert_eq!(bob.became(&sent).await["status"], "delivered");
    let sent = send(&ada, &json!({ "coreId": bob_id, "threadId": bob.thread }), "It is").await;
    bob.hears("It is").await;
    assert_eq!(ada.became(&sent).await["status"], "delivered");
    // They find each other again. Whoever is called has to be where it was.
    if is_called {
        let is_away = async { drop(bob.until(|state| state["contacts"][0]["link"] == "offline").await) };
        barn.person = barn.person.away(is_away).await;
    } else {
        bob.person = bob.person.away(async {}).await;
    }
    bob.until(|state| is_home(state, &barn_id)).await;
    [ada, barn, bob]
}

/// Bob has two contacts, Ada and her barn, which are of no group yet. Each opened a project to him.
async fn know_two(before: &[&str]) -> Option<[Desk; 3]> {
    let [mut ada, mut barn, mut bob] = people(before).await?;
    barn = link(barn, &mut bob).await;
    ada.core.set(json!({ "contacts": true })).await;
    let [ada_id, barn_id, bob_id] = [ada.id().await, barn.id().await, bob.id().await];
    let (host, join_link) = ada.invite().await;
    ada = host;
    bob.core.ask::<AsItIs<Join>>(json!({ "link": join_link })).await;
    bob.linked(&ada_id).await;
    ada.linked(&bob_id).await;
    let ada = Desk::new(ada, &ada_id, "I count the nails").await;
    let barn = Desk::new(barn, &barn_id, "I paint the shed").await;
    let mut bob = Desk::new(bob, &bob_id, "I buy the paint").await;
    ada.open(&bob, true).await;
    barn.open(&bob, true).await;
    bob.until(|state| state["contacts"].as_array().unwrap().iter().all(|one| one["offers"][0]["name"] == "project"))
        .await;
    Some([ada, barn, bob])
}

/// Ada and her barn each had Bob as a contact before they were of one group. The barn takes what is Ada's to what it has.
async fn become_one(before: &[&str]) -> Option<()> {
    let [mut ada, mut barn, mut bob] = know_two(before).await?;
    let [ada_id, barn_id, bob_id] = [&ada, &barn, &bob].map(|desk| desk.id.clone());
    write((&mut ada.person, &ada_id), (&mut bob.person, &bob_id)).await;
    write((&mut bob.person, &bob_id), (&mut barn.person, &barn_id)).await;
    join(&mut ada.person.core, &mut barn.person.core).await;
    let first = if ada.person.is_shipped { &barn } else { &ada };
    first.core().call::<SetBotsHome>(HomeParams { core_id: Some(barn_id.clone()) }).await;

    let has_two = |one: &Value, what: &str| one[what].as_array().is_some_and(|all| all.len() == 2);
    let state = bob.until(|state| is_home(state, &barn_id) && has_two(&state["contacts"][0], "offers")).await;
    assert_eq!(state["contacts"][0]["group"], "Home");
    let state = barn.until(|state| is_home(state, &bob_id) && has_two(&state["contacts"][0], "grants")).await;
    let grants = state["contacts"][0]["grants"].as_array().unwrap();
    assert_eq!(grants.iter().filter(|grant| grant["machine"] == *ada_id).count(), 1);
    ada.until(|state| state["contacts"] == json!([])).await;
    let all = [said("in", &bob_id, "delivered"), said("out", &ada_id, "delivered")];
    assert_eq!(barn.person.talk(&bob_id).await, all);
    write((&mut barn.person, &barn_id), (&mut bob.person, &bob_id)).await;

    let there = json!({ "coreId": barn_id, "threadId": format!("{}~{}", ada.thread, &ada_id[..16]) });
    let sent = send(&bob, &there, "Is it dry now?").await;
    ada.hears("Is it dry now?").await;
    assert_eq!(bob.became(&sent).await["status"], "delivered");
    bob.send(&barn, "And the door?").await;
    barn.hears("And the door?").await;
    Some(())
}

#[tokio::test]
async fn one_whom_both_had_is_one() {
    become_one(&[]).await.unwrap();
}

#[tokio::test]
async fn one_of_before_whom_both_had_is_one() {
    become_one(&["Bob"]).await;
}

#[tokio::test]
async fn one_whom_a_machine_of_before_had_too_is_one() {
    become_one(&["Ada"]).await;
}

/// Ada began to hand Bob over, and Bob takes the two for one only later. What Bob writes to the barn meanwhile waits
/// there, and comes once.
#[tokio::test]
async fn what_one_says_before_the_two_are_one_waits() {
    let [mut ada, mut barn, mut bob] = know_two(&[]).await.unwrap();
    join(&mut ada.person.core, &mut barn.person.core).await;
    let since = [ada.state().await, barn.state().await].map(|state| state["contacts"][0]["addedAt"].clone());
    let waiting = json!({ "since": api::Time::now(), "answer": [], "cancel": [], "close": [] });
    let begun = json!([{ "coreId": bob.id, "from": ada.id, "admission": since[0], "mergedInto": since[1],
        "mergeId": "begun", "waiting": waiting }]);
    let keep = "INSERT INTO documents (id, data) VALUES ('contacts:handed', ?1)";
    barn.person.folder.journal().execute(keep, [begun.to_string()]).unwrap();

    let early = bob.send(&barn, "Is the shed dry?").await;
    bob.send(&ada, "Is the nail in?").await;
    ada.hears("Is the nail in?").await;
    let letters = async |barn: &Desk| barn.core().call::<AsItIs<Get>>(barn.at()).await["messages"].clone();
    assert_eq!(letters(&barn).await, json!([]), "the barn does not know yet what Bob speaks of");

    barn.core().call::<SetBotsHome>(HomeParams { core_id: Some(barn.id.clone()) }).await;
    barn.hears("Is the shed dry?").await;
    assert_eq!(bob.became(&early).await["status"], "delivered");
    ada.until(|state| state["contacts"] == json!([])).await;
    let came = letters(&barn).await;
    assert_eq!((came.as_array().unwrap().len(), &came[0]["text"]), (1, &json!("Is the shed dry?")));
}

/// The barn stopped right after it called Bob, who follows it since. Ada is gone, so nobody tells the barn of him again.
#[tokio::test]
async fn one_who_was_called_as_the_machine_stopped_is_called_again() {
    let [ada, mut barn, mut bob] = go_with(&[], true).await.unwrap();
    let [ada_id, barn_id, bob_id] = [&ada, &barn, &bob].map(|desk| desk.id.clone());
    drop(ada);
    let journal = barn.person.folder.data().join("boite.db");
    let forget = async {
        let journal = rusqlite::Connection::open(journal).unwrap();
        let kept = "SELECT data FROM documents WHERE id = 'contacts'";
        let kept: Value =
            serde_json::from_str(&journal.query_row(kept, [], |row| row.get::<_, String>(0)).unwrap()).unwrap();
        let called = json!([{ "from": ada_id, "at": 0, "contact": kept[0], "requests": [], "url": kept[0]["url"],
            "dialed": true }]);
        let keep = "INSERT OR REPLACE INTO documents (id, data) VALUES ('contacts', '[]'), ('contacts:handed', '[]'),
            ('contacts:incoming', ?1)";
        journal.execute(keep, [called.to_string()]).unwrap();
    };
    barn.person = barn.person.away(forget).await;
    barn.until(|state| is_home(state, &bob_id)).await;
    barn.person.say(&bob_id, "again").await;
    bob.person.until(&barn_id, |one| one["latest"]["text"] == "I say again").await;
}

/// Bob is where the barn cannot be reached. He stays with Ada, and nothing changes for the two.
#[tokio::test]
async fn one_who_does_not_reach_the_other_machine_stays() {
    let (mut ada, mut bob) = (Person::new("Ada").await, Person::new("Bob").await);
    let mut barn = Person::with("Barn", NAMED, vec![]).await;
    ada = link(ada, &mut bob).await;
    let [ada_id, barn_id, bob_id] = [ada.id().await, barn.id().await, bob.id().await];
    join(&mut ada.core, &mut barn.core).await;
    barn.core.set(json!({ "contacts": true })).await;
    barn.core.call::<SetBotsHome>(HomeParams { core_id: Some(barn_id) }).await;
    let journal = ada.folder.data().join("logs");
    let is_said = async || {
        let files = fs::read_dir(&journal).into_iter().flatten().flatten();
        files.filter_map(|file| fs::read_to_string(file.path()).ok()).any(|log| log.contains("for now: unreachable"))
    };
    soon("Bob was to go to the barn", is_said).await;
    write((&mut ada, &ada_id), (&mut bob, &bob_id)).await;
    write((&mut bob, &bob_id), (&mut ada, &ada_id)).await;
}

/// Whoever is named runs the Boite of before.
pub async fn people(before: &[&str]) -> Option<[Person; 3]> {
    let mut people = vec![];
    for name in ["Ada", "Barn", "Bob"] {
        let person = if before.contains(&name) { Person::shipped(name).await } else { Some(Person::new(name).await) };
        people.push(person?);
    }
    people.try_into().ok()
}

async fn go_with(before: &[&str], is_called: bool) -> Option<[Desk; 3]> {
    let [ada, barn, bob] = people(before).await?;
    Some(go_home(ada, barn, bob, is_called).await)
}

/// Ada takes her mochis back, and with them whoever went over.
async fn go_and_come_back(is_called: bool) {
    let [mut ada, mut barn, mut bob] = go_with(&[], is_called).await.unwrap();
    let ada_id = ada.id.clone();
    ada.core().call::<SetBotsHome>(HomeParams { core_id: Some(ada_id.clone()) }).await;
    let state = bob.until(|state| is_home(state, &ada_id) && state["contacts"][0]["offers"] != json!([])).await;
    assert_eq!(state["contacts"][0]["name"], "Home");
    let bob_id = bob.id.clone();
    let state = ada.until(|state| is_home(state, &bob_id)).await;
    assert_eq!(state["contacts"][0]["grants"][0]["machine"], Value::Null, "the project is one of hers again");
    barn.until(|state| state["contacts"] == json!([])).await;
    bob.send(&ada, "Was it the shed?").await;
    ada.hears("Was it the shed?").await;
    ada.send(&bob, "It was").await;
    bob.hears("It was").await;
    write((&mut ada.person, &ada_id), (&mut bob.person, &bob_id)).await;
}

#[tokio::test]
async fn one_who_called_goes_over_and_comes_back() {
    go_and_come_back(false).await;
}

#[tokio::test]
async fn one_who_is_called_goes_over_and_comes_back() {
    go_and_come_back(true).await;
}

#[tokio::test]
async fn one_of_before_who_called_goes_over() {
    go_with(&["Bob"], false).await;
}

#[tokio::test]
async fn one_of_before_who_is_called_goes_over() {
    go_with(&["Bob"], true).await;
}

#[tokio::test]
async fn one_comes_over_from_a_machine_of_before() {
    go_with(&["Ada"], false).await;
}

#[tokio::test]
async fn one_who_is_called_comes_over_from_a_machine_of_before() {
    go_with(&["Ada"], true).await;
}
