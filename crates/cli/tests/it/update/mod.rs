//! Boite takes the place of itself: a core that was installed, and a server of the test that has another release.

use crate::{
    core::{Core, Folder, PATIENCE},
    installs::{sha256, tgz},
    internet::Internet,
};
use api::{
    Empty, Time,
    messages::{self, Role},
    questions, threads,
    turns::TurnStatus,
    update::{
        Blocked, Cancel, Changed, Channel, Everything, EverythingParams, Follow, FollowParams, Get, Install,
        InstallParams, Mode, Phase, Status, StatusParams,
    },
};
use base64::{Engine, prelude::BASE64_STANDARD};
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{Value, json};
use std::{env::consts, fs, io::ErrorKind, os::unix, path::PathBuf, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixDatagram, UnixListener, UnixStream},
    time::{sleep, timeout},
};

/// Before the version of the workspace, which is what this very program was built as.
const OLD: &str = "2.9.0";
const NEW: &str = "3.1.0";

/// Boite as `boite install` leaves it, and what it may become.
struct Installed {
    /// On the disk of the program, which is large: here it is only another name of it.
    root: PathBuf,
    folder: Folder,
    web: Internet,
    key: Ed25519KeyPair,
}

impl Installed {
    async fn new() -> Self {
        let folder = Folder::new();
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(folder.path().file_name().unwrap());
        let release = root.join("releases").join(OLD);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(release.join("ui")).unwrap();
        fs::write(release.join("ui/index.html"), OLD).unwrap();
        fs::hard_link(env!("CARGO_BIN_EXE_boite"), release.join("boite")).unwrap();
        host::turn_link(&root.join("current"), &release).unwrap();
        let key = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        Self { root, folder, web: Internet::new().await, key }
    }

    async fn start(&self, args: &[&str], more: &[(&str, &str)]) -> Core {
        let key = BASE64_STANDARD.encode(self.key.public_key());
        let env = [("BOITE_WEB", self.web.address.clone()), ("BOITE_UPDATE_KEY", key)];
        let env = env.into_iter().chain(more.iter().map(|(name, value)| (*name, value.to_string())));
        Core::start_from(&self.root.join("current/boite"), &self.folder, args, env).await
    }

    /// Has a channel offer a release whose program is `program`. `more` says otherwise.
    fn ship(&self, channel: &str, version: &str, program: &[u8], more: Value) {
        let archive = tgz(&[("boite", program, b'0'), ("ui/index.html", version.as_bytes(), b'0')]);
        self.web.put("dl.test/boite", archive.clone());
        let mut said = json!({
            "channel": channel, "target": format!("{}-{}", consts::OS, consts::ARCH), "version": version,
            "publishedAt": "2026-12-22T00:00:00Z", "journal": [1, 1], "host": host::PROTOCOL,
            "url": "https://dl.test/boite", "sha256": sha256(&archive), "archiveBytes": archive.len(), "format": "tgz",
            "files": [{ "path": "boite", "bytes": program.len() }, { "path": "ui/index.html", "bytes": version.len() }],
        });
        for (name, value) in more.as_object().unwrap() {
            said[name] = value.clone();
        }
        self.sign(channel, &said, &self.key);
    }

    fn sign(&self, channel: &str, said: &Value, key: &Ed25519KeyPair) {
        let signature = BASE64_STANDARD.encode(key.sign(said.to_string().as_bytes()));
        self.web.put(&feed(channel), format!("{signature}\n{said}"));
    }
}

