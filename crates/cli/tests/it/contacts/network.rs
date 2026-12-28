//! The ways in that an owner opens for others: a share in Tailscale, three routes on the internet, and a door on the
//! local network.

use super::{NEAR, Person, meet, rewritten, said};
use crate::{
    core::{Core, Folder, soon},
    group::AsItIs,
    mcp::site::{Asked, Said, Site},
};
use api::{
    Empty,
    contacts::{CancelInvites, FunnelStatus, Get, Invite, Join, Reachable, Share, State, TailscaleKey, Updated, Via},
    devices::{FirewallState, FirewallStatus},
    policy,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::TcpStream,
    thread,
    time::{Duration, Instant},
};

/// What Tailscale says of a machine that others may reach by its name.
pub const NAMED: &str = r#"{"BackendState":"Running","Self":{"DNSName":"box.tail0.ts.net.","TailscaleIPs":["100.64.0.7"]},"CertDomains":["box.tail0.ts.net"]}"#;
const PAGE: &str = "https://login.tailscale.com/admin/invite/i1";

/// The internet, with the servers of names and the one of Tailscale.
async fn internet() -> Site {
    let json = |said: Value| (200, ("content-type", "application/json".into()), said.to_string());
    Site::open(move |asked: &Asked| -> Said {
        match &*asked.what {
            // Nobody says who holds the zone, so its name is asked for here too.
            "GET dns.google/resolve?name=ts.net&type=2" => json(json!({ "Status": 0 })),
            "GET dns.google/resolve?name=box.tail0.ts.net&type=1" => {
                json(json!({ "Status": 0, "Answer": [{ "type": 1, "data": "203.0.113.7" }] }))
            }
            // Funnel leads it to the core, which says so to whoever gives no name.
            "POST box.tail0.ts.net:8443/contacts/join" => {
                (403, ("content-type", "text/plain".into()), "x-boite-peer: expected a core id".into())
            }
            "GET api.tailscale.com/api/v2/tailnet/-/devices" => json(json!({ "devices": [
                { "nodeId": "n1", "name": "box.tail0.ts.net", "addresses": ["100.64.0.7"], "tags": [] },
            ] })),
            "GET api.tailscale.com/api/v2/tailnet/-/acl" => {
                json(json!({ "acls": [{ "action": "accept", "src": ["*"], "dst": ["*:*"] }] }))
            }
            "POST api.tailscale.com/api/v2/device/n1/device-invites" => json(json!([{ "inviteUrl": PAGE }])),
            "POST api.tailscale.com/api/v2/device-invites/-/accept" => json(json!({})),
            _ => (404, ("content-type", "text/plain".into()), String::new()),
        }
    })
    .await
}

impl Person {
    /// One of whom Tailscale says this, on an internet of the test.
    async fn on(site: &Site, name: &str, status: &str) -> Self {
        let person = Self::with(name, status, vec![("BOITE_WEB", site.address.clone())]).await;
        person.core.set(json!({ "contacts": true })).await;
        person
    }

    /// What is told of the contacts, once it is as it should be.
    async fn state(&mut self, mut wanted: impl FnMut(&State) -> bool) -> State {
        loop {
            let state = self.core.call::<Get>(Empty {}).await;
            if wanted(&state) {
                return state;
            }
            self.core.hear::<Updated>(|_| true).await;
        }
    }

    /// The routes that Tailscale has for this machine, in the order they were opened.
    fn routes(&self) -> Vec<String> {
        let routes = fs::read_to_string(self.folder.path().join("tailscale.routes")).unwrap_or_default();
        routes.lines().map(str::to_string).collect()
    }
}

fn routes_to(core: &Core) -> Vec<String> {
    ["/contacts/join", "/coordination/contact/link", "/agent-messages"]
        .map(|path| format!("{path} {}{path}", core.url))
        .into()
}

