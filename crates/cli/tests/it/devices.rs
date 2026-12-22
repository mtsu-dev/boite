//! Who may talk to a core, and for how long.

use crate::core::{Core, Folder, record, shut_down};
use api::{
    Empty, PROTOCOL, Problem, ThreadId, Time,
    agent::{OwnParams, Where},
    code,
    core::{DeviceHello, Hello, Named, Principal},
    devices::{
        EnableParams, FirewallState, FirewallStatus, Focus, FocusParams, List, NetworkChanged, Pair, PairParams,
        Revoke, RevokeParams, Role, SessionState, SessionsUpdated, TailnetDisable, TailnetEnable, TailnetState,
        TailnetStatus,
    },
    push::{self, Keys, Kind, Label, Notification, Subscription, Wanted},
    questions::{self, AnswerParams, Ask, AskParams, Asked, QuestionAnswer},
    settings, threads,
    turns::{self, TurnStatus},
};
use base64::{Engine, prelude::BASE64_STANDARD as BASE64, prelude::BASE64_URL_SAFE_NO_PAD as BASE64_URL};
use client::Client;
use futures_util::FutureExt;
use ring::{
    aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    agreement::{self, ECDH_P256, EphemeralPrivateKey, agree_ephemeral},
    digest::{SHA256, digest},
    hmac,
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED, ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey},
};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::TcpStream,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    task::{JoinSet, spawn_blocking},
    time::timeout,
};

/// `printenv` is how the agent shows what it was started with.
#[cfg(unix)]
#[tokio::test]
async fn an_agent_speaks_for_its_conversation_as_long_as_it_lives() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread_id = core.thread(&folder).await.id;
    let turn = core.prompt(thread_id, "/run printenv BOITE_AGENT_TOKEN\n/ask ready?").await;
    let ready = core.hear::<Asked>(|_| true).await.0;
    let token = core.last_words(thread_id).await.trim().to_string();
    let kept = "SELECT count(*) FROM runs WHERE instr(data, ?1)";
    assert_eq!(folder.journal().query_row(kept, [&token], |row| row.get(0)), Ok(0), "the journal has only its hash");

    let (agent, welcome, _) = Client::connect(&core.url, &token, "boite").await.unwrap();
    assert_eq!((welcome.principal, welcome.thread_id), (Principal::Agent, Some(thread_id)));
    assert_eq!(agent.call::<Where>(&OwnParams { thread_id }).await.unwrap().title, "/run printenv BOITE_AGENT_TOKEN");
    let other = agent.call::<Where>(&OwnParams { thread_id: ThreadId::new() }).await;
    assert_eq!(other.unwrap_err().code, code::UNAUTHORIZED);
    let whole = serde_json::from_value(serde_json::json!({ "threadId": thread_id })).unwrap();
    assert_eq!(agent.call::<threads::Get>(&whole).await.unwrap_err().code, code::UNAUTHORIZED);

    core.crash().await;
    let mut core = Core::start(&folder).await;
    let (agent, _, mut events) = Client::connect(&core.url, &token, "boite").await.unwrap();
    let options = vec!["Blue".into(), "Red".into()];
    let aside =
        AskParams { thread_id, text: "Which one?".into(), options, multiple: false, open: None, decision: None };
    let question_id = agent.call::<Ask>(&aside).await.unwrap().question_id;

    let said = QuestionAnswer { text: Some("yes".into()), ..QuestionAnswer::default() };
    core.call::<questions::Answer>(AnswerParams { thread_id, question_id: ready.id, answer: said }).await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    while events.next().await.is_some() {}
    assert!(Client::connect(&core.url, &token, "boite").await.is_err(), "its token went with it");

    let open = core.call::<questions::List>(serde_json::from_str("{}").unwrap()).await;
    assert_eq!(open.iter().map(|question| question.id).collect::<Vec<_>>(), [question_id]);
    let red = QuestionAnswer { option_ids: vec!["2".into()], ..QuestionAnswer::default() };
    core.call::<questions::Answer>(AnswerParams { thread_id, question_id, answer: red }).await;
    core.hear::<turns::Finished>(|_| true).await;
    assert_eq!(core.last_words(thread_id).await.trim(), "> Which one?\n\nRed");
    assert!(core.call::<questions::List>(serde_json::from_str("{}").unwrap()).await.is_empty());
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
        let head = [0x30, 0x2a, 0x30, 5, 6, 3, 0x2b, 0x65, 0x70, 3, 0x21, 0];
        let public = BASE64.encode([&head, self.key.public_key().as_ref()].concat());
        hex(format!("-----BEGIN PUBLIC KEY-----\n{public}\n-----END PUBLIC KEY-----\n").as_bytes())
    }

    pub fn proof(&self, core: &str, at: Time) -> Hello {
        let nonce = "0123456789abcdef".to_string() + &ThreadId::new().to_string();
        let sig = self.sign(&format!("boite-device-hello\n{core}\n{}\n{nonce}", at.0));
        Hello { device: Some(DeviceHello::Proof { id: self.id.clone(), at, nonce, sig }), ..nobody() }
    }
}

