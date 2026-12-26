//! Machines without a group that a person linked by hand, and the app of the owner that carries between two of which one
//! does not reach the other.

use crate::{
    core::{Core, Folder},
    group::{End, join, settled, stands, write},
};
use api::{
    Empty, code,
    group::{MachineParams, Remove},
    messages::{Message, Role},
    panel::Reveal,
    talk::{
        Carried, Carry, Changed, Check, Configure, Forward, ForwardParams, Identity, Peer, Peers, Read, Register,
        RegisterParams, Reply, ReplyParams, Send, Trust, TrustParams, Untrust,
    },
};
use client::{Client, Events};
use futures_util::future::join_all;
use serde_json::{Value, json};
use std::sync::Arc;

/// Each of the two knows the other from then on. Gives their names.
async fn link(near: &Core, far: &Core, as_known: impl Fn(Peer) -> Peer) -> [String; 2] {
    let cards = [near.call::<Identity>(Empty {}).await, far.call::<Identity>(Empty {}).await];
    let names = cards.clone().map(|card| card.core_id);
    let [here, there] = cards.map(as_known);
    assert_eq!(near.call::<Trust>(TrustParams { peer: there }).await.read_threads, Some(false));
    far.call::<Trust>(TrustParams { peer: here }).await;
    names
}

/// Two linked machines write to each other and read what they may, until one of them wants no more of it.
async fn live(mut near: Core, mut far: Core, folders: &[Folder; 2]) {
    let [near_id, far_id] = link(&near, &far, |card| card).await;
    let ends = [End::new(&mut near, &folders[0], &near_id).await, End::new(&mut far, &folders[1], &far_id).await];
    write((&mut near, &ends[0]), (&mut far, &ends[1]), "Is the shed blue?").await;
    write((&mut far, &ends[1]), (&mut near, &ends[0]), "It is green.").await;
    near.call::<Check>(MachineParams { core_id: far_id.clone() }).await;
    assert_eq!(near.call::<Peers>(Empty {}).await.len(), 1);
    // A window here opens what is there, and a program of the owner that draws none is not one.
    let _plugin = Client::connect(&near.url, &near.token, "plugin").await.unwrap();
    let target = json!({ "kind": "thread", "threadId": ends[1].thread, "coreId": far_id });
    assert_eq!(near.ask::<Reveal>(json!({ "target": target })).await.delivered, 1);

    far.call::<Untrust>(MachineParams { core_id: near_id.clone() }).await;
    assert_eq!(far.call::<Peers>(Empty {}).await.len(), 0);
    let page = json!({ "threadId": ends[0].thread, "target": ends[1].address() });
    let refused = near.refused::<Read>(page).await;
    // The Boite before this one says less of why.
    let is_said = ["unknown peer", "did not answer the read"].iter().any(|why| refused.message.contains(why));
    assert!(is_said, "{}", refused.message);
    near.refused::<Check>(json!({ "coreId": far_id })).await;

    // What waits for a machine is given up with the link to it.
    far.stop().await;
    let letter =
        |id: &str| json!({ "threadId": ends[0].thread, "to": ends[1].address(), "text": "Hello?", "requestId": id });
    let sent = near.ask::<Send>(letter("1")).await;
    near.call::<Untrust>(MachineParams { core_id: far_id.clone() }).await;
    let sent = settled(&mut near, &ends[0], &sent.id).await;
    assert_eq!((&sent["status"], &sent["error"]), (&json!("rejected"), &json!("Machine permission revoked")));
    let refused = near.refused::<Send>(letter("2")).await;
    assert!(refused.message.contains("not trusted"), "{}", refused.message);
    near.stop().await;
}

#[tokio::test]
async fn two_machines_are_linked_without_a_group() {
    let folders = [Folder::new(), Folder::new()];
    live(Core::start(&folders[0]).await, Core::start(&folders[1]).await, &folders).await;
}

#[tokio::test]
async fn a_link_goes_to_a_machine_that_did_not_change_yet() {
    let folders = [Folder::new(), Folder::new()];
    let Some(shipped) = Core::shipped(&folders[1]).await else { return };
    live(Core::start(&folders[0]).await, shipped, &folders).await;
}

#[tokio::test]
async fn a_link_comes_from_a_machine_that_did_not_change_yet() {
    let folders = [Folder::new(), Folder::new()];
    let Some(shipped) = Core::shipped(&folders[0]).await else { return };
    live(shipped, Core::start(&folders[1]).await, &folders).await;
}

