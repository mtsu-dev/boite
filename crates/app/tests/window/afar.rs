//! What a person does with another machine: its settings, its updates, and a conversation that goes there.

use super::{Core, Window};
#[cfg(target_os = "linux")]
use api::{
    Refresh,
    update::{self, Channel},
};
use api::{moves, projects, settings};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use serde_json::json;
use std::{fs, path::Path, process::Command, sync::atomic::Ordering::Relaxed};

/// Two machines of a group, the second called this by the person of the first.
fn pair(name: &str, other: Core) -> Option<(Core, Core)> {
    let core = Core::paced(name, 0)?;
    core.joins(&other);
    core.calls(&other, "Attic");
    Some((core, other))
}

impl Window<'_> {
    /// Waits for the box of what was opened.
    fn has_box(&mut self) {
        self.until("the box", |window| window.query_by_role(Role::MultilineTextInput).is_some());
    }

    /// Has the conversation in view go to a machine, by what is said over its box.
    fn goes_to(&mut self, machine: &str) {
        self.click("Choose a machine");
        self.press(&format!("{machine} · "));
        self.click("Move conversation");
    }
}

#[test]
fn a_person_changes_a_setting_of_another_machine() {
    let Some(other) = Core::paced("set-other", 0) else { return };
    let Some((core, other)) = pair("set", other) else { return };
    let mut window = core.window();
    window.page("General");
    window.see("Let agents ask without stopping");
    window.press("Agent settings apply on");
    window.take(Role::CheckBox, "Attic");
    // The same page, which says whose it is.
    window.click("Agent settings apply on Attic");
    window.key(egui::Modifiers::NONE, egui::Key::Escape);
    window.until("its settings", |window| {
        window.query_by_role_and_label(Role::Switch, "Let agents ask without stopping").is_some()
    });
    window.flip("Let agents ask without stopping");
    window.wait();
    assert!(core.settings().async_questions && !other.settings().async_questions);
    // The folders of this computer are none of its own.
    window.page("Instructions and skills");
    window.see("Agent settings apply on Attic");
    window.see("Connect folder");
    assert!(window.harness.query_by_label("Browse").is_none());
    // Back on this computer, that did not change.
    window.click("Machines and updates");
    window.gone("Agent settings apply on Attic");
    window.see("(you)");
}

#[test]
fn a_machine_is_opened_and_added_again_from_the_list_of_them() {
    let Some(other) = Core::paced("roster-other", 0) else { return };
    let Some((core, other)) = pair("roster", other) else { return };
    let door = core.guarded();
    other.quiet("Cellar", 1);
    let mut window = core.window();
    window.page("Machines and updates");
    window.reach("Open machine: Attic");
    window.has_box();
    window.write("What is stored here?");
    window.see("What is stored here?");
    window.until("a conversation there", |_| other.threads().len() == 2);
    assert!(core.threads().is_empty());

    window.page("Machines and updates");
    door.is_shut.store(true, Relaxed);
    other.sends_all_away();
    // Asked again, it still says no.
    window.reach("Add again: Attic");
    window.until("its refusal", |window| window.query_by_label("Add again: Attic").is_some());
    // Once it lets this computer in it comes back, and nobody asks.
    door.is_shut.store(false, Relaxed);
    window.gone("Add again: Attic");
    window.see("Connected");
    window.until("the way in", |window| window.query_by_role_and_label(Role::Button, "Open machine: Attic").is_some());
}

