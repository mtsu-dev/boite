//! Two projects of two people that belong together: their agents see each other's conversations, and nobody else's.

use super::{Person, letters::Desk, meet, relay::list};
use crate::{core::words, group::AsItIs, team::spawn};
use api::{
    contacts::Updated,
    providers::SetEnabled,
    shared::{Changed, Configure, Decide, Get, List, Offer, Read, Revoke, Search, Subscribe, Threads},
    talk,
};
use serde_json::{Value, json};
use std::time::Duration;

impl Desk {
    pub fn place(&self) -> Value {
        json!({ "ownerCoreId": self.id, "coreId": self.id, "projectId": self.project })
    }

    /// Its project, whose contacts another machine of its owner is linked to.
    pub fn place_behind(&self, other: &Self) -> Value {
        json!({ "ownerCoreId": other.id, "coreId": self.id, "projectId": self.project })
    }

    /// Its association as this owner sees it, once `state` is what became of it.
    pub async fn one(&mut self, state: &str) -> Value {
        self.finds(|one| one["shared"]["state"] == state).await
    }

    /// Its association, once it is as it should be.
    pub async fn finds(&mut self, wanted: impl Fn(&Value) -> bool) -> Value {
        loop {
            let all = self.core().call::<AsItIs<List>>(self.at()).await;
            if let Some(found) = all.as_array().unwrap().iter().find(|one| wanted(one)) {
                return found.clone();
            }
            // One that did not change yet says nothing of it.
            match self.person.is_shipped {
                true => tokio::time::sleep(Duration::from_millis(20)).await,
                false => drop(self.person.core.hear::<Updated>(|_| true).await),
            }
        }
    }

    /// Hears of what changes in its association from now on.
    pub async fn listens(&self, id: &str) {
        let scope = json!({ "threadId": self.thread, "sharedProjectId": id, "enabled": true });
        self.core().ask::<AsItIs<Subscribe>>(scope).await;
    }

