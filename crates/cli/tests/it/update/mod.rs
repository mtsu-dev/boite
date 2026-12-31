//! Boite takes the place of itself: a core in the folder of a server, and an internet of the test that has a release.

mod back;
mod offers;
mod phone;
mod window;

use crate::{
    core::{Core, Folder, soon, zip},
    installs::{FILE, PROGRAM},
    internet::Internet,
};
use api::{
    Empty, Refresh, composer,
    messages::{self, Role},
    questions, threads,
    turns::{self, TurnStatus},
    update::{Cancel, Changed, Get, Install, InstallParams, Mode, Phase, Status},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use blake2::{Blake2b512, Digest};
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{Value, json};
use std::{env::consts, fs, os::unix, path::PathBuf};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
};

// The journal of the program, `JOURNAL`.
include!(concat!(env!("OUT_DIR"), "/journal.rs"));

/// Their names and what they hold.
type Files<'a> = [(&'a str, &'a [u8])];

const OLD: &str = "2.9.0";
const NEW: &str = "3.1.0";

/// Boite in the folder of a server that a service looks after, and what it may become.
struct Installed {
    /// On the disk of the program, which is large: here it is only another name of it.
    root: PathBuf,
    folder: Folder,
    web: Internet,
    key: Ed25519KeyPair,
}

impl Installed {
    async fn new() -> Self {
        Self::called(OLD).await
    }

    async fn called(version: &str) -> Self {
        let folder = Folder::new();
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(folder.path().file_name().unwrap());
        let _ = fs::remove_dir_all(&root);

        let place = Self { root: root.join("server"), folder, web: Internet::new().await, key: key(7) };
        place.lay(version);
        place
    }

    /// Puts the files of a server in its folder.
    fn lay(&self, version: &str) {
        fs::create_dir_all(self.root.join("ui")).unwrap();
        fs::hard_link(env!("CARGO_BIN_EXE_boite"), self.root.join("boite-core")).unwrap();
        for (name, text) in
            [("ui/index.html", version), ("boite", "#!/bin/sh\n"), ("server-release.json", &about(version))]
        {
            fs::write(self.root.join(name), text).unwrap();
        }
    }

    /// As its service does. It looks for a release only when it is asked to.
    async fn start(&self, args: &[&str], more: &[(&str, &str)]) -> Core {
        let env = [("BOITE_WEB", &*self.web.address), ("BOITE_UPDATE_KEY", &public(&self.key))]
            .into_iter()
            .chain([("INVOCATION_ID", "1"), ("BOITE_UPDATE_SOON", "600000")])
            .chain(more.iter().copied())
            .map(|(name, value)| (name, value.to_string()))
            .collect::<Vec<_>>();
        Core::start_from(&self.root.join("boite-core"), &self.folder, args, env).await
    }

    /// Has a channel offer a release whose program is `program`.
    fn ship(&self, channel: &str, version: &str, program: &[u8]) {
        let about = about(version);
        self.pack(channel, version, JOURNAL, &[("boite-core", program), ("server-release.json", about.as_bytes())]);
    }

    /// The same with more to say: `files` are those of a server, and the usual ones are put beside them.
    fn pack(&self, channel: &str, version: &str, journal: usize, files: &Files) {
        let mut all = vec![("ui/index.html", version.as_bytes(), FILE), ("boite", b"#!/bin/sh\n", PROGRAM)];
        all.extend(files.iter().map(|(name, bytes)| (*name, *bytes, PROGRAM)));
        let archive = zip(&all);
        self.offer(channel, version, journal, &sign(&self.key, &archive));
        self.web.put(&payload(version), archive);
    }

    fn offer(&self, channel: &str, version: &str, journal: usize, signature: &str) {
        let target = format!("linux-{}-server", consts::ARCH);
        let said = json!({
            "version": version, "pub_date": "2026-12-22T00:00:00Z", "journal_schema": journal, "server_channel": true,
            "platforms": { target: { "url": format!("https://{}", payload(version)), "signature": signature } },
        });
        self.web.put(&feed(channel), json!({ "tag": format!("v{version}") }).to_string());
        self.web.put(&format!("{DOWNLOADS}/v{version}/latest.json"), said.to_string());
    }
}

impl Drop for Installed {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.root.parent().unwrap());
    }
}

