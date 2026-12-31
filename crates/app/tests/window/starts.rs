//! What a new person finds: where the projects at rest stand, how the first page fits, and what an agent reads of the
//! window.

use super::{Core, Window};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::Queryable;
use std::fs;

impl Window<'_> {
    /// Where the button of a project stands in the list, once it is there.
    pub(super) fn height_of(&self, name: &str) -> Option<f32> {
        // The title bar may name it too.
        let named = self.harness.query_all_by_role_and_label(Role::Button, name).map(|button| button.rect());
        named.min_by(|one, other| one.left().total_cmp(&other.left())).map(|place| place.top())
    }
}

#[test]
fn projects_at_rest_fold_under_what_they_are() {
    let Some(core) = Core::paced("inactive", 0) else { return };
    core.conversation("Asks", "/ask Which one?");
    core.quiet("empty", 0);
    core.quiet("asleep", 1);
    let mut window = core.window();
    window.click("Asks");
    window.harness.event(egui::Event::PointerGone);
    // Something waits in one project: the one at rest is under it, in the list still, and the empty one is folded.
    window.see("Inactive · 1");
    window.see("No conversations · 1");
    window.see("asleep 0");
    // They slide to their places.
    window.wait();
    assert!(window.height_of("asleep 0") > window.height_of("Asks"));
    window.gone("empty");
    window.click("No conversations · 1");
    window.see("empty");
    window.click("Inactive · 1");
    window.gone("asleep 0");
    window.click("Inactive · 1");

    // What a person looks at stays where they clicked it. Once they wrote in it, it is not at rest.
    window.click("asleep 0");
    window.harness.event(egui::Event::PointerGone);
    window.see("Back to the asleep conversations");
    window.wait();
    assert!(window.harness.query_by_label("Inactive · 1").is_some());
    window.harness.get_by_role(Role::MultilineTextInput).type_text("Not sent yet");
    window.harness.step();
    window.gone("Inactive · 1");
    window.click("Asks");
    window.harness.event(egui::Event::PointerGone);
    window.wait();
    assert!(window.harness.query_by_label("Inactive · 1").is_none());
}

#[test]
fn the_project_stays_in_a_narrow_page() {
    let Some(core) = Core::paced("narrow-home", 0) else { return };
    core.quiet("site", 0);
    fs::write(core.folder.join("data/window.json"), r#"{"toured":8,"wide":460}"#).unwrap();
    let mut window = core.window();
    window.harness.set_size(egui::vec2(880.0, 700.0));
    window.see("Project: site");
    window.wait();
    let place = window.harness.get_by_role_and_label(Role::Button, "Project: site").rect();
    let words = window.harness.get_by_role_and_label(Role::Heading, "Start a conversation in").rect();
    assert!(place.left() > 460.0 && words.left() > 460.0, "{place} {words}");
}

#[test]
fn an_agent_reads_the_names_of_this_window() {
    let Some(core) = Core::paced("names", 0) else { return };
    core.quiet("site", 0);
    let mut window = core.window();
    window.see("Project: site");
    let thread = core.conversation("Reads", "/run boite settings general");
    core.rests(thread);
    window.click("Reads");
    window.see("\"Let agents ask without stopping\"");
    window.page("Appearance");
    window.take(Role::RadioButton, "Français");
    window.click("Retour aux conversations");
    let thread = core.conversation("Relit", "/run boite settings general");
    core.rests(thread);
    window.click("Relit");
    window.see("\"Laisser les agents poser des questions sans s'arrêter\"");
}

#[test]
fn there_is_no_list_before_there_is_something_in_it() {
    let Some(core) = Core::paced("bare", 0) else { return };
    let mut window = core.window();
    window.see("Settings");
    window.see("Activity");
    window.wait();
    let shown = |window: &Window, name: &str| window.harness.query_by_label(name).is_some();
    assert!(!shown(&window, "Search") && !shown(&window, "Toggle the sidebar"));
    window.key(Modifiers::COMMAND, Key::S);
    window.see("Search");
    window.key(Modifiers::COMMAND, Key::S);
    window.gone("Search");
    window.click("Toggle the sidebar");
    window.see("Search");
}

#[test]
fn the_list_comes_with_the_first_project() {
    let Some(core) = Core::paced("first-project", 0) else { return };
    let mut window = core.window();
    window.see("Settings");
    window.wait();
    assert!(window.harness.query_by_label("Search").is_none());
    core.conversation("The first", "Hello");
    window.see("Search");
    window.see("The first");
}
