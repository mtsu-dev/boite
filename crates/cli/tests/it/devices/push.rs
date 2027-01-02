//! Notifications, as a browser receives them.

use super::{Phone, paired_as};
use crate::{
    core::{Core, Folder, record},
    mochis::born,
    team::only_echo,
};
use api::{
    Empty, ThreadId, Time, code,
    devices::{Focus, FocusParams, Pair, PairParams, Role},
    push::{self, Keys, Kind, Label, Notification, Subscription, Wanted},
    questions::Asked,
    threads::{self, MarkRead, MarkReadParams},
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as BASE64_URL};
use client::Client;
use futures_util::FutureExt;
use ring::{
    aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    agreement::{self, ECDH_P256, EphemeralPrivateKey, agree_ephemeral},
    hmac,
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey},
};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};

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
    let (mut stream, request) = loop {
        let (mut stream, _) = timeout(Duration::from_secs(20), service.accept()).await.expect("it is sent").unwrap();
        let request = posted(&mut stream).await;
        // The core may look something else up meanwhile, which finds nothing here.
        if request.0.starts_with("POST") {
            break (stream, request);
        }
    };
    stream.write_all(format!("HTTP/1.1 {status} x\r\nContent-Length: 0\r\n\r\n").as_bytes()).await.unwrap();
    request
}

