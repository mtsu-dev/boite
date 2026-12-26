//! The foot of the list and the settings.

use super::{Core, Window};
use api::{Empty, accounts, settings};
use egui::accesskit::{Role, Toggled};
use egui_kittest::kittest::{By, NodeT, Queryable};
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt, path::Path};

/// A program of the test, in the place of one that a person would have.
fn script(file: &Path, what: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, format!("#!/bin/sh\n{what}\n")).unwrap();
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
}

fn write(file: &Path, what: &Value) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, what.to_string()).unwrap();
}

impl Core {
    fn settings(&self) -> settings::Settings {
        self.runtime.block_on(self.client.call::<settings::Get>(&Empty {})).unwrap()
    }
}

impl Window<'_> {
    /// Opens a page of the settings.
    fn page(&mut self, name: &str) {
        self.click("Settings");
        self.click(name);
    }

    fn is_on(&self, name: &str) -> bool {
        let switch = self.harness.query_by_role_and_label(Role::Switch, name);
        switch.is_some_and(|switch| switch.accesskit_node().toggled() == Some(Toggled::True))
    }
}

#[test]
fn a_person_answers_from_the_list_of_what_happened() {
    let Some(core) = Core::start("activity") else { return };
    core.conversation("Something else", "The one in view");
    core.conversation("Clean the cache", "/allow rm -rf target/tmp");
    let mut window = core.window();
    window.click("Activity, Needs you: 1");
    let asked = || By::new().predicate(|node| node.description().is_some_and(|said| said == "rm -rf target/tmp"));
    window.until("what it asks", |window| window.query_all(asked()).next().is_some());
    window.click("Allow once");
    window.gone("Allow once");
    window.press("Move to Done (2)");
    window.gone("Move to Done (2)");
}

#[test]
fn a_setting_is_kept_where_it_belongs() {
    let Some(core) = Core::start("settings") else { return };
    let mut window = core.window();
    window.page("General");
    window.until("the settings of the core", |window| {
        window
            .query_by_role_and_label(Role::Switch, "Short answers")
            .is_some_and(|switch| switch.accesskit_node().toggled() == Some(Toggled::True))
    });
    window.flip("Short answers");
    window.wait();
    assert!(!window.is_on("Short answers") && !core.settings().short_answers);
    // What the core does not take is said, and the field shows what it was.
    window.click("Memory and processes");
    let budget = "Memory budget for all agents";
    window.until(budget, |window| window.query_by_role_and_label(Role::TextInput, budget).is_some());
    let field = window.harness.get_by_role_and_label(Role::TextInput, budget);
    field.focus();
    field.type_text("5");
    window.harness.step();
    window.key(egui::Modifiers::NONE, egui::Key::Enter);
    window.click("Dismiss");
    assert_eq!(core.settings().agent_memory_budget_percent.0, 60);
    // This window keeps its own.
    window.click("Appearance");
    window.until("the languages", |window| window.query_by_role_and_label(Role::RadioButton, "Français").is_some());
    window.harness.get_by_role_and_label(Role::RadioButton, "Français").click();
    window.harness.step();
    window.see("Apparence");
    let kept: Value = serde_json::from_slice(&fs::read(core.folder.join("data/window.json")).unwrap()).unwrap();
    assert_eq!(kept["look"]["language"], "french");
}

#[test]
fn a_person_finds_a_setting() {
    let Some(core) = Core::start("found") else { return };
    let mut window = core.window();
    window.page("General");
    let field = "Search settings";
    window.until(field, |window| window.query_by_role_and_label(Role::TextInput, field).is_some());
    window.harness.get_by_role_and_label(Role::TextInput, field).focus();
    window.harness.get_by_role_and_label(Role::TextInput, field).type_text("prompt cache warm");
    window.harness.step();
    window.click("Keep the prompt cache warm");
    window.flip("Keep the prompt cache warm");
    window.until("how long", |window| window.query_by_role_and_label(Role::TextInput, "For at most").is_some());
    window.wait();
    assert_eq!(core.settings().cache_keepalive.map(|keep| keep.hours.0), Some(4));
}

