//! Who may talk to a core, and for how long.

mod door;
mod pace;
mod push;
mod reads;

pub use door::knock;
pub use push::{Browser, delivery, posted};

use crate::{
    commands::at_the_server,
    core::{Core, Folder, record, script, shut_down, soon},
    workspace::fetch,
};
use api::{
    Empty, PROTOCOL, Problem, ThreadId, Time,
    agent::Where,
    artifacts::{Block, BlockParams},
    browser, code,
    core::{DeviceHello, Hello, Named, Principal},
    devices::{
        EnableParams, FirewallState, FirewallStatus, List, NetworkChanged, Pair, PairParams, Revoke, RevokeParams,
        Role, SessionState, SessionsUpdated, TailnetDisable, TailnetEnable, TailnetState, TailnetStatus,
    },
    questions::{self, AnswerParams, Ask, AskParams, Asked, QuestionAnswer},
    settings,
    threads::{self, ThreadParams},
    turns::{self, TurnStatus},
};
use base64::{Engine, prelude::BASE64_STANDARD as BASE64, prelude::BASE64_URL_SAFE_NO_PAD as BASE64_URL};
use client::{Client, Events};
use host::task::spawn_blocking;

use ring::{
    digest::{SHA256, digest},
    rand::SystemRandom,
    signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey},
};
use serde_json::json;
use std::net::{SocketAddr, TcpStream, UdpSocket};
use tokio::task::JoinSet;

/// `printenv` is how the agent shows what it was started with.
#[tokio::test]
async fn an_agent_speaks_for_its_conversation_until_that_is_put_away() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread_id = core.thread(&folder).await.id;
    let turn = core.prompt(thread_id, "/run printenv BOITE_AGENT_TOKEN\n/ask ready?").await;
    let ready = core.hear::<Asked>(|_| true).await.0;
    let token = core.last_words(thread_id).await.trim().to_string();
    let kept = "SELECT count(*) FROM runs, doors WHERE instr(data || key, ?1)";
    assert_eq!(folder.journal().query_row(kept, [&token], |row| row.get(0)), Ok(0), "the journal has only its hash");

    let (agent, welcome, _) = Client::connect(&core.url, &token, "boite").await.unwrap();
    assert_eq!((welcome.principal, welcome.thread_id), (Principal::Agent, Some(thread_id)));
    assert_eq!(
        agent.call::<Where>(&ThreadParams { thread_id }).await.unwrap().title,
        "/run printenv BOITE_AGENT_TOKEN"
    );
    let other = agent.call::<Where>(&ThreadParams { thread_id: ThreadId::new() }).await;
    assert_eq!(other.unwrap_err().code, code::REFUSED);
    let whole = serde_json::from_value(serde_json::json!({ "threadId": thread_id })).unwrap();
    assert_eq!(agent.call::<threads::Get>(&whole).await.unwrap_err().code, code::REFUSED);
    let switch = json!({ "threadId": thread_id, "action": { "kind": "profile-switch", "profile": "default" } });
    let switch = serde_json::from_value(switch).unwrap();
    assert_eq!(agent.call::<browser::Command>(&switch).await.unwrap_err().code, code::REFUSED);

    core.crash().await;
    let mut core = Core::start(&folder).await;
    let (agent, _, mut events) = Client::connect(&core.url, &token, "boite").await.unwrap();
    let options = vec!["Blue".into(), "Red".into()];
    let aside =
        AskParams { thread_id, text: "Which one?".into(), options, multiple: false.into(), open: None, decision: None };
    let question_id = agent.call::<Ask>(&aside).await.unwrap().question_id;

    core.reply(&ready, "yes").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    let runs = || folder.journal().query_row("SELECT count(*) FROM runs", [], |row| row.get::<_, i64>(0)).unwrap();
    soon("its agent ends", async || runs() == 0).await;
    Client::connect(&core.url, &token, "boite").await.expect("what the agent left behind still speaks for it");

    let open = core.call::<questions::List>(serde_json::from_str("{}").unwrap()).await;
    assert_eq!(open.iter().map(|question| question.id).collect::<Vec<_>>(), [question_id]);
    let red = QuestionAnswer { option_ids: vec!["2".into()], ..QuestionAnswer::default() };
    core.call::<questions::Answer>(AnswerParams::new(thread_id, question_id, red)).await;
    core.hear::<turns::Finished>(|_| true).await;
    assert_eq!(core.last_words(thread_id).await.trim(), "> Which one?\n\nRed");
    assert!(core.call::<questions::List>(serde_json::from_str("{}").unwrap()).await.is_empty());

    core.ask::<threads::Archive>(json!({ "threadId": thread_id })).await;
    while events.next().await.is_some() {}
    assert!(Client::connect(&core.url, &token, "boite").await.is_err(), "its token went with it");
    core.ask::<threads::Archive>(json!({ "threadId": thread_id, "archived": false })).await;
    assert_ne!(core.answer(thread_id, "/run printenv BOITE_AGENT_TOKEN").await.trim(), token);
    assert!(Client::connect(&core.url, &token, "boite").await.is_err(), "nor does it come back");
    core.stop().await;
}