impl Drop for Installed {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Where a channel says what it has for this machine.
fn feed(channel: &str) -> String {
    format!("raw.githubusercontent.com/mtsu-dev/boite/boite3-feed/{channel}-{}-{}", consts::OS, consts::ARCH)
}

fn this() -> Vec<u8> {
    fs::read(env!("CARGO_BIN_EXE_boite")).unwrap()
}

async fn status(core: &Core, refresh: bool) -> Status {
    core.call::<Get>(StatusParams { refresh }).await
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
    let service = UnixDatagram::bind(folder.path().join("notify")).unwrap();
    let notify = folder.path().join("notify").to_string_lossy().into_owned();
    let mut core = place.start(&["--port", &port], &[("NOTIFY_SOCKET", &notify)]).await;
    assert_eq!(status(&core, true).await.phase, Phase::Current, "nothing was shipped yet");
    place.ship("boite3", NEW, &this(), json!({}));
    let offered = status(&core, true).await;
    assert_eq!((offered.mode, offered.phase, offered.version.as_deref()), (Mode::Systemd, Phase::Available, Some(NEW)));

    let thread = core.thread(folder).await;
    let words = (0..200).map(|word| format!("w{word}")).collect::<Vec<_>>().join(" ");
    let turn = core.prompt(thread.id, &format!("/slow 20\n{words}\n/ask done?")).await;
    core.hear::<messages::Delta>(|delta| delta.text.contains("w9 ")).await;
    let next = core.prompt_as("once", thread.id, "and then this").await;
    install(&core, NEW).await;
    let (url, was) = (core.url.clone(), core.token.clone());
    core.follow(folder).await;

    assert_eq!((&core.url, &core.token), (&url, &was), "a client finds it where the other one was");
    assert_eq!(status(&core, false).await.current_version, NEW);
    let record: Value = serde_json::from_slice(&fs::read(folder.data().join("core.json")).unwrap()).unwrap();
    let mut told = [0; 64];
    let length = timeout(PATIENCE, service.recv(&mut told)).await.expect("systemd hears of it").unwrap();
    assert_eq!(str::from_utf8(&told[..length]).unwrap(), format!("MAINPID={}", record["pid"]));

    core.call::<threads::Subscribe>(threads::ThreadParams { thread_id: thread.id }).await;
    assert_eq!(core.prompt_as("once", thread.id, "and then this").await.id, next.id);
    answer(&mut core, &thread, "yes").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    assert_eq!(core.finished(next.id).await.status, TurnStatus::Done);
    let messages = core.messages(thread.id).await;
    let said: Vec<_> = messages.iter().filter(|message| message.head.role == Role::Assistant).collect();
    let said: Vec<_> = said.iter().map(|message| crate::core::words(&message.parts)).collect();
    assert_eq!(said, [format!("{words}\nyes\n"), "and then this\n".into()], "every word, once");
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
    core.call::<questions::Answer>(questions::AnswerParams { thread_id: thread.id, question_id, answer }).await;
}

#[tokio::test]
async fn a_release_that_is_not_right_is_never_started() {
    let place = Installed::new().await;
    let mut core = place.start(&[], &[]).await;
    let stranger = Ed25519KeyPair::from_seed_unchecked(&[8; 32]).unwrap();
    place.sign("boite3", &json!({ "version": NEW }), &stranger);
    assert_eq!(status(&core, true).await.version, None);
    stands(&core, "its signature is not the one of Boite").await;

    let archive = tgz(&[("boite", b"#!/bin/sh\n", b'0'), ("ui/index.html", NEW.as_bytes(), b'0')]);
    let short = &archive[..archive.len() / 2];
    let cases = [
        (json!({ "archiveBytes": short.len() }), "its digest is another one"),
        (json!({ "archiveBytes": short.len(), "sha256": sha256(short) }), "it ends too early"),
        #[cfg(target_os = "linux")]
        (json!({ "sha256": "f".repeat(64) }), "This disk is full"),
    ];
    for (more, why) in cases {
        place.ship("boite3", NEW, b"#!/bin/sh\n", more);
        if why.contains("full") {
            unix::fs::symlink("/dev/full", place.root.join(format!("releases/.{}.part", "f".repeat(64)))).unwrap();
        } else {
            place.web.put("dl.test/boite", short);
        }
        status(&core, true).await;
        core.heard();
        install(&core, NEW).await;
        until(&mut core, Phase::Error).await;
        stands(&core, why).await;
    }
    assert!(!place.root.join("releases").join(NEW).exists());
    core.stop().await;
}

#[tokio::test]
async fn a_core_that_does_not_come_up_gives_the_place_back() {
    let place = Installed::new().await;
    let (folder, note) = (&place.folder, |name: &str| place.folder.data().join(name));
    let mut core = place.start(&[], &[("BOITE_UPDATE_PATIENCE", "2000")]).await;
    let thread = core.thread(folder).await;
    let turn = core.prompt(thread.id, "/ask still there?").await;
    core.hear::<questions::Asked>(|_| true).await;

    // One that hangs, and one that ends after it changed the journal.
    let changes = "#!/bin/sh\ncd \"$BOITE_DATA_DIR\"\ntouch here\nwhile [ ! -e go ]; do sleep 0.02; done\nexit 3\n";
    for (program, journal, why) in
        [("#!/bin/sh\nexec sleep 1000\n", [1, 1], "it did not answer within 2 s"), (changes, [1, 2], "exit status: 3")]
    {
        place.ship("boite3", NEW, program.as_bytes(), json!({ "journal": journal }));
        status(&core, true).await;
        install(&core, NEW).await;
        if journal[1] == 2 {
            let seen = async {
                while !note("here").exists() {
                    sleep(Duration::from_millis(20)).await;
                }
            };
            timeout(PATIENCE, seen).await.expect("it is started");
            let journal = folder.journal();
            journal.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true).unwrap();
            journal.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
            journal.execute_batch("DELETE FROM messages; DROP TABLE timers; PRAGMA user_version = 2").unwrap();
            drop(journal);
            fs::write(note("go"), "").unwrap();
        }
        core.follow(folder).await;
        stands(&core, &format!("Boite {NEW} did not start, so this one goes on: ")).await;
        stands(&core, why).await;
    }