/// The head of a request, and its body.
pub async fn posted(stream: &mut TcpStream) -> (String, Vec<u8>) {
    let mut request = vec![];
    loop {
        stream.read_buf(&mut request).await.unwrap();
        let Some(head) = request.windows(4).position(|end| end == b"\r\n\r\n") else { continue };
        let body = request[head + 4..].to_vec();
        let head = String::from_utf8(request[..head].to_vec()).unwrap().to_lowercase();
        let length = head
            .split("content-length: ")
            .nth(1)
            .map_or("0", |rest| rest.lines().next().unwrap())
            .parse::<usize>()
            .unwrap();
        if body.len() == length {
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
    let look =
        |attentive, idle_ms| FocusParams { thread_id: Some(thread_id), attentive, idle_ms, ..FocusParams::default() };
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
    core.reply(&asked, "yes").await;
    core.finished(turn.id).await;
    core.call::<Focus>(look(true, Some(0.0))).await;
    let turn = core.turn(thread_id, "Say this back").await;
    assert!(service.accept().now_or_never().is_none(), "it waits for as long as they look");
    core.call::<Focus>(look(false, None)).await;
    let done = browser.open(&delivery(&service, 201).await.1);
    assert_eq!((done.tag, done.kind), (format!("turn-{}", turn.id), Some(Kind::Finished)));
    assert_eq!(done.body, core.last_words(thread_id).await.trim());

    // What is incognito says no more than that it is there.
    let browser = Browser::new();
    phone.call::<push::Subscribe>(&browser.subscription()).await.unwrap();
    let hidden = core.incognito("echo").await;
    core.turn(hidden.id, "Say nothing of this").await;
    // That one is not told of at all: the phone did not start it.
    let asked = json!({ "projectId": hidden.project_id, "providerId": "echo", "accountId": hidden.account_id,
        "incognito": true });
    let own = phone.call::<threads::Create>(&serde_json::from_value(asked).unwrap()).await.unwrap().read().unwrap().id;
    let turn = core.turn(own, "Nor of this").await;
    let done = browser.open(&delivery(&service, 201).await.1);
    assert_eq!((done.title.as_str(), done.body.as_str()), ("Boite", "Incognito conversation"));
    assert_eq!(done.tag, format!("turn-{}", turn.id));

    let (sent, _) = tokio::join!(phone.call::<push::Test>(&Empty {}), delivery(&service, 410));
    assert!(!sent.unwrap_err().message.contains("this-device"));
    assert!(!phone.call::<push::Status>(&Empty {}).await.unwrap().subscribed, "that browser is gone");
    core.stop().await;
}

/// It leaves out what is only done, and hears of what is said to its person or waits for them.
#[tokio::test]
async fn a_phone_with_its_own_switches_hears_a_mochi_and_a_card() {
    let folder = Folder::new();
    let service = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut core = Core::start_with(&folder, [("BOITE_WEB", service.local_addr().unwrap().to_string())]).await;
    only_echo(&core).await;
    let (_, mochi) = born(&mut core, &folder, "Pixel").await;
    let link = core.call::<Pair>(PairParams::default()).await;
    let (phone, _, _events) = Client::open(&core.url, &Phone::new().offer(&link.grant)).await.unwrap();
    let wanted = Wanted {
        kinds: Some(vec![Kind::Approvals, Kind::Questions]),
        phone_kinds: Some(vec![Kind::Approvals, Kind::Questions, Kind::Direct, Kind::Updates]),
    };
    let browser = Browser::new();
    let subscription = Subscription { wanted, ..browser.subscription() };
    phone.call::<push::Subscribe>(&subscription).await.unwrap();
    core.turn(mochi, "/say The tray is full.").await;
    let said = browser.open(&delivery(&service, 201).await.1);
    assert_eq!((said.body.as_str(), said.kind), ("The tray is full.", Some(Kind::Direct)));

    let browser = Browser::new();
    let subscription = Subscription { wanted: subscription.wanted, ..browser.subscription() };
    phone.call::<push::Subscribe>(&subscription).await.unwrap();
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "/say All is done.").await;
    core.turn(thread, "/run boite settings request focusGuard false --why windows").await;
    let asked = browser.open(&delivery(&service, 201).await.1);
    assert_eq!((asked.thread_id, asked.kind), (Some(thread), Some(Kind::Approvals)), "{}", asked.body);

    // What an agent asks with its own tool is heard though it works on. A card of `boite ask` is not.
    let browser = Browser::new();
    let subscription = Subscription { wanted: subscription.wanted, ..browser.subscription() };
    phone.call::<push::Subscribe>(&subscription).await.unwrap();
    core.turn(thread, "/run boite ask Red?").await;
    core.turn(thread, "/wonder Blue?").await;
    let asked = browser.open(&delivery(&service, 201).await.1);
    assert_eq!((asked.body.as_str(), asked.kind), ("Blue?", Some(Kind::Questions)));

    // One that a command waits for is.
    let browser = Browser::new();
    let subscription = Subscription { wanted: subscription.wanted, ..browser.subscription() };
    phone.call::<push::Subscribe>(&subscription).await.unwrap();
    core.turn(thread, "/run boite ask Green? --wait --timeout 0").await;
    let asked = browser.open(&delivery(&service, 201).await.1);
    assert_eq!((asked.body.as_str(), asked.kind), ("Green?", Some(Kind::Questions)));

    // What a helper asks leads to the conversation it works for.
    let browser = Browser::new();
    let subscription = Subscription { wanted: subscription.wanted, ..browser.subscription() };
    phone.call::<push::Subscribe>(&subscription).await.unwrap();
    core.turn(thread, "/run boite delegate spawn \"/ask Black?\" --title Helper").await;
    let asked = browser.open(&delivery(&service, 201).await.1);
    assert_eq!((asked.title.as_str(), asked.body.as_str(), asked.thread_id), ("Helper", "Black?", Some(thread)));
    core.stop().await;
}

fn looks(thread: ThreadId) -> FocusParams {
    FocusParams { thread_id: Some(thread), attentive: true, ..FocusParams::default() }
}

async fn listen(phone: &Client) -> Browser {
    let browser = Browser::new();
    phone.call::<push::Subscribe>(&browser.subscription()).await.unwrap();
    browser
}

/// What a phone is told next.
async fn next(service: &TcpListener, browser: Browser) -> (String, Option<Kind>) {
    let note = browser.open(&delivery(service, 201).await.1);
    (note.body, note.kind)
}

fn done(words: &str) -> (String, Option<Kind>) {
    (words.into(), Some(Kind::Finished))
}

#[tokio::test]
async fn what_is_done_waits_while_its_person_is_at_a_computer() {
    let folder = Folder::new();
    let service = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut core = Core::start_with(&folder, [("BOITE_WEB", service.local_addr().unwrap().to_string())]).await;
    let (phone, _events) = paired_as(&core, "phone").await;
    let [shown, other, asks] =
        [core.thread(&folder).await.id, core.thread(&folder).await.id, core.thread(&folder).await.id];

    // Another phone holds nothing back, even one that says it is a desktop app.
    let (second, _events) = paired_as(&core, "shell").await;
    second.call::<Focus>(&looks(shown)).await.unwrap();
    let browser = listen(&phone).await;
    core.turn(other, "/say One").await;
    assert_eq!(next(&service, browser).await, done("One"));
    second.call::<Focus>(&FocusParams::default()).await.unwrap();

    // What waits keeps back neither a question nor an error.
    let link = core.call::<Pair>(PairParams { role: Role::Owner }).await;
    let mut hello = Phone::new().offer(&link.grant);
    hello.client.name = "shell".into();
    let (laptop, _, _events) = Client::open(&core.url, &hello).await.unwrap();
    laptop.call::<Focus>(&looks(shown)).await.unwrap();
    let browser = listen(&phone).await;
    core.turn(other, "/say Two").await;
    core.prompt(asks, "/ask Ready?").await;
    assert_eq!(next(&service, browser).await, ("Ready?".into(), Some(Kind::Questions)));
    let browser = listen(&phone).await;
    laptop.call::<Focus>(&looks(shown)).await.unwrap();
    core.turn(shown, "/say Three").await;
    core.turn(other, "/fail no").await;
    assert_eq!(next(&service, browser).await.1, Some(Kind::Errors));

    // One was read, and the other goes as soon as nobody is there.
    let browser = listen(&phone).await;
    core.call::<MarkRead>(MarkReadParams { thread_id: other, interruption_at: None }).await;
    laptop.call::<Focus>(&FocusParams::default()).await.unwrap();
    assert_eq!(next(&service, browser).await, done("Three"));
    assert_eq!(waiting(&folder), 0);
    core.stop().await;
}

fn waiting(folder: &Folder) -> i64 {
    folder.journal().query_row("SELECT count(*) FROM news", [], |row| row.get(0)).unwrap()
}

#[tokio::test]
async fn what_is_done_waits_two_minutes_at_most_and_through_a_restart() {
    let folder = Folder::new();
    let service = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let web = || [("BOITE_WEB", service.local_addr().unwrap().to_string())];
    let mut core = Core::start_with(&folder, web()).await;
    let link = core.call::<Pair>(PairParams::default()).await;
    let key = Phone::new();
    let (phone, welcome, _events) = Client::open(&core.url, &key.offer(&link.grant)).await.unwrap();
    let (shown, other) = (core.thread(&folder).await.id, core.thread(&folder).await.id);
    let (desk, _, _events) = Client::connect(&core.url, &core.token, "shell").await.unwrap();
    desk.call::<Focus>(&looks(shown)).await.unwrap();
    listen(&phone).await;
    core.turn(other, "/say Kept").await;
    // It says goodbye to the computer before it ends, which is not that its person left.
    core.hand_over().await;
    assert_eq!(waiting(&folder), 1);

    // The computer is not back yet.
    let mut core = Core::start_with(&folder, web()).await;
    let hello = key.proof(&welcome.core.core_id, Time::now());
    let (phone, _, _events) = Client::open(&core.url, &hello).await.unwrap();
    let browser = listen(&phone).await;
    core.turn(other, "/fail no").await;
    assert_eq!(next(&service, browser).await.1, Some(Kind::Errors));
    core.stop().await;
    assert_eq!(waiting(&folder), 1);

    // The turn ended two minutes ago, and somebody is still there.
    let mut core = Core::start_with(&folder, web()).await;
    let hello = key.proof(&welcome.core.core_id, Time::now());
    let (phone, _, _events) = Client::open(&core.url, &hello).await.unwrap();
    let (desk, _, _events) = Client::connect(&core.url, &core.token, "shell").await.unwrap();
    let browser = listen(&phone).await;
    let earlier = "UPDATE news SET data = json_set(data, '$.at', at - 120000)";
    folder.journal().execute(earlier, []).unwrap();
    desk.call::<Focus>(&looks(shown)).await.unwrap();
    assert_eq!(next(&service, browser).await, done("Kept"));
    assert_eq!(waiting(&folder), 0);

    // It was told once.
    let browser = listen(&phone).await;
    core.turn(other, "/fail no").await;
    assert_eq!(next(&service, browser).await.1, Some(Kind::Errors));
    core.stop().await;
}

#[tokio::test]
async fn what_ends_right_after_a_restart_waits_for_the_computer_to_come_back() {
    let folder = Folder::new();
    let service = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let web = || [("BOITE_WEB", service.local_addr().unwrap().to_string())];
    let mut core = Core::start_with(&folder, web()).await;
    let link = core.call::<Pair>(PairParams::default()).await;
    let key = Phone::new();
    let (phone, welcome, _events) = Client::open(&core.url, &key.offer(&link.grant)).await.unwrap();
    let (thread, other) = (core.thread(&folder).await.id, core.thread(&folder).await.id);
    let browser = listen(&phone).await;
    let turn = core.prompt(thread, "/ask Ready?").await;
    let asked = core.hear::<Asked>(|_| true).await.0;
    assert_eq!(next(&service, browser).await.1, Some(Kind::Questions));
    core.crash().await;

    let mut core = Core::start_with(&folder, web()).await;
    let hello = key.proof(&welcome.core.core_id, Time::now());
    let (phone, _, _events) = Client::open(&core.url, &hello).await.unwrap();
    let browser = listen(&phone).await;
    core.reply(&asked, "yes").await;
    core.finished_since(&turn).await;
    core.turn(other, "/fail no").await;
    assert_eq!(next(&service, browser).await.1, Some(Kind::Errors));
    assert_eq!(waiting(&folder), 1);
    core.stop().await;
}
