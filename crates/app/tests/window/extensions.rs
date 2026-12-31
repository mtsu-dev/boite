//! What people add to Boite, from repositories that these tests write: nothing here goes to the network.

use super::{App, Core, Harness, Window};
use api::{
    Empty,
    plugins::{self, Plugin},
};
use egui::{Key, Modifiers, accesskit::Role, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

/// What every manifest has here. The rest is `more`.
fn manifest(id: &str, version: &str, more: Value) -> String {
    let mut manifest = json!({
        "schema": 2, "id": id, "name": id.to_uppercase(), "version": version, "description": "Says hello.",
        "homepage": "https://example.com/hello",
    });
    more.as_object().unwrap().iter().for_each(|(name, value)| manifest[name] = value.clone());
    manifest.to_string()
}

/// One that only adds words, and asks for two things.
fn greeter(id: &str, version: &str) -> String {
    let guide = json!([{ "name": "hello-guide", "description": "How to greet.", "body": "# Greet\n\nSay hello." }]);
    let settings = json!([
        { "key": "loud", "type": "switch", "label": "Greet loudly", "default": false },
        { "key": "who", "type": "text", "label": "Whom to greet", "default": "everyone" },
        { "key": "times", "type": "number", "label": "How many times", "default": 1, "min": 1, "max": 9, "step": 1 },
        { "key": "pitch", "type": "slider", "label": "How high", "default": 50, "min": 0, "max": 100, "step": 10 },
        { "key": "tone", "type": "select", "label": "In which tone", "default": "dry",
          "options": [{ "value": "dry", "label": "Dry" }, { "value": "warm", "label": "Warm" }] },
    ]);
    let asks = json!(["threads.read", "threads.write"]);
    manifest(id, version, json!({ "permissions": asks, "settings": settings, "provides": { "skills": guide } }))
}

/// Puts a file in the repository of `https://example.com/<path>`.
fn published(folder: &Path, path: &str, file: &str) {
    let place = folder.join("git/example.com").join(path);
    fs::create_dir_all(&place).unwrap();
    fs::write(place.join("boite-plugin.json"), file).unwrap();
    let git = |args: &[&str]| {
        let ours = ["-c", "user.name=test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"];
        let ended = Command::new("git").current_dir(&place).args(ours).args(args).output().unwrap();
        assert!(ended.status.success(), "{}", String::from_utf8_lossy(&ended.stderr));
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "a version"]);
}

impl Core {
    /// One whose internet is a folder, where this one is recommended.
    fn extended(name: &str, listed: &Value) -> Option<Self> {
        Self::among(name, 0, |folder| {
            fs::write(folder.join("list.json"), listed.to_string()).unwrap();
            let at = |name: &str| folder.join(name).display().to_string();
            vec![("BOITE_GIT", at("git").replace('\\', "/")), ("BOITE_RECOMMENDED", at("list.json"))]
        })
    }

    fn plugin(&self, id: &str) -> Option<Plugin> {
        let all = self.runtime.block_on(self.client.call::<plugins::List>(&Empty {})).unwrap();
        all.into_iter().find(|plugin| plugin.id == id)
    }

    fn holds(&self, id: &str, key: &str, value: &Value) -> bool {
        self.plugin(id).is_some_and(|plugin| json!(plugin.setting_values).get(key) == Some(value))
    }

    fn granted(&self, id: &str) -> Value {
        json!(self.plugin(id).unwrap().granted)
    }
}

impl Window<'_> {
    pub(super) fn is_named(&self, kind: Role, name: &str) -> bool {
        self.harness.query_by_role_and_label(kind, name).is_some()
    }
}

