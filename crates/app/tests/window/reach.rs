//! What reaches this machine and what it reaches: phones, conversations of elsewhere, windows and the keys that
//! go from one region of the window to the next.

use super::{Core, Window};
use api::{Empty, accounts, group};
use app::App;
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use serde_json::{Value, json};
use std::{fs, path::Path};
#[cfg(unix)]
use {
    api::{
        PROTOCOL,
        core::{Hello, Named},
        devices,
    },
    client::Client,
    egui::OutputCommand,
};

/// Tailscale on a machine that is signed in: nothing is served until a person allows it, on a page of theirs.
#[cfg(unix)]
const TAILSCALE: &str = r#"#!/bin/sh
case "$*" in
"status --json") echo '{"BackendState":"Running","Self":{"DNSName":"box.tail0.ts.net."},"CertDomains":["box.tail0.ts.net"]}' ;;
"serve status --json") cat "$0.json" 2>/dev/null ;;
"serve --bg --https=443 http://127.0.0.1:"*)
  [ -e "$0.allowed" ] || { echo 'Visit https://login.tailscale.com/f/serve?node=n1' >&2; exit 1; }
  echo '{"Web":{"box.tail0.ts.net:443":{"Handlers":{"/":{"Proxy":"'"$4"'"}}}}}' > "$0.json" ;;
"serve --https=443 off") echo '{}' > "$0.json" ;;
*) exit 2 ;;
esac
"#;

#[cfg(unix)]
fn tailscale(folder: &Path) -> Vec<(&'static str, String)> {
    use std::os::unix::fs::PermissionsExt;
    let program = folder.join("tailscale");
    fs::write(&program, TAILSCALE).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(folder.join("tailscale.json"), "{}").unwrap();
    vec![("BOITE_TAILSCALE_CLI", program.display().to_string())]
}

/// A client that comes in with a link, under this name.
#[cfg(unix)]
pub(super) fn hello(name: &str, link: &str) -> Hello {
    let grant = link.split_once("grant=").unwrap().1.split(['&', '#']).next().unwrap();
    let client = Named { name: name.into(), version: "1".into(), device: None };
    let nonce = Some("a nonce of its own".into());
    Hello {
        token: None,
        grant: Some(grant.into()),
        nonce,
        device: None,
        ticket: None,
        protocol_version: PROTOCOL,
        client,
        accepts: Vec::new(),
    }
}

impl Core {
    #[cfg(unix)]
    fn public_url(&self) -> Option<String> {
        self.settings().public_url.map(|url| url.0)
    }

    #[cfg(unix)]
    fn devices(&self) -> Vec<devices::Session> {
        self.runtime.block_on(self.client.call::<devices::List>(&Empty {})).unwrap()
    }
}

impl Window<'_> {
    /// Opens what can be done with a project, by the keyboard: the list can still move under a pointer as it comes in.
    fn manage(&mut self, project: &str) {
        self.until(project, |window| window.query_by_role_and_label(Role::Button, project).is_some());
        self.harness.get_by_role_and_label(Role::Button, project).focus();
        self.harness.run_steps(2);
        self.until("the keyboard on it", |window| window.get_by_role_and_label(Role::Button, project).is_focused());
        self.key(Modifiers::SHIFT, Key::F10);
        self.click("Manage project");
    }

    /// What a button copies.
    #[cfg(unix)]
    pub(super) fn copies(&mut self, name: &str) -> String {
        self.until(name, |window| window.query_by_role_and_label(Role::Button, name).is_some());
        self.harness.get_by_role_and_label(Role::Button, name).scroll_to_me();
        self.harness.run_steps(30);
        self.harness.get_by_role_and_label(Role::Button, name).click();
        for _ in 0..4 {
            self.harness.step();
            let commands = &self.harness.output().platform_output.commands;
            if let Some(OutputCommand::CopyText(text)) =
                commands.iter().find(|it| matches!(it, OutputCommand::CopyText(_)))
            {
                return text.clone();
            }
        }
        panic!("{name} copied nothing");
    }

    fn opens(&mut self, page: &str) {
        self.page(page);
    }
}

