//! Which release is offered, and to whom.

use super::{Installed, feed, install, status};
use crate::{
    core::{Core, Folder},
    internet::Internet,
};
use api::update::{
    Blocked, Channel, Everything, EverythingParams, Follow, FollowParams, Get, Mode, Phase, StatusParams,
};
use base64::{Engine, prelude::BASE64_STANDARD};

use serde_json::json;
use std::{env::consts, fs, io::ErrorKind};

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