fn nobody() -> Hello {
    let client = Named { name: "phone".into(), version: "1".into(), device: None };
    Hello { token: None, grant: None, nonce: None, device: None, ticket: None, protocol_version: PROTOCOL, client }
}

pub fn hex(bytes: &[u8]) -> String {
    digest(&SHA256, bytes).as_ref().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Why the core does not let someone in.
async fn refusal(core: &Core, hello: &Hello) -> Problem {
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
    assert_eq!(guest.call::<Pair>(&PairParams::default()).await.unwrap_err().code, code::UNAUTHORIZED);
    assert!(guest.call::<List>(&Empty {}).await.unwrap()[0].current);

    core.call::<Revoke>(RevokeParams { session_id: session }).await;
    core.hear::<SessionsUpdated>(|event| event.state == SessionState::Revoked).await;
    while events.next().await.is_some() {}
    assert!(guest.call::<List>(&Empty {}).await.is_err());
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
        let kept = String::from_utf8_lossy(&std::fs::read(&file).unwrap()).into_owned();
        assert!(!kept.contains(&again.token) && !kept.contains(&link.grant), "{}", file.display());
    }
    core.call::<Revoke>(RevokeParams { session_id: again.id }).await;
    while events.next().await.is_some() {}
    assert!(Client::connect(&core.url, &again.token, "laptop").await.is_err());
    assert_eq!(refusal(&core, &Phone::new().offer(&own.grant)).await.code, code::UNAUTHORIZED, "nor by its own link");
    core.stop().await;
}

/// How a connection to `address` ends that says these headers and then nothing of sense: with the status of the
/// answer, or the code of the close.
pub fn knock(address: &str, headers: &str) -> u16 {
    let mut stream = TcpStream::connect(address).unwrap();
    let request = format!(
        "GET /rpc HTTP/1.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\n\
         Sec-WebSocket-Key: MDEyMzQ1Njc4OWFiY2RlZg==\r\n{headers}\r\n\r\n"
    );
    stream.write_all(&[request.as_bytes(), b"\x81\x82\0\0\0\0hi"].concat()).unwrap();
    let mut answer = [0; 2048];
    let mut read = 0;
    loop {
        let head = answer[..read].windows(4).position(|end| end == b"\r\n\r\n").map(|at| at + 4);
        match head.map(|head| (&answer[9..12], &answer[head..read])) {
            Some((b"101", [_, _, high, low, ..])) => return u16::from_be_bytes([*high, *low]),
            Some((status, _)) if status != b"101" => return std::str::from_utf8(status).unwrap().parse().unwrap(),
            _ => read += Some(stream.read(&mut answer[read..]).unwrap()).filter(|more| *more > 0).unwrap(),
        }
    }
}

pub async fn set(core: &Core, change: Value) {
    core.call::<settings::Set>(change.as_object().unwrap().clone()).await;
}

#[tokio::test]
async fn the_network_reaches_the_core_only_while_the_owner_wants_it() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let port = core.url.rsplit_once(':').unwrap().1.to_string();
    set(&core, json!({ "listenOnLan": true })).await;
    let mut link = core.call::<Pair>(PairParams::default()).await;
    while link.url.starts_with(&core.url) {
        core.hear::<NetworkChanged>(|_| true).await;
        link = core.call::<Pair>(PairParams::default()).await;
    }
    let there = link.url.split("/?").next().unwrap().to_string();
    let address = there.strip_prefix("http://").unwrap().to_string();
    let (_, welcome, mut events) = Client::open(&there, &Phone::new().offer(&link.grant)).await.unwrap();
    assert_eq!(format!("http://{}:{port}", welcome.core.endpoint.host), there);

    assert!(!shut_down(&there, &core.token), "not from there, even with the token of the owner");
    set(&core, json!({ "publicUrl": "HTTPS://Box.Example:443/", "browserOrigins": ["https://other.example/page"] }))
        .await;
    assert!(core.call::<Pair>(PairParams::default()).await.url.starts_with("https://box.example/?grant="));
    let wrong = json!({ "publicUrl": "http://box.example" }).as_object().unwrap().clone();
    assert_eq!(core.client.call::<settings::Set>(&wrong).await.unwrap_err().code, code::INVALID_PARAMS);
    for (origin, code) in [
        (there.as_str(), 4001),
        ("https://box.example", 4001),
        ("https://other.example", 4001),
        ("https://evil.example", 4003),
        (&format!("http://evil.example:{port}"), 4003),
    ] {
        assert_eq!(knock(&address, &format!("Host: {address}\r\nOrigin: {origin}")), code, "{origin}");
    }

    set(&core, json!({ "listenOnLan": false })).await;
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
    assert_eq!(from("203.0.113.8").await.unwrap(), 4001);
    assert_eq!(knock(&address, &format!("Host: {address}")), 4001, "this machine never waits");
    core.stop().await;
}

