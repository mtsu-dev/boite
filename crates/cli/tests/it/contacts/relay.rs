//! A contact is linked to one machine of an owner who has two, and works with the agents of the other. Each of the
//! three also runs the Boite of before.

use super::{Person, letters::Desk, meet};
use crate::{
    core::soon,
    group::{AsItIs, join},
};
use api::{
    contacts::{CloseProject, OpenProject},
    shared::Offer,
    talk::{self, ListContacts, Read, Search},
};
use serde_json::{Value, json};

/// The project of another machine is open to somebody.
pub async fn open(ada: &Desk, barn: &Desk, bob: &Desk, reads: bool) -> Value {
    let asked = json!({ "coreId": bob.id, "projectId": barn.project, "readThreads": reads, "machine": barn.id });
    ada.core().ask::<AsItIs<OpenProject>>(asked).await
}

pub async fn send(from: &Desk, to: &Value, text: &str) -> Value {
    let asked = json!({ "threadId": from.thread, "to": to, "text": text, "replyTo": null, "requestId": text });
    from.core().ask::<AsItIs<talk::Send>>(asked).await
}

pub async fn list(of: &Desk) -> Value {
    of.core().ask::<AsItIs<ListContacts>>(json!({ "threadId": of.thread })).await
}

/// What is known of the contacts of one that has none itself.
pub async fn hears_of(barn: &mut Desk, bob: &Desk) {
    let to = json!({ "coreId": bob.id, "threadId": bob.thread });
    loop {
        let found = list(barn).await;
        if found["agents"].as_array().unwrap().iter().any(|one| one["coreId"] == to["coreId"]) {
            return;
        }
        barn.person.core.hear::<api::contacts::Updated>(|_| true).await;
    }
}

/// Ada is linked to Bob, and has another machine in the barn.
pub async fn three(host: Person, mut barn: Person, mut guest: Person) -> [Desk; 3] {
    let (mut host, [host_id, guest_id]) = meet(host, &mut guest).await;
    let barn_id = barn.id().await;
    join(&mut host.core, &mut barn.core).await;
    barn.core.set(json!({ "contacts": true })).await;
    let ada = Desk::new(host, &host_id, "I count the nails").await;
    let barn = Desk::new(barn, &barn_id, "I paint the shed").await;
    let bob = Desk::new(guest, &guest_id, "I buy the paint").await;
    [ada, barn, bob]
}

async fn work_from_the_barn(host: Person, barn: Person, guest: Person) {
    let [mut ada, mut barn, mut bob] = three(host, barn, guest).await;
    let (host_id, barn_id) = (ada.id.clone(), barn.id.clone());

    // Ada opens it from the machine that is linked, which asks the other for its name.
    let nowhere = json!({ "coreId": bob.id, "projectId": barn.project, "machine": "nobody" });
    ada.core().refused::<OpenProject>(nowhere).await;
    let nothing = json!({ "coreId": bob.id, "projectId": ada.project, "machine": barn.id });
    ada.core().refused::<OpenProject>(nothing).await;
    let known = open(&ada, &barn, &bob, false).await;
    let grant = &known["grants"][0];
    assert_eq!((&grant["machine"], &grant["name"]), (&json!(barn.id), &json!("project")));

    // Bob sees who works there, as somebody of the machine that he knows.
    bob.until(|state| state["contacts"][0]["offers"][0]["name"] == "project").await;
    let found = list(&bob).await;
    assert_eq!(found["unavailable"], json!([]));
    let theirs = &found["agents"][0];
    assert_eq!((&theirs["coreId"], &theirs["machine"]), (&json!(host_id), &json!("Ada")));
    let alias = format!("{}~{}", barn.thread, &barn_id[..16]);
    assert_eq!(theirs["threadId"], alias);
    let to = json!({ "coreId": host_id, "threadId": alias });
    let page = json!({ "threadId": bob.thread, "target": to });
    bob.core().refused::<Read>(page.clone()).await;
    open(&ada, &barn, &bob, true).await;
    let read = bob.core().ask::<AsItIs<Read>>(page).await;
    assert_eq!(
        (&read["entries"][0]["text"], &read["contact"]["threadId"]),
        (&json!("I paint the shed"), &json!(alias))
    );
    let words = json!({ "threadId": bob.thread, "query": "paint shed" });
    let found = bob.core().ask::<AsItIs<Search>>(words).await;
    assert_eq!(found["matches"][0]["threadId"], alias);

    // They write to each other, and neither learns more.
    let sent = send(&bob, &to, "Which colour do you need?").await;
    let heard = barn.hears("Which colour do you need?").await;
    assert!(heard.contains("CONTACT") && heard.contains("Bob") && !heard.contains(&host_id), "{heard}");
    assert_eq!(bob.became(&sent).await["status"], "delivered");
    let back = json!({ "coreId": bob.id, "threadId": bob.thread });
    let sent = send(&barn, &back, "The blue one").await;
    let heard = bob.hears("The blue one").await;
    assert!(heard.contains("Ada") && !heard.contains("Barn"), "{heard}");
    let sent = barn.became(&sent).await;
    assert_eq!((&sent["status"], &sent["contact"]["name"]), (&json!("delivered"), &json!("Bob")));

    // What he opens to her is open to the machine in the barn too.
    bob.open(&ada, true).await;
    hears_of(&mut barn, &bob).await;
    let read = barn.core().ask::<AsItIs<Read>>(json!({ "threadId": barn.thread, "target": back })).await;
    assert_eq!(read["entries"][0]["text"], "I buy the paint");

    // What is written while the barn is dark waits, and Bob hears that not all is there.
    let mut late = Value::Null;
    barn.person = barn
        .person
        .away(async {
            let found = list(&bob).await;
            assert_eq!(found["agents"], json!([]));
            assert_eq!(found["unavailable"], json!(["Ada (1 of its machines did not answer)"]));
            late = send(&bob, &to, "Is it dry?").await;
        })
        .await;
    barn.hears("Is it dry?").await;
    assert_eq!(bob.became(&late).await["status"], "delivered");

    // Nothing is left of it once it is closed.
    let closed = json!({ "coreId": bob.id, "projectId": barn.project, "machine": barn.id });
    ada.core().ask::<AsItIs<CloseProject>>(closed).await;
    let sent = send(&bob, &to, "And now?").await;
    assert_eq!(bob.became(&sent).await["status"], "rejected");
    assert_eq!(list(&bob).await["agents"], json!([]));
    ada.until(|state| state["contacts"][0]["grants"] == json!([])).await;
}