const DOWNLOADS: &str = "github.com/mtsu-dev/boite/releases/download";

/// Where a channel says which release is its last.
fn feed(channel: &str) -> String {
    format!("raw.githubusercontent.com/mtsu-dev/boite/refs/heads/desktop-feed-{channel}/latest.json")
}

fn payload(version: &str) -> String {
    let arch = if consts::ARCH == "aarch64" { "arm64" } else { "x64" };
    format!("{DOWNLOADS}/v{version}/boite-server_{version}_{arch}.zip")
}

fn about(version: &str) -> String {
    json!({ "version": version, "host": host::PROTOCOL }).to_string()
}

fn key(seed: u8) -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap()
}

/// A key as the settings of the desktop app have it.
fn public(key: &Ed25519KeyPair) -> String {
    let bytes = [b"Ed", &b"12345678"[..], key.public_key().as_ref()].concat();
    BASE64_STANDARD.encode(format!("untrusted comment: a key\n{}\n", BASE64_STANDARD.encode(bytes)))
}

/// A signature as `latest.json` has it.
fn sign(key: &Ed25519KeyPair, archive: &[u8]) -> String {
    let signed = key.sign(&Blake2b512::digest(archive));
    let packet = BASE64_STANDARD.encode([b"ED", &b"12345678"[..], signed.as_ref()].concat());
    let seal = BASE64_STANDARD.encode(key.sign(&[signed.as_ref(), b"file:server.zip"].concat()));
    BASE64_STANDARD.encode(format!("untrusted comment: x\n{packet}\ntrusted comment: file:server.zip\n{seal}\n"))
}

fn this() -> Vec<u8> {
    fs::read(env!("CARGO_BIN_EXE_boite")).unwrap()
}

async fn status(core: &Core, refresh: bool) -> Status {
    core.call::<Get>(Refresh { refresh }).await
}

async fn install(core: &Core, version: &str) -> Status {
    core.call::<Install>(InstallParams { version: version.into() }).await
}

async fn until(core: &mut Core, phase: Phase) -> Status {
    core.hear::<Changed>(|changed| changed.0.phase == phase).await.0
}

/// The old one serves, and says why it still is the old one.
async fn stands(core: &Core, why: &str) {
    let Status { phase, current_version, error, .. } = status(core, false).await;
    let error = error.unwrap_or_default();
    assert!(phase == Phase::Error && current_version == OLD && error.contains(why), "{phase:?}: {error}");
}