    core.call::<threads::Subscribe>(threads::ThreadParams { thread_id: thread.id }).await;
    answer(&mut core, &thread, "yes").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    assert_eq!(core.last_words(thread.id).await, "yes\n");
    core.stop().await;
}

/// One that ends at once says which release was brought.
#[tokio::test]
async fn what_the_channel_has_by_then_is_what_comes() {
    let place = Installed::new().await;
    let mut core = place.start(&[], &[]).await;
    let ship = |version: &str| place.ship("boite3", version, b"#!/bin/sh\nexit 3\n", json!({}));
    for (later, brought) in [(None, NEW), (Some("3.2.0"), "3.2.0")] {
        ship(NEW);
        assert_eq!(status(&core, true).await.version.as_deref(), Some(NEW));
        match later {
            Some(version) => ship(version),
            None => place.web.put(&feed("boite3"), "not for now"),
        }
        // Too long ago to be sure, and too soon for Boite to look by itself.
        let before = Time::now().0 - 120_000;
        let old = "UPDATE documents SET data = json_set(data, '$.checked_at', ?1) WHERE id = 'update'";
        assert_eq!(place.folder.journal().execute(old, [before]).unwrap(), 1);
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
    place.ship("boite3", NEW, b"#!/bin/sh\nexit 1\n", json!({ "host": host::PROTOCOL + 1 }));
    status(&core, true).await;

    install(&core, NEW).await;
    until(&mut core, Phase::Waiting).await;
    assert_eq!(core.call::<Cancel>(Empty {}).await.phase, Phase::Available);
    install(&core, NEW).await;
    until(&mut core, Phase::Waiting).await;
    let late = core.prompt(thread.id, "after that").await;
    answer(&mut core, &thread, "yes").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    assert_eq!(core.finished(late.id).await.status, TurnStatus::Done);
    core.follow(&place.folder).await;
    stands(&core, "it ended at once").await;
    core.stop().await;
}

/// A host of another Boite, which is told to end and does.
#[tokio::test]
async fn a_host_that_speaks_otherwise_is_replaced() {
    let folder = Folder::new();
    host::private_folder(&folder.data()).unwrap();
    let socket = folder.data().join("host.sock");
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
    let turn = core.prompt(thread.id, "hello").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    core.stop().await;
}

async fn frame(from: &mut UnixStream) -> Value {
    let (head, body) = (from.read_u32_le().await.unwrap(), from.read_u32_le().await.unwrap());
    let mut frame = vec![0; (head + body) as usize];
    from.read_exact(&mut frame).await.unwrap();
    serde_json::from_slice(&frame[..head as usize]).unwrap()
}

#[tokio::test]
async fn a_channel_and_a_rule_decide_what_is_offered() {
    let place = Installed::new().await;
    let rules = place.folder.path().join("policy.json");
    let core = place.start(&[], &[("BOITE_POLICY_FILE", &rules.to_string_lossy())]).await;
    let follow = async |channel, consent| core.client.call::<Follow>(&FollowParams { channel, consent }).await;
    assert!(follow(Channel::Nightly, false).await.unwrap_err().message.contains("Confirm"));
    // Another channel offers what it has, newer or not, unless it cannot read the journal.
    place.ship("boite3-nightly", "2.8.0-nightly.1", b"new", json!({ "journal": [2, 3] }));
    let status = follow(Channel::Nightly, true).await.unwrap();
    assert_eq!((status.channel, status.phase), (Channel::Nightly, Phase::Blocked));
    assert_eq!(status.blocked, Some(Blocked { schema: 3, data: 1 }));
    place.ship("boite3-nightly", "2.8.0-nightly.1", b"new", json!({}));
    let params = EverythingParams { agents: vec!["nobody".into()], server: Some("2.7.0".into()) };
    assert_eq!(self::status(&core, true).await.phase, Phase::Available);
    let started = core.call::<Everything>(params).await;
    assert_eq!((started.agents.len(), started.failed[0].provider_id.as_str()), (0, "nobody"));
    assert!(started.server_error.unwrap().contains("2.7.0 is not what is offered now"));
    place.ship("boite3", "2.8.0", b"new", json!({}));
    assert_eq!(follow(Channel::Stable, false).await.unwrap().phase, Phase::Current, "older than this one");

    fs::write(rules, r#"{"updates":{"server":"off"}}"#).unwrap();
    let refused = core.client.call::<Get>(&StatusParams { refresh: true }).await.unwrap_err();
    assert!(refused.message.contains("updates.server"), "{refused:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_boite_that_somebody_else_put_there_asks_nothing() {
    let (folder, web) = (Folder::new(), Internet::new().await);
    let core = Core::start_with(&folder, [("BOITE_WEB", web.address.clone())]).await;
    let status = status(&core, true).await;
    assert_eq!((status.mode, status.phase, status.chooses_channel), (Mode::Manual, Phase::Idle, false));
    core.stop().await;
}

/// What `scripts/port/ship.ts` makes is installed by itself, and offered to the one that is there. It takes Bun.
#[tokio::test]
async fn what_is_shipped_can_be_installed() {
    let place = Installed::new().await;
    let at = |name: &str| place.folder.path().join(name);
    let seed = [&b"\x30\x2e\x02\x01\x00\x30\x05\x06\x03\x2b\x65\x70\x04\x22\x04\x20"[..], &[7; 32]].concat();
    let pem = format!("-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n", BASE64_STANDARD.encode(seed));
    fs::write(at("key.pem"), pem).unwrap();
    fs::create_dir_all(at("ui")).unwrap();
    fs::write(at("ui/index.html"), "shipped").unwrap();
    let ship = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/port/ship.ts");
    let mut command = std::process::Command::new("bun");
    command.arg(ship).arg("--key").arg(at("key.pem")).arg("--out").arg(at("out")).arg("--ui").arg(at("ui"));
    command.args(["--address", "https://dl.test", "--program", env!("CARGO_BIN_EXE_boite")]);
    match command.output() {
        Err(error) if error.kind() == ErrorKind::NotFound => return eprintln!("not tested: there is no bun"),
        done => assert!(done.as_ref().unwrap().status.success(), "{done:?}"),
    }
    let (target, version) = (format!("{}-{}", consts::OS, consts::ARCH), env!("CARGO_PKG_VERSION"));
    let archive = at(&format!("out/boite3-{version}-{target}.tgz"));

    fs::create_dir_all(at("unpacked")).unwrap();
    let tar = std::process::Command::new("tar").arg("-xzf").arg(&archive).arg("-C").arg(at("unpacked")).status();
    assert!(tar.unwrap().success());
    assert!(fs::read_to_string(at("unpacked/NOTICES")).unwrap().contains("ring 0."));
    let mut install = std::process::Command::new(at("unpacked/boite"));
    install.args(["install", "--port", "7000", "--into"]).arg(at("own")).env("XDG_CONFIG_HOME", at("config"));
    assert!(install.status().unwrap().success());
    assert_eq!(fs::read_to_string(at("own/current/ui/index.html")).unwrap(), "shipped");
    #[cfg(target_os = "linux")]
    {
        let unit = fs::read_to_string(at("config/systemd/user/boite3.service")).unwrap();
        assert!(unit.contains(&format!("ExecStart=\"{}\" core --port 7000\n", at("own/current/boite").display())));
    }

    place.web.put(&format!("dl.test/boite3-{version}-{target}.tgz"), fs::read(archive).unwrap());
    place.web.put(&feed("boite3"), fs::read(at(&format!("out/boite3-{target}"))).unwrap());
    let mut core = place.start(&[], &[]).await;
    assert_eq!(status(&core, true).await.version.as_deref(), Some(version));
    self::install(&core, version).await;
    core.follow(&place.folder).await;
    assert_eq!(status(&core, false).await.current_version, version);
    core.stop().await;
}