#[tokio::test]
async fn whoever_wrote_hears_that_it_was_read_and_need_not_ask() {
    let folders = [Folder::new(), Folder::new()];
    let (mut near, mut far) = (Core::start(&folders[0]).await, Core::start(&folders[1]).await);
    let [near_id, far_id] = link(&near, &far, |card| card).await;
    let from = End::new(&mut near, &folders[0], &near_id).await;
    let to = End::new(&mut far, &folders[1], &far_id).await;
    let paused = |paused: bool| {
        let config = json!({ "mode": "team", "resources": "", "remote": true, "paused": paused });
        json!({ "threadId": to.thread, "config": config })
    };
    far.ask::<Configure>(paused(true)).await;
    let letter = json!({ "threadId": from.thread, "to": to.address(), "text": "Is it blue?", "requestId": "1" });
    let sent = near.ask::<Send>(letter).await;
    // It is there, and waits.
    while stands(&near, &from, &sent.id).await["status"] != "received" {
        near.hear::<Changed>(|event| event.thread_id == from.thread).await;
    }

    // No question gets there any more.
    let nowhere = Peer { url: "http://127.0.0.1:9".into(), ..far.call::<Identity>(Empty {}).await };
    near.call::<Trust>(TrustParams { peer: nowhere }).await;
    far.ask::<Configure>(paused(false)).await;
    assert_eq!(settled(&mut near, &from, &sent.id).await["status"], "delivered");
    near.stop().await;
    far.stop().await;
}

#[tokio::test]
async fn a_link_is_the_key_of_another_machine_and_a_safe_address() {
    let folders = [Folder::new(), Folder::new()];
    let (near, far) = (Core::start(&folders[0]).await, Core::start(&folders[1]).await);
    let own = near.call::<Identity>(Empty {}).await;
    let card = json!(far.call::<Identity>(Empty {}).await);
    let changed = |name: &str, value: Value| {
        let mut peer = card.clone();
        peer[name] = value;
        peer
    };
    let mut wrong = vec![json!(own), changed("publicKey", json!("no key")), changed("coreId", json!(own.core_id))];
    let urls =
        ["http://box.example", "https://me:word@box.example", "https://box.example/path", "ftp://127.0.0.1", "box"];
    wrong.extend(urls.map(|url| changed("url", json!(url))));
    for peer in wrong {
        let refused = near.refused::<Trust>(json!({ "peer": peer })).await;
        assert_eq!(refused.code, code::INVALID_PARAMS, "{peer}");
    }
    let link = near.ask::<Trust>(json!({ "peer": changed("url", json!("https://box.example/")) })).await;
    assert_eq!((&*link.url, link.read_threads, link.via_client), ("https://box.example", Some(false), Some(false)));
    // Said again, it changes only what is said.
    near.ask::<Trust>(json!({ "peer": changed("readThreads", json!(true)) })).await;
    near.ask::<Trust>(json!({ "peer": card })).await;
    let links = near.call::<Peers>(Empty {}).await;
    assert_eq!((links.len(), links[0].read_threads, json!(links[0].url)), (1, Some(true), card["url"].clone()));
}

/// An app that is connected to a machine, and says so of the one it reaches.
pub async fn app(core: &Core, reaches: &str) -> (Arc<Client>, Events) {
    let (client, events) = core.another().await;
    client.call::<Register>(&RegisterParams { core_id: reaches.into(), enabled: true }).await.unwrap();
    (Arc::new(client), events)
}

/// The next thing that a machine asks this app to carry.
pub async fn asked(events: &mut Events) -> Option<Carry> {
    loop {
        let told = events.next().await?;
        if told.is::<Carry>() {
            return Some(told.read().unwrap());
        }
    }
}

/// Brings a question to its machine, and the answer back.
async fn bring(near: &Client, far: &Client, carry: Carry) {
    let Carry { request_id, from_core_id: core_id, body, signature, .. } = carry;
    let response = far.call::<Forward>(&ForwardParams { core_id, body, signature }).await.unwrap();
    near.call::<Reply>(&ReplyParams { request_id, response }).await.unwrap();
}

