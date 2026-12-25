//! Boite beside the Boite Server app of a phone, whose controller is a script of the test here.

use super::{NEW, install, status, until};
use crate::core::{Core, Folder, soon};
use api::update::{Channel, Mode, Phase};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
};

/// It answers as the controller does, and says that the release is ready when the test wants that.
const CONTROLLER: &str = r#"#!/bin/sh
case "$2" in
  update)
    next=$(cat "$(dirname "$0")/../next")
    printf '{"ok":true,"version":"%s","available":"%s","channel":"nightly","managedUpdate":1}' "$BOITE_WAS" "$next" ;;
  managed-update-launch)
    basename "$(dirname "$3")" | grep -Eq "$BOITE_NAMES" || { echo "$3 is not in its private folder" >&2; exit 1; }
    # Whoever waits for it never finds a half of it.
    cd "$(dirname "$0")/.." && cp "$3" plan.new && mv plan.new plan.json && echo '{"ok":true}' ;;
esac
"#;

/// What this program is called where nothing beside it says otherwise.
const THIS: &str = env!("CARGO_PKG_VERSION");

/// What the controller takes for the folder of an update, in its own words.
fn names() -> &'static str {
    let controller = include_str!("../../../../../apps/android-server/termux/managed-update.ts");
    let (before, _) = controller.split_once("$/.test(entry.name)").unwrap();
    before.rsplit_once('/').unwrap().1
}

/// The folders of the app, around the data folder of the test.
fn installed(root: &Path) {
    let release = root.join("releases").join(THIS);
    for part in ["bin", "cli", "data"] {
        fs::create_dir_all(root.join(part)).unwrap();
    }
    fs::create_dir_all(release.join("ui")).unwrap();
    symlink(&release, root.join("current")).unwrap();
    for (name, text) in [
        ("bin/bun", CONTROLLER),
        ("config.json", r#"{"channel":"nightly"}"#),
        ("next", NEW),
        ("current/boite-server.ts", "export const MANAGED_UPDATE_PROTOCOL = 1;\n"),
        ("current/managed-update.ts", ""),
    ] {
        fs::write(root.join(name), text).unwrap();
    }
    fs::set_permissions(root.join("bin/bun"), fs::Permissions::from_mode(0o755)).unwrap();
}

#[tokio::test]
async fn the_app_of_a_phone_brings_its_release() {
    let folder = Folder::new();
    let root = folder.path();
    installed(root);
    let at = |name: &str| root.join(name).to_string_lossy().into_owned();
    let env = [
        ("BOITE_CLI_DIR", at("cli")),
        ("BOITE_UI_DIR", at("current/ui")),
        ("BOITE_ANDROID_SERVER_ROOT", root.to_string_lossy().into_owned()),
        ("BOITE_UPDATE_SOON", "600000".into()),
        ("BOITE_UPDATE_FRESH", "0".into()),
        ("BOITE_WAS", THIS.into()),
        ("BOITE_NAMES", format!("{}$", names())),
    ];
    fs::write(root.join("data/server-update-result.json"), r#"{"version":"3.0.0","error":"it was taken back"}"#)
        .unwrap();
    let mut core = Core::start_with(&folder, env).await;
    let before = status(&core, false).await;
    assert_eq!((before.mode, before.phase, before.channel), (Mode::Android, Phase::Error, Channel::Nightly));
    assert_eq!(before.error.as_deref(), Some("it was taken back"));
    // It says how an update went once it has this core running again.
    for (said, phase) in [(r#"{"error":null}"#, Phase::Idle), (r#"{"error":"it did not start"}"#, Phase::Error)] {
        fs::write(root.join("data/server-update-result.json"), said).unwrap();
        assert_eq!(status(&core, false).await.phase, phase);
    }
    let offered = status(&core, true).await;
    assert_eq!((offered.phase, offered.version.as_deref()), (Phase::Available, Some(NEW)));

    install(&core, NEW).await;
    let plan = root.join("plan.json");
    soon("the controller has a plan", async || plan.exists()).await;
    let plan: Value = serde_json::from_slice(&fs::read(plan).unwrap()).unwrap();
    assert_eq!((plan["originalPid"].as_u64(), plan["dataDir"].as_str()), (Some(core.pid().into()), Some(&*at("data"))));
    assert_eq!((&plan["version"], &plan["previousVersion"]), (&json!(NEW), &json!(THIS)));
    let errand = root.join(format!(".boite-update-{}", plan["id"].as_str().unwrap()));
    assert!(errand.join("plan.json").exists() && !errand.join("admitted").exists());
    core.call::<api::update::Cancel>(api::Empty {}).await;
    soon("it is called off", async || errand.join("cancelled").exists()).await;

    // What another channel has is not what its owner said yes to.
    fs::remove_file(root.join("plan.json")).unwrap();
    fs::write(root.join("config.json"), r#"{"channel":"stable"}"#).unwrap();
    fs::write(root.join("next"), "3.2.0").unwrap();
    install(&core, NEW).await;
    soon("there is another plan", async || root.join("plan.json").exists()).await;
    let plan: Value = serde_json::from_slice(&fs::read(root.join("plan.json")).unwrap()).unwrap();
    assert_eq!(plan["version"], NEW);
    let errand = root.join(format!(".boite-update-{}", plan["id"].as_str().unwrap()));
    fs::write(errand.join("ready"), "").unwrap();
    until(&mut core, Phase::Installing).await;
    core.wait().await;
    assert_eq!(fs::read_to_string(errand.join("admitted")).unwrap(), plan["id"].as_str().unwrap());
    assert!(!errand.join("cancelled").exists());
}
