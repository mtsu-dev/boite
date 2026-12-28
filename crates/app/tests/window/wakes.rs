//! What wakes a mochi from outside, as a person sets it.

use super::{Core, Window};
use api::{
    mails::Access,
    mcp::Standing,
    mochis::Get,
    triggers::{Outcome, Source, Trigger},
};
use app::App;
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    thread,
    time::Duration,
};

const CLIENT: [&str; 2] = ["123456789012-abcdefgh12345678.apps.googleusercontent.com", "GOCSPX-of-a-made-up-client"];

impl Core {
    fn triggers(&self) -> Vec<Trigger> {
        self.call::<Get>(json!({})).triggers
    }

    /// What a service outside is told when it calls a webhook with this secret.
    fn rings(&self, trigger: &Trigger, secret: &str) -> String {
        let path = trigger.webhook_path.as_ref().unwrap();
        let bearer = format!("Authorization: Bearer {secret}\r\n");
        said(&self.address, &format!("POST {path}"), &bearer, "deployed")
    }
}

/// The first line of the answer.
fn said(address: &str, what: &str, more: &str, body: &str) -> String {
    let mut stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let head = format!("{what} HTTP/1.1\r\nHost: {address}\r\n{more}Content-Length: {}\r\n\r\n{body}", body.len());
    stream.write_all(head.as_bytes()).unwrap();
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).unwrap();
    line
}

/// The secret on the page, which is the only text of this shape there.
fn secret(window: &Window) -> Option<String> {
    let is_one = |text: &String| text.len() == 64 && text.bytes().all(|sign| sign.is_ascii_hexdigit());
    window.harness.query_all_by_role(Role::Label).find_map(|node| node.accesskit_node().value().filter(is_one))
}

/// Whether some file of the core has this in it, but for the one that keeps what is secret.
fn told(folder: &Path, text: &str) -> bool {
    fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).any(|path| {
        if path.is_dir() {
            return told(&path, text);
        }
        path.extension().is_some_and(|end| end == "log")
            && String::from_utf8_lossy(&fs::read(path).unwrap()).contains(text)
    })
}

impl Window<'_> {
    #[track_caller]
    pub fn picks(&mut self, role: Role, name: &str) {
        self.until(name, |window| window.query_by_role_and_label(role, name).is_some());
        self.harness.get_by_role_and_label(role, name).scroll_to_me();
        self.harness.run_steps(30);
        self.hit(name, |window| window.query_by_role_and_label(role, name).map(|found| found.rect()));
    }

    fn sets_up(&mut self) {
        self.press("Olive, Done");
        self.press("Olive's settings");
    }

    /// Opens a trigger, or a new one. The mochi has a name of its own on this page: that of the trigger is the last.
    fn drafts(&mut self, does: &str) {
        self.reach(does);
        self.see("Event source");
    }

    /// Chooses what wakes it. Beside the desk of the mochi, the form has no room for all of them on one line.
    fn listens_to(&mut self, source: &str) {
        self.reach("Event source: Webhook");
        self.take(Role::CheckBox, source);
    }

    /// Presses the button of the mailbox, once it can be. Its server has the same further down, among the connectors.
    fn first(&mut self, name: &str) {
        let first = |window: &Harness<App>| {
            let found = window.query_all_by_role_and_label(Role::Button, name).next();
            found.filter(|found| !found.accesskit_node().is_disabled()).map(|found| found.rect())
        };
        self.until(name, |window| first(window).is_some());
        self.harness.query_all_by_role_and_label(Role::Button, name).next().unwrap().scroll_to_me();
        self.harness.run_steps(30);
        self.hit(name, first);
    }
}