/// A device with a key of its own.
pub struct Phone {
    key: Ed25519KeyPair,
    /// The 32 bytes it is made from.
    seed: Vec<u8>,
    pub public: String,
    pub id: String,
}

impl Phone {
    pub fn new() -> Self {
        let made = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let key = Ed25519KeyPair::from_pkcs8(made.as_ref()).unwrap();
        let public = BASE64_URL.encode(key.public_key());
        let id = hex(key.public_key().as_ref());
        Self { key, seed: made.as_ref()[16..48].into(), public, id }
    }

    fn sign(&self, text: &str) -> String {
        BASE64_URL.encode(self.key.sign(text.as_bytes()))
    }

    pub fn offer(&self, grant: &str) -> Hello {
        let sig = self.sign(&format!("boite-device-admit\n{grant}\n{}", self.public));
        let device = DeviceHello::Offer { public_key: self.public.clone(), name: "Phone".into(), sig };
        Hello { grant: Some(grant.into()), nonce: Some("a nonce of the page".into()), device: Some(device), ..nobody() }
    }

    /// The key of a core, as the one before this one keeps it, and the name of a core with that key.
    pub fn pem(&self) -> String {
        let head = [0x30, 0x2e, 2, 1, 0, 0x30, 5, 6, 3, 0x2b, 0x65, 0x70, 4, 0x22, 4, 0x20];
        format!(
            "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
            BASE64.encode([&head, &*self.seed].concat())
        )
    }

    pub fn core_id(&self) -> String {
        hex(self.public_pem().as_bytes())
    }

    /// The half of that key that the core gives to others.
    pub fn public_pem(&self) -> String {
        let head = [0x30, 0x2a, 0x30, 5, 6, 3, 0x2b, 0x65, 0x70, 3, 0x21, 0];
        let public = BASE64.encode([&head, self.key.public_key().as_ref()].concat());
        format!("-----BEGIN PUBLIC KEY-----\n{public}\n-----END PUBLIC KEY-----\n")
    }

    pub fn proof(&self, core: &str, at: Time) -> Hello {
        let nonce = "0123456789abcdef".to_string() + &ThreadId::new().to_string();
        let sig = self.sign(&format!("boite-device-hello\n{core}\n{}\n{nonce}", at.0));
        Hello { device: Some(DeviceHello::Proof { id: self.id.clone(), at, nonce, sig }), ..nobody() }
    }
}

fn nobody() -> Hello {
    let client = Named { name: "phone".into(), version: "1".into(), device: None };
    let accepts = vec![];
    Hello {
        token: None,
        grant: None,
        nonce: None,
        device: None,
        ticket: None,
        protocol_version: PROTOCOL,
        client,
        accepts,
    }
}

/// A phone that came in with a link.
pub async fn paired(core: &Core) -> Client {
    paired_as(core, "phone").await.0
}

/// A program that came in with a link, under that name.
pub async fn paired_as(core: &Core, name: &str) -> (Client, Events) {
    let link = core.call::<Pair>(PairParams::default()).await;
    let mut hello = Phone::new().offer(&link.grant);
    hello.client.name = name.into();
    let (client, _, events) = Client::open(&core.url, &hello).await.unwrap();
    (client, events)
}

