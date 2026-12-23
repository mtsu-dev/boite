//! The contacts of somebody who has several machines: which of them has the Operator, and what the agents of the others
//! ask through it.

use super::{
    Person,
    letters::Desk,
    operator::{Side, operated, pending},
};
use crate::{
    core::{Core, holds},
    group::AsItIs,
    mochis::until,
};
use api::{
    Empty, Problem,
    contacts::{CancelRequest, Decide},
    group::{self, SetBotsHome},
    mochis::{Changed, Ensure, Get, PassStatus, Profile, Save, Snapshot, Standing, Status},
    questions::Asked,
    threads::TrustContactHistory,
};
use serde_json::{Value, json};

/// The group of a machine, once it is so.
pub async fn grouped(core: &mut Core, is_so: impl Fn(&Value) -> bool) -> Value {
    loop {
        let group = core.call::<AsItIs<group::Get>>(Empty {}).await;
        if is_so(&group) {
            return group;
        }
        core.hear::<group::Updated>(|_| true).await;
    }
}

/// How many machines a group has.
fn count(group: &Value) -> usize {
    group["cores"].as_array().map_or(0, Vec::len)
}

/// Puts a machine in the group of another, which has one from then on.
pub async fn enter(host: &mut Person, guest: &mut Person) {
    if host.core.call::<AsItIs<group::Get>>(Empty {}).await.is_null() {
        host.core.ask::<AsItIs<group::Create>>(json!({ "name": "Home" })).await;
    }
    let invite = host.core.call::<AsItIs<group::Invite>>(Empty {}).await["invite"].clone();
    let all = count(&guest.core.ask::<AsItIs<group::Join>>(json!({ "invite": invite })).await);
    grouped(&mut host.core, |group| count(group) == all).await;
}

/// Their owner names the machine that has the mochis. All of them know it then.
pub async fn home(id: &str, machines: &mut [&mut Person]) {
    let first = machines.first_mut().unwrap();
    first.core.ask::<AsItIs<SetBotsHome>>(json!({ "coreId": id })).await;
    for machine in machines {
        grouped(&mut machine.core, |group| group["botsHome"] == json!(id)).await;
    }
}

/// Somebody's machine, with contacts.
pub async fn desk(person: Person, about: &str) -> Desk {
    person.core.set(json!({ "contacts": true })).await;
    let id = person.id().await;
    Desk::new(person, &id, about).await
}

/// Two machines of a group, each with an Operator that its owner made there.
async fn two(near: Person, far: Person) -> (Side, Side) {
    let mut near = Side::over(desk(near, "I paint the shed").await).await;
    let mut far = Side::over(desk(far, "I buy the paint").await).await;
    enter(&mut near.person, &mut far.person).await;
    (near, far)
}

pub async fn has_none(desk: &mut Desk) {
    desk.until(|state| state["bot"].is_null()).await;
}

/// The owner puts the Operator of a machine away, as its menu does.
pub async fn put_away(side: &Side) -> Result<Profile, Problem> {
    let known = side.core().ask::<Get>(json!({})).await;
    let own = known.profiles.into_iter().find(|profile| profile.builtin.is_some()).unwrap();
    let mut value = json!(own);
    let fields = value.as_object_mut().unwrap();
    fields.retain(|key, _| !["id", "revision", "createdAt", "updatedAt", "builtin"].contains(&key.as_str()));
    fields.insert("status".into(), json!("archived"));
    let asked = json!({ "id": own.id, "expectedRevision": own.revision, "value": value });
    side.core().attempt::<Save>(asked).await
}

async fn stays_away(side: &Side, there: &str) {
    let why = side.core().refused::<Ensure>(json!({ "kind": "contacts" })).await.message;
    let expected =
        format!("agents.builtin.ensure: {there} runs the group's Contacts mochi; the copy here stays archived");
    assert_eq!(why, expected);
}

/// The Operator of a machine goes to the one that its owner names, and the agents of both ask it there.
async fn goes_home(near: Person, far: Person) {
    let near = desk(near, "I paint the shed").await;
    let (mut near, mut far) = (Side::over(near).await, desk(far, "I buy the paint").await);
    enter(&mut near.person, &mut far.person).await;
    let own = near.state().await["bot"]["agentId"].clone();
    // A Boite that did not change yet leaves one that is at work where it is, or whose memory is.
    let first = near.operator;
    near.rests(first).await;
    let is_kept = |status: &Status| status.memory.as_ref().is_some_and(|last| last.status != PassStatus::Running);
    until(&mut near.person.core, |shown| shown.status.iter().any(is_kept)).await;
    home(&far.id.clone(), &mut [&mut near.desk.person, &mut far.person]).await;
    // Nor does it say of its contacts that one left.
    let is_gone = |shown: &Snapshot| shown.profiles.iter().all(|one| one.own.status == Standing::Archived);
    until(&mut near.person.core, is_gone).await;
    has_none(&mut near).await;
    let there = far.until(|state| state["bot"]["agentId"] == own).await["bot"]["threadId"].clone();
    let operator = there.as_str().unwrap().parse().unwrap();
    far.core().subscribe(operator).await;

    let told = near.agent(&["threads ask Who knows which blue it is?"]).await;
    holds(&told, &[": pending"]);
    let asked = near.request(|one| one["stage"] == "bot").await;
    let id = asked["id"].as_str().unwrap();
    let mut far = Side { desk: far, operator };
    holds(&far.woken(&format!("Request {id}: thread")).await, &[", on Den) wants thread"]);
}