#[tokio::test]
async fn a_turn_runs_through_an_update() {
    let place = Installed::new().await;
    let (folder, port) = (&place.folder, (20_000 + std::process::id() % 10_000).to_string());
    let mut core = place.start(&["--port", &port], &[]).await;
    assert_eq!(status(&core, true).await.phase, Phase::Current, "nothing was shipped yet");
    place.ship("stable", NEW, &this());
    let offered = status(&core, true).await;
    assert_eq!((offered.mode, offered.phase, offered.version.as_deref()), (Mode::Systemd, Phase::Available, Some(NEW)));

    let thread = core.thread(folder).await;
    let words = (0..200).map(|word| format!("w{word}")).collect::<Vec<_>>().join(" ");
    let turn = core.prompt(thread.id, &format!("/slow 20\n{words}\n/ask done?")).await;
    core.hear::<messages::Delta>(|delta| delta.text.contains("w9 ")).await;
    let next = json!({ "threadId": thread.id, "prompt": "and then this", "clientRequestId": "once" });
    assert_eq!(core.ask::<composer::Enqueue>(next.clone()).await.status, composer::Standing::Queued);
    // What the Boite before this one kept of an update, and what it kept of another server.
    let backup = |name: &str, of: &str| {
        let backup = place.root.with_file_name(format!(".boite-backup-{name}"));
        fs::create_dir(&backup).unwrap();
        fs::write(backup.join("backup.json"), json!({ "installation": of }).to_string()).unwrap();
        backup
    };
    let here = place.root.to_string_lossy();
    let (ours, other, watched) = (backup("1", &here), backup("2", "/elsewhere"), backup("3", &here));
    // The Boite before this one is still at that update, and was done with this other one.
    let (work, done) = (place.root.with_file_name(".boite-update-3"), place.root.with_file_name(".boite-update-1"));
    fs::create_dir(&work).unwrap();
    fs::create_dir(&done).unwrap();
    fs::write(done.join("finished"), "").unwrap();
    install(&core, NEW).await;
    let (url, was, pid) = (core.url.clone(), core.token.clone(), core.pid());
    core.follow(folder).await;

    assert_eq!((&core.url, &core.token), (&url, &was), "a client finds it where the other one was");
    assert_eq!(status(&core, false).await.current_version, NEW);
    let record: Value = serde_json::from_slice(&fs::read(folder.data().join("core.json")).unwrap()).unwrap();
    assert_eq!(record["pid"], pid, "its service looks after the same process");
    assert_eq!(fs::read_to_string(place.root.join("ui/index.html")).unwrap(), NEW);
    assert_eq!(status(&core, true).await.phase, Phase::Current);
    soon("nothing is left of the old one", async || !ours.exists()).await;
    let mut beside: Vec<_> =
        fs::read_dir(place.root.parent().unwrap()).unwrap().map(|entry| entry.unwrap().path()).collect();
    beside.sort();
    assert_eq!(beside, [&other, &watched, &done, &work, &place.root].map(Clone::clone));
    fs::remove_dir(work).unwrap();
    status(&core, true).await;
    soon("the one before it is done", async || !watched.exists()).await;

    core.subscribe(thread.id).await;
    assert_eq!(core.ask::<composer::Enqueue>(next).await.status, composer::Standing::Queued, "it is the same one");
    answer(&mut core, &thread, "yes").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    let next = core.hear::<turns::Finished>(|event| event.0.id != turn.id).await.0;
    assert_eq!((next.thread_id, next.status), (thread.id, TurnStatus::Done));
    let messages = core.messages(thread.id).await;
    let said: Vec<_> = messages.iter().filter(|message| message.head.role == Role::Assistant).collect();
    let said: Vec<_> = said.iter().map(|message| crate::core::words(&message.parts)).collect();
    assert_eq!(said, [format!("{words}\nyes\n"), "and then this".into()], "every word, once");
    core.stop().await;
}

/// Answers the question that a conversation asks, now or soon.
async fn answer(core: &mut Core, thread: &threads::Thread, text: &str) {
    let opened = core.open(thread.id).await;
    let question_id = match opened["opened"]["questions"].get(0) {
        Some(asked) => serde_json::from_value(asked["id"].clone()).unwrap(),
        None => core.hear::<questions::Asked>(|_| true).await.0.id,
    };
    let answer = questions::QuestionAnswer { text: Some(text.into()), ..Default::default() };
    core.call::<questions::Answer>(questions::AnswerParams::new(thread.id, question_id, answer)).await;
}

#[tokio::test]
async fn a_release_that_is_not_right_is_never_started() {
    let place = Installed::new().await;
    let core = place.start(&[], &[]).await;
    let (fine, other) = (about(NEW), about("3.0.9"));
    let program: (&str, &[u8]) = ("boite-core", b"#!/bin/sh\n");
    let packs: [(&Files, &str); 5] = [
        (&[program, ("server-release.json", fine.as_bytes())], "verification failed"),
        (&[program, ("server-release.json", fine.as_bytes())], "the disk is full"),
        (&[program, ("server-release.json", other.as_bytes())], "the archive is that of Boite 3.0.9"),
        (&[("server-release.json", fine.as_bytes())], "the archive is not a whole server"),
        (&[program, ("server-release.json", fine.as_bytes()), ("core.json", b"{}")], "no part of a server"),
    ];
    // Not every system has a disk that is always full.
    let is_told = |why: &str| !why.contains("full") || fs::exists("/dev/full").unwrap();
    for (files, why) in packs.into_iter().filter(|(_, why)| is_told(why)) {
        place.pack("stable", NEW, JOURNAL, files);
        let part = place.root.with_file_name(".server-next").join(format!("{NEW}.zip"));
        if why.contains("full") {
            unix::fs::symlink("/dev/full", &part).unwrap();
        } else if why.contains("verification") {
            place.offer("stable", NEW, JOURNAL, &sign(&key(8), b"another"));
        }
        assert_eq!(status(&core, true).await.version.as_deref(), Some(NEW));
        install(&core, NEW).await;
        soon("it fails", async || status(&core, false).await.phase == Phase::Error).await;
        stands(&core, why).await;
        if why.contains("full") {
            fs::remove_file(part).unwrap();
        }
    }
    assert_eq!(fs::read_to_string(place.root.join("ui/index.html")).unwrap(), OLD);
    core.stop().await;
}

