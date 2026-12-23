//! Agents that Boite installs itself, from a publisher that the test plays.

use crate::{
    core::{self, Core, Folder, sh, soon},
    internet::Internet,
    providers::describe,
};
use api::{
    Empty, accounts,
    installs::{Cancel, CancelParams, Install, InstallState, Progress, ProviderParams, Uninstall},
    messages::Delta,
    providers::{self, Listing},
    turns::TurnStatus,
};
use flate2::{
    Compression,
    write::{DeflateEncoder, GzEncoder},
};
use ring::digest::{SHA256, digest};
use serde_json::{Value, json};
use std::{fs, io::Write, path::PathBuf};

pub const FILE: u32 = 0o100_644;
pub const PROGRAM: u32 = 0o100_755;
const LINK: u32 = 0o120_777;

/// Where the program of a release is in it.
pub const RUN: &str = if cfg!(windows) { "tool/run.exe" } else { "tool/run" };

/// The test agent, for a release to hold. `more` makes one longer than another.
pub fn program(more: &str) -> Vec<u8> {
    core::program(&format!("# {more}\nexec '{}' \"$@\"", env!("CARGO_BIN_EXE_boite")))
}

/// A zip of files, each with its mode.
pub fn zip(files: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let (mut zip, mut list) = (vec![], vec![]);
    for (name, bytes, mode) in files {
        let mut packed = DeflateEncoder::new(vec![], Compression::default());
        packed.write_all(bytes).unwrap();
        let packed = packed.finish().unwrap();
        let at = zip.len() as u32;
        // What both heads say: the version, how it is packed, its date, its digest, its sizes and its name.
        let mut said = [[20, 0], [0, 0], [8, 0], [0, 0], [0, 0], [0, 0], [0, 0]].concat();
        said.extend([packed.len() as u32, bytes.len() as u32].map(u32::to_le_bytes).concat());
        said.extend([name.len() as u16, 0].map(u16::to_le_bytes).concat());
        zip.extend([b"PK\x03\x04", &*said, name.as_bytes(), &packed].concat());
        let place = [[0; 4], [0; 4], (mode << 16).to_le_bytes(), at.to_le_bytes()].concat();
        list.extend([b"PK\x01\x02\x14\x03", &*said, &place[2..], name.as_bytes()].concat());
    }
    let (start, size, count) = (zip.len() as u32, list.len() as u32, files.len() as u16);
    zip.extend(list);
    zip.extend([b"PK\x05\x06\0\0\0\0", &*[count, count].map(u16::to_le_bytes).concat()].concat());
    zip.extend([size.to_le_bytes(), start.to_le_bytes()].concat());
    zip.extend([0, 0]);
    zip
}