const CODEX: &str = r#"
while read -r line; do
  id=$(printf %s "$line" | sed 's/.*"id":\([0-9]*\).*/\1/')
  case "$line" in
    *rateLimits/read*) echo "{\"id\":$id,\"result\":$(cat "$CODEX_HOME/limits.json")}" ;;
    *initialize\"*) echo "{\"id\":$id,\"result\":{}}" ;;
  esac
done"#;

#[test]
fn a_person_reads_what_is_left_of_a_subscription() {
    let started = Core::among("limits", 15, |folder| {
        let at = folder.join(".codex");
        script(&folder.join("bin/codex"), CODEX);
        write(&at.join("auth.json"), &json!({}));
        let window = |used: u32, minutes: u32| json!({ "usedPercent": used, "windowDurationMins": minutes, "resetsAt": 4_070_908_800_i64 });
        let limits = json!({ "rateLimits": { "primary": window(100, 300), "secondary": window(60, 10080) } });
        write(&at.join("limits.json"), &limits);
        let path = format!("{}:/usr/bin:/bin", folder.join("bin").display());
        // The agent is the one put here, and the internet a port where nothing listens.
        let web = ("BOITE_WEB", "127.0.0.1:9".into());
        vec![("BOITE_HOST_AGENTS", "1".into()), ("CODEX_HOME", at.display().to_string()), ("PATH", path), web]
    });
    let Some(core) = started else { return };
    let mut window = core.window();
    window.press("Account limits");
    window.press("40% left");
    window.harness.run_steps(2);
    window.see("Weekly: 40% left");
    window.see("5 hours: 0% left");
    window.click("Limits page");
    window.see("Resume conversations after a usage limit");
}

#[test]
fn a_person_signs_in_to_an_agent() {
    let started = Core::among("accounts", 15, |folder| {
        let signs = folder.join("signs");
        let login = r#"
            echo "Open https://agent.example/oauth?state=1"
            read code
            test "$code" = right || { echo "Wrong code"; exit 3; }
            echo "{}" > "$HERMES_HOME/auth.json""#;
        script(&signs, login);
        let program = super::program().unwrap();
        let profile = json!({
            "executable": [{ "kind": "file", "value": program }],
            "isolation": { "HERMES_HOME": "{isolationDir}" },
        });
        let agent = json!({
            "schemaVersion": 1, "id": "signer", "name": "Signer", "shortName": "Signer", "protocol": "echo",
            "models": [{ "id": "default", "name": "Default" }],
            "capabilities": { "approvals": true, "hooks": false, "checkpoint": false, "images": true,
                "planMode": false, "resume": true },
            "auth": { "kind": "oauth-cli", "session": ["auth.json"] },
            "login": { "command": [signs] },
            "roots": ["{isolationDir}"],
            "profiles": { std::env::consts::OS: profile },
        });
        write(&folder.join("data/providers/signer.json"), &agent);
        Vec::new()
    });
    let Some(core) = started else { return };
    let mut window = core.window();
    window.page("Providers");
    window.click("Signer");
    window.click("Sign in");
    window.see("Open the sign-in page");
    let code = "Code or address the page ends on";
    let field = window.harness.get_by_role_and_label(Role::PasswordInput, code);
    field.focus();
    field.type_text("right");
    window.harness.step();
    window.key(egui::Modifiers::NONE, egui::Key::Enter);
    window.see("Check connection");
    window.wait();
    let accounts = core.runtime.block_on(core.client.call::<accounts::List>(&Empty {})).unwrap();
    let signed = accounts.iter().find(|account| account.provider_id == "signer").unwrap();
    assert_eq!(signed.status, accounts::AccountStatus::Ok);
}

#[test]
fn a_page_explains_a_setting_and_has_its_updates_beside_its_machines() {
    let Some(core) = Core::start("tips") else { return };
    let mut window = core.window();
    window.page("General");
    let about = "About Short answers";
    window.until(about, |window| window.query_by_role_and_label(Role::Button, about).is_some());
    window.click(about);
    window.click("Machines and updates");
    window.see("Add a device");
    window.until("the two halves", |window| window.query_by_role_and_label(Role::Tab, "Updates").is_some());
    window.harness.get_by_role_and_label(Role::Tab, "Updates").click();
    window.harness.step();
    window.gone("Add a device");
}

#[test]
fn a_machine_offers_its_builds_when_it_has_a_fleet() {
    for (name, has_fleet) in [("fleet", true), ("alone", false)] {
        // Any file stands for the socket of a fleet that nobody calls.
        let socket = |folder: &Path| if has_fleet { folder.join("site").display().to_string() } else { String::new() };
        let Some(core) = Core::among(name, 15, |folder| vec![("BOITE_FLEET_LINK", socket(folder))]) else { return };
        let mut window = core.window();
        window.page("Machines and updates");
        window.see("Conversations from other machines");
        // The fleet runs on Linux only.
        let offers = has_fleet && cfg!(target_os = "linux");
        if offers {
            window.see("Builds between machines");
        }
        let builds = window.harness.query_by_role_and_label(Role::Switch, "Builds between machines");
        assert_eq!(builds.is_some(), offers);
    }
}
