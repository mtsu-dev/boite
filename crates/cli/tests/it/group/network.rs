//! Where the machines of a group find one another, and how often one may ask something of another.

use super::{AsItIs, join, until};
use crate::{
    contacts::doors::{ASK, Road},
    core::{Core, Folder, soon},
    devices::{Phone, knock, refusal},
    links::{self, app},
};
use api::{
    Empty, code,
    core::Hello,
    group::{Create, GetTicket, Invite, Join, JoinParams, Leave, MachineParams, NameParams, TicketParams},
    talk::{Check, ListContacts, Read},
};
#[cfg(windows)]
use api::{devices::FirewallStatus, group::Get};
use client::Client;
use futures_util::future::join_all;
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
    let core = Core::start(&folder).await;
    let Some(home) = at_home(&core) else { return };
    assert!(!answers(&home));
    let group = core.call::<Create>(NameParams { name: "Home".into() }).await;
    assert!(group.cores[0].addresses.contains(&home) && answers(&home), "the others hear it first: {group:?}");
    core.call::<Leave>(Empty {}).await;
    // The doors may still be about to close when another group starts.
    for _ in 0..40 {
        core.call::<Create>(NameParams { name: "Home".into() }).await;
        assert!(answers(&home), "whoever comes now finds nobody");
        core.call::<Leave>(Empty {}).await;
    }
    soon("the network is closed", async || !answers(&home)).await;
    core.stop().await;

    // An administrator closes it whatever the owner says, on the command line too.
    let policy = folder.path().join("policy.json");
    std::fs::write(&policy, json!({ "network": { "lan": false } }).to_string()).unwrap();
    let env = [("BOITE_POLICY_FILE", policy.to_str().unwrap().to_string())];
    let core = Core::start_as(&folder, &["--host", "0.0.0.0"], env).await;
    core.call::<Create>(NameParams { name: "Home".into() }).await;
    let other = Folder::new();
    let guest = Core::start(&other).await;
    let invite = core.call::<Invite>(Empty {}).await.invite;
    let group = guest.call::<Join>(JoinParams { invite }).await;
    let there = group.cores.iter().find(|machine| machine.core_id != group.own).unwrap();
    assert_eq!(there.addresses, [&*core.url]);
    assert!(!answers(&home.replace(home.rsplit(':').next().unwrap(), core.url.rsplit(':').next().unwrap())));
}

/// Another machine sends away whoever it let in by an address that this one names no more.
#[cfg(windows)]
#[tokio::test]
async fn a_group_names_its_addresses_once_the_firewall_was_asked() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let made = core.call::<Create>(NameParams { name: "Home".into() }).await.cores.remove(0).addresses;
    // Asking what the firewall says takes seconds there, and asks it again.
    let firewall = core.call::<FirewallStatus>(Empty {}).await;
    let now = core.call::<Get>(Empty {}).await.unwrap().cores.remove(0).addresses;
    assert_eq!(now, made, "{firewall:?}");
    let is_open = made.iter().any(|address| !address.contains("127.0.0.1"));
    assert_eq!(is_open, !firewall.allowed.is_empty(), "{made:?}, {firewall:?}");
    if !is_open {
        eprintln!(
            "NOT TESTED, the firewall of this computer lets nobody in: a group that names more than the loopback"
        );
    }
    core.stop().await;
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

/// Whoever asks too much is told so, and is heard again a minute later. Its agents hear what it `says` of that.
async fn crowded(mut near: Core, mut far: Core, folders: &[Folder; 2], says: &str) {
    let (far_id, _) = join(&mut far, &mut near).await;
    let thread_id = near.thread(&folders[0]).await.id;
    near.set(json!({ "coordinationReach": "group" })).await;
    // What stands before a machine is one more address of it, once a page was opened there.
    let road = Road::by("127.0.0.2", &far.url).await.ok();
    if let Some(Road { url, .. }) = &road {
        let page = format!("Host: {}\r\nOrigin: {url}", url.strip_prefix("http://").unwrap());
        far.set(json!({ "browserOrigins": [url] })).await;
        let [here, there] = [&near, &far].map(|core| core.url.strip_prefix("http://").unwrap().to_string());
        assert_eq!(knock(&there, &page), 4001);
        until(&mut near, |_| knock(&here, &page) == 4001).await;
    }

    let list = json!({ "threadId": thread_id });
    let mut asked = 0;
    loop {
        // A few at once, as its agents would.
        let found = join_all((0..8).map(|_| near.ask::<AsItIs<ListContacts>>(list.clone()))).await;
        let answered = found.iter().filter(|found| found["unavailable"] == json!([])).count();
        asked += answered;
        assert!(asked <= 600, "it is still answered");
        if answered < found.len() {
            break;
        }
    }
    assert!(asked > 480, "a machine has more than {asked} questions in a minute");

    // It says so for itself, so nobody else is asked to reach it: no other address of it, and no app.
    let (_app, mut asks) = app(&near, &far_id).await;
    let before = road.as_ref().map(|road| road.times(ASK));
    let page = json!({ "threadId": thread_id, "target": { "coreId": far_id, "threadId": thread_id } });
    let refused = tokio::select! {
        refused = near.refused::<Read>(page) => refused.message,
        _ = links::asked(&mut asks) => panic!("the app is asked"),
    };
    assert!(refused.ends_with(says), "{refused}");
    assert_eq!(road.as_ref().map(|road| road.times(ASK)), before);
}

#[tokio::test]
async fn a_machine_that_asks_too_much_waits() {
    let folders = [Folder::new(), Folder::new()];
    let (near, far) = (Core::start(&folders[0]).await, Core::start(&folders[1]).await);
    crowded(near, far, &folders, ": this machine asked too much this minute").await;
}

#[tokio::test]
async fn a_machine_that_did_not_change_yet_waits_too() {
    let folders = [Folder::new(), Folder::new()];
    let Some(shipped) = Core::shipped(&folders[0]).await else { return };
    crowded(shipped, Core::start(&folders[1]).await, &folders, " did not answer the read").await;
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
    let ticket = host.call::<GetTicket>(TicketParams { core_id: guest_id, url: None }).await.ticket;
    let hello = Hello { ticket: Some(ticket), ..Phone::new().offer("") };
    let hello = Hello { grant: None, device: None, nonce: None, ..hello };
    Client::open(&guest.url, &hello).await.unwrap();
    let port = guest.url.rsplit(':').next().unwrap().to_string();
    guest.crash().await;
    let guest = Core::start_as(&folders[1], &["--port", &port], []).await;
    let why = refusal(&guest, &hello).await;
    assert_eq!((why.code, why.message.contains("was already used")), (code::UNAUTHORIZED, true), "{why:?}");
}
