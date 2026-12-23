//! A conversation that is looked for by its address: the machine that the address names is asked, and nobody else.

use super::{
    Person,
    relay::{hears_of, three},
};
use crate::{
    core::{Core, commands},
    group::AsItIs,
    talk::said,
};
use api::{ThreadId, code, talk::ListContacts};
use serde_json::{Value, json};

/// Which of these conversations are found with an address, and who did not answer.
async fn found(core: &Core, thread: ThreadId, of: &[ThreadId], address: &str) -> (Vec<ThreadId>, Value) {
    let found = core.ask::<AsItIs<ListContacts>>(json!({ "threadId": thread, "address": address })).await;
    let agents = found["agents"].as_array().unwrap();
    let is_there = |id: &&ThreadId| agents.iter().any(|one| one["threadId"] == json!(id));
    (of.iter().filter(is_there).copied().collect(), found["unavailable"].clone())
}

/// Ada is linked to Bob. Her other machine looks for a conversation of its own, for one of hers, and for one of his.
async fn looked_for(host: Person) {
    let [mut ada, mut barn, bob] = three(host, Person::new("The barn").await, Person::new("Bob").await).await;
    bob.open(&ada, true).await;
    hears_of(&mut barn, &bob).await;
    let from = barn.thread;
    let near = barn.core().thread(&barn.person.folder).await.id;
    let all = [near, ada.thread, bob.thread];
    let [near, hers, his] = all;
    let find = async |core: &Core, address: String| found(core, from, &all, &address).await;

    let start = &ada.id[..8];
    for address in
        [format!("ada/{hers}"), format!("ADA/{hers}"), format!("{start}/{hers}"), format!("{}/{hers}", ada.id)]
    {
        assert_eq!(find(barn.core(), address.clone()).await, (vec![near, hers], json!([])), "{address}");
    }
    let own = [near.to_string(), format!("here/{near}"), format!("the-barn/{near}"), format!("{}/{near}", barn.id)];
    for address in own {
        assert_eq!(find(barn.core(), address.clone()).await, (vec![near], json!([])), "{address}");
    }
    // A contact may have the name of a machine, and an id alone may be of another one.
    for address in [format!("ada/{his}"), his.to_string(), format!("bob/{his}"), format!("nobody/{his}")] {
        assert_eq!(find(barn.core(), address.clone()).await, (all.to_vec(), json!([])), "{address}");
    }
    for address in [json!(7), Value::Null, json!(""), json!("x".repeat(301))] {
        let refused = barn.core().misread::<ListContacts>(json!({ "threadId": from, "address": address })).await;
        assert_eq!(refused.code, code::INVALID_PARAMS);
        assert_eq!(refused.message, "collaboration.directory.address: expected 1 to 300 characters");
        assert_eq!(refused.data.unwrap()["field"], "address");
    }

    // One that does not answer has the last word: the thread may well be there.
    let dark = async {
        assert_eq!(find(barn.core(), format!("ada/{hers}")).await, (vec![near], json!(["Ada"])));
        let asks = ["threads read", "threads log", "thread show", "threads wait", "threads send", "send"];
        let asks = asks.map(|what| format!("{what} ada/{hers}{}", if what.ends_with("send") { " Hello" } else { "" }));
        let told = said(&mut barn.person.core, from, &commands(&asks)).await;
        let why = format!(
            "thread ada/{hers}: no reachable thread has this address (unavailable, so not searched: Ada); boite \
             threads lists them, boite threads find <words> searches them"
        );
        assert_eq!(told.matches(&why).count(), asks.len(), "{told}");
    };
    ada.person = ada.person.away(dark).await;
}

#[tokio::test]
async fn an_address_asks_the_machine_that_it_names() {
    looked_for(Person::new("Ada").await).await;
}

#[tokio::test]
async fn an_address_asks_a_machine_that_did_not_change_yet() {
    let Some(ada) = Person::shipped("Ada").await else { return };
    looked_for(ada).await;
}