#[tokio::test]
async fn an_operator_goes_to_the_machine_that_is_named() {
    goes_home(Person::new("Den").await, Person::new("Loft").await).await;
}

#[tokio::test]
async fn an_operator_goes_to_a_machine_that_did_not_change_yet() {
    let Some(shipped) = Person::shipped("Loft").await else { return };
    goes_home(Person::new("Den").await, shipped).await;
}

#[tokio::test]
async fn an_operator_comes_from_a_machine_that_did_not_change_yet() {
    let Some(shipped) = Person::shipped("Den").await else { return };
    goes_home(shipped, Person::new("Loft").await).await;
}

/// The one of a machine that is named has the group for itself. That of the other goes once it is at rest.
async fn makes_way(near: Person, far: Person) {
    let (mut near, mut far) = two(near, far).await;
    let operator = near.operator;
    let busy = near.begins(operator, "/ask Which blue is it?").await;
    let which = near.person.core.hear::<Asked>(|_| true).await.0;
    home(&far.id.clone(), &mut [&mut near.desk.person, &mut far.desk.person]).await;
    let why = put_away(&far).await.unwrap_err().message;
    let expected =
        "agents.profile.save: Operator is the group's Contacts mochi on its Mochis machine; pause or reset it";
    assert_eq!(why, expected);
    assert_eq!(near.state().await["bot"]["threadId"], json!(operator));

    near.person.core.reply(&which, "The wide one").await;
    near.person.core.done(busy).await;
    has_none(&mut near).await;
    assert!(near.core().row(operator).await.archived);
    assert_eq!(far.state().await["bot"]["threadId"], json!(far.operator));
    stays_away(&near, "Loft").await;
}

#[tokio::test]
async fn an_operator_makes_way_for_that_of_the_machine_that_is_named() {
    makes_way(Person::new("Den").await, Person::new("Loft").await).await;
}

#[tokio::test]
async fn an_operator_makes_way_for_that_of_a_boite_that_did_not_change_yet() {
    let Some(shipped) = Person::shipped("Loft").await else { return };
    makes_way(Person::new("Den").await, shipped).await;
}

/// Where their owner named no machine, one may go as long as another has one: never the last.
#[tokio::test]
async fn the_last_operator_of_a_group_stays() {
    let (near, far) = two(Person::new("Den").await, Person::new("Loft").await).await;
    let (mut gone, stays) = match tokio::join!(put_away(&near), put_away(&far)) {
        (Ok(_), Ok(_)) => panic!("both went"),
        (Err(_), Ok(_)) => (far, near),
        (Ok(_), Err(_)) => (near, far),
        (Err(_), Err(_)) => {
            put_away(&near).await.unwrap();
            (near, far)
        }
    };
    has_none(&mut gone).await;
    let there = stays.state().await["self"]["machine"].clone();
    stays_away(&gone, there.as_str().unwrap()).await;
    let why = put_away(&stays).await.unwrap_err().message;
    let expected = "agents.profile.save: Operator is the group's Contacts mochi: no other machine of the group that \
                    answers runs one; pause or reset it";
    assert_eq!(why, expected);
    let told = gone.agent(&["threads ask Who knows which blue it is?"]).await;
    holds(&told, &["open Contacts in the app: opening it the first time creates the Contacts mochi"]);

    // Out of the group, it has its own again.
    gone.core().call::<AsItIs<group::Leave>>(Empty {}).await;
    gone.core().ask::<AsItIs<Ensure>>(json!({ "kind": "contacts" })).await;
    assert_eq!(gone.state().await["bot"]["threadId"], json!(gone.operator));
}

/// The machine that would send its Operator leaves first: the one that waits for it makes its own.
#[tokio::test]
async fn a_machine_whose_operator_never_came_makes_one() {
    let mut near = Side::over(desk(Person::new("Den").await, "I paint the shed").await).await;
    let mut far = desk(Person::new("Loft").await, "I buy the paint").await;
    enter(&mut near.person, &mut far.person).await;
    let operator = near.operator;
    near.begins(operator, "/ask Which blue is it?").await;
    near.person.core.hear::<Asked>(|_| true).await;
    home(&far.id.clone(), &mut [&mut near.desk.person, &mut far.person]).await;
    while near.core().ask::<Get>(json!({})).await.status.iter().all(|one| one.leaving.is_none()) {
        near.person.core.hear::<Changed>(|_| true).await;
    }
    near.core().call::<AsItIs<group::Leave>>(Empty {}).await;
    let made = far.until(|state| !state["bot"].is_null()).await["bot"].clone();
    assert_ne!(made["agentId"], near.state().await["bot"]["agentId"]);
}