/// Two machines that have no address of each other, and an app that is connected to both.
async fn carried(mut near: Core, mut far: Core, folders: &[Folder; 2]) {
    let unreached = |card| Peer { url: "http://127.0.0.1:1".into(), via_client: Some(true), ..card };
    let [near_id, far_id] = link(&near, &far, unreached).await;
    let ends = [End::new(&mut near, &folders[0], &near_id).await, End::new(&mut far, &folders[1], &far_id).await];
    let page = json!({ "threadId": ends[0].thread, "target": ends[1].address() });
    let refused = near.refused::<Read>(page.clone()).await;
    assert!(refused.message.contains("did not answer"), "{}", refused.message);

    let ((here, mut asks), (there, mut asks_there)) = (app(&near, &far_id).await, app(&far, &near_id).await);
    let (to, from) = (there.clone(), here.clone());
    let there = host::task::spawn(async move {
        while let Some(carry) = asked(&mut asks).await {
            bring(&here, &there, carry).await;
        }
    });
    let back = host::task::spawn(async move {
        while let Some(carry) = asked(&mut asks_there).await {
            bring(&to, &from, carry).await;
        }
    });
    // The letters of each are carried, and what it hears of them.
    let trust = |core_id: &str| json!({ "coreId": core_id });
    near.ask::<Check>(trust(&far_id)).await;
    far.ask::<Check>(trust(&near_id)).await;
    for (from, to, core, other) in [(0, 1, &mut near, &mut far)] {
        let letter =
            json!({ "threadId": ends[from].thread, "to": ends[to].address(), "text": "Hello", "requestId": "1" });
        let sent = core.ask::<Send>(letter).await;
        assert_eq!(settled(core, &ends[from], &sent.id).await["status"], "delivered");
        let heard = other.first_messages(ends[to].thread).await;
        // Once from the core, and once from the agent that repeats what it reads.
        let is_it =
            |message: &&Message| message.head.role == Role::System && json!(message).to_string().contains(&sent.id);
        assert_eq!(heard.iter().filter(is_it).count(), 1);
    }
    // It goes, and with it the way.
    there.abort();
    back.abort();
    let _ = (there.await, back.await);
    let refused = near.refused::<Read>(page).await;
    assert!(refused.message.contains("did not answer"), "{}", refused.message);
    near.stop().await;
    far.stop().await;
}

#[tokio::test]
async fn an_app_carries_between_two_machines() {
    let folders = [Folder::new(), Folder::new()];
    carried(Core::start(&folders[0]).await, Core::start(&folders[1]).await, &folders).await;
}

#[tokio::test]
async fn an_app_carries_to_a_machine_that_did_not_change_yet() {
    let folders = [Folder::new(), Folder::new()];
    let Some(shipped) = Core::shipped(&folders[1]).await else { return };
    carried(Core::start(&folders[0]).await, shipped, &folders).await;
}

#[tokio::test]
async fn an_app_answers_only_what_it_was_asked_and_cannot_forge() {
    let folders = [Folder::new(), Folder::new()];
    let (near, far) = (Core::start(&folders[0]).await, Core::start(&folders[1]).await);
    let [near_id, far_id] = link(&near, &far, |card| Peer { via_client: Some(true), ..card }).await;
    near.refused::<Register>(json!({ "coreId": near_id, "enabled": true })).await;
    let (here, mut asks) = app(&near, &far_id).await;
    let (other, _events) = near.another().await;
    let forged = Carried { status: 200, body: json!({ "result": [] }).to_string(), signature: "forged".into() };
    let answered = async {
        let request_id = asked(&mut asks).await.unwrap().request_id;
        let reply = |response| ReplyParams { request_id: request_id.clone(), response };
        assert_eq!(other.call::<Reply>(&reply(forged.clone())).await.unwrap_err().code, code::INVALID_PARAMS);
        let huge = Carried { status: 42, ..forged.clone() };
        assert_eq!(here.call::<Reply>(&reply(huge)).await.unwrap_err().code, code::INVALID_PARAMS);
        here.call::<Reply>(&reply(forged)).await.unwrap();
    };
    let params = MachineParams { core_id: far_id.clone() };
    let (checked, ()) = tokio::join!(near.client.call::<Check>(&params), answered);
    let refused = checked.unwrap_err().message;
    assert!(refused.contains("could not verify the agent link"), "{refused}");
    // Nor does it speak for a machine.
    let forward = json!({ "coreId": far_id, "body": "{}", "signature": "" });
    let said = near.ask::<Forward>(forward).await;
    assert_eq!((said.status, &*said.body, &*said.signature), (403, "invalid signed message", ""));
    let said = near.ask::<Forward>(json!({ "coreId": "nobody", "body": "{}", "signature": "" })).await;
    assert_eq!((said.status, &*said.body), (403, "unknown peer"));
}

/// A machine that was linked by hand asks for itself, and less often than one of the group.
#[tokio::test]
async fn a_linked_machine_waits_sooner_than_one_of_the_group() {
    let folders = [Folder::new(), Folder::new()];
    let (near, far) = (Core::start(&folders[0]).await, Core::start(&folders[1]).await);
    let [_, far_id] = link(&near, &far, |card| card).await;
    let mut asked = 0;
    while near.attempt::<Check>(json!({ "coreId": far_id })).await.is_ok() {
        asked += 1;
        assert!(asked <= 120, "it is still answered");
    }
    assert!(asked > 80, "it may ask more than {asked} times in a minute");
}

