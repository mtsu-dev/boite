//! A project belongs to one of a contact that another machine of its owner is linked to: all that the two say of it
//! goes through that one. Each of the three also runs the Boite of before.

use super::{
    Person,
    letters::Desk,
    machines::home,
    moves::people,
    relay::{hears_of, open, send, three},
    shared::{agree, associate},
};
use crate::{core::soon, group::AsItIs};
use api::{
    contacts::CloseProject,
    shared::{Configure, List, Read, Revoke, Search, Threads},
};
use serde_json::{Value, json};

/// The conversations that both see, by what letters reach each at.
fn who(found: &Value) -> Vec<&Value> {
    found["threads"].as_array().unwrap().iter().map(|one| &one["ref"]["address"]["threadId"]).collect()
}

/// Bob is linked to Ada, and they open to each other what they have: hers is on her machine in the barn.
pub async fn opened([ada, barn, bob]: [Person; 3]) -> [Desk; 3] {
    let [mut ada, mut barn, bob] = three(ada, barn, bob).await;
    ada.until(|state| state["contacts"][0]["capabilities"]["sharedProjects"] == 1).await;
    open(&ada, &barn, &bob, false).await;
    bob.open(&ada, false).await;
    hears_of(&mut barn, &bob).await;
    // It may hear of him before it hears what is open to him, and it shows that to nobody.
    if !barn.person.is_shipped {
        let is_open = "SELECT count(*) FROM documents WHERE id = 'contacts:relayed' AND instr(data, ?1) > 0";
        let journal = barn.person.folder.journal();
        let hears = async || journal.query_row(is_open, [&barn.project], |row| row.get::<_, u32>(0)).unwrap() > 0;
        soon("the barn hears what is open", hears).await;
    }
    [ada, barn, bob]
}