#[tokio::test]
async fn somebody_of_another_network_comes_in_by_three_routes_that_close_again() {
    let site = internet().await;
    let mut ada = Person::on(&site, "Ada", NAMED).await;
    let made = ada.core.ask::<Invite>(json!({ "internet": true })).await;
    assert_eq!((made.via, made.share), (Via::Internet, Share::None));
    rewritten(&made.link, |said| assert_eq!(said["u"], "https://box.tail0.ts.net:8443"));
    assert_eq!(ada.routes(), routes_to(&ada.core));
    let state = ada.state(|state| state.funnel.as_ref().is_some_and(|it| it.status == FunnelStatus::Ready)).await;
    assert_eq!(state.funnel.unwrap().url, "https://box.tail0.ts.net:8443");

    // Its Boite comes back at another port, and the link that somebody holds goes on leading to it.
    let mut ada = ada.away(async {}).await;
    ada.state(|state| state.funnel.as_ref().is_some_and(|it| it.status == FunnelStatus::Ready)).await;
    soon("the routes follow", async || ada.routes() == routes_to(&ada.core)).await;

    assert_eq!(ada.core.call::<CancelInvites>(Empty {}).await.cancelled, 1);
    ada.state(|state| state.funnel.is_none()).await;
    soon("nothing is left open", async || ada.routes().is_empty()).await;

    // What was served before stays, and an invitation that comes to nothing opens nothing.
    fs::write(ada.folder.path().join("tailscale.status"), r#"{"BackendState":"NeedsLogin"}"#).unwrap();
    let why = ada.core.refused::<Invite>(json!({ "internet": true })).await.message;
    assert_eq!(why, "contacts.invite: Tailscale is not connected on this machine; sign in, then invite again");
    assert_eq!(ada.routes(), [""; 0]);
}

#[tokio::test]
async fn a_route_that_could_not_be_closed_is_closed_later() {
    let site = internet().await;
    let ada = Person::on(&site, "Ada", NAMED).await;
    ada.core.ask::<Invite>(json!({ "internet": true })).await;
    let program = ada.folder.path().join(if cfg!(windows) { "tailscale.cmd" } else { "tailscale" });
    let works = fs::read(&program).unwrap();
    let fails =
        if cfg!(windows) { "@type nul > \"%~dpn0.tried\" & exit /b 1\r\n" } else { "touch \"$0.tried\"; exit 1\n" };
    fs::write(&program, fails).unwrap();
    assert_eq!(ada.core.call::<CancelInvites>(Empty {}).await.cancelled, 1);
    soon("it is tried", async || program.with_extension("tried").exists()).await;
    let (open, before) = (ada.routes(), routes_to(&ada.core));
    assert_eq!(open, before);
    let ada = ada.away(async { fs::write(&program, works).unwrap() }).await;
    soon("nothing is left open", async || ada.routes().is_empty()).await;
}

/// Ada's machine gets another name. Bob, who calls it by the one before, hears of that while he still can.
#[tokio::test]
async fn one_who_calls_hears_of_another_name() {
    let (ada, mut bob) = (Person::new("Ada").await, Person::new("Bob").await);
    let (ada, [ada_id, _]) = meet(ada, &mut bob).await;
    fs::write(ada.folder.path().join("tailscale.status"), NAMED).unwrap();
    let (ada, _) = ada.invite().await;
    let url = ada.core.url.replace("127.0.0.1", "box.tail0.ts.net");
    bob.until(&ada_id, |one| one["url"] == *url).await;
}

#[tokio::test]
async fn an_owner_without_tailscale_reads_what_to_do() {
    let site = internet().await;
    let nameless = r#"{"BackendState":"Running","Self":{"DNSName":"","TailscaleIPs":["100.64.0.7"]}}"#;
    // The app tells these three apart by how they begin.
    for (status, internet, words) in [
        (r#"{"BackendState":"Stopped"}"#, false, "contacts.invite: this machine is not on a tailnet; "),
        (nameless, false, "contacts.invite: Tailscale gave this machine no name"),
        (nameless, true, "contacts.invite: Tailscale gave this machine no name"),
    ] {
        let ada = Person::on(&site, "Ada", status).await;
        let why = ada.core.refused::<Invite>(json!({ "internet": internet })).await.message;
        assert!(why.starts_with(words), "{why}");
    }
    let ada = Person::with("Ada", NAMED, vec![("BOITE_TAILSCALE_CLI", String::new())]).await;
    ada.core.set(json!({ "contacts": true })).await;
    if ada.core.call::<Get>(Empty {}).await.tailscale.fqdn.is_none() {
        let why = ada.core.refused::<Invite>(json!({ "internet": true })).await.message;
        assert!(why.starts_with("contacts.invite: the tailscale command was not found"), "{why}");
    }
}

#[tokio::test]
async fn a_key_of_tailscale_shares_the_machine_with_whoever_is_invited() {
    let site = internet().await;
    let (ada, mut bob) = (Person::on(&site, "Ada", NAMED).await, Person::on(&site, "Bob", NEAR).await);
    let key = ["tskey", "api", "nobodys-0123456789"].join("-");
    let why = ada.core.refused::<TailscaleKey>(json!({ "key": "nobodys" })).await;
    assert_eq!(why.message, "key: expected a Tailscale API key starting with tskey-, or null to clear it");
    let kept = ada.core.ask::<TailscaleKey>(json!({ "key": key })).await;
    assert_eq!((kept.fqdn.as_deref(), kept.api_key), (Some("box.tail0.ts.net"), true));
    assert_eq!(kept.policy, Reachable::Open, "everybody reaches everything in this tailnet");
    assert!(kept.policy_fix.unwrap().contains(&format!("100.64.0.7:{}", ada.core.url.rsplit(':').next().unwrap())));

    let made = ada.core.ask::<Invite>(json!({})).await;
    assert_eq!((made.share, made.via), (Share::Created { url: PAGE.into() }, Via::Tailnet));
    let link = rewritten(&made.link, |said| {
        assert_eq!(said["s"], PAGE);
        said["u"] = json!(said["u"].as_str().unwrap().replace("box.tail0.ts.net", "localhost"));
    });
    bob.core.ask::<TailscaleKey>(json!({ "key": key })).await;
    bob.core.ask::<Join>(json!({ "link": link })).await;
    bob.linked(&ada.id().await).await;
    let taken = site.asked("device-invites/-/accept");
    assert_eq!(taken.iter().map(Asked::json).collect::<Vec<_>>(), [json!([{ "invite": PAGE }])]);
    assert!(
        site.asked("api.tailscale.com").iter().all(|asked| asked.header("authorization") == format!("Bearer {key}"))
    );

    // It is in one file that nobody else reads, and nowhere else.
    let data = ada.folder.data();
    let read = |name: &str| {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            match fs::read(data.join(name)) {
                // ERROR_LOCK_VIOLATION: SQLite locks a part of its files on Windows for as long as a change takes.
                Err(error) if cfg!(windows) && error.raw_os_error() == Some(33) && Instant::now() < end => {
                    thread::sleep(Duration::from_millis(10));
                }
                read => return read.unwrap(),
            }
        }
    };
    let holds = |name: &str| read(name).windows(key.len()).any(|bytes| bytes == key.as_bytes());
    assert!(holds("contacts-tailscale-key"));
    let others = fs::read_dir(&data).unwrap().map(|file| file.unwrap()).filter(|file| file.path().is_file());
    for file in
        others.map(|file| file.file_name().into_string().unwrap()).filter(|name| name != "contacts-tailscale-key")
    {
        assert!(!holds(&file), "{file} has the key");
    }
    assert!(!ada.core.ask::<TailscaleKey>(json!({ "key": null })).await.api_key);
    assert!(!data.join("contacts-tailscale-key").exists());
}

#[tokio::test]
async fn a_machine_that_is_not_found_yet_says_when_to_try_again() {
    let site = internet().await;
    let (ada, bob) = (Person::on(&site, "Ada", NAMED).await, Person::on(&site, "Bob", NEAR).await);
    let made = ada.core.ask::<Invite>(json!({ "share": false })).await;
    let link = rewritten(&made.link, |said| said["u"] = json!("https://desk.invalid:8443"));
    let why = bob.core.refused::<Join>(json!({ "link": link })).await;
    assert!(why.message.starts_with("could not find Ada at https://desk.invalid:8443: "), "{}", why.message);
    assert_eq!(why.data.unwrap()["retryAfterMs"], 5000);
    // One that is there and answers no longer says nothing of the kind.
    let link = rewritten(&made.link, |said| said["u"] = json!("http://localhost:9"));
    let why = bob.core.refused::<Join>(json!({ "link": link })).await;
    assert!(why.message.starts_with("could not reach Ada at http://localhost:9: "), "{}", why.message);
    assert!(why.data.is_none());
}

/// Two people at the same table: one calls the other by its number on the local network.
async fn share_a_table(mut host: Person, mut guest: Person) {
    for person in [&host, &guest] {
        person.core.set(json!({ "contacts": true })).await;
    }
    let ids = [host.id().await, guest.id().await];
    let lan = host.core.call::<AsItIs<Get>>(Empty {}).await["lan"].clone();
    if lan["url"].is_null() {
        // This machine is on no such network, and says so.
        let why = host.core.refused::<AsItIs<Invite>>(json!({ "lan": true })).await.message;
        assert!(why.starts_with("contacts.invite: this machine has no private local network address"), "{why}");
        return;
    }
    let made = host.core.ask::<AsItIs<Invite>>(json!({ "lan": true })).await;
    assert_eq!((&made["via"], &made["share"]["status"]), (&json!("lan"), &json!("none")));
    let link = made["link"].as_str().unwrap();
    rewritten(link, |said| assert_eq!((&said["v"], &said["n"], &said["u"]), (&json!(2), &json!("lan"), &lan["url"])));
    let joined = guest.core.ask::<AsItIs<Join>>(json!({ "link": link })).await;
    assert_eq!((&joined["url"], &joined["lan"]), (&lan["url"], &json!(true)));
    assert_eq!(host.linked(&ids[1]).await["lan"], true);
    guest.linked(&ids[0]).await;
    host.say(&ids[1], "hello").await;
    assert_eq!(host.talk(&ids[1]).await, [said("out", "hello", "delivered")]);
    guest.say(&ids[0], "good-day").await;
    assert_eq!(guest.talk(&ids[0]).await[1], said("out", "good-day", "delivered"));
}

/// Whether this machine lets anybody in: Windows keeps a network shut that it takes for a public one.
async fn is_open(person: &Person) -> bool {
    let state = person.core.call::<FirewallStatus>(Empty {}).await.state;
    let is_open = matches!(state, FirewallState::Ready | FirewallState::Unsupported);
    if !is_open {
        eprintln!("skipped: the firewall of this machine is shut ({state:?})");
    }
    is_open
}

#[tokio::test]
#[cfg_attr(windows, ignore = "the firewall keeps the door closed until somebody allows this program")]
async fn two_people_meet_on_the_local_network() {
    let ada = Person::new("Ada").await;
    if !is_open(&ada).await {
        return;
    }
    share_a_table(ada, Person::new("Bob").await).await;
    let Some(shipped) = Person::shipped("Bob").await else { return };
    share_a_table(Person::new("Ada").await, shipped).await;
    share_a_table(Person::shipped("Ada").await.unwrap(), Person::new("Bob").await).await;
}

/// What a machine answers there, if it does.
fn status(at: &str, path: &str) -> Option<u16> {
    let mut stream = TcpStream::connect_timeout(&at.parse().unwrap(), Duration::from_secs(2)).ok()?;
    let asked = format!("POST {path} HTTP/1.1\r\nHost: {at}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    let mut said = String::new();
    stream.write_all(asked.as_bytes()).ok()?;
    stream.read_to_string(&mut said).ok()?;
    said.split(' ').nth(1)?.parse().ok()
}

#[tokio::test]
#[cfg_attr(windows, ignore = "the firewall keeps the door closed until somebody allows this program")]
async fn the_door_on_the_local_network_is_for_contacts_and_the_administrator_shuts_it() {
    let office = Folder::new();
    let rules = office.path().join("policy.json");
    let env = vec![("BOITE_POLICY_FILE", rules.to_string_lossy().into_owned())];
    let mut ada = Person::with("Ada", NEAR, env).await;
    if !is_open(&ada).await {
        return;
    }
    ada.core.set(json!({ "contacts": true })).await;
    let Some(url) = ada.core.call::<Get>(Empty {}).await.lan.url else { return };
    let at = url.strip_prefix("http://").unwrap().to_string();
    let asks = |path: &str| status(&at, path);
    assert_eq!(asks("/"), None, "nobody is expected yet");
    let mut bob = Person::new("Bob").await;
    bob.core.set(json!({ "contacts": true })).await;
    let ids = [ada.id().await, bob.id().await];
    let link = ada.core.ask::<Invite>(json!({ "lan": true })).await.link;
    // It answers contacts, who prove who they are, and shows nothing of the rest.
    assert_eq!(["/", "/rpc", "/agent-messages"].map(asks), [Some(404), Some(404), Some(403)]);
    bob.core.ask::<Join>(json!({ "link": link })).await;
    ada.linked(&ids[1]).await;
    bob.linked(&ids[0]).await;

    fs::write(&rules, r#"{ "network": { "lan": false } }"#).unwrap();
    ada.core.call::<policy::Get>(Empty {}).await;
    bob.until(&ids[0], |one| one["link"] == "connecting").await;
    soon("the door closes", async || asks("/").is_none()).await;
    let why = ada.core.refused::<Invite>(json!({ "lan": true })).await.message;
    assert!(why.contains("network.lan"), "{why}");
    fs::write(&rules, "{}").unwrap();
    ada.core.call::<policy::Get>(Empty {}).await;
    bob.linked(&ids[0]).await;
}
