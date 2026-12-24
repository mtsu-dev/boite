//! A contact that only one machine of a group is linked to: the agents of the others ask it by that one, once their
//! owner named the machine that has the mochis.

use super::{
    Person,
    letters::Desk,
    machines::{desk, enter, home},
    moves::link,
    network::NAMED,
    operator::{Side, operated, pending},
    parted::finds,
    relay,
};
use crate::{core::holds, group::AsItIs};
use api::{
    contacts::{CancelRequest, CutOffAccess, Decide},
    threads::TrustContactHistory,
};
use serde_json::{Value, json};

/// Ada, whom Bob alone is linked to, and Loft, which has the Operator of the group and which Ada does not reach: she
/// stays with Bob.
async fn three(mut ada: Person, bob: Person, loft: Person) -> (Side, Desk, Side) {
    let bob = link(bob, &mut ada).await;
    let [ada_id, bob_id] = [ada.id().await, bob.id().await];
    let ada = Side::new(ada, &ada_id, "I paint the shed").await;
    let mut bob = Desk::new(bob, &bob_id, "I buy the paint").await;
    let mut loft = Side::over(desk(loft, "I mix the paint").await).await;
    enter(&mut loft.person, &mut bob.person).await;
    home(&loft.id.clone(), &mut [&mut loft.desk.person, &mut bob.person]).await;
    let is_told = |one: &Value| {
        let able = &one["capabilities"]["contactsBot"];
        (&one["coreId"], &one["heldBy"], able) == (&json!(ada_id), &json!(bob_id), &json!(1))
    };
    loft.until(|state| state["contacts"].as_array().unwrap().iter().any(is_told)).await;
    (ada, bob, loft)
}

fn id(request: &Value) -> &str {
    request["id"].as_str().unwrap()
}

fn ended(id: &Value, status: &str) -> impl Fn(&Value) -> bool {
    move |one| one["id"] == *id && one["status"] == status
}

async fn ask_by_the_machine_that_is_linked(ada: Person, bob: Person, loft: Person) {
    let is_of_today = loft.is_shipped;
    let (mut ada, mut bob, mut loft) = three(ada, bob, loft).await;
    holds(&loft.settles(&["contacts"]).await, &[&format!("Ada [{}]", ada.id), "linked through Bob"]);

    // The contact reads who asks as somebody on the machine that it is linked to.
    loft.agent(&["threads ask --contact Ada Lend me a brush"]).await;
    let theirs = ada.request(pending("in")).await;
    let from = &theirs["from"];
    assert_eq!((&from["coreId"], &from["machine"]), (&json!(bob.id), &json!("Home")));
    assert_eq!(from["threadId"], json!(format!("{}~{}", loft.thread, &loft.id[..16])));
    let yes = json!({ "id": theirs["id"], "accept": true, "threadId": ada.thread });
    ada.core().ask::<AsItIs<Decide>>(yes).await;
    let made = loft.request(|one| one["status"] == "accepted").await;
    assert_eq!(made["relation"]["remote"]["threadId"], json!(ada.thread));
    let there = format!("Ada/{}", ada.thread);
    loft.hears(&format!("boite send {there}")).await;

    // They write to each other by it. A Boite that did not change yet finds nobody there by the name that it told.
    loft.core().call::<TrustContactHistory>(loft.at()).await;
    let there = if is_of_today { format!("{}/{}", ada.id, ada.thread) } else { there };
    holds(&loft.agent(&[&format!("send {there} The wide one, please")]).await, &["Delivery is not consent"]);
    ada.hears("The wide one, please").await;

    // What nobody wants any more, nobody has to answer.
    loft.agent(&["threads ask --contact Ada --new Paint my door"]).await;
    let theirs = ada.request(pending("in")).await;
    let own = loft.request(pending("out")).await;
    assert_eq!((&theirs["text"], &own["contact"]), (&json!("Paint my door"), &json!("Ada")));
    loft.core().ask::<AsItIs<CancelRequest>>(json!({ "id": own["id"] })).await;
    ada.request(ended(&theirs["id"], "cancelled")).await;
    bob.request(ended(&own["id"], "cancelled")).await;

    // An agent of that machine asks nobody in particular. The Operator sends it to the contact, by the machine it is on.
    bob.agent(&["threads ask Who has a ladder?"]).await;
    let asked = bob.request(pending("out")).await;
    loft.woken(&format!("Request {}: thread", id(&asked))).await;
    loft.settles(&[&format!("contacts forward {} Ada", id(&asked))]).await;
    let theirs = ada.request(pending("in")).await;
    assert_eq!((&theirs["from"]["threadId"], &theirs["text"]), (&json!(bob.thread), &json!("Who has a ladder?")));
    ada.settles(&[&format!("contacts refuse {} It is broken", id(&theirs))]).await;
    bob.hears("It is broken").await;
    loft.request(ended(&asked["id"], "refused")).await;
}