#[tokio::test]
async fn an_agent_asks_a_contact_through_the_machine_that_has_the_operator() {
    let (mut ada, mut bob) = operated(Person::new("Ada").await, Person::new("Bob").await).await;
    let mut den = desk(Person::new("Den").await, "I mix the paint").await;
    enter(&mut bob.person, &mut den.person).await;
    home(&bob.id.clone(), &mut [&mut bob.desk.person, &mut den.person]).await;

    // The contact sees one Boite, and hears nothing of the machine behind it.
    den.agent(&["threads ask Who knows which blue it is?"]).await;
    let id = den.request(|one| one["stage"] == "bot").await["id"].as_str().unwrap().to_string();
    holds(&bob.woken(&format!("Request {id}: thread")).await, &[", on Den) wants thread"]);
    bob.settles(&[&format!("contacts forward {id} Ada")]).await;
    den.request(|one| one["contact"] == "Ada" && one["stage"].is_null()).await;
    let asked = ada.request(pending("in")).await;
    let from = &asked["from"];
    assert_eq!((&from["coreId"], &from["machine"]), (&json!(bob.id), &json!("Home")));
    assert_eq!(from["threadId"], json!(format!("{}~{}", den.thread, &den.id[..16])));
    ada.settles(&[&format!("contacts refuse {} There is none", asked["id"].as_str().unwrap())]).await;
    let refused = |one: &Value| one["id"] == json!(id) && one["status"] == "refused";
    bob.request(refused).await;
    den.request(refused).await;
    holds(&den.hears("There is none").await, &["Ada's Operator refused your request"]);

    // One that names its contact goes there at once. Taken back, it is so everywhere. Its agent may do that once their
    // owner said that what it read is fine.
    den.core().call::<TrustContactHistory>(den.at()).await;
    den.agent(&["threads ask --contact Ada Lend me a brush"]).await;
    let theirs = ada.request(pending("in")).await;
    let own = den.request(pending("out")).await;
    assert_eq!((&theirs["text"], &own["contact"]), (&json!("Lend me a brush"), &json!("Ada")));
    den.core().ask::<AsItIs<CancelRequest>>(json!({ "id": own["id"] })).await;
    let cancelled = |id: Value| move |one: &Value| one["id"] == id && one["status"] == "cancelled";
    ada.request(cancelled(theirs["id"].clone())).await;
    bob.request(cancelled(own["id"].clone())).await;

    // Whoever is in touch may write at once.
    den.agent(&["threads ask --contact Ada Lend me a ladder"]).await;
    let theirs = ada.request(pending("in")).await;
    let yes = json!({ "id": theirs["id"], "accept": true, "threadId": ada.thread });
    ada.core().ask::<AsItIs<Decide>>(yes).await;
    let there = format!("send Ada/{}", ada.thread);
    den.hears(&format!("boite {there}")).await;
    holds(&den.agent(&[&format!("{there} The tall one")]).await, &["Delivery is not consent"]);
    ada.hears("The tall one").await;

    // What is asked while that machine is off waits for it.
    let Side { desk: Desk { person, id, thread, project }, operator } = bob;
    let meanwhile = async {
        den.agent(&["threads ask Who has a ladder?"]).await;
        assert_eq!(den.request(pending("out")).await["stage"], "host");
    };
    let person = person.away(meanwhile).await;
    person.core.subscribe(operator).await;
    let mut bob = Side { desk: Desk { person, id, thread, project }, operator };
    holds(&bob.woken("Who has a ladder?").await, &[", on Den) wants thread"]);
    den.request(|one| one["stage"] == "bot").await;
}

/// What a machine asked waits for the Operator of the one that is named, whichever that is by then.
#[tokio::test]
async fn what_waits_goes_to_the_machine_that_is_named_now() {
    let (mut near, mut far) = two(Person::new("Den").await, Person::new("Loft").await).await;
    let mut third = desk(Person::new("Shed").await, "I mix the paint").await;
    enter(&mut near.person, &mut third.person).await;
    let operator = far.operator;
    far.begins(operator, "/ask Which blue is it?").await;
    let which = far.person.core.hear::<Asked>(|_| true).await.0;
    let (first, second) = (near.id.clone(), far.id.clone());
    home(&first, &mut [&mut near.desk.person, &mut far.desk.person, &mut third.person]).await;
    third.agent(&["threads ask Who knows which blue it is?"]).await;
    let asked = third.request(|one| one["stage"] == "bot").await;
    let is_it = |one: &Value| one["id"] == asked["id"] && one["from"]["coreId"] == json!(third.id);
    near.request(is_it).await;

    home(&second, &mut [&mut near.desk.person, &mut far.desk.person, &mut third.person]).await;
    has_none(&mut near).await;
    assert_eq!(near.state().await["requests"], json!([]));
    far.request(is_it).await;
    far.person.core.reply(&which, "The wide one").await;
    let told = format!("Request {}: thread", asked["id"].as_str().unwrap());
    holds(&far.woken(&told).await, &[", on Shed) wants thread"]);
}