#[cfg(unix)]
#[tokio::test]
async fn tailscale_gives_the_core_its_public_address() {
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::new();
    let program = folder.path().join("tailscale");
    let script = r#"#!/bin/sh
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
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, PermissionsExt::from_mode(0o755)).unwrap();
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

    assert_eq!(core.call::<TailnetDisable>(Empty {}).await.state, TailnetState::Off);
    assert!(core.call::<Pair>(PairParams::default()).await.url.starts_with(&core.url));
    assert!(!core.call::<TailnetStatus>(Empty {}).await.public_url_matches);
    assert_eq!(core.call::<FirewallStatus>(Empty {}).await.state, FirewallState::Unsupported, "only Windows is asked");
    core.stop().await;
}

/// A browser that waits for one notification, as nobody else can read it.
pub struct Browser {
    key: EphemeralPrivateKey,
    public: Vec<u8>,
}

const AUTH: [u8; 16] = [7; 16];

impl Browser {
    pub fn new() -> Self {
        let key = EphemeralPrivateKey::generate(&ECDH_P256, &SystemRandom::new()).unwrap();
        let public = key.compute_public_key().unwrap().as_ref().to_vec();
        Self { key, public }
    }

    pub fn subscription(&self) -> Subscription {
        Subscription {
            endpoint: "https://fcm.googleapis.com/fcm/send/this-device".into(),
            keys: Keys { p256dh: BASE64_URL.encode(&self.public), auth: BASE64_URL.encode(AUTH) },
            wanted: Wanted::default(),
        }
    }

    /// The other half of RFC 8291.
    pub fn open(self, sealed: &[u8]) -> Notification {
        let (salt, theirs, text) = (&sealed[..16], &sealed[21..86], &mut sealed[86..].to_vec());
        let derive = |salt: &[u8], secret: &[u8], info: &[&[u8]], length: usize| {
            let secret = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, salt), secret);
            let info = [&info.concat()[..], &[1]].concat();
            hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, secret.as_ref()), &info).as_ref()[..length].to_vec()
        };
        let peer = agreement::UnparsedPublicKey::new(&ECDH_P256, theirs);
        let shared = agree_ephemeral(self.key, &peer, |shared| shared.to_vec()).unwrap();
        let secret = derive(&AUTH, &shared, &[b"WebPush: info\0", &self.public, theirs], 32);
        let key = derive(salt, &secret, &[b"Content-Encoding: aes128gcm\0"], 16);
        let nonce = derive(salt, &secret, &[b"Content-Encoding: nonce\0"], 12);
        let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &key).unwrap());
        let nonce = Nonce::try_assume_unique_for_key(&nonce).unwrap();
        let text = key.open_in_place(nonce, Aad::empty(), text).unwrap();
        serde_json::from_slice(text.strip_suffix(&[2]).unwrap()).unwrap()
    }
}

/// What the push service is given next, and answers with `status`: the head of the request and its body.
pub async fn delivery(service: &TcpListener, status: u16) -> (String, Vec<u8>) {
    let (mut stream, _) = timeout(Duration::from_secs(20), service.accept()).await.expect("it is sent").unwrap();
    let mut request = vec![];
    loop {
        stream.read_buf(&mut request).await.unwrap();
        let Some(head) = request.windows(4).position(|end| end == b"\r\n\r\n") else { continue };
        let body = request[head + 4..].to_vec();
        let head = String::from_utf8(request[..head].to_vec()).unwrap().to_lowercase();
        let length = head.split("content-length: ").nth(1).unwrap().lines().next().unwrap().parse::<usize>().unwrap();
        if body.len() == length {
            stream.write_all(format!("HTTP/1.1 {status} x\r\nContent-Length: 0\r\n\r\n").as_bytes()).await.unwrap();
            return (String::from_utf8(request[..request.len() - length].to_vec()).unwrap(), body);
        }
    }
}

