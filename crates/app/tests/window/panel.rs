//! What a person opens beside a conversation.

use super::Core;
use egui::{Key, Modifiers, accesskit::Role, vec2};
use egui_kittest::kittest::Queryable;
use std::fs;

#[test]
fn a_person_reads_a_file_beside_a_conversation() {
    let Some(core) = Core::start("beside") else { return };
    core.conversation("Read with me", "/tool one\nIt is in the notes");
    fs::create_dir_all(core.folder.join("site/notes")).unwrap();
    fs::write(core.folder.join("site/notes/today.md"), "# Bikes\n\nEleven at the station.").unwrap();
    let mut window = core.window();
    window.click("Read with me");
    window.see("Worked for");
    window.click("Panel");
    window.see("Open a panel");
    // Its letter, since nothing is being written.
    window.key(Modifiers::NONE, Key::F);
    window.click("notes");
    window.click("today.md");
    window.see("Eleven at the station.");
    window.click("Show the source");
    window.see("# Bikes");
    window.key(Modifiers::COMMAND, Key::W);
    window.click("notes");
    window.key(Modifiers::COMMAND | Modifiers::ALT, Key::B);
    window.gone("Hide the panel");
    // It opens as it was left, here and in a window that begins.
    drop(window);
    let mut window = core.window();
    window.click("Read with me");
    window.click("Panel");
    window.see("Files of the working folder");
}

#[test]
fn a_person_plans_what_there_is_to_do() {
    let Some(core) = Core::start("tasks") else { return };
    core.conversation("Plan it", "/tasks Count every bike; Oil the chains");
    let mut window = core.window();
    window.click("Plan it");
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::K);
    window.see("Oil the chains");
    window.harness.get_by_role(Role::TextInput).focus();
    window.harness.step();
    window.harness.get_by_role(Role::TextInput).type_text("Paint the station");
    window.key(Modifiers::NONE, Key::Enter);
    window.click("Confirm that it is done: Paint the station");
    window.see("Back to do: Paint the station");
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::K);
    window.gone("Hide the panel");
}

#[test]
fn a_narrow_window_puts_the_panel_over_the_conversation() {
    let Some(core) = Core::start("narrow") else { return };
    core.conversation("In a corner", "The first words");
    let mut window = core.window();
    window.click("In a corner");
    window.see("Worked for");
    window.harness.set_size(vec2(960.0, 700.0));
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::F);
    window.see("Files of the working folder");
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Hide the panel");
    window.see("The first words");
}

#[test]
fn a_person_reads_what_two_agents_wrote_and_what_runs() {
    let Some(core) = Core::paced("between", 60) else { return };
    let station = core.conversation("The station", "Here");
    let mut window = core.window();
    // Its agent writes for some seconds, and is gone after.
    let long = "one more bike ".repeat(40);
    core.conversation("The bikes", &format!("/run boite send {station} How many are there?\n{long}"));
    window.click("The bikes");
    window.click("Panel");
    window.see("Open a panel");
    window.key(Modifiers::NONE, Key::T);
    window.see("At work");
    window.click("Open a panel");
    window.key(Modifiers::NONE, Key::M);
    window.see("Sent to");
    window.click("Processes");
    window.see("No longer running");
}
