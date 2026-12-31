//! The foot of the list and the settings.

use super::{Core, Window};
use api::{Empty, questions, settings};
use egui::accesskit::{Role, Toggled};
use egui_kittest::kittest::{By, NodeT, Queryable};
use serde_json::{Value, from_value, json};
use std::{fs, path::Path};

pub(super) fn write(file: &Path, what: &Value) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, what.to_string()).unwrap();
}

impl Core {
    pub(crate) fn settings(&self) -> settings::Settings {
        self.runtime.block_on(self.client.call::<settings::Get>(&Empty {})).unwrap()
    }
}

impl Window<'_> {
    fn is_on(&self, name: &str) -> bool {
        let switch = self.harness.query_by_role_and_label(Role::Switch, name);
        switch.is_some_and(|switch| switch.accesskit_node().toggled() == Some(Toggled::True))
    }
}

#[test]
fn a_person_answers_from_the_list_of_what_happened() {
    let Some(core) = Core::start("activity") else { return };
    core.conversation("Something else", "The one in view");
    // Its agent puts this one in Done. The others only end, which their rows say.
    core.rests(core.conversation("The garden", "[spawn:boite thread done 2>&1]\n"));
    core.conversation("Clean the cache", "/allow rm -rf target/tmp");
    let mut window = core.window();
    window.click("Activity, 1 needs you");
    let asked = || By::new().predicate(|node| node.description().is_some_and(|said| said == "rm -rf target/tmp"));
    window.until("what it asks", |window| window.query_all(asked()).next().is_some());
    window.click("Allow once");
    window.gone("Allow once");
    window.press("Move to Done (1)");
    window.gone("Move to Done (1)");
}

#[test]
fn a_person_reads_all_of_a_long_question_in_the_list_of_what_happened() {
    let Some(core) = Core::start("activity-long") else { return };
    let thread = core.conversation("The bikes", "Say something");
    core.rests(thread);
    let text = (1..=12).map(|nth| format!("Bike number {nth}.")).collect::<Vec<_>>().join("\n");
    let asked = json!({ "threadId": thread, "text": text, "options": ["Yes", "No"] });
    core.runtime.block_on(core.client.call::<questions::Ask>(&from_value(asked).unwrap())).unwrap();
    let mut window = core.window();
    window.click("Activity, 1 needs you");
    // The list has its name too, on one line.
    let tall = |window: &Window| {
        let named = window.harness.query_all_by_role_and_label(Role::Button, "The bikes");
        named.map(|one| one.rect().height()).fold(0.0, f32::max)
    };
    window.see("Show all");
    let short = tall(&window);
    window.click("Show all");
    window.see("Show less");
    // Six lines more, of which none is as low as this.
    assert!(tall(&window) > short + 6.0 * 12.0);
    window.click("Show less");
    window.see("Show all");
    assert_eq!(tall(&window), short);
}

#[test]
fn a_setting_is_kept_where_it_belongs() {
    let Some(core) = Core::start("settings") else { return };
    let mut window = core.window();
    window.page("General");
    window.until("the settings of the core", |window| {
        window
            .query_by_role_and_label(Role::Switch, "Let agents ask without stopping")
            .is_some_and(|switch| switch.accesskit_node().toggled() == Some(Toggled::True))
    });
    window.flip("Let agents ask without stopping");
    window.wait();
    assert!(!window.is_on("Let agents ask without stopping") && !core.settings().async_questions);
    // What the core does not take is said, and the field shows what it was.
    window.page("Memory and processes");
    let budget = "Memory budget for all agents";
    window.until(budget, |window| window.query_by_role_and_label(Role::TextInput, budget).is_some());
    let field = window.harness.get_by_role_and_label(Role::TextInput, budget);
    field.focus();
    field.type_text("5");
    window.harness.step();
    window.key(egui::Modifiers::NONE, egui::Key::Enter);
    window.click("Close");
    assert_eq!(core.settings().agent_memory_budget_percent.0, 60);
    // This window keeps its own.
    window.page("Appearance");
    window.take(Role::RadioButton, "Français");
    window.see("Apparence");
    let kept: Value = serde_json::from_slice(&fs::read(core.folder.join("data/window.json")).unwrap()).unwrap();
    assert_eq!(kept["look"]["language"], "french");
}

