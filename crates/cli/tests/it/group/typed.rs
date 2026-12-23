//! The group and the phones of a machine that has no window, from its terminal.

use crate::{
    core::{Core, Folder},
    devices::Phone,
};
use api::{
    Empty,
    core::{Hello, Principal},
    group::Get,
};
use client::Client;
use std::{
    io::Write,
    process::{Command, Stdio},
};

/// What `boite-core` prints, or why it does not do it.
pub fn typed(folder: &Folder, words: &[&str], input: &str) -> Result<String, String> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_boite"));
    command.arg("core").args(words).env("BOITE_DATA_DIR", folder.data());
    let piped = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut ran = piped.spawn().unwrap();
    // One that wants none may be gone already.
    let _ = ran.stdin.take().unwrap().write_all(input.as_bytes());
    let ran = ran.wait_with_output().unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap().trim_end().to_string();
    if ran.status.success() { Ok(text(ran.stdout)) } else { Err(text(ran.stderr)) }
}

#[tokio::test]
async fn a_machine_without_a_window_joins_from_its_terminal() {
    let folders = [Folder::new(), Folder::new()];
    let [near, far] = [Core::start(&folders[0]).await, Core::start(&folders[1]).await];
    let [here, there] = [&folders[0], &folders[1]];
    assert_eq!(typed(here, &["group"], "").unwrap(), "this machine belongs to no group");
    let why = typed(here, &["group", "invite"], "").unwrap_err();
    assert_eq!(why, "boite-core group: This machine belongs to no group.");
    let made = typed(here, &["group", "create", "Home"], "").unwrap();
    assert!(made.starts_with("group Home, 1 machine, 0 devices\n  * "), "{made}");
    let invite = typed(here, &["group", "invite"], "").unwrap();
    // An argument is there for every program of the machine to read.
    let why = typed(there, &["group", "join", &invite], "").unwrap_err();
    assert!(why.starts_with("boite-core group: group join takes no argument"), "{why}");
    assert!(typed(there, &["group", "join"], "").unwrap_err().contains("from its standard input"));
    let joined = typed(there, &["group", "join"], &format!("{invite}\n")).unwrap();
    assert!(joined.starts_with("group Home, 2 machines, 0 devices\n") && joined.lines().count() == 3, "{joined}");
    assert_eq!(near.call::<Get>(Empty {}).await.unwrap().cores.len(), 2);
    assert_eq!(typed(there, &["group", "leave"], "").unwrap(), "this machine belongs to no group");
    let why = typed(there, &["group", "leaf"], "").unwrap_err();
    assert!(why.ends_with("group expects status, create, invite, join or leave, got leaf"), "{why}");

    for (words, role) in [(&["pair"][..], Principal::Session), (&["pair", "--owner"], Principal::Owner)] {
        let link = typed(there, words, "").unwrap();
        let grant = link.split_once("?grant=").unwrap().1.split('#').next().unwrap();
        let hello = Hello { device: None, ..Phone::new().offer(grant) };
        let (_, welcome, _) = Client::open(&far.url, &hello).await.unwrap();
        assert_eq!(welcome.principal, role);
    }
    let why = typed(&Folder::new(), &["pair"], "").unwrap_err();
    assert!(why.starts_with("boite-core pair: no core has run here: "), "{why}");
}