#[tokio::test]
async fn a_phone_is_notified_of_what_nobody_looks_at() {
    let folder = Folder::new();
    let service = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = service.local_addr().unwrap().to_string();
    let mut core = Core::start_with(&folder, [("BOITE_WEB", address)]).await;
    let link = core.call::<Pair>(PairParams::default()).await;
    let (phone, welcome, _events) = Client::open(&core.url, &Phone::new().offer(&link.grant)).await.unwrap();
    assert_eq!(core.client.call::<push::Status>(&Empty {}).await.unwrap_err().code, code::REFUSED);
    let status = phone.call::<push::Status>(&Empty {}).await.unwrap();
    record("result", "push.status", &serde_json::to_string(&status).unwrap());
    assert!(!status.subscribed);

    let browser = Browser::new();
    let elsewhere = Subscription { endpoint: "https://192.168.1.1/admin".into(), ..browser.subscription() };
    assert_eq!(phone.call::<push::Subscribe>(&elsewhere).await.unwrap_err().code, code::INVALID_PARAMS);
    phone.call::<push::Subscribe>(&browser.subscription()).await.unwrap();
    let (sent, (head, body)) = tokio::join!(phone.call::<push::Test>(&Empty {}), delivery(&service, 201));
    sent.unwrap();
    assert!(head.starts_with("POST /fcm/send/this-device HTTP/1.1"), "{head}");
    let signed = head.split("vapid t=").nth(1).unwrap().lines().next().unwrap();
    let (token, key) = signed.split_once(", k=").unwrap();
    assert_eq!(key, status.public_key);
    let (said, signature) = token.rsplit_once('.').unwrap();
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, BASE64_URL.decode(key).unwrap())
        .verify(said.as_bytes(), &BASE64_URL.decode(signature).unwrap())
        .unwrap();
    let claims = BASE64_URL.decode(said.split_once('.').unwrap().1).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&claims).unwrap()["aud"], "https://fcm.googleapis.com");
    assert_eq!(browser.open(&body).label, Some(Label::Connected));

    // Somebody has the conversation before their eyes. That is no reason to let an agent wait.
    let thread_id = core.thread(&folder).await.id;
    let look = |attentive, idle_ms| FocusParams { thread_id: Some(thread_id), attentive, idle_ms };
    core.call::<Focus>(look(true, None)).await;
    let browser = Browser::new();
    phone.call::<push::Subscribe>(&browser.subscription()).await.unwrap();
    let turn = core.prompt(thread_id, "/ask **Ready** to go?").await;
    let asked = core.hear::<Asked>(|_| true).await.0;
    let question = browser.open(&delivery(&service, 201).await.1);
    assert_eq!((question.body.as_str(), question.kind), ("Ready to go?", Some(Kind::Questions)));
    assert_eq!((question.thread_id, question.badge), (Some(thread_id), Some(1)));
    assert_eq!(question.core, Some(welcome.core.core_id));

    // They saw how the first turn ended, and left before the second did.
    let browser = Browser::new();
    phone.call::<push::Subscribe>(&browser.subscription()).await.unwrap();
    let answer = QuestionAnswer { text: Some("yes".into()), ..QuestionAnswer::default() };
    core.call::<questions::Answer>(AnswerParams { thread_id, question_id: asked.id, answer }).await;
    core.finished(turn.id).await;
    core.call::<Focus>(look(true, Some(0.0))).await;
    let turn = core.prompt(thread_id, "Say this back").await;
    core.finished(turn.id).await;
    assert!(service.accept().now_or_never().is_none(), "it waits for as long as they look");
    core.call::<Focus>(look(false, None)).await;
    let done = browser.open(&delivery(&service, 201).await.1);
    assert_eq!((done.tag, done.kind), (format!("turn-{}", turn.id), Some(Kind::Finished)));
    assert_eq!(done.body, core.last_words(thread_id).await.trim());

    // What is incognito says no more than that it is there.
    let browser = Browser::new();
    phone.call::<push::Subscribe>(&browser.subscription()).await.unwrap();
    let hidden = core.incognito("echo").await.id;
    let turn = core.prompt(hidden, "Say nothing of this").await;
    core.finished(turn.id).await;
    let done = browser.open(&delivery(&service, 201).await.1);
    assert_eq!((done.title.as_str(), done.body.as_str()), ("Boite", "Incognito conversation"));

    let (sent, _) = tokio::join!(phone.call::<push::Test>(&Empty {}), delivery(&service, 410));
    assert!(!sent.unwrap_err().message.contains("this-device"));
    assert!(!phone.call::<push::Status>(&Empty {}).await.unwrap().subscribed, "that browser is gone");
    core.stop().await;
}