/// Has nobody read this file until what it gives is dropped.
#[cfg(unix)]
fn shut(file: &Path) -> impl Drop {
    use std::os::unix::fs::PermissionsExt;
    struct Shut(std::path::PathBuf);
    impl Drop for Shut {
        fn drop(&mut self) {
            fs::set_permissions(&self.0, fs::Permissions::from_mode(0o600)).unwrap();
        }
    }
    fs::set_permissions(file, fs::Permissions::from_mode(0o000)).unwrap();
    Shut(file.into())
}

/// The same, as a program that holds it for itself does.
#[cfg(windows)]
fn shut(file: &Path) -> impl Drop {
    use std::os::windows::fs::OpenOptionsExt;
    struct Shut(Option<fs::File>);
    impl Drop for Shut {
        fn drop(&mut self) {
            self.0.take();
        }
    }
    Shut(Some(fs::File::options().read(true).share_mode(0).open(file).unwrap()))
}

#[test]
fn settings_that_cannot_be_read_are_not_lost() {
    let Some(core) = Core::start("unread") else { return };
    let kept = core.folder.join("data/window.json");
    let before = fs::read(&kept).unwrap();
    let held = shut(&kept);
    let mut window = core.window();
    window.see("The settings of this window could not be read");
    drop(held);
    window.click("Close");
    // The tour asks for the language too.
    window.click("Close the tour");
    window.page("Appearance");
    window.take(Role::RadioButton, "Français");
    window.see("Apparence");
    assert_eq!(fs::read(&kept).unwrap(), before);
}

#[test]
fn a_person_finds_a_setting() {
    let Some(core) = Core::start("sought") else { return };
    let mut window = core.window();
    window.page("General");
    let field = "Search settings";
    window.until(field, |window| window.query_by_role_and_label(Role::TextInput, field).is_some());
    // By what comes of one of its choices too.
    window.harness.get_by_role_and_label(Role::TextInput, field).focus();
    window.harness.get_by_role_and_label(Role::TextInput, field).type_text("restored erased");
    window.harness.step();
    window.click("Keep conversations");
    window.see("A done conversation is deleted after 30 days, can be restored for 30 more, then is erased.");
    window.harness.get_by_role_and_label(Role::TextInput, field).focus();
    window.harness.get_by_role_and_label(Role::TextInput, field).type_text("prompt cache warm");
    window.harness.step();
    window.click("Keep the prompt cache warm");
    window.flip("Keep the prompt cache warm");
    window.until("how long", |window| window.query_by_role_and_label(Role::TextInput, "For at most").is_some());
    window.wait();
    assert_eq!(core.settings().cache_keepalive.map(|keep| keep.hours.0), Some(4));
    // Enter is of what has the keyboard, and opens what was found only from the search.
    window.harness.get_by_role_and_label(Role::TextInput, field).focus();
    window.harness.get_by_role_and_label(Role::TextInput, field).type_text("prompt cache warm");
    window.harness.step();
    window.harness.step();
    let back = "Back to conversations";
    window.harness.get_by_role_and_label(Role::Button, back).focus();
    window.harness.step();
    window.harness.step();
    let found = window.harness.query_by_role_and_label(Role::Button, "Keep the prompt cache warm");
    assert!(found.is_some());
    window.key(egui::Modifiers::NONE, egui::Key::Enter);
    window.wait();
    assert!(window.harness.query_by_label(back).is_none());
}

#[test]
fn a_page_explains_a_setting_and_has_its_updates_beside_its_machines() {
    let Some(core) = Core::start("tips") else { return };
    let mut window = core.window();
    window.page("General");
    let about = "About Let agents ask without stopping";
    window.until(about, |window| window.query_by_role_and_label(Role::Button, about).is_some());
    window.click(about);
    window.click("Machines and updates");
    window.see("Add a device");
    window.take(Role::Tab, "Updates");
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