#[test]
fn the_secret_of_a_webhook_is_shown_once_and_opens_it() {
    let Some(core) = Core::paced("wakes-webhook", 0) else { return };
    core.mochi("Olive", None);
    let mut window = core.window();
    window.sets_up();
    window.drafts("Add trigger");
    window.fill("Name", "Deploys");
    // What is written is not lost by Escape: it asks first, and Cancel goes back to it.
    let asks = |window: &Window| window.harness.query_by_label_contains("Discard this trigger?").is_some();
    // The first one may only leave the field.
    for _ in 0..2 {
        if !asks(&window) {
            window.key(Modifiers::NONE, Key::Escape);
            window.harness.run_steps(2);
        }
    }
    assert!(asks(&window));
    window.click("Cancel");
    window.fill("What should the mochi do?", "/say Deployed.");
    window.reach("Save");
    window.see("Copy this secret now.");
    let first = secret(&window).expect("the secret of the new webhook");
    let made = core.triggers().remove(0);
    assert!(made.own.name == "Deploys" && made.has_secret);
    assert!(core.rings(&made, &first).contains("202"));
    window.see("Mochi woken");
    window.reach("Hide secret");
    window.gone("Hide secret");
    assert_eq!(secret(&window), None);
    // Another one, at the second press. The one before opens nothing.
    window.reach("Rotate secret");
    window.see("The old secret stops working immediately.");
    window.reach("Confirm: Rotate secret");
    window.see("Hide secret");
    let second = secret(&window).expect("the other secret");
    assert_ne!(first, second);
    assert!(core.rings(&made, &first).contains("401"));
    // It is nowhere once the page was left, nor in what the core writes down.
    window.click("Back to the conversation");
    window.press("Olive's settings");
    window.reach("Rotate secret");
    assert_eq!(secret(&window), None);
    assert!([&first, &second].iter().all(|secret| !told(&core.folder, secret)));
    window.picks(Role::Switch, "Enable or disable Deploys");
    window.until("the trigger off", |_| !core.triggers()[0].own.enabled);
    window.reach("Remove");
    window.reach("Confirm: Remove");
    window.see("No event triggers yet.");
    assert!(core.triggers().is_empty());
}

#[test]
fn a_file_that_changes_wakes_a_mochi() {
    let Some(core) = Core::paced("wakes-file", 0) else { return };
    core.conversation("The kitchen", "/say Painted.");
    core.mochi("Olive", None);
    let mut window = core.window();
    window.sets_up();
    window.drafts("Add trigger");
    window.listens_to("Project files");
    window.fill("Name", "Notes");
    window.fill("What should the mochi do?", "/say Read.");
    window.fill("Paths or globs, separated by commas", "notes/*.{md,txt}, README.md");
    window.fill("Group changes for (ms)", "5");
    // The core takes no less than 50: until then it cannot be saved.
    window.reach("Save");
    window.fill("Group changes for (ms)", "50");
    assert!(core.triggers().is_empty());
    window.reach("Save");
    window.until("the trigger", |_| !core.triggers().is_empty());
    let Source::File { patterns, debounce_ms: 50, .. } = &core.triggers()[0].own.source else { panic!("no file") };
    assert_eq!(patterns, &["notes/*.{md,txt}", "README.md"]);
    window.see("Project files · site");
    // The folder is watched a moment after the trigger is there.
    window.until("its wake", |_| {
        fs::write(core.folder.join("site/README.md"), api::Time::now().0.to_string()).unwrap();
        core.triggers()[0].last_outcome == Some(Outcome::Fired)
    });
    window.see("Mochi woken");
    // One that changed elsewhere says so in its form, which keeps what is written.
    window.drafts("Edit");
    window.fill("Name", "Papers");
    let now = core.triggers().remove(0);
    let mut value = json!(now.own);
    value["cooldownSeconds"] = json!(120);
    core.call::<api::triggers::Save>(json!({ "id": now.id, "expectedRevision": now.revision, "value": value }));
    window.see("This trigger changed elsewhere.");
    window.reach("Discard");
    window.reach("Confirm: Discard");
    window.see("Notes");
}

/// Google, played on this machine: one signs in there, and its mailbox is empty.
fn google() -> String {
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = door.local_addr().unwrap().to_string();
    thread::spawn(move || door.incoming().for_each(|stream| drop(answer(stream.unwrap()))));
    address
}