#[tokio::test]
async fn a_contact_works_with_the_agents_of_another_machine() {
    work_from_the_barn(Person::new("Ada").await, Person::new("Barn").await, Person::new("Bob").await).await;
}

#[tokio::test]
async fn one_works_with_them_through_a_boite_of_before() {
    let Some(ada) = Person::shipped("Ada").await else { return };
    work_from_the_barn(ada, Person::new("Barn").await, Person::new("Bob").await).await;
}

#[tokio::test]
async fn one_works_with_those_of_a_boite_of_before() {
    let Some(barn) = Person::shipped("Barn").await else { return };
    work_from_the_barn(Person::new("Ada").await, barn, Person::new("Bob").await).await;
}

#[tokio::test]
async fn one_with_a_boite_of_before_works_with_them() {
    let Some(bob) = Person::shipped("Bob").await else { return };
    work_from_the_barn(Person::new("Ada").await, Person::new("Barn").await, bob).await;
}

/// What a finding closed to a contact stays closed when the Boite changes, though the machine that is linked to it still
/// says that it is open, or says it anew. Its owner has to open it on the machine that has it.
#[tokio::test]
async fn what_was_closed_by_a_finding_stays_closed() {
    let Some(mut barn) = Person::shipped("Barn").await else { return };
    let mut guest = Person::new("Bob").await;
    let (mut host, [host_id, guest_id]) = meet(Person::new("Ada").await, &mut guest).await;
    let barn_id = barn.id().await;
    join(&mut host.core, &mut barn.core).await;
    barn.core.set(json!({ "contacts": true })).await;
    let ada = Desk::new(host, &host_id, "I count the nails").await;
    let mut barn = Desk::new(barn, &barn_id, "I paint the shed").await;
    let mut bob = Desk::new(guest, &guest_id, "I buy the paint").await;
    open(&ada, &barn, &bob, false).await;
    bob.until(|state| state["contacts"][0]["offers"][0]["name"] == "project").await;
    assert_eq!(list(&bob).await["agents"].as_array().unwrap().len(), 1);

    let journal = barn.person.folder.data().join("journal.db");
    let key = format!("contact-policy-revoked:{}", json!([bob.id, barn.project]));
    let closed = async {
        let journal = rusqlite::Connection::open(journal).unwrap();
        journal.execute("INSERT INTO settings VALUES (?1, 'true')", [key]).unwrap();
    };
    barn.person = barn.person.away(closed).await.renewed().await;
    let answers = async || list(&bob).await["unavailable"] == json!([]);
    soon("the barn answers", answers).await;
    assert_eq!(list(&bob).await["agents"], json!([]));

    let named = json!({ "coreId": bob.id, "projectId": barn.project, "machine": barn.id });
    ada.core().ask::<AsItIs<CloseProject>>(named).await;
    let copies = "SELECT data FROM documents WHERE id = 'contacts:relayed'";
    let copies = || barn.person.folder.journal().query_row(copies, [], |row| row.get::<_, String>(0)).unwrap();
    soon("the barn hears of it", async || copies() == "[]").await;
    open(&ada, &barn, &bob, false).await;
    soon("the barn hears that it is open", async || copies().contains(&barn.project)).await;
    assert_eq!(list(&bob).await["agents"], json!([]));
    let offer = json!({ "coreId": bob.id, "projectId": barn.project, "remote": bob.place(), "requestId": "again" });
    barn.core().ask::<AsItIs<Offer>>(offer).await;
    soon("Bob sees it again", async || list(&bob).await["agents"].as_array().unwrap().len() == 1).await;
}
