//! The pages of the settings that are more than lines of a table.

use super::{Core, Window, settings::write};
use api::{Empty, keybindings, mochis};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::{By, NodeT, Queryable};
use serde_json::{Value, json};
use std::fs;

impl Core {
    /// What the window keeps of itself.
    pub(super) fn kept(&self) -> Value {
        serde_json::from_slice(&fs::read(self.folder.join("data/window.json")).unwrap()).unwrap()
    }
}

#[test]
fn a_person_wears_a_palette_and_makes_it_their_own() {
    let Some(core) = Core::start("palette") else { return };
    let mut window = core.window();
    window.page("Appearance");
    window.take(Role::RadioButton, "Dark");
    window.see("In use: Original");
    window.click("All themes");
    // One that is only pointed at shows, and is not taken.
    window.hover("Nord");
    window.see("Preview: Nord, not saved");
    assert!(core.kept()["look"]["dark"].is_null());
    window.click("Nord");
    window.see("In use: Nord");
    assert_eq!(core.kept()["look"]["dark"]["roles"][0], 0x2e_34_40);
    window.click("Customize colors");
    window.press("Background, #2E3440");
    window.fill("Hex (Background)", "#ffffff");
    window.see("In use: Custom");
    window.see("Low text contrast 1.");
    window.click("Improve contrast");
    window.gone("Improve contrast");
    window.reach("Undo");
    window.see("Improve contrast");
    window.reach("Reset");
    window.see("In use: Original");
    assert!(core.kept()["look"]["dark"].is_null());
}

#[test]
fn a_palette_of_the_night_is_taken_back_by_day() {
    let Some(core) = Core::start("night") else { return };
    let mut window = core.window();
    window.page("Appearance");
    window.take(Role::RadioButton, "Dark");
    window.click("All themes");
    window.click("Nord");
    window.see("In use: Nord");
    window.take(Role::RadioButton, "Light");
    window.see("In use: Original");
    // It is worn at once, in the place of what was chosen for the night.
    window.click("OLED");
    window.see("In use: OLED");
    assert_eq!(core.kept()["look"]["theme"], "dark");
    window.reach("Undo");
    window.see("In use: Nord");
    window.until("the night as it was", |_| core.kept()["look"]["dark"]["roles"][0] == 0x2e_34_40);
}

#[test]
fn a_person_reads_the_time_their_way_and_widens_a_conversation() {
    let Some(core) = Core::start("hours") else { return };
    let thread = core.conversation("The width of a page", "Say something");
    core.rests(thread);
    let mut window = core.window();
    window.harness.set_size(egui::vec2(1900.0, 800.0));
    let box_wide = |window: &Window| window.harness.get_by_role(Role::MultilineTextInput).rect().width();
    window.press("The width of a page");
    window.until("the box", |window| window.query_by_role(Role::MultilineTextInput).is_some());
    let before = box_wide(&window);
    window.page("Appearance");
    window.take(Role::RadioButton, "24-hour");
    window.take(Role::RadioButton, "Wide");
    window.see("Lines run wider, for code and tables.");
    window.click("Back to conversations");
    window.until("the box", |window| window.query_by_role(Role::MultilineTextInput).is_some());
    assert!(box_wide(&window) - before > 300.0, "{before} became {}", box_wide(&window));
    assert_eq!(core.kept()["look"]["hours"], "twentyFour");
}

#[test]
fn a_person_sees_what_was_spent() {
    let Some(core) = Core::start("usage") else { return };
    let thread = core.conversation("What this costs", "One turn");
    core.rests(thread);
    let mut window = core.window();
    window.page("Usage");
    window.see("Tokens, last 30 days");
    window.part("7 days");
    window.part("Turns");
    window.see("Turns, last 7 days");
    window.see("1 turn in 7 days");
    // It is there again for who comes back, with what was spent since.
    window.click("Limits");
    window.see("Resume conversations after a usage limit");
    core.rests(core.conversation("What more costs", "Another turn"));
    window.click("Usage");
    window.see("Tokens, last 30 days");
    window.part("Turns");
    window.see("2 turns in 30 days");
}

#[test]
fn a_person_changes_a_key_and_takes_it_from_another_command() {
    let Some(core) = Core::start("rekeyed") else { return };
    let own = || {
        let known = core.runtime.block_on(core.client.call::<keybindings::Get>(&Empty {})).unwrap();
        json!(known.bindings)
    };
    let mut window = core.window();
    window.page("Keyboard");
    window.press("Show or hide the sidebar, ");
    window.see("Press the keys");
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::F9);
    window.see("changed");
    assert_eq!(own(), json!({ "sidebar": "mod+shift+f9" }));
    // The keys of another command are asked for before they move.
    window.press("Search, ");
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::F9);
    window.click("Move it here");
    window.gone("Move it here");
    window.until("both changed", |_| own().as_object().is_some_and(|all| all.len() == 2));
    assert_eq!(own()["palette"], "mod+shift+f9");
    window.click("Reset all");
    window.see("Put all 2 changed shortcuts back on their defaults?");
    window.click("Reset all");
    window.gone("Reset all");
    assert_eq!(own(), json!({}));
}