/// One that ends at once says which release was brought.
#[tokio::test]
async fn what_the_channel_has_by_then_is_what_comes() {
    let place = Installed::new().await;
    // Found too long ago to be sure.
    let mut core = place.start(&[], &[("BOITE_UPDATE_FRESH", "0")]).await;
    let ship = |version: &str| place.ship("stable", version, b"#!/bin/sh\nexit 3\n");
    for (later, brought) in [(None, NEW), (Some("3.2.0"), "3.2.0")] {
        ship(NEW);
        assert_eq!(status(&core, true).await.version.as_deref(), Some(NEW));
        match later {
            Some(version) => ship(version),
            None => place.web.put(&feed("stable"), "not for now"),
        }
        install(&core, NEW).await;
        core.follow(&place.folder).await;
        stands(&core, &format!("Boite {brought} did not start, so this one goes on: ")).await;
    }
    core.stop().await;
}

#[tokio::test]
async fn agents_end_before_a_core_that_cannot_talk_to_them() {
    let place = Installed::new().await;
    let mut core = place.start(&[], &[]).await;
    let thread = core.thread(&place.folder).await;
    let turn = core.prompt(thread.id, "/ask still there?").await;
    core.hear::<questions::Asked>(|_| true).await;
    let about = json!({ "version": NEW, "host": host::PROTOCOL + 1 }).to_string();
    place.pack(
        "stable",
        NEW,
        JOURNAL,
        &[("boite-core", b"#!/bin/sh\nexit 1\n"), ("server-release.json", about.as_bytes())],
    );
    status(&core, true).await;

    install(&core, NEW).await;
    until(&mut core, Phase::Waiting).await;
    assert_eq!(core.call::<Cancel>(Empty {}).await.phase, Phase::Available);
    install(&core, NEW).await;
    until(&mut core, Phase::Waiting).await;
    let late = json!({ "threadId": thread.id, "prompt": "after that", "clientRequestId": "late" });
    assert_eq!(core.ask::<composer::Enqueue>(late).await.status, composer::Standing::Queued);
    answer(&mut core, &thread, "yes").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    let late = core.hear::<turns::Finished>(|event| event.0.id != turn.id).await.0;
    assert_eq!((late.thread_id, late.status), (thread.id, TurnStatus::Done));
    core.follow(&place.folder).await;
    stands(&core, "it ended at once").await;
    core.stop().await;
}

/// A host of another Boite, which is told to end and does.
#[tokio::test]
async fn a_host_that_speaks_otherwise_is_replaced() {
    let folder = Folder::new();
    let logs = folder.data().join("logs");
    host::private_folder(&logs).unwrap();
    let socket = logs.join("host.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let old = async {
        let (mut stream, _) = listener.accept().await.unwrap();
        assert_eq!(frame(&mut stream).await, json!({ "Hello": { "version": host::PROTOCOL } }));
        let hello = json!({ "Hello": { "version": host::PROTOCOL + 1, "children": [] } }).to_string();
        stream.write_u32_le(hello.len() as u32).await.unwrap();
        stream.write_u32_le(0).await.unwrap();
        stream.write_all(hello.as_bytes()).await.unwrap();
        assert_eq!(frame(&mut stream).await, json!("Stop"));
        fs::remove_file(&socket).unwrap();
    };
    let (mut core, ()) = tokio::join!(Core::start(&folder), old);
    let thread = core.thread(&folder).await;
    assert_eq!(core.turn(thread.id, "hello").await.status, TurnStatus::Done);
    core.stop().await;
}

async fn frame(from: &mut UnixStream) -> Value {
    let (head, body) = (from.read_u32_le().await.unwrap(), from.read_u32_le().await.unwrap());
    let mut frame = vec![0; (head + body) as usize];
    from.read_exact(&mut frame).await.unwrap();
    serde_json::from_slice(&frame[..head as usize]).unwrap()
}
