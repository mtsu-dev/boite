//! What a person may lend by a way that others can read.

use super::Core;
use api::{mochis::Get, remote, triggers};
use app::App;
use egui::{Event, Key, Modifiers, accesskit::Role};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead, BufReader, Write},
    net::{Shutdown, TcpListener, TcpStream},
    thread,
};

impl Core {
    /// Has the windows that open from here on come by this name, as those of another machine do.
    fn is_called(&self, name: &'static str) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let path = self.folder.join("data/core.json");
        let mut record: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        record["port"] = json!(listener.local_addr().unwrap().port());
        fs::write(&path, record.to_string()).unwrap();
        let core = self.address.clone();
        thread::spawn(move || {
            for window in listener.incoming().flatten() {
                let core = core.clone();
                thread::spawn(move || pass(window, &core, name));
            }
        });
    }
}

/// Passes on what the two say to each other. Only the connection asks by this name: whether the core is well is told to
/// this machine alone.
fn pass(mut window: TcpStream, core: &str, name: &str) -> io::Result<()> {
    let mut core = TcpStream::connect(core)?;
    let (mut asks, mut line) = (BufReader::new(window.try_clone()?), String::new());
    let mut is_theirs = false;
    while asks.read_line(&mut line)? > 2 {
        is_theirs |= line.starts_with("GET /rpc");
        if is_theirs && line.to_lowercase().starts_with("host:") {
            line = format!("Host: {name}\r\n");
        }
        core.write_all(line.as_bytes())?;
        line.clear();
    }
    core.write_all(b"\r\n")?;
    let mut answers = core.try_clone()?;
    thread::spawn(move || {
        let _ = io::copy(&mut answers, &mut window);
        window.shutdown(Shutdown::Both)
    });
    io::copy(&mut asks, &mut core)?;
    core.shutdown(Shutdown::Both)
}

#[test]
fn what_is_answered_by_a_key_rests_where_anybody_could_read_it() {
    let Some(core) = Core::paced("plain-mochi", 0) else { return };
    let mochi = core.mochi("Olive", None);
    core.call::<api::settings::Set>(json!({ "remoteAccess": true }));
    let hosted = json!({ "agentId": mochi, "name": "Hosted", "enabled": true, "notifyUrl": null, "onReply": true });
    core.call::<remote::Save>(json!({ "value": hosted }));
    core.call::<triggers::Save>(json!({ "value": {
        "agentId": mochi, "name": "The bell", "prompt": "/say Heard.", "enabled": true, "cooldownSeconds": 60,
        "source": { "kind": "webhook" },
    } }));
    let can = |core: &Core, name: &str| {
        let mut window = core.window();
        window.press("Olive, ");
        window.press("Olive's settings");
        window.until(name, |window| window.query_by_role_and_label(Role::Button, name).is_some());
        window.wait();
        let button = window.harness.get_by_role_and_label(Role::Button, name);
        !button.accesskit_node().is_disabled()
    };
    for name in ["Rotate token", "Rotate secret"] {
        assert!(can(&core, name), "{name}");
    }
    core.is_called("boite.example");
    for name in ["Rotate token", "Rotate secret"] {
        assert!(!can(&core, name), "{name}");
    }
    let mut window = core.window();
    window.press("Olive, ");
    window.press("Olive's settings");
    let field = |window: &Harness<App>| {
        window.query_by_role_and_label(Role::TextInput, "Add remote access").map(|it| it.accesskit_node().is_disabled())
    };
    window.until("the name of a new one", |window| field(window).is_some());
    assert_eq!(field(&window.harness), Some(true));
    window.see("Credentials only travel over an encrypted connection");
    assert_eq!(core.call::<Get>(json!({})).remote_accesses.len(), 1);
}

#[test]
fn a_key_goes_in_plain_within_a_network_only_and_the_card_says_so() {
    let Some(core) = Core::paced("plain", 0) else { return };
    core.is_called("nas.local:3773");
    let mut window = core.window();
    core.conversation("Needs a key", "/run boite secret ask API_KEY --why to_call_the_weather\nThank you");
    window.click("Needs a key");
    window.see("someone on your network could read this key");
    window.harness.get_by_role(Role::PasswordInput).focus();
    window.harness.step();
    window.harness.event(Event::Paste("a value of a person".into()));
    window.harness.step();
    window.key(Modifiers::NONE, Key::Enter);
    window.see("API_KEY kept until");
    drop(window);

    // By a name of the internet nothing is asked for that could not be sent.
    core.is_called("boite.example");
    let mut window = core.window();
    core.conversation("Another key", "/run boite secret ask OTHER --why to_look\nToo bad");
    core.conversation("Pastes a key", "Hello");
    window.click("Another key");
    window.see("a key cannot be sent from here");
    assert!(window.harness.query_by_role(Role::PasswordInput).is_none(), "there is nothing to write in");
    assert!(window.harness.query_by_label_contains("Send for 1 hour").is_none());

    window.click("Pastes a key");
    window.see("Hello");
    window.until("the box", |window| window.query_by_role(Role::MultilineTextInput).is_some());
    window.harness.get_by_role(Role::MultilineTextInput).focus();
    window.harness.step();
    window.harness.event(Event::Paste(format!("Use sk-{} there", "sample".repeat(6))));
    window.harness.step();
    window.see("To protect the key, open Boite on its computer");
    let protect = window.harness.get_by_label("Protect the key");
    assert!(protect.accesskit_node().is_disabled(), "what could not be sent is not offered");
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("API key detected");

    window.click("Another key");
    window.click("Decline");
    window.see("OTHER declined");
}