#[test]
fn what_an_extension_asks_for_is_shown_before_it_is_added() {
    let Some(core) = Core::extended("asks", &json!([])) else { return };
    published(&core.folder, "owner/greeter", &greeter("greeter", "1.0.0"));
    published(&core.folder, "owner/wrong", "{}");
    let mut window = core.window();
    window.page("Plugins");
    window.see("No plugin matches.");
    window.click("From a URL");
    // What cannot be read says so, and what was typed stays.
    window.fill("Repository URL", "https://example.com/owner/none");
    window.click("Preview");
    window.see("Boite could not read this repository.");
    window.fill("Repository URL", "https://example.com/owner/wrong");
    window.click("Preview");
    window.see("Boite refused this plugin");
    window.see("1 or 2");
    window.fill("Repository URL", "https://example.com/owner/greeter");
    window.gone("Boite refused this plugin");
    window.click("Preview");
    window.see("This plugin runs no program.");
    window.see("Read your conversations");
    assert!(core.plugin("greeter").is_none(), "it was only read");

    // Nothing is installed before the list of what it asks for was answered, nor by leaving it.
    // In a window that is too low for the list, the list begins at its title and not at its buttons.
    window.harness.set_size(vec2(1280.0, 240.0));
    window.reach("Install GREETER");
    let title = "GREETER wants to access your Boite";
    window.see(title);
    window.harness.run_steps(30);
    assert!(window.harness.get_by_label(title).rect().top() > 32.0);
    window.harness.set_size(vec2(1280.0, 800.0));
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("GREETER wants to access your Boite");
    assert!(core.plugin("greeter").is_none());
    window.reach("Install GREETER");
    window.take(Role::CheckBox, "Manage your conversations");
    window.click("Allow");
    window.until("it is there", |_| core.plugin("greeter").is_some_and(|plugin| plugin.version.is_some()));
    assert_eq!(core.granted("greeter"), json!(["threads.read"]), "what was unticked is not given");
    window.until("an empty form", |window| window.query_by_label("This plugin runs no program.").is_none());

    // The list says what was given, and what was refused can be given later.
    window.click("Settings of GREETER");
    window.click("Edit");
    window.see("What GREETER may reach");
    window.take(Role::CheckBox, "Manage your conversations");
    window.click("Save");
    window.until("both given", |_| core.granted("greeter") == json!(["threads.read", "threads.write"]));
    window.gone("What GREETER may reach");
    window.reach("Uninstall");
    assert!(core.plugin("greeter").is_some(), "it is asked once more");
    window.reach("Confirm: Uninstall");
    window.until("it is gone", |_| core.plugin("greeter").is_none());
    window.until("its dialog too", |window| window.query_by_label("Settings of GREETER").is_none());
}

#[test]
fn a_person_sets_what_an_extension_declares() {
    let listed: Value = serde_json::from_str(&greeter("greeter", "1.0.0")).unwrap();
    let Some(core) = Core::extended("declared", &json!([listed])) else { return };
    let mut window = core.window();
    window.page("Plugins");
    // One of the list is offered on its card.
    window.click("Install");
    window.click("Allow");
    window.until("it is there", |window| window.query_by_role_and_label(Role::Switch, "GREETER").is_some());
    window.until("it can be set", |window| !window.get_by_label("Settings of GREETER").accesskit_node().is_disabled());
    window.click("Settings of GREETER");
    window.flip("Greet loudly");
    window.until("the switch kept", |_| core.holds("greeter", "loud", &json!(true)));
    window.fill("Whom to greet", "the team");
    window.key(Modifiers::NONE, Key::Enter);
    window.until("the text kept", |_| core.holds("greeter", "who", &json!("the team")));
    // What the manifest does not take stays there with the reason, and nothing of it is kept.
    window.fill("How many times", "12");
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Must be a number, at least 1, at most 9, a multiple of 1 from 1.");
    assert!(!core.holds("greeter", "times", &json!(12)));
    window.fill("How many times", "3");
    window.key(Modifiers::NONE, Key::Enter);
    window.until("the number kept", |_| core.holds("greeter", "times", &json!(3)));
    window.until("no reason any more", |window| window.query_all_by_label_contains("Must be").next().is_none());
    window.harness.get_by_role_and_label(Role::Slider, "How high").focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::ArrowRight);
    window.until("the slider kept", |_| core.holds("greeter", "pitch", &json!(60)));
    window.press("In which tone");
    window.take(Role::CheckBox, "Warm");
    window.until("the choice kept", |_| core.holds("greeter", "tone", &json!("warm")));
    // The one of its corner has the same name.
    window.press("Close");
    window.until("the end of its settings", |window| window.query_all_by_label("Greet loudly").next().is_none());

    // Its card turns it off, and the filters know.
    window.flip("GREETER");
    window.until("it is off", |_| core.plugin("greeter").is_some_and(|plugin| !plugin.enabled));
    window.part("On");
    window.see("No plugin is on.");
    window.part("Off");
    window.until("it is there", |window| window.query_by_label("Settings of GREETER").is_some());
    assert!(window.is_named(Role::Switch, "GREETER"));
    drop(window);

    // On a phone, in the longer language, its ways out are apart, while it asks once more too.
    let mut window = core.window_in("fr", |app| app);
    window.click("Réglages");
    let page = |window: &Harness<App>| {
        window.query_all_by_role_and_label(Role::Button, "Extensions").next().map(|button| button.rect())
    };
    window.hit("Extensions", page);
    window.click("Réglages de GREETER");
    window.reach("Désinstaller");
    window.harness.set_size(vec2(360.0, 740.0));
    window.until("room for both", |window| {
        let sure = window.query_by_role_and_label(Role::Button, "Confirmer\u{a0}: Désinstaller").map(|it| it.rect());
        let mut ends = window.query_all_by_role_and_label(Role::Button, "Fermer").map(|it| it.rect());
        sure.is_some_and(|sure| sure.right() < 360.0 && ends.all(|end| !end.intersects(sure)))
    });
}