/// What a machine said before it was sent away comes back after: as often as somebody else may ask, and each thing once.
#[tokio::test]
async fn a_machine_that_was_sent_away_waits_as_soon_as_a_stranger() {
    let folders = [Folder::new(), Folder::new()];
    let (mut host, mut guest) = (Core::start(&folders[0]).await, Core::start(&folders[1]).await);
    let (host_id, guest_id) = join(&mut host, &mut guest).await;
    let (here, mut asks) = app(&guest, &host_id).await;
    host.crash().await;
    let mut carried = vec![];
    let check = async {
        // Several at once: Windows takes two seconds to say that nobody is there, and what is a minute old is not heard.
        for _ in 0..5 {
            join_all((0..26).map(|_| guest.refused::<Check>(json!({ "coreId": host_id })))).await;
        }
    };
    let keep = async {
        while let Some(Carry { request_id, body, signature, .. }) = asked(&mut asks).await {
            let response = Carried { status: 503, body: String::new(), signature: String::new() };
            here.call::<Reply>(&ReplyParams { request_id, response }).await.unwrap();
            carried.push(ForwardParams { core_id: guest_id.clone(), body, signature });
        }
    };
    tokio::select! {
        () = check => {}
        () = keep => panic!("the app is still there"),
    }

    let host = Core::start(&folders[0]).await;
    host.call::<Remove>(MachineParams { core_id: guest_id.clone() }).await;
    let mut said = vec![];
    for question in &carried {
        said.push(host.client.call::<Forward>(question).await.unwrap().status);
        assert_eq!(host.client.call::<Forward>(question).await.unwrap().status, 403, "it was said before");
    }
    let heard = said.iter().take_while(|status| **status == 410).count();
    assert!((80..=120).contains(&heard) && said[heard..].iter().all(|status| *status == 429), "{said:?}");
}

/// The app that is connected to both reaches a machine of the group where the other one cannot, and reads nothing of it.
#[tokio::test]
async fn an_app_carries_within_a_group_when_nothing_else_does() {
    let folders = [Folder::new(), Folder::new()];
    let (mut host, mut guest) = (Core::start(&folders[0]).await, Core::start(&folders[1]).await);
    let (host_id, guest_id) = join(&mut host, &mut guest).await;
    let far = End::new(&mut guest, &folders[1], &guest_id).await;
    let near = End::new(&mut host, &folders[0], &host_id).await;
    let peer = Peer { read_threads: Some(true), ..host.call::<Identity>(Empty {}).await };
    guest.call::<Trust>(TrustParams { peer }).await;
    let (here, mut asks) = app(&host, &guest_id).await;
    guest.crash().await;

    let page = serde_json::from_value(json!({ "threadId": near.thread, "target": far.address() })).unwrap();
    let brought = async {
        let carry = asked(&mut asks).await.unwrap();
        assert!(!carry.body.contains("directory") && !carry.body.contains(&far.thread.to_string()), "{}", carry.body);
        let guest = Core::start(&folders[1]).await;
        bring(&here, &guest.client, carry).await;
        guest
    };
    let (read, _guest) = tokio::join!(host.client.call::<Read>(&page), brought);
    assert_eq!(read.unwrap().entries[0].text, "I paint the shed");
}

/// What two machines had by hand would outlive their group, so the group takes its place, and what each may read with it.
#[tokio::test]
async fn a_link_ends_once_its_machine_is_in_the_group() {
    let folders = [Folder::new(), Folder::new()];
    let (mut near, mut far) = (Core::start(&folders[0]).await, Core::start(&folders[1]).await);
    let [_, far_id] = link(&near, &far, |card| card).await;
    let peer = Peer { read_threads: Some(true), ..far.call::<Identity>(Empty {}).await };
    near.call::<Trust>(TrustParams { peer }).await;
    let (near_id, _) = join(&mut near, &mut far).await;
    for core in [&near, &far] {
        assert!(core.call::<Peers>(Empty {}).await.is_empty());
    }
    let ends = [End::new(&mut near, &folders[0], &near_id).await, End::new(&mut far, &folders[1], &far_id).await];
    let page = |from: usize, of: usize| json!({ "threadId": ends[from].thread, "target": ends[of].address() });
    assert_eq!(far.ask::<Read>(page(1, 0)).await.entries[0].text, "I paint the shed");
    let refused = near.refused::<Read>(page(0, 1)).await.message;
    assert!(refused.contains("not allowed to read"), "{refused}");

    near.call::<Remove>(MachineParams { core_id: far_id }).await;
    far.refused::<Read>(page(1, 0)).await;
}