    /// What it hears of its association, once that is true.
    pub async fn sees(&mut self, scope: &Value, mut wanted: impl FnMut(&Value) -> bool) -> Value {
        loop {
            match self.core().attempt::<AsItIs<Threads>>(scope.clone()).await {
                Ok(found) if wanted(&found) => return found,
                Ok(_) => drop(self.person.core.hear::<Changed>(|_| true).await),
                // It asked under what it knew before it heard that the other side changed it, or heard it meanwhile.
                Err(problem) => {
                    let is_late = ["grantRevision", "changed during request"].map(|it| problem.message.contains(it));
                    assert!(is_late.contains(&true), "{problem:?}");
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }
        }
    }
}

/// Two owners let their projects belong together. Gives the name of that.
pub async fn associate(host: &mut Desk, guest: &mut Desk) -> String {
    host.open(guest, false).await;
    guest.open(host, false).await;
    host.until(|state| state["contacts"][0]["capabilities"]["sharedProjects"] == 1).await;
    agree((host.place(), host), (guest.place(), guest), "offer").await
}

/// The first proposes that these places belong together, and the other says yes.
pub async fn agree((own, host): (Value, &mut Desk), (there, guest): (Value, &mut Desk), request: &str) -> String {
    let offer = json!({
        "coreId": there["ownerCoreId"], "projectId": own["projectId"], "remote": there, "requestId": request
    });
    host.core().ask::<AsItIs<Offer>>(offer).await;
    let id = guest.one("pending").await["shared"]["id"].as_str().unwrap().to_string();
    let decide = json!({ "sharedProjectId": id, "accept": true, "requestId": request });
    guest.core().ask::<AsItIs<Decide>>(decide).await;
    host.one("active").await;
    id
}

/// Ada proposes that her project and one of Bob's belong together, and takes it back in the end.
async fn belong_together(host: Person, mut guest: Person) {
    let (host, [host_id, guest_id]) = meet(host, &mut guest).await;
    let mut ada = Desk::new(host, &host_id, "I paint the shed").await;
    let mut bob = Desk::new(guest, &guest_id, "I buy the paint").await;
    ada.open(&bob, false).await;
    bob.open(&ada, false).await;
    let is_able = |state: &Value| state["contacts"][0]["capabilities"]["sharedProjects"] == 1;
    ada.until(is_able).await;

    // One that is proposed lets nobody see anything.
    let offer = json!({
        "coreId": guest_id, "projectId": ada.project, "remote": bob.place(), "requestId": "offer"
    });
    let offered = ada.core().ask::<AsItIs<Offer>>(offer.clone()).await;
    let id = offered["shared"]["id"].clone();
    assert_eq!((&offered["shared"]["state"], &offered["contact"]["name"]), (&json!("pending"), &json!("Bob")));
    let again = ada.core().ask::<AsItIs<Offer>>(offer).await;
    assert_eq!(again["shared"]["id"], id, "it is proposed once");
    let [here, there] = [&ada, &bob].map(|desk| json!({ "threadId": desk.thread, "sharedProjectId": id }));
    ada.core().refused::<Threads>(here.clone()).await;
    let waiting = bob.one("pending").await;
    assert_eq!((&waiting["shared"]["id"], &waiting["contact"]["name"]), (&id, &json!("Ada")));
    let decide = json!({ "sharedProjectId": id, "accept": true, "requestId": "accept" });
    assert_eq!(bob.core().ask::<AsItIs<Decide>>(decide).await["shared"]["state"], "active");
    let made = ada.one("active").await;
    assert_eq!((&made["connection"], &made["protection"]["defaultDeny"]), (&json!("connected"), &json!(true)));

    // Both see who works there. What was said is read once its owner says so, and who looks hears of that.
    ada.listens(id.as_str().unwrap()).await;
    let found = ada.sees(&here, |_| true).await;
    assert_eq!((found["threads"].as_array().unwrap().len(), &found["unavailable"]), (2, &json!([])));
    let theirs = found["threads"].as_array().unwrap().iter().find(|one| one["ref"]["project"] == bob.place()).unwrap();
    assert_eq!((&theirs["ref"]["threadId"], &theirs["readThreads"]), (&json!(bob.thread), &json!(false)));
    assert_eq!(theirs["machine"], "Bob");
    assert!(theirs["agent"]["title"].as_str().unwrap().contains("I buy the paint"), "{theirs}");
    let read = json!({ "threadId": ada.thread, "sharedProjectId": id, "target": theirs["ref"] });
    ada.core().refused::<Read>(read.clone()).await;
    let search = json!({ "threadId": ada.thread, "sharedProjectId": id, "query": "paint" });
    let found = ada.core().ask::<AsItIs<Search>>(search.clone()).await;
    let of_bob = |found: &Value| {
        let all = found["matches"].as_array().unwrap();
        all.iter().find(|one| one["coreId"] == guest_id).map(|one| one["matched"].clone())
    };
    assert_eq!(of_bob(&found), Some(json!(["title"])), "a closed conversation is found by its name alone");
    bob.open(&ada, true).await;
    let is_open = |found: &Value| found["threads"].as_array().unwrap().iter().all(|one| one["readThreads"] == true);
    ada.sees(&here, is_open).await;
    let said = ada.core().ask::<AsItIs<Read>>(read.clone()).await;
    assert_eq!(said["entries"][0]["text"], "I buy the paint");
    let found = ada.core().ask::<AsItIs<Search>>(search).await;
    assert_eq!(of_bob(&found), Some(json!(["title", "chat"])));

    // One that takes no part is not even opened: this row is no conversation, and whoever opens it fails.
    if !ada.person.is_shipped {
        let journal = ada.person.folder.journal();
        let row = json!({ "projectId": ada.project, "archived": false, "updatedAt": 1, "incognito": true });
        journal.execute("INSERT INTO threads (id, data) VALUES ('none', ?1)", [row.to_string()]).unwrap();
        let found = ada.core().ask::<AsItIs<Threads>>(here.clone()).await;
        journal.execute("DELETE FROM threads WHERE id = 'none'", []).unwrap();
        assert_eq!(found["threads"].as_array().unwrap().len(), 2);
    }

    // The agents find each other as before, through the association now. It has a rule of its own: how far they reach
    // otherwise says nothing of it.
    ada.core().set(json!({ "coordinationReach": "project" })).await;
    let found = list(&ada).await;
    let bobs = &found["agents"][0];
    assert_eq!((&bobs["threadId"], &bobs["sharedThread"]["project"]), (&json!(bob.thread), &bob.place()));
    let page = json!({ "threadId": ada.thread, "target": { "coreId": guest_id, "threadId": bob.thread } });
    let said = ada.core().ask::<AsItIs<talk::Read>>(page).await;
    assert_eq!(said["entries"][0]["text"], "I buy the paint");
    let sent = ada.send(&bob, "Which blue is it?").await;
    assert_eq!(sent["sharedProjectId"], id);
    if !ada.person.is_shipped {
        assert_eq!(sent["origin"], "agent");
    }
    assert!(bob.hears("Which blue is it?").await.contains("CONTACT"));
    assert_eq!(ada.became(&sent).await["status"], "delivered");

    // One that its owner keeps to its own project is not shown to the other any more, who hears of that.
    let bobs = |found: &Value| {
        found["threads"].as_array().unwrap().iter().filter(|one| one["ref"]["project"] == bob.place()).count()
    };
    ada.sees(&here, |found| bobs(found) == 1).await;
    bob.core().rests(bob.thread).await;
    for (remote, shown) in [(false, 0), (true, 1)] {
        let config = json!({ "mode": "brief", "resources": "", "remote": remote, "paused": false });
        // What it heard before says nothing of this.
        ada.person.core.heard();
        bob.core().ask::<talk::Configure>(json!({ "threadId": bob.thread, "config": config })).await;
        ada.person.core.hear::<Changed>(|_| true).await;
        ada.sees(&here, |found| bobs(found) == shown).await;
    }

    // Who works for the other's agent is shown as well.
    let child = spawn(bob.core(), bob.thread, "I sand the door\n/allow rest").await;
    let of_child = |found: &Value| {
        found["threads"].as_array().unwrap().iter().find(|one| one["ref"]["threadId"] == json!(child)).cloned()
    };
    let found = ada.sees(&here, |found| of_child(found).is_some()).await;
    let page = json!({ "threadId": ada.thread, "sharedProjectId": id, "target": of_child(&found).unwrap()["ref"] });
    assert_ne!(ada.core().ask::<AsItIs<Read>>(page).await["entries"], json!([]));

    // An owner changes only what is its own.
    let asked = json!({
        "sharedProjectId": id,
        "compute": { "enabled": false, "profiles": [], "permissionMode": "default", "maxConcurrent": 1 }
    });
    let before = made["shared"]["access"][0]["revision"].as_u64().unwrap();
    let changed = ada.core().ask::<AsItIs<Configure>>(asked).await;
    let access = &changed["shared"]["access"][0];
    assert_eq!((&access["compute"]["maxConcurrent"], access["revision"].as_u64()), (&json!(1), Some(before + 1)));
    ada.sees(&here, is_open).await;

    // One that ended lets nobody see anything any more, and does not come back.
    let end = json!({ "sharedProjectId": id, "requestId": "end" });
    assert_eq!(bob.core().ask::<AsItIs<Revoke>>(end).await["shared"]["state"], "revoked");
    ada.one("revoked").await;
    for (desk, scope) in [(&ada, &here), (&bob, &there)] {
        desk.core().refused::<Threads>(scope.clone()).await;
        assert_eq!(desk.core().ask::<AsItIs<Get>>(scope.clone()).await["shared"]["state"], "revoked");
    }
    ada.core().refused::<Read>(read).await;
    ada.core().refused::<talk::Send>(json!({
        "threadId": ada.thread, "to": { "coreId": guest_id, "threadId": bob.thread }, "text": "Late", "replyTo": null,
        "requestId": "late"
    })).await;
    let all = bob.core().first_messages(bob.thread).await;
    assert!(all.iter().all(|one| !words(&one.parts).contains("Late")));
}

#[tokio::test]
async fn two_projects_belong_together() {
    belong_together(Person::new("Ada").await, Person::new("Bob").await).await;
}

#[tokio::test]
async fn a_project_belongs_to_one_of_a_boite_that_did_not_change_yet() {
    let Some(shipped) = Person::shipped("Bob").await else { return };
    belong_together(Person::new("Ada").await, shipped).await;
}

#[tokio::test]
async fn a_boite_that_did_not_change_yet_proposes_to_belong_together() {
    let Some(shipped) = Person::shipped("Ada").await else { return };
    belong_together(shipped, Person::new("Bob").await).await;
}

/// Bob answers at once and the machine in the barn, which cannot, is waited for. What he said is not shown any more if
/// Ada ends in between what he said it by.
#[cfg(unix)]
#[tokio::test]
async fn what_ends_while_another_is_waited_for_is_not_shown() {
    use super::{
        moves::people,
        relay::{list, three},
    };

    let [ada, barn, bob] = people(&[]).await.unwrap();
    let [mut ada, barn, mut bob] = three(ada, barn, bob).await;
    let signal = |name: &str| {
        let mut kill = std::process::Command::new("kill");
        assert!(kill.args([name, &barn.person.core.pid().to_string()]).status().unwrap().success());
    };
    ada.open(&bob, false).await;
    bob.open(&ada, true).await;
    ada.until(|state| state["contacts"][0]["capabilities"]["sharedProjects"] == 1).await;
    let mut id = agree((ada.place(), &mut ada), (bob.place(), &mut bob), "at first").await;
    for (is_search, next) in [(false, "after the list"), (true, "after the search")] {
        let asks = async || {
            let words = json!({ "threadId": ada.thread, "query": "buy paint" });
            if is_search { ada.core().ask::<AsItIs<talk::Search>>(words).await } else { list(&ada).await }
        };
        let is_named = |found: &Value| found.to_string().contains(&bob.id);
        let found = asks().await;
        assert!(is_named(&found), "{found}");
        signal("-STOP");
        let ends = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let end = json!({ "sharedProjectId": id, "requestId": format!("before {next}") });
            ada.core().ask::<AsItIs<Revoke>>(end).await;
            signal("-CONT");
        };
        let (found, ()) = tokio::join!(asks(), ends);
        assert!(!is_named(&found), "{found}");
        bob.one("revoked").await;
        id = agree((ada.place(), &mut ada), (bob.place(), &mut bob), next).await;
    }
}