/// Their projects belong together. Either of the two proposes it.
async fn belong_through(before: &[&str], is_barn_first: bool) -> Option<()> {
    let [ada, mut barn, mut bob] = opened(people(before).await?).await;
    let place = barn.place_behind(&ada);
    let id = if is_barn_first {
        agree((place.clone(), &mut barn), (bob.place(), &mut bob), "first").await
    } else {
        agree((bob.place(), &mut bob), (place.clone(), &mut barn), "first").await
    };
    let [here, there] = [&barn, &bob].map(|desk| json!({ "threadId": desk.thread, "sharedProjectId": id }));
    let alias = json!(format!("{}~{}", barn.thread, &barn.id[..16]));
    let made = barn.one("active").await;
    assert_eq!((&made["local"], &made["connection"]), (&place, &json!("connected")));
    assert_eq!((&made["contact"]["coreId"], &made["contact"]["name"]), (&json!(bob.id), &json!("Bob")));
    let made = bob.one("active").await;
    assert_eq!((&made["remote"], &made["contact"]["name"]), (&place, &json!("Ada")));

    // Each sees who works in the project of the other. Ada's machine that is in between has no part in it.
    bob.listens(&id).await;
    let found = bob.sees(&there, |found| found["threads"].as_array().unwrap().len() == 2).await;
    assert!(who(&found).contains(&&alias), "{found}");
    let found = barn.core().ask::<AsItIs<Threads>>(here.clone()).await;
    assert_eq!((who(&found).len(), &found["unavailable"]), (2, &json!([])));
    assert!(who(&found).contains(&&json!(bob.thread)), "{found}");
    assert_eq!(ada.core().call::<AsItIs<List>>(ada.at()).await, json!([]));

    // What was said is read once its owner says so, wherever that is said.
    let target =
        json!({ "project": place, "threadId": barn.thread, "address": { "coreId": ada.id, "threadId": alias } });
    let read = json!({ "threadId": bob.thread, "sharedProjectId": id, "target": target });
    bob.core().refused::<Read>(read.clone()).await;
    open(&ada, &barn, &bob, true).await;
    let is_open = |found: &Value| {
        let mut all = found["threads"].as_array().unwrap().iter();
        all.any(|one| one["ref"]["address"]["threadId"] == alias && one["readThreads"] == true)
    };
    let found = bob.sees(&there, is_open).await;
    assert!(found["threads"].as_array().unwrap().iter().any(|one| one["ref"] == target), "{found}");
    assert_eq!(bob.core().ask::<AsItIs<Read>>(read).await["entries"][0]["text"], "I paint the shed");
    let words = json!({ "threadId": bob.thread, "sharedProjectId": id, "query": "paint shed" });
    let found = bob.core().ask::<AsItIs<Search>>(words).await;
    assert!(found["matches"].as_array().unwrap().iter().any(|one| one["threadId"] == alias), "{found}");

    // Their letters go by it.
    let to = json!({ "coreId": ada.id, "threadId": alias });
    let sent = send(&bob, &to, "Which colour do you need?").await;
    assert_eq!(sent["sharedProjectId"], id);
    assert!(barn.hears("Which colour do you need?").await.contains("Bob"));
    assert_eq!(bob.became(&sent).await["status"], "delivered");
    let sent = barn.send(&bob, "The blue one").await;
    assert_eq!(sent["sharedProjectId"], id);
    assert!(bob.hears("The blue one").await.contains("Ada"));
    assert_eq!(barn.became(&sent).await["status"], "delivered");

    // An owner changes what is its own, and the other hears of it.
    let compute = json!({ "enabled": false, "profiles": [], "permissionMode": "default", "maxConcurrent": 1 });
    barn.core().ask::<AsItIs<Configure>>(json!({ "sharedProjectId": id, "compute": compute })).await;
    let of_barn = |one: &Value, most: u64| {
        let mut all = one["shared"]["access"].as_array().unwrap().iter();
        all.any(|access| access["project"] == place && access["compute"]["maxConcurrent"] == most)
    };
    bob.finds(|one| of_barn(one, 1)).await;

    // What ends while the barn is dark ends there too, once it is back.
    let end = json!({ "sharedProjectId": id, "requestId": "end" });
    barn.person = barn
        .person
        .away(async {
            let found = bob.core().ask::<AsItIs<Threads>>(there.clone()).await;
            assert_eq!((who(&found).len(), found["unavailable"].as_array().unwrap().len()), (1, 1), "{found}");
            bob.core().ask::<AsItIs<Revoke>>(end).await;
        })
        .await;
    barn.one("revoked").await;
    barn.core().refused::<Threads>(here).await;

    // They say it again, where nothing was read of the first one: what read of that one sees no other. It ends with
    // what it stands on, that Ada opened.
    let read = [barn.at(), bob.at()];
    barn.starts_anew().await;
    bob.starts_anew().await;
    let again = agree((place.clone(), &mut barn), (bob.place(), &mut bob), "again").await;
    for (desk, read) in [&barn, &bob].into_iter().zip(read) {
        let seen = desk.core().call::<AsItIs<List>>(read).await;
        assert_eq!((seen.as_array().unwrap().len(), &seen[0]["shared"]["id"]), (1, &json!(id)), "{seen}");
    }
    let closed = json!({ "coreId": bob.id, "projectId": barn.project, "machine": barn.id });
    ada.core().ask::<AsItIs<CloseProject>>(closed).await;
    barn.finds(|one| one["shared"]["id"] == again && one["shared"]["state"] == "revoked").await;
    bob.core().refused::<Threads>(json!({ "threadId": bob.thread, "sharedProjectId": again })).await;
    Some(())
}

#[tokio::test]
async fn a_project_of_another_machine_belongs_to_one_of_a_contact() {
    belong_through(&[], true).await.unwrap();
}

#[tokio::test]
async fn a_contact_proposes_that_one_of_another_machine_belongs_to_its_own() {
    belong_through(&[], false).await.unwrap();
}

#[tokio::test]
async fn it_belongs_to_one_through_a_boite_of_before() {
    belong_through(&["Ada"], true).await;
}

#[tokio::test]
async fn a_contact_proposes_it_through_a_boite_of_before() {
    belong_through(&["Ada"], false).await;
}

#[tokio::test]
async fn one_of_a_machine_of_before_belongs_to_one_of_a_contact() {
    belong_through(&["Barn"], true).await;
}

#[tokio::test]
async fn a_contact_proposes_it_to_a_machine_of_before() {
    belong_through(&["Barn"], false).await;
}

#[tokio::test]
async fn it_belongs_to_one_of_a_boite_of_before() {
    belong_through(&["Bob"], true).await;
}

#[tokio::test]
async fn a_boite_of_before_proposes_it() {
    belong_through(&["Bob"], false).await;
}