/// Not on Windows, whose firewall asks an administrator.
#[cfg(unix)]
#[test]
fn a_phone_is_paired_shown_and_sent_away() {
    let Some(core) = Core::start("phone") else { return };
    let mut window = core.window();
    window.opens("Machines and updates");
    window.reach("Add a device");
    let code = "The link that adds a device, as a QR code";
    let shown = |window: &Harness<App>| window.query_by_role_and_label(Role::Image, code).is_some();
    let near = "This link only works on this computer";
    let is_near = |window: &Harness<App>| window.query_all_by_label_contains(near).next().is_some();
    window.until("a link", |window| shown(window) || is_near(window));
    // A group listens at the private addresses of a machine. One that has none shows no code until the person opens it.
    if is_near(&window.harness) {
        assert!(!shown(&window.harness));
        window.reach("Make it reachable on the local network");
        window.until("the code", shown);
        assert!(core.settings().listen_on_lan);
    } else {
        window.see("Reachable on this network at");
    }
    window.see("Scan with your phone");
    let link = window.copies("Copy link");
    let there = link.split("/?").next().unwrap();
    assert!(!there.contains("127.0.0.1"), "{there}");
    // It lets a device in for as long as nobody ended it, so it is there again after another page.
    window.page("System");
    window.until("the end of the code", |window| !shown(window));
    window.click("Machines and updates");
    window.until("the code again", shown);
    assert_eq!(window.copies("Copy link"), link);

    let (_, _, mut events) = core.runtime.block_on(Client::open(there, &hello("My phone", &link))).unwrap();
    // The link is for one device: the code goes with it.
    window.see("My phone");
    window.see("Conversations, without settings or terminals");
    window.see("Last online");
    window.until("the end of the code", |window| !shown(window));
    window.gone("Copy link");
    assert_eq!(core.devices().len(), 1);
    window.reach("Remove from the group");
    assert_eq!(core.devices().len(), 1, "it asks first");
    window.reach("Confirm: Remove from the group");
    window.gone("My phone");
    core.runtime.block_on(async { while events.next().await.is_some() {} });
    assert!(core.runtime.block_on(Client::open(there, &hello("My phone", &link))).is_err());
}

#[cfg(unix)]
#[test]
fn a_machine_says_how_it_is_reached_and_why_not() {
    let Some(core) = Core::among("reach", 15, tailscale) else { return };
    let mut window = core.window();
    window.opens("System");
    window.see("Ready: this core can be served at https://box.tail0.ts.net.");
    window.reach("Enable HTTPS via Tailscale");
    window.see("Your tailnet has not allowed Serve yet.");
    window.see("Allow Serve");
    fs::write(core.folder.join("tailscale.allowed"), "").unwrap();
    window.reach("Enable HTTPS via Tailscale");
    window.see("This core is served at https://box.tail0.ts.net.");
    assert_eq!(core.public_url().as_deref(), Some("https://box.tail0.ts.net"));
    window.gone("Allow Serve");
    window.reach("Disable");
    window.reach("Confirm: Disable");
    window.see("Ready: this core can be served");
    // An address that is not one stays out, and the core says why.
    window.fill("Public HTTPS address", "http://box.example");
    window.see("expected an https address");
    assert_eq!(core.public_url(), None);
    window.fill("Public HTTPS address", "https://box.example");
    window.until("the address", |_| core.public_url().as_deref() == Some("https://box.example"));
}

#[test]
fn a_machine_joins_another_with_its_link_and_the_enter_key() {
    let Some(core) = Core::start("joins") else { return };
    let Some(other) = Core::start("joins-other") else { return };
    let link = other.runtime.block_on(other.client.call::<group::AddDevice>(&Empty {})).unwrap().url;
    let mut window = core.window();
    window.opens("Machines and updates");
    let name = "Link from another machine";
    window.until(name, |window| window.query_by_role_and_label(Role::PasswordInput, name).is_some());
    window.harness.get_by_role_and_label(Role::PasswordInput, name).focus();
    window.harness.run_steps(2);
    window.harness.get_by_role_and_label(Role::PasswordInput, name).type_text(&link);
    window.harness.run_steps(2);
    window.key(Modifiers::NONE, Key::Enter);
    window.until("both machines", |window| window.query_all_by_label_contains("Machine name: ").count() == 2);
}