#[tokio::test]
async fn a_contact_is_asked_by_the_machine_that_is_linked_to_it() {
    let (ada, bob) = (Person::new("Ada").await, Person::new("Bob").await);
    let loft = Person::with("Loft", NAMED, vec![]).await;
    ask_by_the_machine_that_is_linked(ada, bob, loft).await;
}

#[tokio::test]
async fn a_contact_is_asked_by_a_machine_that_did_not_change_yet() {
    let Some(bob) = Person::shipped("Bob").await else { return };
    let loft = Person::with("Loft", NAMED, vec![]).await;
    ask_by_the_machine_that_is_linked(Person::new("Ada").await, bob, loft).await;
}

#[tokio::test]
async fn a_contact_is_asked_for_a_machine_that_did_not_change_yet() {
    let Some(loft) = Person::shipped_with("Loft", NAMED).await else { return };
    ask_by_the_machine_that_is_linked(Person::new("Ada").await, Person::new("Bob").await, loft).await;
}

/// What is asked while that machine is off waits for it, and is over when it goes for good.
#[tokio::test]
async fn what_a_machine_is_to_ask_waits_for_it() {
    let loft = Person::with("Loft", NAMED, vec![]).await;
    let (mut ada, bob, mut loft) = three(Person::new("Ada").await, Person::new("Bob").await, loft).await;
    let Desk { person, id: bob_id, thread, project } = bob;
    let meanwhile = async {
        loft.agent(&["threads ask --contact Ada Lend me a brush"]).await;
        let asked = loft.request(pending("out")).await;
        assert_eq!((&asked["contact"], &asked["stage"]), (&json!("Ada"), &Value::Null));
    };
    let bob = Desk { person: person.away(meanwhile).await, id: bob_id, thread, project };
    finds(&ada, &bob).await;
    assert_eq!(ada.request(pending("in")).await["text"], "Lend me a brush");

    let gone = async {
        loft.agent(&["threads ask --contact Ada --new Paint my door"]).await;
        let asked = json!({ "coreId": bob.id });
        loft.core().ask::<AsItIs<api::group::Remove>>(asked).await;
        let over = loft.request(|one| one["text"] == "Paint my door" && one["status"] == "refused").await;
        assert_eq!(over["reason"], "Not delivered: the machine that held Ada left the group");
        loft.hears("was not sent: Not delivered: the machine that held Ada left the group").await;
    };
    bob.person.away(gone).await;
}

/// Its Operator closes a project of any machine of the group, by the name that they all show.
#[tokio::test]
async fn an_operator_closes_what_another_machine_opened() {
    let (mut ada, mut bob) = operated(Person::new("Ada").await, Person::new("Bob").await).await;
    let mut barn = desk(Person::new("Barn").await, "I count the nails").await;
    enter(&mut ada.desk.person, &mut barn.person).await;
    ada.open(&bob, false).await;
    relay::open(&ada, &barn, &bob, false).await;
    bob.until(|state| state["contacts"][0]["offers"].as_array().unwrap().len() == 2).await;
    let asked = json!({ "threadId": ada.operator, "contact": "Bob", "project": "PROJECT", "reason": "It is over" });
    let done = ada.core().ask::<CutOffAccess>(asked).await;
    assert_eq!((done.relations, done.projects), (0, 2));
    bob.until(|state| state["contacts"][0]["offers"] == json!([])).await;
    ada.until(|state| state["contacts"][0]["grants"] == json!([])).await;
}