/// The same as a tar, packed.
pub fn tgz(files: &[(&str, &[u8], u8)]) -> Vec<u8> {
    let mut packed = GzEncoder::new(vec![], Compression::fast());
    for (name, bytes, kind) in files {
        let mut head = [0; 512];
        head[..name.len()].copy_from_slice(name.as_bytes());
        head[124..135].copy_from_slice(format!("{:011o}", bytes.len()).as_bytes());
        head[156] = *kind;
        // Its own eight bytes count as spaces.
        head[148..156].fill(b' ');
        let sum: u32 = head.iter().map(|byte| u32::from(*byte)).sum();
        head[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        packed.write_all(&head).unwrap();
        packed.write_all(bytes).unwrap();
        packed.write_all(&vec![0; bytes.len().next_multiple_of(512) - bytes.len()]).unwrap();
    }
    packed.write_all(&[0; 1024]).unwrap();
    packed.finish().unwrap()
}

pub fn sha256(bytes: &[u8]) -> String {
    digest(&SHA256, bytes).as_ref().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// An agent whose release holds [`RUN`], of `bytes` bytes. `more` says otherwise.
pub fn offer(folder: &Folder, id: &str, version: &str, archive: &[u8], bytes: usize, more: Value) {
    let mut install = json!({
        "version": version, "url": format!("https://dl.test/{id}-{version}"), "sha256": sha256(archive),
        "archiveBytes": archive.len(), "files": [{ "path": RUN, "bytes": bytes }],
    });
    for (name, value) in more.as_object().unwrap() {
        install[name] = value.clone();
    }
    let executable = json!([{ "kind": "file", "value": format!("{{agentsDir}}/{RUN}") }]);
    let profile = json!({ "executable": executable, "install": install });
    describe(folder, id, json!([]), json!({ "profiles": { std::env::consts::OS: profile } }));
}

async fn install(core: &Core, id: &str) -> InstallState {
    core.call::<Install>(ProviderParams { provider_id: id.into() }).await
}

/// How the installation of an agent ends.
pub async fn installed(core: &mut Core, id: &str) -> InstallState {
    let ended = |state: &InstallState| matches!(state, InstallState::Installed { .. } | InstallState::Failed { .. });
    core.hear::<Progress>(|event| event.provider_id == id && ended(&event.state)).await.state
}

/// What the list of agents says of the release of one.
pub fn listed(listing: &Listing, id: &str) -> Value {
    let all = listing.loaded.iter().map(|one| serde_json::from_str::<Value>(one.text()).unwrap());
    all.into_iter().find(|one| one["id"] == id).unwrap()
}

pub fn releases(folder: &Folder, id: &str) -> Vec<PathBuf> {
    let all = fs::read_dir(folder.data().join("agents").join(id).join("releases")).into_iter().flatten();
    let mut all: Vec<_> = all.map(|entry| entry.unwrap().path()).collect();
    all.sort();
    all
}

#[tokio::test]
async fn an_agent_is_installed_and_works_without_a_terminal() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let run = program(&"some weight ".repeat(20_000));
    let archive = zip(&[("README", b"read me", FILE), (RUN, &run, FILE)]);
    offer(&folder, "kept", "1.2.0", &archive, run.len(), json!({}));
    // Its address moved, and the line breaks in the middle.
    internet.move_to("dl.test/kept-1.2.0", "far.test/kept");
    internet.cut("far.test/kept", &archive, archive.len() / 2);
    let mut core = internet.core(&folder).await;
    let before = listed(&core.call::<providers::List>(Empty {}).await, "kept");
    assert_eq!(before["available"], false);
    assert_eq!(before["install"], json!({ "state": "absent", "version": "1.2.0", "archiveBytes": archive.len() }));

    let InstallState::Downloading { version, total_bytes, .. } = install(&core, "kept").await else { panic!() };
    assert_eq!((&*version, total_bytes), ("1.2.0", archive.len() as u64));
    let listing = core.hear::<providers::Updated>(|event| listed(&event.0, "kept")["available"] == true).await;
    assert_eq!(listed(&listing.0, "kept")["enabled"], true);
    let done = installed(&mut core, "kept").await;
    assert!(matches!(&done, InstallState::Installed { version, available, .. } if version == available), "{done:?}");
    assert_eq!(internet.asked("far.test/kept"), [0, archive.len() as u64 / 2], "it goes on from where it was cut");
    assert_eq!(releases(&folder, "kept"), [folder.data().join("agents/kept/releases/1.2.0")]);

    // Its account is there, and it works.
    let accounts = core.call::<accounts::List>(Empty {}).await;
    assert!(accounts.iter().any(|account| account.provider_id == "kept"));
    let thread = core.thread_with(&folder, "kept").await;
    let turn = core.prompt(thread.id, "/slow 300\nstill here").await;
    core.hear::<Delta>(|_| true).await;
    // It is not taken from under its agent at work. Once that has nothing to do, all of it goes.
    let named = ProviderParams { provider_id: "kept".into() };
    let busy = core.client.call::<Uninstall>(&named).await.unwrap_err();
    assert_eq!(busy.message, "kept is running 1 process right now");
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    let gone = core.call::<Uninstall>(named).await;
    assert!(matches!(gone, InstallState::Absent { .. }), "{gone:?}");
    assert_eq!(listed(&core.call::<providers::List>(Empty {}).await, "kept")["available"], false);
    assert!(!folder.data().join("agents/kept").exists());

    // It comes again, and the next one replaces it.
    install(&core, "kept").await;
    installed(&mut core, "kept").await;
    assert_eq!(internet.asked("far.test/kept").len(), 3);
    core.stop().await;
    let next = tgz(&[("tool", b"", b'5'), (RUN, &program("2"), b'0')]);
    offer(&folder, "kept", "1.10.0", &next, program("2").len(), json!({ "format": "tgz" }));
    internet.put("dl.test/kept-1.10.0", next);
    let mut core = internet.core(&folder).await;
    let now = listed(&core.call::<providers::List>(Empty {}).await, "kept");
    assert_eq!((&now["install"]["version"], &now["install"]["available"]), (&json!("1.2.0"), &json!("1.10.0")));
    install(&core, "kept").await;
    let done = installed(&mut core, "kept").await;
    assert!(matches!(&done, InstallState::Installed { version, .. } if version == "1.10.0"), "{done:?}");
    assert_eq!(releases(&folder, "kept"), [folder.data().join("agents/kept/releases/1.10.0")]);
    core.stop().await;
}

#[tokio::test]
async fn nothing_but_the_announced_release_is_installed() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let run = program("");
    let size = run.len();
    let good = zip(&[(RUN, &run, FILE)]);
    let cases = [
        ("digest", good.clone(), size, json!({ "sha256": sha256(b"other") }), "hashes to"),
        ("larger", good.clone(), size, json!({ "archiveBytes": 100 }), "bytes, the descriptor expected 100"),
        ("inflated", good.clone(), size + 1, json!({}), &*format!("{RUN} unpacked to")),
        ("escaping", zip(&[("../../out", b"", FILE), (RUN, &run, FILE)]), size, json!({}), "escapes its directory"),
        ("missing", zip(&[("tool/other", &run, FILE)]), size, json!({}), &*format!("the archive does not hold {RUN}")),
        ("linked", zip(&[(RUN, b"/etc/passwd", LINK)]), 11, json!({}), &*format!("{RUN} is not a plain file")),
        ("device", tgz(&[(RUN, b"", b'3')]), 1, json!({ "format": "tgz" }), &*format!("{RUN} is not a plain file")),
        ("broken", good[..good.len() - 30].to_vec(), size, json!({}), "the archive is not a zip"),
        ("nowhere", good.clone(), size, json!({ "url": "https://dl.test/lost" }), "https://dl.test/lost answered 404"),
    ];
    for (id, archive, size, more, _) in &cases {
        offer(&folder, id, "1.0.0", archive, *size, more.clone());
        internet.put(&format!("dl.test/{id}-1.0.0"), archive.clone());
    }
    let other = if std::env::consts::ARCH == "x86_64" { "arm64" } else { "x64" };
    offer(&folder, "elsewhere", "1.0.0", &good, size, json!({ "arch": other }));
    offer(&folder, "huge", "1.0.0", &good, size, json!({ "archiveBytes": 1_u64 << 39 }));
    let mut core = internet.core(&folder).await;
    for (id, .., expected) in &cases {
        install(&core, id).await;
        let InstallState::Failed { message, .. } = installed(&mut core, id).await else { panic!("{id} is installed") };
        assert!(message.contains(expected), "{id}: {message}");
        assert_eq!(releases(&folder, id), Vec::<PathBuf>::new(), "{id} left something");
    }
    let listing = core.call::<providers::List>(Empty {}).await;
    assert_eq!(listed(&listing, "digest")["install"]["state"], "failed");
    let told = format!("elsewhere requires {other}; this machine is ");
    let message = listed(&listing, "elsewhere")["install"]["message"].clone();
    assert!(message.as_str().unwrap().starts_with(&told), "{message}");
    for (id, why) in [("elsewhere", &*told), ("huge", "not enough free space for huge: ")] {
        let refused = core.refused::<Install>(json!({ "providerId": id })).await;
        assert!(refused.message.starts_with(why), "{}", refused.message);
    }
    core.stop().await;
}