/// Nothing is found on an agent that its owner turned off since they said that it looks.
#[tokio::test]
async fn an_agent_that_is_off_looks_at_nothing() {
    let mut guest = Person::new("Bob").await;
    let (host, [host_id, guest_id]) = meet(Person::new("Ada").await, &mut guest).await;
    let mut ada = Desk::new(host, &host_id, "I paint the shed").await;
    let mut bob = Desk::new(guest, &guest_id, "I buy the paint").await;
    let id = associate(&mut ada, &mut bob).await;
    let account = ada.core().account("echo").await.unwrap().id;
    let reviewer = json!({ "enabled": true, "providerId": "echo", "accountId": account, "model": null, "effort": null,
        "revokeOnViolation": true });
    ada.core().ask::<AsItIs<Configure>>(json!({ "sharedProjectId": id, "reviewer": reviewer })).await;
    ada.core().ask::<SetEnabled>(json!({ "providerId": "echo", "enabled": false })).await;
    let scope = json!({ "threadId": bob.thread, "sharedProjectId": id });
    bob.core().ask::<AsItIs<Threads>>(scope).await;
    let verdict = &ada.reviews(&id).await["verdicts"][0];
    assert_eq!((&verdict["verdict"], &verdict["action"]), (&json!("unavailable"), &json!("none")));
    assert_eq!(verdict["reason"], "Review authority changed before examination.");
}