pub fn hex(bytes: &[u8]) -> String {
    digest(&SHA256, bytes).as_ref().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Why the core does not let someone in.
pub async fn refusal(core: &Core, hello: &Hello) -> Problem {
    let refused = Client::open(&core.url, hello).await.err().expect("the core says no");
    refused.downcast().expect("it says why")
}

#[tokio::test]
async fn a_phone_comes_in_with_a_link_and_leaves_when_the_owner_says() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (phone, thief) = (Phone::new(), Phone::new());
    let link = core.call::<Pair>(PairParams::default()).await;
    assert_eq!(link.url, format!("{}/?grant={}", core.url, link.grant));
    let forged = Hello { device: thief.offer("another link").device, ..phone.offer(&link.grant) };
    assert_eq!(refusal(&core, &forged).await.code, code::UNAUTHORIZED);
    let nameless = Phone { public: "no key".into(), ..Phone::new() };
    let why = refusal(&core, &nameless.offer(&link.grant)).await;
    assert_eq!((why.code, &why.data.unwrap()["field"]), (code::INVALID_PARAMS, &json!("device.publicKey")));

    let (_, welcome, mut lost) = Client::open(&core.url, &phone.offer(&link.grant)).await.unwrap();
    record("result", "hello", &serde_json::to_string(&welcome).unwrap());
    assert_eq!((welcome.principal, welcome.device), (Principal::Session, Some(phone.id.clone())));
    assert!(welcome.session.is_none(), "it signs, and needs no token");
    let session = core.hear::<SessionsUpdated>(|event| event.state == SessionState::Created).await.session_id;
    assert_eq!(refusal(&core, &thief.offer(&link.grant)).await.code, code::UNAUTHORIZED);
    // Its answer got lost, so it asks again, and is still one device.
    Client::open(&core.url, &phone.offer(&link.grant)).await.unwrap();
    while lost.next().await.is_some() {}
    assert_eq!(core.call::<List>(Empty {}).await.iter().map(|row| row.id).collect::<Vec<_>>(), [session]);

    core.crash().await;
    let mut core = Core::start(&folder).await;
    let core_id = &welcome.core.core_id;
    let hello = phone.proof(core_id, Time::now());
    let (guest, _, mut events) = Client::open(&core.url, &hello).await.unwrap();
    assert_eq!(refusal(&core, &hello).await.message, "This signature was already used.");
    assert_eq!(refusal(&core, &phone.proof("another core", Time::now())).await.code, code::UNAUTHORIZED);
    let late = Time(Time::now().0 - 3 * 60 * 1000);
    assert_eq!(refusal(&core, &phone.proof(core_id, late)).await.code, code::REFUSED);
    assert_eq!(guest.call::<Pair>(&PairParams::default()).await.unwrap_err().code, code::REFUSED);
    assert!(guest.call::<List>(&Empty {}).await.unwrap()[0].current);
    let drawn = guest.call::<Block>(&BlockParams { html: "<p>Drawn here</p>".into() }).await.unwrap();
    assert_eq!(fetch(&core.url, &drawn.url, "").0, "200");

    core.call::<Revoke>(RevokeParams { session_id: session }).await;
    core.hear::<SessionsUpdated>(|event| event.state == SessionState::Revoked).await;
    while events.next().await.is_some() {}
    assert!(guest.call::<List>(&Empty {}).await.is_err());
    assert_eq!(fetch(&core.url, &drawn.url, "").0, "404", "nor does an address it had open anything");
    // It throws its key away only if this very core says so.
    let hello = phone.proof(core_id, Time::now());
    let Some(DeviceHello::Proof { nonce, .. }) = &hello.device else { unreachable!() };
    let proof = refusal(&core, &hello).await.data.unwrap();
    let pem = proof["publicKey"].as_str().unwrap();
    assert_eq!((proof["reason"].as_str(), &hex(pem.as_bytes())), (Some("device-revoked"), core_id));
    let public = BASE64.decode(pem.lines().nth(1).unwrap()).unwrap();
    let said = format!("boite-group-device-revoked\n{core_id}\n{nonce}\n{}", phone.id);
    let signature = BASE64.decode(proof["sig"].as_str().unwrap()).unwrap();
    UnparsedPublicKey::new(&ED25519, &public[12..]).verify(said.as_bytes(), &signature).unwrap();
    core.stop().await;
}