#[test]
fn the_page_follows_who_goes_through_it_by_tab() {
    let Some(core) = Core::start("tabs") else { return };
    let mut window = core.window();
    window.page("Keyboard");
    let field = "Filter commands";
    window.until(field, |window| window.query_by_role_and_label(Role::TextInput, field).is_some());
    window.harness.get_by_role_and_label(Role::TextInput, field).focus();
    window.harness.step();
    // No line is passed over because it was out of sight.
    let last = "Go to conversation 9";
    let is_there = |window: &mut Window| {
        window.key(Modifiers::NONE, Key::Tab);
        window.harness.run_steps(4);
        let held = window.harness.query_all(By::new().predicate(|node| node.is_focused())).last()?;
        let sight = window.harness.ctx.content_rect();
        assert!(sight.contains_rect(held.rect()), "out of sight: {:?}", held.rect());
        held.accesskit_node().label().filter(|label| label.starts_with(last))
    };
    assert!((0..300).any(|_| is_there(&mut window).is_some()), "Tab never came to {last}");
}

#[test]
fn a_page_shows_what_the_administrator_decided() {
    let started = Core::among("policy", 15, |folder| {
        let file = folder.join("policy.json");
        write(
            &file,
            &json!({ "updates": { "agents": "off" }, "network": { "lan": false, "groups": false }, "mcp": false }),
        );
        vec![("BOITE_POLICY_FILE", file.display().to_string())]
    });
    let Some(core) = started else { return };
    let mut window = core.window();
    window.page("General");
    window.see("4 locked");
    window.click("Providers");
    let updates = "Update agents automatically";
    window.until(updates, |window| {
        let switch = window.query_by_role_and_label(Role::Switch, updates);
        switch.is_some_and(|switch| switch.accesskit_node().is_disabled())
    });
    window.reach("About Managed by your organization");
    window.see("The key updates.agents in ");
    window.click("MCP Servers");
    // The page that closes has a button of the same name.
    window.until("its end", |window| window.query_by_role_and_label(Role::Switch, updates).is_none());
    window.reach("About Managed by your organization");
    window.see("The key mcp in ");
    window.click("Machines and updates");
    let link = "Link from another machine";
    window.until(link, |window| {
        let field = window.query_by_role_and_label(Role::PasswordInput, link);
        field.is_some_and(|field| field.accesskit_node().is_disabled())
    });
}

#[test]
fn a_person_keeps_their_browsing_apart() {
    let Some(core) = Core::start("profiles") else { return };
    let mut window = core.window();
    window.page("Browser");
    window.fill("New profile name", "Work");
    window.click("Add profile");
    window.see("Rename");
    window.wait();
    let names = || core.settings().browser_profiles.0.iter().map(|one| one.name.0.clone()).collect::<Vec<_>>();
    assert_eq!(names(), ["Work"]);
    window.click("Rename");
    window.fill("New name for Work", "Private");
    window.click("Save");
    window.see("Choose a name of 1 to 40 characters");
    window.fill("New name for Work", "Studio");
    window.click("Save");
    window.see("Rename");
    window.wait();
    assert_eq!(names(), ["Studio"]);
    window.press("Open new tabs here");
    window.wait();
    assert_eq!(core.settings().browser_default_profile.0, core.settings().browser_profiles.0[0].id.0);
    let id = core.settings().browser_profiles.0[0].id.0.clone();
    let kept = core.folder.join("data/webview/profiles").join(id);
    fs::create_dir_all(kept.join("storage")).unwrap();
    // This computer has what its pages kept.
    window.press("Delete");
    window.press("Delete");
    window.gone("Rename");
    window.until("no profile", |_| names().is_empty());
    // Elsewhere the system keeps it, and `tests/page` erases it there.
    if cfg!(target_os = "linux") {
        window.until("the end of what its pages kept", |_| !kept.exists());
    }
}

#[cfg(unix)]
#[test]
fn profiles_added_before_the_core_answers_are_all_kept() {
    let Some(core) = Core::start("profiles-slow") else { return };
    let mut window = core.window();
    window.page("Browser");
    window.see("Add profile");
    core.stalled(|| {
        for name in ["Work", "Studio"] {
            window.fill("New profile name", name);
            window.click("Add profile");
            window.see(name);
        }
    });
    let names = || core.settings().browser_profiles.0.iter().map(|one| one.name.0.clone()).collect::<Vec<_>>();
    window.until("both", |_| names() == ["Work", "Studio"]);
}

#[test]
fn a_person_pauses_every_mochi() {
    let Some(core) = Core::start("engine") else { return };
    let mut window = core.window();
    // There is no list before there is something in it, unless a person wants it.
    window.gone("Display options");
    window.key(Modifiers::COMMAND, Key::S);
    window.click("New mochi");
    window.click("Engine settings");
    window.flip("Pause every mochi");
    window.wait();
    let known = core.runtime.block_on(core.client.call::<mochis::Get>(&mochis::GetParams::default())).unwrap();
    assert!(known.limits.paused);
}
