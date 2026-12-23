//! Where the machines of a group find one another, and how often one may ask something of another.

use super::{AsItIs, join, until};
use crate::{
    core::{Core, Folder, soon},
    devices::{Phone, refusal},
};
use api::{
    Empty, code,
    core::Hello,
    group::{Create, GetTicket, Invite, Join, JoinParams, Leave, MachineParams, NameParams, TicketParams, Updated},
    talk::{Check, ListContacts},
    threads::ThreadParams,
};
use client::Client;
use host::network::{Leads, addresses};
use serde_json::json;
use std::net::{TcpListener, TcpStream};

/// Where the network of the home finds a core, on a machine that has one and lets it in.
fn at_home(core: &Core) -> Option<String> {
    let home = addresses().unwrap().into_iter().find(|address| address.leads == Leads::Home);
    let Some(home) = home.filter(|_| !host::Firewall::IS_THERE) else {
        eprintln!("skipped: this machine is on no network of a home, or has a firewall to ask");
        return None;
    };
    Some(core.url.replace("127.0.0.1", &home.ip.to_string()))
}

fn answers(url: &str) -> bool {
    TcpStream::connect(url.trim_start_matches("http://")).is_ok()
}

#[tokio::test]
async fn a_group_opens_the_network_of_the_home_for_as_long_as_it_lasts() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let Some(home) = at_home(&core) else { return };
    assert!(!answers(&home));
    core.call::<Create>(NameParams { name: "Home".into() }).await;
    until(&mut core, |group| group.as_ref().unwrap().cores[0].addresses.contains(&home)).await;
    assert!(answers(&home));
    core.call::<Leave>(Empty {}).await;
    soon("the network is closed", async || !answers(&home)).await;
    core.stop().await;

    // An administrator closes it whatever the owner says, on the command line too.
    let policy = folder.path().join("policy.json");
    std::fs::write(&policy, json!({ "network": { "lan": false } }).to_string()).unwrap();
    let env = [("BOITE_POLICY_FILE", policy.to_str().unwrap().to_string())];
    let core = Core::start_as(&folder, &["--host", "0.0.0.0"], env).await;
    core.call::<Create>(NameParams { name: "Home".into() }).await;
    let guest = Core::start(&Folder::new()).await;
    let invite = core.call::<Invite>(Empty {}).await.invite;
    let group = guest.call::<Join>(JoinParams { invite }).await;
    let there = group.cores.iter().find(|machine| machine.core_id != group.own).unwrap();
    assert_eq!(there.addresses, [&*core.url]);
    assert!(!answers(&home.replace(home.rsplit(':').next().unwrap(), core.url.rsplit(':').next().unwrap())));
}

#[tokio::test]
async fn machines_find_one_another_over_ipv6() {
    if TcpListener::bind("[::1]:0").is_err() {
        return eprintln!("skipped: this machine has no IPv6");
    }
    let folders = [Folder::new(), Folder::new()];
    let mut host = Core::start_as(&folders[0], &["--host", "::1"], []).await;
    let mut guest = Core::start_as(&folders[1], &["--host", "::1"], []).await;
    assert!(host.url.starts_with("http://[::1]:"), "{}", host.url);
    let (host_id, guest_id) = join(&mut host, &mut guest).await;
    host.call::<Check>(MachineParams { core_id: guest_id }).await;
    guest.call::<Check>(MachineParams { core_id: host_id }).await;
}

/// Whoever asks too much is told so, and is heard again a minute later.
async fn crowded(mut near: Core, mut far: Core, folders: &[Folder; 2]) {
    join(&mut far, &mut near).await;
    let thread_id = near.thread(&folders[0]).await.id;
    near.set(json!({ "coordinationReach": "group" })).await;
    let mut asked = 0;
    let unheard = loop {
        let found = near.call::<AsItIs<ListContacts>>(ThreadParams { thread_id }).await;
        asked += 1;
        match found["unavailable"].as_array() {
            Some(names) if !names.is_empty() => break names.len(),
            _ => assert!(asked <= 120, "it is still answered"),
        }
    };
    assert_eq!(unheard, 1);
    assert!(asked > 80, "a machine has more than {asked} questions in a minute");
}

#[tokio::test]
async fn a_machine_that_asks_too_much_waits() {
    let folders = [Folder::new(), Folder::new()];
    crowded(Core::start(&folders[0]).await, Core::start(&folders[1]).await, &folders).await;
}

#[tokio::test]
async fn a_machine_that_did_not_change_yet_waits_too() {
    let folders = [Folder::new(), Folder::new()];
    let Some(shipped) = Core::shipped(&folders[0]).await else { return };
    crowded(shipped, Core::start(&folders[1]).await, &folders).await;
}

#[tokio::test]
async fn invitations_are_not_tried_without_end() {
    let folders = [Folder::new(), Folder::new()];
    let [host, guest] = [Core::start(&folders[0]).await, Core::start(&folders[1]).await];
    host.call::<Create>(NameParams { name: "Home".into() }).await;
    let invite = host.call::<Invite>(Empty {}).await.invite;
    guest.call::<Join>(JoinParams { invite: invite.clone() }).await;
    guest.call::<Leave>(Empty {}).await;
    let mut said = vec![];
    for _ in 0..30 {
        let refused = guest.refused::<Join>(json!({ "invite": invite })).await;
        assert_eq!((refused.code, &refused.data.unwrap()["field"]), (code::REFUSED, &json!("invite")));
        said.push(refused.message);
    }
    let last = said.pop().unwrap();
    assert!(said.iter().all(|why| why.contains("was already used")), "{said:?}");
    assert!(last.starts_with("No machine accepted the invitation"), "{last}");
}

#[tokio::test]
async fn a_ticket_counts_once_even_after_a_restart() {
    let folders = [Folder::new(), Folder::new()];
    let [mut host, mut guest] = [Core::start(&folders[0]).await, Core::start(&folders[1]).await];
    let (_, guest_id) = join(&mut host, &mut guest).await;
    // Until the addresses of a machine that just joined are settled, the ticket may be for one that it gives no more.
    let hello = loop {
        let ticket = host.call::<GetTicket>(TicketParams { core_id: guest_id.clone(), url: None }).await;
        let hello = Hello { ticket: Some(ticket.ticket), ..Phone::new().offer("") };
        let hello = Hello { grant: None, device: None, nonce: None, ..hello };
        match Client::open(&guest.url, &hello).await {
            Ok(_) => break hello,
            Err(why) => assert!(why.to_string().contains("an address this machine does not give"), "{why}"),
        }
        host.hear::<Updated>(|_| true).await;
    };
    let port = guest.url.rsplit(':').next().unwrap().to_string();
    guest.crash().await;
    let mut guest = Core::start_as(&folders[1], &["--port", &port], []).await;
    // It gives the address of the home again once it listens there.
    let why = loop {
        let why = refusal(&guest, &hello).await;
        if !why.message.contains("an address this machine does not give") {
            break why;
        }
        guest.hear::<Updated>(|_| true).await;
    };
    assert_eq!((why.code, why.message.contains("was already used")), (code::UNAUTHORIZED, true), "{why:?}");
}