#[tokio::test]
async fn a_computer_without_a_key_is_told_a_token_that_nobody_keeps() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let link = core.call::<Pair>(PairParams { role: Role::Owner }).await;
    let hello = Hello { grant: Some(link.grant.clone()), nonce: Some("a nonce of its own".into()), ..nobody() };
    let first = Client::open(&core.url, &hello).await.unwrap().1.session.unwrap();
    let again = Client::open(&core.url, &hello).await.unwrap().1.session.unwrap();
    assert_eq!(first.id, again.id);
    let other = Hello { nonce: Some("a nonce of a thief".into()), ..hello };
    assert_eq!(refusal(&core, &other).await.code, code::UNAUTHORIZED);
    assert!(Client::connect(&core.url, &first.token, "laptop").await.is_err(), "the last answer counts");

    let (laptop, welcome, mut events) = Client::connect(&core.url, &again.token, "laptop").await.unwrap();
    assert_eq!(welcome.principal, Principal::Owner);
    let own = laptop.call::<Pair>(&PairParams { role: Role::Owner }).await.unwrap();
    for file in std::fs::read_dir(folder.data()).unwrap().map(|file| file.unwrap().path()).filter(|path| path.is_file())
    {
        // Windows lets nobody read what the core holds a lock on.
        let kept = match std::fs::read(&file) {
            Ok(kept) => kept,
            Err(_) if cfg!(windows) => continue,
            Err(error) => panic!("{}: {error}", file.display()),
        };
        let kept = String::from_utf8_lossy(&kept);
        assert!(!kept.contains(&again.token) && !kept.contains(&link.grant), "{}", file.display());
    }
    core.call::<Revoke>(RevokeParams { session_id: again.id }).await;
    while events.next().await.is_some() {}
    assert!(Client::connect(&core.url, &again.token, "laptop").await.is_err());
    assert_eq!(refusal(&core, &Phone::new().offer(&own.grant)).await.code, code::UNAUTHORIZED, "nor by its own link");
    core.stop().await;
}

/// Where the network reaches a core that listens to it, and what lets a device in there. A core leaves link-local
/// addresses out: on a machine that has no other, there is nothing to test, and it says so.
pub async fn from_the_network(core: &mut Core) -> Option<(String, String)> {
    // Nothing is sent: the system picks the address that it would speak from.
    let own = UdpSocket::bind("0.0.0.0:0").and_then(|socket| {
        socket.connect("192.0.2.1:9")?;
        socket.local_addr()
    });
    if !matches!(own, Ok(SocketAddr::V4(own)) if !own.ip().is_link_local() && !own.ip().is_loopback()) {
        eprintln!("skipped: this machine is on no network");
        return None;
    }
    core.set(json!({ "listenOnLan": true })).await;
    loop {
        let link = core.call::<Pair>(PairParams::default()).await;
        if !link.url.starts_with(&core.url) {
            return Some((link.url.split("/?").next().unwrap().into(), link.grant));
        }
        core.hear::<NetworkChanged>(|_| true).await;
    }
}

#[tokio::test]
async fn the_network_reaches_the_core_only_while_the_owner_wants_it() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let port = core.url.rsplit_once(':').unwrap().1.to_string();
    let Some((there, grant)) = from_the_network(&mut core).await else { return };
    let address = there.strip_prefix("http://").unwrap().to_string();
    let (_, welcome, mut events) = Client::open(&there, &Phone::new().offer(&grant)).await.unwrap();
    assert_eq!(format!("http://{}:{port}", welcome.core.endpoint.host), there);

    assert!(!shut_down(&there, &core.token), "not from there, even with the token of the owner");
    core.set(json!({ "publicUrl": "HTTPS://Box.Example:443/", "browserOrigins": ["https://other.example/page"] }))
        .await;
    assert!(core.call::<Pair>(PairParams::default()).await.url.starts_with("https://box.example/?grant="));
    let wrong = json!({ "publicUrl": "http://box.example" }).as_object().unwrap().clone();
    assert_eq!(core.client.call::<settings::Set>(&wrong).await.unwrap_err().code, code::INVALID_PARAMS);
    for (origin, code) in [
        (there.as_str(), 4001),
        ("https://box.example", 4001),
        ("https://other.example", 4001),
        ("https://evil.example", 403),
        (&format!("http://evil.example:{port}"), 403),
    ] {
        assert_eq!(knock(&address, &format!("Host: {address}\r\nOrigin: {origin}")), code, "{origin}");
    }

    // The key of a phone puts the machine in a group of its own, and one in a group hears its members there anyway.
    core.call::<api::group::Leave>(Empty {}).await;
    core.set(json!({ "listenOnLan": false })).await;
    while events.next().await.is_some() {}
    // Until nobody listens there any more.
    while TcpStream::connect(&address).is_ok() {
        core.hear::<NetworkChanged>(|_| true).await;
    }
    core.stop().await;
}