/// What an organization keeps from everybody is not offered, and says who decided it.
#[cfg(unix)]
#[test]
fn a_locked_network_is_not_offered() {
    use super::hands::is_greyed;
    let put = |folder: &Path| {
        let policy = folder.join("policy.json");
        fs::write(&policy, r#"{ "network": { "lan": false, "tailscaleServe": false } }"#).unwrap();
        let mut all = tailscale(folder);
        all.push(("BOITE_POLICY_FILE", policy.display().to_string()));
        all
    };
    let Some(core) = Core::among("locked", 15, put) else { return };
    let mut window = core.window();
    window.opens("System");
    window.until("HTTPS, held", |window| is_greyed(window, "Enable HTTPS via Tailscale"));
    window.click("Machines and updates");
    window.reach("Add a device");
    let near = "This link only works on this computer";
    let is_near = |window: &Harness<App>| window.query_all_by_label_contains(near).next().is_some();
    let code = "The link that adds a device, as a QR code";
    window.until("a link", |window| is_near(window) || window.query_by_role_and_label(Role::Image, code).is_some());
    if is_near(&window.harness) {
        window.until("the network, held", |window| is_greyed(window, "Make it reachable on the local network"));
        return;
    }
    // A machine that has a Tailscale of its own is still reached by it, and by nothing else.
    let group = core.runtime.block_on(core.client.call::<group::Get>(&Empty {})).unwrap().unwrap();
    let own = group.cores.into_iter().find(|one| one.core_id == group.own).unwrap();
    let is_tailnet = |address: &String| ["//100.", ".ts.net", "//127."].iter().any(|part| address.contains(part));
    assert!(own.addresses.iter().all(is_tailnet), "{:?}", own.addresses);
}

/// A machine whose Tailscale does not let this account ask says so once, with the way out.
#[cfg(unix)]
#[test]
fn a_tailscale_that_keeps_boite_out_says_one_thing() {
    let core = Core::among("tailscale-out", 15, |folder: &Path| {
        let all = tailscale(folder);
        fs::write(folder.join("tailscale"), "#!/bin/sh\necho 'access denied: not an operator' >&2\nexit 1\n").unwrap();
        all
    });
    let Some(core) = core else { return };
    let mut window = core.window();
    window.opens("System");
    window.see("sudo tailscale set --operator=$USER");
    assert!(window.harness.query_all_by_label_contains("did not answer as expected").next().is_none());
}

#[test]
fn a_person_names_a_machine_and_gives_it_a_role() {
    let Some(core) = Core::start("roles") else { return };
    let Some(other) = Core::start("roles-other") else { return };
    let link = other.runtime.block_on(other.client.call::<group::AddDevice>(&Empty {})).unwrap().url;
    core.runtime.block_on(core.client.call::<group::Join>(&group::JoinParams { invite: link })).unwrap();
    let group = || core.runtime.block_on(core.client.call::<group::Get>(&Empty {})).unwrap().unwrap();
    let (own, of) = (group().own, |id: &str| group().cores.into_iter().find(|one| one.core_id == id).unwrap().name);
    let name = of(&own);
    let mut window = core.window();
    window.opens("Machines and updates");
    window.until("both machines", |window| window.query_all_by_label_contains("Machine name: ").count() == 2);
    // The names of machines can be long, and those of two in a test are the same.
    for (nth, name) in ["The attic", "The cellar"].into_iter().enumerate() {
        let field = |window: &Harness<App>, act: fn(egui_kittest::Node)| {
            act(window.get_all_by_label_contains("Machine name: ").nth(nth).unwrap());
        };
        field(&window.harness, |field| field.scroll_to_me());
        window.harness.run_steps(30);
        field(&window.harness, |field| field.focus());
        window.harness.run_steps(2);
        window.harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
        window.harness.get_all_by_label_contains("Machine name: ").nth(nth).unwrap().type_text(name);
        window.harness.run_steps(2);
        window.key(Modifiers::NONE, Key::Tab);
    }
    window.press("Machine icon: The attic");
    window.click("NAS");
    let kept = || fs::read_to_string(core.folder.join("data/window.json")).unwrap_or_default();
    window.until("what is kept", |_| kept().contains("The attic") && kept().contains("nas"));
    assert_eq!(of(&own), name, "only this window calls it so");
    // This computer is the first line, whatever the order of the core.
    let homes: [fn(group::Group) -> Option<String>; 2] = [|group| group.settings_home, |group| group.bots_home];
    for (nth, home) in homes.into_iter().enumerate() {
        let named = |window: &Harness<App>| window.query_all_by_role_and_label(Role::RadioButton, "The attic").count();
        window.until("both roles", |window| named(window) == 2);
        window.harness.get_all_by_role_and_label(Role::RadioButton, "The attic").nth(nth).unwrap().scroll_to_me();
        window.harness.run_steps(30);
        window.hit("the role", |window| {
            window.query_all_by_role_and_label(Role::RadioButton, "The attic").nth(nth).map(|role| role.rect())
        });
        window.until("who has the role", |_| home(group()).as_deref() == Some(&*own));
    }
}

/// The window asks this of each project, which it does not know yet when it opens on the page.
#[test]
fn a_window_that_opens_on_the_machines_says_what_agents_may_see() {
    let Some(core) = Core::start("seen-first") else { return };
    core.rests(core.conversation("The first one", "Something said here"));
    let kept = core.folder.join("data/window.json");
    let mut left: Value = serde_json::from_slice(&fs::read(&kept).unwrap()).unwrap();
    left["last"] = json!({ "machine": null, "on": { "settings": "machines" } });
    fs::write(&kept, left.to_string()).unwrap();
    let mut window = core.window();
    window.see("Windows that agents may see");
    window.see("No app is allowed yet.");
}

#[test]
fn a_person_hides_a_program_from_every_agent() {
    let Some(core) = Core::start("hidden") else { return };
    core.rests(core.conversation("The first one", "Something said here"));
    let mut window = core.window();
    window.manage("site");
    window.click("Windows that agents may see");
    window.see("No app is allowed yet.");
    window.fill("Search settings", "never see");
    window.click("Windows that agents never see");
    let names = || core.settings().window_capture_exclusions.0.into_iter().map(|one| one.0).collect::<Vec<_>>();
    window.fill("Executable name or path", "notes");
    window.until("the name", |_| names() == ["notes"]);
    window.see("Stop excluding notes");
    // One more before the core said a word of the last: neither is lost.
    window.fill("Executable name or path", "mail");
    window.fill("Executable name or path", "chat");
    window.until("both", |_| names() == ["notes", "mail", "chat"]);
    for name in ["mail", "chat"] {
        window.reach(&format!("Stop excluding {name}"));
    }
    window.until("the first alone", |_| names() == ["notes"]);
    // It is there already, however it is written.
    window.fill("Executable name or path", "Notes");
    window.see("notes is already on the list.");
    assert_eq!(names(), ["notes"]);
    window.reach("Stop excluding notes");
    window.gone("Stop excluding notes");
    window.until("no name", |_| names().is_empty());
}

#[test]
fn a_person_adds_a_program_with_the_button_beside_its_field() {
    let Some(core) = Core::start("hidden-button") else { return };
    let mut window = core.window();
    window.opens("Machines and updates");
    let name = "Executable name or path";
    window.until(name, |window| window.query_by_role_and_label(Role::TextInput, name).is_some());
    window.harness.get_by_role_and_label(Role::TextInput, name).focus();
    window.harness.run_steps(2);
    window.harness.get_by_role_and_label(Role::TextInput, name).type_text("notes");
    window.harness.run_steps(2);
    window.reach("Add");
    window.see("Stop excluding notes");
    let names = || core.settings().window_capture_exclusions.0.into_iter().map(|one| one.0).collect::<Vec<_>>();
    window.until("the name", |_| names() == ["notes"]);
}

/// A machine that is in no group has its name, its sign and how it stands, as one of a group.
#[test]
fn a_machine_alone_is_called_as_a_person_wants() {
    let Some(core) = Core::among("alone", 0, |_| vec![("BOITE_MACHINE_NAME", "Shed".into())]) else { return };
    let mut window = core.window();
    window.opens("Machines and updates");
    window.see("(you)");
    window.see("Connected");
    window.fill("Machine name: Shed", "The attic");
    window.press("Machine icon: The attic");
    window.click("NAS");
    let kept = || fs::read_to_string(core.folder.join("data/window.json")).unwrap_or_default();
    window.until("what is kept", |_| kept().contains("The attic") && kept().contains("nas"));
}

/// A session of Claude Code, as it keeps it.
fn transcript(cwd: &str, title: &str) -> String {
    let at = |second: u32| format!("2026-09-10T08:00:0{second}.000Z");
    let said =
        json!({ "id": "m1", "model": "claude-sonnet-5", "content": [{ "type": "text", "text": "There are many." }] });
    let lines = [
        json!({ "type": "user", "cwd": cwd, "timestamp": at(1), "message": { "content": "Count the files" } }),
        json!({ "type": "assistant", "timestamp": at(2), "message": said }),
        json!({ "type": "ai-title", "aiTitle": title }),
    ];
    lines.map(|line| format!("{line}\n")).concat()
}

#[test]
fn a_person_brings_in_a_session_from_elsewhere() {
    let Some(core) = Core::start("imports") else { return };
    core.rests(core.conversation("The first one", "Something said here"));
    let account = serde_json::from_value(json!({ "providerId": "claude", "label": "Mine" })).unwrap();
    let account = core.runtime.block_on(core.client.call::<accounts::Add>(&account)).unwrap();
    let cwd = core.folder.join("site").display().to_string();
    let name = cwd.replace(|letter: char| !letter.is_ascii_alphanumeric(), "-");
    let sessions = Path::new(&account.isolation_dir.unwrap()).join("projects").join(name);
    fs::create_dir_all(&sessions).unwrap();
    for (file, title) in [("c-1", "Folder listing"), ("c-2", "Gone meanwhile")] {
        fs::write(sessions.join(format!("{file}.jsonl")), transcript(&cwd, title)).unwrap();
    }
    let mut window = core.window();
    window.manage("site");
    window.see("Move project up");
    assert!(window.harness.query_by_label("Import a session").is_none(), "it is tried by who asked for it");
    window.key(Modifiers::NONE, Key::Escape);
    window.switch("Session import");
    window.manage("site");
    window.click("Import a session");
    window.see("Import a session into site");
    window.see("Gone meanwhile");
    // The dialog finds its place again once its lines are there, and a click goes to a place.
    window.harness.step();
    window.harness.step();
    let holds = |window: &Harness<App>, title: &str| window.get_by_role_and_label(Role::Button, title).is_focused();
    let titles = ["Folder listing", "Gone meanwhile"];
    window.until("a line with the keyboard", |window| titles.iter().any(|title| holds(window, title)));
    let second = titles.into_iter().find(|title| !holds(&window.harness, title)).unwrap();
    window.key(Modifiers::NONE, Key::ArrowDown);
    window.until("the second one", |window| holds(window, second));
    // One that went since the list was made: the dialog says why, and stays for another.
    fs::remove_file(sessions.join("c-2.jsonl")).unwrap();
    window.click("Gone meanwhile");
    window.see("c-2");
    window.click("Folder listing");
    window.gone("Import a session into site");
    window.see("There are many.");
    assert!(core.threads().iter().any(|thread| thread.title == "Folder listing"));
    window.manage("site");
    window.click("Import a session");
    window.until("the one that came in, which cannot come again", |window| {
        window.query_all_by_role_and_label(Role::Button, "Folder listing").any(|row| row.accesskit_node().is_disabled())
    });
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Import a session into site");
}