/// A Bun whose scripts are those of a shell, and one that says that it runs until it is told to end.
#[cfg(unix)]
#[test]
fn a_person_starts_and_stops_the_program_of_an_extension() {
    use api::plugins::{AppStatus, Dev};
    use std::os::unix::fs::PermissionsExt;
    let started = Core::among("service", 0, |folder| {
        let skip = "#!/bin/sh\nwhile case \"$1\" in --preload) shift;; -*) ;; *) false;; esac; do shift; done\n";
        let bun = folder.join("bun");
        fs::write(&bun, format!("{skip}exec sh \"$@\"\n")).unwrap();
        fs::set_permissions(&bun, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(folder.join("list.json"), "[]").unwrap();
        let at = |name: &str| folder.join(name).display().to_string();
        vec![("BOITE_BUN", at("bun")), ("BOITE_GIT", at("git")), ("BOITE_RECOMMENDED", at("list.json"))]
    });
    let Some(core) = started else { return };
    let place = core.folder.join("written");
    fs::create_dir(&place).unwrap();
    let more = json!({ "runtime": "bun", "executable": "clock", "permissions": [], "provides": { "service": {} } });
    fs::write(place.join("boite-plugin.json"), manifest("clock", "1.0.0", more)).unwrap();
    fs::write(place.join("clock.js"), "exec sleep 600\n").unwrap();
    let params = serde_json::from_value(json!({ "path": place })).unwrap();
    core.runtime.block_on(core.client.call::<Dev>(&params)).unwrap();
    let app = || core.plugin("clock").unwrap().app.unwrap();

    let mut window = core.window();
    window.page("Plugins");
    window.click("Settings of CLOCK");
    window.see("Service · Running");
    // On a phone its buttons leave these words their room.
    let wide = window.harness.get_by_label("Service · Running").rect().width();
    window.harness.set_size(vec2(360.0, 740.0));
    window.until("whole words", |window| {
        window.ctx.content_rect().width() == 360.0
            && window.query_by_label("Service · Running").is_some_and(|said| said.rect().width() >= wide)
    });
    window.harness.set_size(vec2(1280.0, 800.0));
    window.reach("Stop");
    window.until("it ends", |_| app().status == AppStatus::Stopped);
    window.see("Service · Stopped");
    window.reach("Start");
    window.until("it runs", |_| app().status == AppStatus::Running);
    window.flip("Start with Boite");
    window.until("it waits for its person", |_| !app().autostart);
    let first = app().pid;
    window.reach("Restart");
    window.until("another one runs", |_| app().status == AppStatus::Running && app().pid != first);
    // It is in the folder of its author: there is nothing to uninstall.
    assert!(!window.is_named(Role::Button, "Uninstall"));
    window.until("it can be asked again", |window| {
        window.query_by_role_and_label(Role::Button, "Restart").is_some_and(|it| !it.accesskit_node().is_disabled())
    });
}

/// The card of an agent leads to the page of the extensions, that reads the repository at once.
#[test]
fn an_extension_that_an_agent_suggests_is_shown_and_not_added() {
    let Some(core) = Core::extended("suggests-one", &json!([])) else { return };
    published(&core.folder, "owner/greeter", &greeter("greeter", "1.0.0"));
    let thread = core.conversation("Help", "/say Hello.");
    let mut window = core.window();
    window.press("Help");
    window.see("Hello.");
    let plugin = json!({ "url": "https://example.com/owner/greeter", "ref": "main" });
    let asked = json!({ "threadId": thread, "reason": "It greets people.", "page": "plugins", "plugin": plugin });
    core.call::<api::settings::Request>(asked);
    window.see("Plugin to add");
    window.see("example.com/owner/greeter at main");
    window.click("Preview");
    window.see("This plugin runs no program.");
    window.see("Read your conversations");
    assert!(core.plugin("greeter").is_none(), "it was only read");
    window.click("Back to conversations");
    window.see("Preview opened: example.com/owner/greeter at main");
}