#[tokio::test]
async fn whoever_tries_too_often_is_refused_and_nobody_else() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let address = core.url.strip_prefix("http://").unwrap().to_string();
    // As a proxy on this machine passes them on.
    let from = |from: &str| {
        let (address, headers) = (address.clone(), format!("Host: box.example\r\nX-Forwarded-For: 10.9.9.9, {from}"));
        spawn_blocking(move || knock(&address, &headers))
    };
    for _ in 0..4 {
        let tries: JoinSet<_> = (0..5).map(|_| from("203.0.113.7")).collect();
        assert!(tries.join_all().await.into_iter().all(|code| code.unwrap() == 4001));
    }
    assert_eq!(from("203.0.113.7").await.unwrap(), 429);
    let added = "10.9.9.8\r\nX-Forwarded-For: 203.0.113.7";
    assert_eq!(from(added).await.unwrap(), 429, "a proxy may say it on a line of its own");
    // By chance one of them may share the place of that address, not both.
    let others = [from("203.0.113.8").await.unwrap(), from("203.0.113.9").await.unwrap()];
    assert!(others.contains(&4001), "{others:?}");
    assert_eq!(knock(&address, &format!("Host: {address}")), 4001, "this machine never waits");
    // A proxy that does not say whom it brings brings everybody.
    let unnamed = || {
        let address = address.clone();
        spawn_blocking(move || knock(&address, "Host: box.example"))
    };
    for _ in 0..5 {
        let tries: JoinSet<_> = (0..5).map(|_| unnamed()).collect();
        assert!(tries.join_all().await.into_iter().all(|code| code.unwrap() == 4001));
    }
    core.stop().await;
}

#[tokio::test]
async fn tailscale_gives_the_core_its_public_address() {
    let folder = Folder::new();
    let text = r#"
case "$*" in
"status --json") echo '{"BackendState":"Running","Self":{"DNSName":"box.tail0.ts.net."},"CertDomains":["box.tail0.ts.net"]}' ;;
"serve status --json") cat "$0.json" 2>/dev/null ;;
"serve --bg --https=443 http://127.0.0.1:"*)
  [ -e "$0.allowed" ] || { echo 'Visit https://login.tailscale.com/f/serve?node=n1 tskey-auth-secret' >&2; exit 1; }
  echo '{"Web":{"box.tail0.ts.net:443":{"Handlers":{"/":{"Proxy":"'"$4"'"}}}}}' > "$0.json" ;;
"serve --https=443 off") echo '{}' > "$0.json" ;;
*) exit 2 ;;
esac
"#;
    let program = script(&folder.path().join("tailscale"), text);
    let config = folder.path().join("tailscale.json");
    std::fs::write(&config, r#"{"TCP":{"443":{"TCPForward":"127.0.0.1:22"}}}"#).unwrap();
    let core = Core::start_with(&folder, [("BOITE_TAILSCALE_CLI", program.to_string_lossy().into_owned())]).await;

    let taken = core.call::<TailnetEnable>(EnableParams { replace: false }).await;
    assert_eq!((taken.state, taken.served_target.as_deref()), (TailnetState::Conflict, Some("tcp://127.0.0.1:22")));
    let asks = core.call::<TailnetEnable>(EnableParams { replace: true }).await;
    assert_eq!(asks.action_url.as_deref(), Some("https://login.tailscale.com/f/serve?node=n1"));
    assert!(!serde_json::to_string(&asks).unwrap().contains("secret"));
    std::fs::write(folder.path().join("tailscale.allowed"), "").unwrap();
    let on = core.call::<TailnetEnable>(EnableParams { replace: false }).await;
    assert_eq!((on.state, on.served_target, on.public_url_matches), (TailnetState::On, Some(core.url.clone()), true));
    let link = core.call::<Pair>(PairParams::default()).await;
    assert!(link.url.starts_with("https://box.tail0.ts.net/?grant="), "{}", link.url);

    // The same from a terminal.
    let said = |words: &[&str]| at_the_server(&folder, &[&["tailscale"], words].concat(), "").1;
    let told = format!("Serving https://box.tail0.ts.net -> {}. Pairing links use it.\n", core.url);
    assert_eq!((said(&[]), said(&["on"])), (told.clone(), told));
    let ready = "Ready: https://box.tail0.ts.net is not served. Run \"boite-core tailscale on\".\n";
    assert_eq!(said(&["off"]), ready);

    assert_eq!(core.call::<TailnetDisable>(Empty {}).await.state, TailnetState::Off);
    assert!(core.call::<Pair>(PairParams::default()).await.url.starts_with(&core.url));
    assert!(!core.call::<TailnetStatus>(Empty {}).await.public_url_matches);
    let wall = core.call::<FirewallStatus>(Empty {}).await;
    let is_known = wall.state != FirewallState::Error && (wall.state == FirewallState::Unsupported) != cfg!(windows);
    assert!(is_known, "{wall:?}");
    core.stop().await;
}