fn answer(stream: TcpStream) -> std::io::Result<()> {
    let mut read = BufReader::new(stream);
    let (mut head, mut line) = (String::new(), String::new());
    while read.read_line(&mut line)? > 2 {
        head.push_str(&std::mem::take(&mut line));
    }
    let after = |name: &str| {
        let line = head.lines().find(|line| line.to_lowercase().starts_with(name))?;
        Some(line[name.len()..].trim().to_string())
    };
    let mut body = vec![0; after("content-length:").and_then(|long| long.parse().ok()).unwrap_or(0)];
    read.read_exact(&mut body)?;
    let asked: Value = serde_json::from_slice(&body).unwrap_or_default();
    let place = format!("{}{}", after("host:").unwrap_or_default(), head.split(' ').nth(1).unwrap_or_default());
    let result = |said: Value| (200, json!({ "jsonrpc": "2.0", "id": asked["id"], "result": said }));
    let (status, said) = match &*place {
        "gmailmcp.googleapis.com/about" => (
            200,
            json!({ "resource": "https://gmailmcp.googleapis.com/mcp/v1",
                "authorization_servers": ["https://accounts.google.com"] }),
        ),
        "accounts.google.com/.well-known/openid-configuration" => (
            200,
            json!({ "issuer": "https://accounts.google.com", "authorization_endpoint": "https://accounts.google.com/in",
                "token_endpoint": "https://oauth2.googleapis.com/token", "code_challenge_methods_supported": ["S256"] }),
        ),
        "oauth2.googleapis.com/token" => {
            (200, json!({ "access_token": "access", "refresh_token": "renew", "expires_in": 3600 }))
        }
        "gmailmcp.googleapis.com/mcp/v1" if after("authorization:").is_none() => (401, json!({})),
        "gmailmcp.googleapis.com/mcp/v1" => match asked["method"].as_str() {
            Some("initialize") => result(json!({ "protocolVersion": "2025-06-18", "capabilities": { "tools": {} } })),
            Some("tools/call") => result(json!({ "structuredContent": { "threads": [] } })),
            _ => (202, json!({})),
        },
        _ => (404, json!({})),
    };
    let said = said.to_string();
    let about = "WWW-Authenticate: Bearer resource_metadata=\"https://gmailmcp.googleapis.com/about\"\r\n";
    let about = if status == 401 { about } else { "" };
    let head = format!("HTTP/1.1 {status} Said\r\nContent-Type: application/json\r\nConnection: close\r\n{about}");
    write!(read.into_inner(), "{head}Content-Length: {}\r\n\r\n{said}", said.len())
}

#[test]
fn a_person_connects_the_mailbox_of_a_mochi_with_a_client_of_their_own() {
    let put = |_: &Path| vec![("BOITE_WEB", google())];
    let Some(core) = Core::among("wakes-mail", 0, put) else { return };
    core.mochi("Olive", None);
    let mut window = core.window();
    window.sets_up();
    window.drafts("Add trigger");
    window.listens_to("Mail");
    window.fill("Name", "Letters");
    window.fill("What should the mochi do?", "/say Read.");
    window.see("Connect the mailbox first: Save waits for it.");
    window.first("Connect");
    // Boite has no client for Google: the core says so, and the form asks for it.
    window.see("Paste the Web application client");
    window.see("Authorized redirect URI to add to the client");
    // Its server asks for them too, further down among the connectors.
    window.fill_at("Client ID", "mine", 0);
    window.fill_at("Client secret", CLIENT[1], 0);
    window.first("Connect");
    window.see("Enter the client ID Google shows");
    window.fill_at("Client ID", CLIENT[0], 0);
    window.first("Connect");
    window.see("Finish on Google's page, in your browser.");
    let server = core.call::<Get>(json!({})).mailboxes.remove(0).server_id;
    // The person signs in there, and their browser comes back to Boite.
    // The core reads where that is first.
    let page = (0..30).find_map(|_| {
        let page = core.call::<Standing>(json!({ "id": server })).url;
        if page.is_none() {
            window.wait();
        }
        page
    });
    let page = page.expect("the page of Google");
    let field = |name: &str| {
        let after = page.split_once(&format!("{name}=")).unwrap().1;
        after.split('&').next().unwrap().replace("%3A", ":").replace("%2F", "/")
    };
    let back = field("redirect_uri");
    let (host, path) = back.trim_start_matches("http://").split_once('/').unwrap();
    let back =
        said(&host.replace("localhost", "127.0.0.1"), &format!("GET /{path}?code=c&state={}", field("state")), "", "");
    assert!(back.contains("200"), "{back}");
    window.see("Gmail, read-only");
    window.reach("Save");
    window.see("Mail · Gmail, read-only");
    assert!(matches!(core.triggers()[0].own.source, Source::Mail { .. }));
    assert!(!told(&core.folder, CLIENT[1]));
    // It is read no more, and the line of the trigger says so and can sign in again.
    window.drafts("Edit");
    window.first("Disconnect");
    window.see("Its Mail triggers stop waking the mochi");
    window.reach("Confirm: Disconnect");
    window.until("a mailbox nobody reads", |_| core.call::<Get>(json!({})).mailboxes[0].status == Access::Waiting);
    window.reach("Cancel");
    window.see("Mailbox not connected: no mail wakes the mochi.");
    window.first("Connect");
    // Its server is still signed in: that is all it takes, with no other page of Google.
    window.see("Mail · Gmail, read-only");
    assert!(core.call::<Get>(json!({})).mailboxes[0].status == Access::Connected);
    assert!(core.call::<Standing>(json!({ "id": server })).url.is_none());
}
