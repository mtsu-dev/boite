//! A window that starts beside a core of another release.

use super::{Core, Folder, program, until};
use api::questions;
use serde_json::json;
use std::{
    env, fs,
    mem::ManuallyDrop,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// The same program, of a release before this one.
fn older(folder: &Path) -> Option<PathBuf> {
    let own = program()?;
    fs::create_dir(folder).unwrap();
    let copy = folder.join(own.file_name().unwrap());
    fs::copy(&own, &copy).unwrap();
    fs::write(folder.join("server-release.json"), r#"{"version":"0.0.1"}"#).unwrap();
    Some(copy)
}

#[test]
fn a_window_that_starts_ends_no_agent_at_work() {
    let old = env::temp_dir().join(format!("boite-desk-at-work-{}", std::process::id()));
    let Some(program) = older(&old) else { return };
    let core = Core::of(&program, "at-work", 0, |_| Vec::new());
    let asks = core.conversation("At work", "/ask Which one?");
    let waits = || core.does::<questions::List>(json!({})).iter().any(|asked| asked.thread_id == asks);
    until("the question of its agent", waits);
    // The core ends this folder.
    let folder = ManuallyDrop::new(Folder(core.folder.clone()));
    let before = folder.record().unwrap();
    assert_eq!(before["version"], "0.0.1");
    assert_eq!(folder.start("joins").next(), "joined");
    assert_eq!(folder.record().unwrap()["pid"], before["pid"]);
    assert!(waits(), "its agent still asks");
    drop(core);
    let _ = fs::remove_dir_all(old);
}

#[test]
fn a_core_of_another_release_gives_its_place() {
    let folder = Folder::new("older");
    let Some(copy) = older(&folder.0.join("old")) else { return };
    let mut command = Command::new(copy);
    command.args(["core", "--data-dir"]).arg(folder.data()).env("BOITE_HOST_AGENTS", "0");
    command.env("BOITE_WEB", "127.0.0.1:9").env("HOME", &folder.0);
    let mut old = command.env("USERPROFILE", &folder.0).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    until("the old core answers", || folder.is_served());
    let before = folder.record().unwrap();
    assert_eq!(before["version"], "0.0.1");
    assert_eq!(folder.start("stay").next(), "window");
    assert_eq!(folder.record().unwrap()["pid"], before["pid"], "it stays where nobody has another");
    assert_eq!(folder.start("replace").next(), "window");
    let after = folder.record().unwrap();
    assert_ne!(after["pid"], before["pid"]);
    assert_eq!(after["token"], before["token"], "its clients come back by themselves");
    old.wait().unwrap();
}