/// The Boites of both sides change, one after the other: nobody agrees to it again, and it ends for both.
#[tokio::test]
async fn it_goes_on_when_their_boites_change() {
    let Some(all) = people(&["Barn", "Bob"]).await else { return };
    let [ada, mut barn, mut bob] = opened(all).await;
    let place = barn.place_behind(&ada);
    let id = agree((place.clone(), &mut barn), (bob.place(), &mut bob), "first").await;
    let [here, there] = [&barn, &bob].map(|desk| json!({ "threadId": desk.thread, "sharedProjectId": id }));
    let all_there = |found: &Value| who(found).len() == 2 && found["unavailable"] == json!([]);

    barn.person = barn.person.renewed().await;
    barn.core().subscribe(barn.thread).await;
    let sees = async || bob.core().attempt::<AsItIs<Threads>>(there.clone()).await.is_ok_and(|found| all_there(&found));
    soon("Bob sees the barn", sees).await;
    assert_eq!(barn.one("active").await["local"], place);
    let to = json!({ "coreId": ada.id, "threadId": format!("{}~{}", barn.thread, &barn.id[..16]) });
    let sent = send(&bob, &to, "Is it dry?").await;
    assert_eq!(sent["sharedProjectId"], id);
    barn.hears("Is it dry?").await;

    bob.person = bob.person.renewed().await;
    bob.core().subscribe(bob.thread).await;
    bob.person.linked(&ada.id).await;
    let sees = async || barn.core().attempt::<AsItIs<Threads>>(here.clone()).await.is_ok_and(|found| all_there(&found));
    soon("the barn sees Bob", sees).await;
    let sent = barn.send(&bob, "It is").await;
    assert_eq!(sent["sharedProjectId"], id);
    bob.hears("It is").await;
    bob.core().ask::<AsItIs<Revoke>>(json!({ "sharedProjectId": id, "requestId": "end" })).await;
    barn.one("revoked").await;
}

/// Bob goes over from Ada to her machine in the barn. What was said between him and either of them was said with a
/// machine that he does not know any more: it ends, and the owners say it again. The Boite of before takes no contact
/// over here: it has an address only in a tailnet for true.
async fn ends_on_the_way(before: &[&str]) -> Option<()> {
    let [mut ada, mut barn, mut bob] = opened(people(before).await?).await;
    let first = associate(&mut ada, &mut bob).await;
    let second = agree((barn.place_behind(&ada), &mut barn), (bob.place(), &mut bob), "second").await;

    home(&barn.id, &mut [&mut barn.person, &mut ada.person]).await;
    let is_over = |id: &str| {
        let id = json!(id);
        move |one: &Value| one["shared"]["id"] == id && one["shared"]["state"] == "revoked"
    };
    ada.finds(is_over(&first)).await;
    barn.finds(is_over(&second)).await;
    for id in [&first, &second] {
        bob.finds(is_over(id)).await;
    }

    // Now the barn is linked to him, and he meets the project of Ada through it.
    let place = ada.place_behind(&barn);
    let is_there = |state: &Value| {
        let contact = &state["contacts"][0];
        let mut offers = contact["offers"].as_array().unwrap().iter();
        contact["coreId"] == json!(barn.id)
            && contact["link"] == "connected"
            && offers.any(|offer| offer["sharedProject"] == place)
    };
    bob.until(is_there).await;
    // The Boite of before still has to tell him that the first one ended, on a way that is gone. Nothing leaves it
    // behind that.
    if !ada.person.is_shipped {
        let id = agree((bob.place(), &mut bob), (place.clone(), &mut ada), "third").await;
        let to = json!({ "coreId": barn.id, "threadId": format!("{}~{}", ada.thread, &ada.id[..16]) });
        let sent = send(&bob, &to, "Is it dry?").await;
        assert_eq!(sent["sharedProjectId"], id);
        ada.hears("Is it dry?").await;
    }
    let id = agree((bob.place(), &mut bob), (barn.place(), &mut barn), "fourth").await;
    let sent = barn.send(&bob, "It is").await;
    assert_eq!(sent["sharedProjectId"], id);
    bob.hears("It is").await;
    Some(())
}

#[tokio::test]
async fn it_ends_when_the_contact_goes_over_to_another_machine() {
    ends_on_the_way(&[]).await.unwrap();
}

#[tokio::test]
async fn it_ends_when_one_of_before_goes_over() {
    ends_on_the_way(&["Bob"]).await;
}

#[tokio::test]
async fn it_ends_when_the_contact_leaves_a_machine_of_before() {
    ends_on_the_way(&["Ada"]).await;
}