#[tokio::test]
async fn a_download_is_cancelled_or_gone_on_with_after_a_crash() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let run = program(&"some weight ".repeat(20_000));
    let half = run.len() / 2;
    // The program itself is what is downloaded.
    offer(&folder, "kept", "1.0.0", &run, run.len(), json!({ "format": "binary" }));
    internet.stick("dl.test/kept-1.0.0", &run, half);
    let mut core = internet.core(&folder).await;
    let InstallState::Downloading { operation_id, .. } = install(&core, "kept").await else { panic!() };
    let again = core.client.call::<Install>(&ProviderParams { provider_id: "kept".into() }).await.unwrap_err();
    assert_eq!(again.message, "an install of kept is already running");
    let some = |event: &Progress| matches!(event.state, InstallState::Downloading { received_bytes: 1.., .. });
    core.hear::<Progress>(some).await;
    let state = core.call::<Cancel>(CancelParams { provider_id: "kept".into(), operation_id }).await;
    assert!(matches!(state, InstallState::Downloading { .. }), "{state:?}");
    core.hear::<Progress>(|event| matches!(event.state, InstallState::Absent { .. })).await;
    assert_eq!(releases(&folder, "kept"), Vec::<PathBuf>::new());

    install(&core, "kept").await;
    core.hear::<Progress>(some).await;
    core.crash().await;
    internet.put("dl.test/kept-1.0.0", run);
    let mut core = internet.core(&folder).await;
    install(&core, "kept").await;
    let done = installed(&mut core, "kept").await;
    assert!(matches!(done, InstallState::Installed { .. }), "{done:?}");
    let asked = internet.asked("dl.test/kept-1.0.0");
    assert!(asked[2] > 0, "it goes on from where the last core was: {asked:?}");
    core.stop().await;

    // A release whose record cannot be read is not taken for one that is not there.
    fs::write(folder.data().join("agents/kept/current/.install-complete.json"), "{").unwrap();
    let core = internet.core(&folder).await;
    let state = &listed(&core.call::<providers::List>(Empty {}).await, "kept")["install"];
    let why = state["message"].as_str().unwrap_or_default();
    assert!(state["state"] == "failed" && why.contains(".install-complete.json: invalid completion record"), "{state}");
    core.stop().await;
}

