//! A phone of its owner at the machines of a group.

use super::{add, join, link};
use crate::{
    core::{Core, Folder, soon},
    devices::{Browser, Phone, delivery, refusal},
};
use api::{
    ById, Empty, Time,
    core::Hello,
    devices::{List, Pair, PairParams},
    group::{Get, GetTicket, Invite, Join, JoinParams, RevokeDevice, TicketParams},
    push::{self, Kind},
};
use client::Client;
use tokio::net::TcpListener;

#[tokio::test]
async fn a_device_was_last_here_when_it_left_and_never_comes_back_once_removed() {
    let folders = [Folder::new(), Folder::new()];
    let (mut core, mut other) = (Core::start(&folders[0]).await, Core::start(&folders[1]).await);
    let (own, elsewhere) = join(&mut core, &mut other).await;
    let phone = Phone::new();
    let client = add(&phone, &core).await;
    let why = client.call::<GetTicket>(&TicketParams { core_id: elsewhere, url: None }).await.unwrap_err();
    assert!(why.message.contains("has a key"), "{}", why.message);
    let seen = async |core: &Core| core.call::<Get>(Empty {}).await.unwrap().devices.remove(0);
    let here = seen(&core).await;
    assert_eq!((here.online, here.added_at.is_some()), (Some(true), true));
    let let_in = core.call::<List>(Empty {}).await;
    assert_eq!(here.sessions, let_in.iter().map(|session| session.id).collect::<Vec<_>>());
    drop(client);
    soon("it left just now", async || {
        let gone = seen(&core).await;
        gone.online == Some(false) && gone.last_seen_at > here.last_seen_at
    })
    .await;
    assert_eq!(seen(&core).await.added_at, here.added_at);
    Client::open(&core.url, &phone.proof(&own, Time::now())).await.unwrap();

    // The link is still good for another device.
    core.call::<RevokeDevice>(ById { id: phone.id.clone() }).await;
    let grant = link(&core).await;
    assert_eq!(refusal(&core, &phone.offer(&grant)).await.data.unwrap()["reason"], "device-revoked");
    Client::open(&core.url, &Phone::new().offer(&grant)).await.unwrap();
}

/// It goes to every machine at once, and one of them can hear of it from the others after it came.
#[tokio::test]
async fn a_device_faster_than_its_group_waits_at_the_door() {
    let folders = [Folder::new(), Folder::new()];
    let (mut core, mut other) = (Core::start(&folders[0]).await, Core::start(&folders[1]).await);
    let (_, elsewhere) = join(&mut core, &mut other).await;
    let phone = Phone::new();
    let hello = phone.proof(&elsewhere, Time::now());
    let (there, _here) = tokio::join!(Client::open(&other.url, &hello), add(&phone, &core));
    there.expect("the group tells of it in time");
}

#[tokio::test]
async fn news_reach_a_phone_through_the_machine_it_listens_to() {
    let folders = [Folder::new(), Folder::new()];
    let service = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = service.local_addr().unwrap().to_string();
    let host = Core::start_with(&folders[0], [("BOITE_WEB", address)]).await;
    let (phone, browser) = (Phone::new(), Browser::new());
    let client = add(&phone, &host).await;
    client.call::<push::Subscribe>(&browser.subscription()).await.unwrap();

    // It reaches no push service itself.
    let mut guest = Core::start(&folders[1]).await;
    let invite = host.call::<Invite>(Empty {}).await.invite;
    let own = guest.call::<Join>(JoinParams { invite }).await.own;
    Client::open(&guest.url, &phone.proof(&own, Time::now())).await.unwrap();
    let thread = guest.thread(&folders[1]).await.id;
    guest.turn(thread, "Say this back").await;
    let news = browser.open(&delivery(&service, 201).await.1);
    assert_eq!((news.thread_id, news.core, news.kind), (Some(thread), Some(own), Some(Kind::Finished)));
}

/// A phone without a key hears of every machine through the one that has its page.
#[tokio::test]
async fn an_older_phone_is_notified_where_it_was_paired() {
    let folders = [Folder::new(), Folder::new()];
    let (mut core, mut other) = (Core::start(&folders[0]).await, Core::start(&folders[1]).await);
    let (_, elsewhere) = join(&mut core, &mut other).await;
    let link = core.call::<Pair>(PairParams::default()).await;
    let hello = Hello { device: None, nonce: None, ..Phone::new().offer(&link.grant) };
    let (client, ..) = Client::open(&core.url, &hello).await.unwrap();
    let ticket = client.call::<GetTicket>(&TicketParams { core_id: elsewhere, url: None }).await.unwrap().ticket;
    let hello = Hello { grant: None, ticket: Some(ticket), ..hello };
    let (there, ..) = Client::open(&other.url, &hello).await.unwrap();
    let browser = Browser::new();
    let why = there.call::<push::Subscribe>(&browser.subscription()).await.unwrap_err();
    assert!(why.message.contains("the machine it was paired with"), "{}", why.message);
    client.call::<push::Subscribe>(&browser.subscription()).await.unwrap();
}