#[cfg(target_os = "linux")]
impl Core {
    /// One that a service keeps, in a folder that an update can change. It finds no release.
    fn served(name: &str) -> Option<Self> {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("ui")).unwrap();
        fs::hard_link(super::program()?, root.join("boite-core")).unwrap();
        for file in ["boite", "ui/index.html"] {
            fs::write(root.join(file), "").unwrap();
        }
        let env = [("INVOCATION_ID", "1"), ("BOITE_WEB", "http://127.0.0.1:9"), ("BOITE_UPDATE_SOON", "600000")];
        let env = env.map(|(name, value)| (name, value.to_string())).to_vec();
        Some(Self::of(&root.join("boite-core"), name, 0, |_| env))
    }

    fn follows(&self) -> Channel {
        self.runtime.block_on(self.client.call::<update::Get>(&Refresh { refresh: false })).unwrap().channel
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_person_has_a_server_follow_nightly() {
    let Some(other) = Core::served("follow-other") else { return };
    let Some((core, other)) = pair("follow", other) else { return };
    let mut window = core.window();
    window.page("Machines and updates");
    window.take(Role::Tab, "Updates");
    window.see("On each machine");
    // This computer is one of them.
    window.see("(This computer)");
    // It looks as the window opens, and the choice is grey meanwhile. It cannot look for one, and says so.
    window.see("Update failed");
    window.take(Role::RadioButton, "Nightly");
    // It is asked once more, and nothing changes before.
    window.click("Stay on Release");
    window.gone("Stay on Release");
    assert_eq!(other.follows(), Channel::Stable);
    window.take(Role::RadioButton, "Nightly");
    window.click("Switch to Nightly");
    window.until("the other channel", |_| other.follows() == Channel::Nightly);
    // There is a way to look again where it says that.
    window.click("Retry");
}

/// An agent that updates itself, and has a newer release.
#[cfg(unix)]
fn solo(folder: &Path) -> Vec<(&'static str, String)> {
    use std::os::unix::fs::PermissionsExt;
    let (bin, own) = (folder.join("bin"), folder.join("data/providers"));
    for folder in [&bin, &own] {
        fs::create_dir_all(folder).unwrap();
    }
    let text = format!(
        "#!/bin/sh\ncd '{}'\ncase \"$1\" in\n--version) echo solo v$(cat now);;\n\
         check) sleep $(cat takes); printf '{{ \"latestVersion\": \"%s\" }}\\n' $(cat latest);;\n\
         update) sleep 1; cp latest now;;\n*) cd \"$OLDPWD\"; exec '{}' \"$@\";;\nesac\n",
        bin.display(),
        super::program().unwrap().display(),
    );
    for (name, is) in [("now", "1.0.0"), ("latest", "1.2.0"), ("takes", "0")] {
        fs::write(bin.join(name), is).unwrap();
    }
    fs::write(bin.join("solo"), text).unwrap();
    fs::set_permissions(bin.join("solo"), fs::Permissions::from_mode(0o755)).unwrap();
    let update = json!({ "args": ["update"], "latestArgs": ["check"] });
    let profile = json!({ "executable": [{ "kind": "path", "value": "solo" }], "update": update });
    let file = json!({
        "schemaVersion": 1, "id": "solo", "name": "Solo", "shortName": "Solo", "protocol": "echo",
        "models": [{ "id": "default", "name": "Default" }], "auth": { "kind": "none" }, "roots": ["{isolationDir}"],
        "capabilities": { "approvals": true, "hooks": false, "checkpoint": false, "images": true, "planMode": false,
            "resume": true },
        "profiles": { std::env::consts::OS: profile },
    });
    fs::write(own.join("solo.json"), file.to_string()).unwrap();
    vec![("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()))]
}

#[cfg(unix)]
#[test]
fn a_person_goes_to_what_an_update_waits_for() {
    use api::{accounts, installs, threads, turns};
    let Some(other) = Core::among("held-other", 0, solo) else { return };
    let Some((core, other)) = pair("held", other) else { return };
    other.quiet("Cellar", 0);
    let project = other.call::<projects::List>(json!({}))[0].id;
    let accounts = other.call::<accounts::List>(json!({}));
    let account = accounts.iter().find(|account| account.provider_id == "solo").unwrap().id;
    let asked = json!({ "projectId": project, "providerId": "solo", "accountId": account, "title": "Long work" });
    let work = other.call::<threads::Create>(asked).read().unwrap().id;
    other.call::<turns::Start>(json!({ "threadId": work, "prompt": "/ask Which color?" }));
    let mut window = core.window();
    window.harness.ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
    window.see("Cellar: 1 need you");
    let found = other.call::<installs::Updates>(json!({ "refresh": true }));
    assert!(found.iter().any(|agent| agent.provider_id == "solo" && agent.pending), "{found:?}");
    let waits = other.call::<installs::Update>(json!({ "providerId": "solo" }));
    assert_eq!(waits.waiting_thread_ids, Some(vec![work]));

    // The arrow between two versions is in the fonts of the system, which a test has none of.
    window.harness.ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
    window.page("Machines and updates");
    window.click("Updating: Attic");
    window.see("On each machine");
    window.see("Installs automatically when conversations are free");
    window.click("Long work");
    window.see("Which color?");
}

#[cfg(unix)]
#[test]
fn the_card_beside_the_list_brings_what_each_machine_has_until_all_of_it_is_done() {
    use api::installs;
    let Some(other) = Core::among("card-other", 0, solo) else { return };
    let Some(core) = Core::among("card", 0, solo) else { return };
    // The list is put away while there is nothing in it.
    core.conversation("Build it", "Hello");
    core.joins(&other);
    core.calls(&other, "Attic");
    let behind = |core: &Core, refresh: bool| {
        let agents = core.call::<installs::Updates>(json!({ "refresh": refresh }));
        agents.iter().any(|agent| agent.provider_id == "solo" && agent.pending)
    };
    assert!(behind(&core, true) && behind(&other, true));
    let mut window = core.window();
    // The arrow between two versions is in the fonts of the system, which a test has none of.
    window.harness.ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
    // It opens by itself for what is new, and hides none of the list.
    let offer = "Solo · 1.0.0 → 1.2.0";
    window.until("both offers", |window| window.query_all_by_label(offer).count() == 2);
    window.see("2 updates");
    let list = window.harness.get_by_role_and_label(Role::Button, "Settings").rect().right();
    let rows: Vec<_> = window.harness.query_all_by_label(offer).map(|row| row.rect()).collect();
    assert!(rows.iter().all(|row| row.left() > list), "{list}, {rows:?}");
    window.click("Update all");
    window.see("Solo · 1.0.0 → 1.2.0 · Updating");
    window.see("Solo · 1.0.0 → 1.2.0 · Up to date");
    window.see("Everything is up to date");
    assert!(!behind(&core, false) && !behind(&other, false));
    window.gone("Updates available");
}

#[cfg(unix)]
#[test]
fn every_machine_looks_for_what_is_newer_when_a_person_comes_and_again_when_they_ask() {
    let Some(other) = Core::among("look-other", 0, solo) else { return };
    let Some(core) = Core::among("look", 0, solo) else { return };
    // The list is put away while there is nothing in it.
    core.conversation("Build it", "Hello");
    core.joins(&other);
    core.calls(&other, "Attic");
    let mut window = core.window();
    // The arrow between two versions is in the fonts of the system, which a test has none of.
    window.harness.ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
    let offers = |window: &egui_kittest::Harness<app::App>, version: &str| {
        window.query_all_by_label(&format!("Solo · 1.0.0 → {version}")).count()
    };
    // Nobody did before, on either of them.
    window.until("both offers", |window| offers(window, "1.2.0") == 2);
    window.see("2 updates");
    window.see("Checked at");
    for core in [&core, &other] {
        fs::write(core.folder.join("bin/latest"), "1.3.0").unwrap();
        fs::write(core.folder.join("bin/takes"), "1").unwrap();
    }
    window.click("Check for updates");
    // What was offered stays until they know more.
    window.until("both offers while they look", |window| {
        window.query_by_label("Checking for updates").is_some() && offers(window, "1.2.0") == 2
    });
    window.until("the newer ones", |window| offers(window, "1.3.0") == 2);
    window.see("2 updates");
    // They were seen, so the card does not come back for them once it is closed.
    for pressed in [true, false] {
        window.points(egui::pos2(800.0, 300.0), Some(pressed));
    }
    window.gone("Check for updates");
    window.harness.run_steps(8);
    assert!(window.harness.query_by_label("Check for updates").is_none());
}

fn git(path: &Path, args: &[&str]) {
    let own = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "core.autocrlf=false"];
    let done = Command::new("git").arg("-C").arg(path).args(own).args(args).output().unwrap();
    assert!(done.status.success(), "{args:?}: {}", String::from_utf8_lossy(&done.stderr));
}

#[test]
fn a_conversation_goes_to_another_machine() {
    let named = |name| Core::among(name, 0, |_| vec![("BOITE_MACHINE_NAME", "Cellar".into())]);
    let Some(other) = named("goes-other") else { return };
    let Some((core, other)) = pair("goes", other) else { return };
    let (from, to) = (core.folder.join("site"), other.folder.join("site"));
    fs::write(from.join("notes.txt"), "one\n").unwrap();
    for args in [&["init", "-q"][..], &["add", "."], &["commit", "-qm", "first"]] {
        git(&from, args);
    }
    git(&to, &["clone", "-q", &from.to_string_lossy(), "."]);
    let params = projects::AddParams { path: to.display().to_string(), name: None };
    other.runtime.block_on(other.client.call::<projects::Add>(&params)).unwrap();
    for core in [&core, &other] {
        core.call::<settings::Set>(json!({ "groupThreads": true }));
    }
    let shed = core.conversation("The shed", "I paint the shed");
    core.rests(shed);
    let suggests = || core.call::<moves::Propose>(json!({ "threadId": shed, "reason": "The brushes are there" }));

    let mut window = core.window();
    window.click("The shed");
    window.see("I paint the shed");
    suggests();
    window.see("The agent suggests moving this conversation");
    window.see("The brushes are there");
    window.click("Close");
    window.gone("Choose a machine");

    // While it works the move waits, and a person can keep it here.
    window.write("/ask Which color?");
    // What was written has the question too.
    window.see("Skip question");
    suggests();
    window.goes_to("Cellar");
    window.see("Moves to Cellar when this turn ends");
    window.click("Cancel move");
    window.gone("Cancel move");
    window.click("Skip question");
    core.rests(shed);

    suggests();
    window.goes_to("Cellar");
    window.see("This conversation continues on Cellar");
    assert_eq!(window.harness.query_all_by_role(Role::MultilineTextInput).count(), 0, "nothing is said here any more");
    window.click("Open conversation");
    window.has_box();
    window.see("I paint the shed");
    window.write("And the door?");
    // Its agent goes on there, and knows it.
    window.see("came from the other machine");
    assert!(other.threads().iter().any(|thread| thread.title == "The shed"));
}

#[cfg(target_os = "linux")]
#[test]
fn a_path_of_another_machine_is_opened_where_it_is() {
    let Some(other) = Core::paced("paths-other", 0) else { return };
    let Some((core, other)) = pair("paths", other) else { return };
    let apart = other.folder.join("apart.txt").display().to_string();
    fs::write(&apart, "Not of the project").unwrap();
    fs::create_dir_all(other.folder.join("site/notes/deep")).unwrap();
    fs::write(other.folder.join("site/notes/deep/today.md"), "Eleven bikes").unwrap();
    image::RgbImage::from_pixel(60, 40, image::Rgb([40, 90, 160])).save(other.folder.join("site/station.png")).unwrap();
    // The two machines are one disk here. This alone is there for the program of this window and not for that core.
    let own = format!("/proc/self/task/{}/cmdline", std::process::id());
    let said = format!(
        "See {apart}, gone/none.rs, /gone/none.rs, N:/dev/pulls/ or {own}. And [the notes](notes/deep), [the station](station.png)."
    );
    let thread = other.conversation("Its paths", &said);
    other.rests(thread);
    let mut window = core.window();
    window.click("Its paths");
    let follow = |window: &mut Window, name: &str| {
        let link = || egui_kittest::kittest::By::new().role(Role::Link).label(name);
        window.hit(name, |window| window.query_all(link()).last().map(|link| link.rect()));
    };
    for (path, title, whole) in [
        (&*apart, "Outside the project on Attic", &*apart),
        ("gone/none.rs", "Not found on Attic", &other.folder.join("site/gone/none.rs").display().to_string()),
        ("/gone/none.rs", "Not found on this computer", "/gone/none.rs"),
        ("N:/dev/pulls/", "Not found on this computer", r"N:\dev\pulls\"),
    ] {
        follow(&mut window, path);
        window.see(title);
        window.see(whole);
        window.click("Copy path");
        window.until("the path in the clipboard", |window| {
            let copies =
                |command: &egui::OutputCommand| matches!(command, egui::OutputCommand::CopyText(text) if text == whole);
            window.output().platform_output.commands.iter().any(copies)
        });
        window.click("Close");
        window.gone(title);
    }
    // A picture comes through the core of its machine.
    follow(&mut window, "the station");
    window.see("The picture of this file");
    // What this computer alone has could run: it asks first.
    follow(&mut window, &own);
    window.see("Launch cmdline?");
    window.click("Cancel");
    window.gone("Launch");
    // A folder of the project is opened among its files.
    follow(&mut window, "the notes");
    window.see("today.md");
}