#[tokio::test]
async fn nothing_is_brought_of_an_agent_that_goes() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let (hold, lingers) = (folder.path().join("hold"), folder.path().join("lingers"));
    // Its process takes a while to end.
    let run = core::program(&format!(
        "'{}' \"$@\"\n: > '{}'\nwhile [ -e '{}' ]; do sleep 0.1; done",
        env!("CARGO_BIN_EXE_boite"),
        sh(&lingers),
        sh(&hold)
    ));
    for version in ["1.0.0", "1.1.0"] {
        internet.put(&format!("dl.test/kept-{version}"), zip(&[(RUN, &run, FILE)]));
    }
    let release = |version| offer(&folder, "kept", version, &zip(&[(RUN, &run, FILE)]), run.len(), json!({}));
    release("1.0.0");
    let mut core = internet.core(&folder).await;
    install(&core, "kept").await;
    installed(&mut core, "kept").await;
    let thread = core.thread_with(&folder, "kept").await;
    let turn = core.prompt(thread.id, "hello").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    release("1.1.0");
    core.call::<providers::Reload>(Empty {}).await;

    fs::write(&hold, "").unwrap();
    let named = ProviderParams { provider_id: "kept".into() };
    let (gone, ()) = tokio::join!(core.client.call::<Uninstall>(&named), async {
        soon("its process is about to end", async || lingers.exists()).await;
        let refused = core.client.call::<Install>(&named).await;
        fs::remove_file(&hold).unwrap();
        assert_eq!(refused.unwrap_err().message, "kept is being updated or removed");
    });
    assert!(matches!(gone, Ok(InstallState::Absent { .. })), "{gone:?}");
    install(&core, "kept").await;
    let done = installed(&mut core, "kept").await;
    assert!(matches!(&done, InstallState::Installed { version, .. } if version == "1.1.0"), "{done:?}");
    core.stop().await;
}
