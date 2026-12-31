//! The folder of instructions and skills, and what Boite itself tells the agents.

use super::Core;
use api::{Empty, brain};
use app::App;
use egui::{Key, Modifiers, accesskit::Role};
#[cfg(unix)]
use egui_kittest::kittest::NodeT;
use egui_kittest::{Harness, kittest::Queryable};
use serde_json::json;
use std::fs;

#[test]
fn a_person_connects_their_folder_and_says_what_is_shared_of_it() {
    let Some(core) = Core::start("brain") else { return };
    let folder = core.folder.join("shared");
    fs::create_dir_all(folder.join("skills/review")).unwrap();
    fs::write(folder.join("AGENTS.md"), "Short answers.").unwrap();
    let skill = "---\nname: review\ndescription: Reads a change twice.\n---\nRead it.";
    fs::write(folder.join("skills/review/SKILL.md"), skill).unwrap();
    let config = || core.call::<brain::Get>(json!(Empty {})).config;
    let mut window = core.window();
    window.page("Instructions and skills");
    window.see("Connect your brain");
    window.see("Browse");
    window.fill("Brain folder", "not/whole");
    window.reach("Connect folder");
    window.see("Enter the full path of the folder, from the root of the disk.");
    window.fill("Brain folder", &core.folder.join("nowhere").display().to_string());
    window.reach("Connect folder");
    window.see("This folder does not exist or cannot be read on this machine.");
    window.fill("Brain folder", &folder.display().to_string());
    window.reach("Connect folder");
    // It is shared as soon as it is connected, and it is no repository.
    window.see("This folder is not a Git checkout");
    assert!(config().enabled);
    window.flip("Boite guide");
    window.until("the guide", |_| config().boite_guide == Some(false));
    window.reach("Skills  1");
    window.reach("review");
    window.see("Reads a change twice.");
    window.reach("Change folder");
    window.reach("Disconnect");
    window.see("Connect your brain");
    assert_eq!((config().path, config().enabled), (None, false));
}

#[test]
fn a_person_edits_what_boite_tells_the_agents_and_goes_back() {
    let Some(core) = Core::start("instructions") else { return };
    let edits = || core.settings().boite_instructions.unwrap_or_default();
    let mut window = core.window();
    window.page("Instructions and skills");
    window.reach("Conversation start");
    window.see("You run in Boite");
    window.reach_first("Edit");
    // Escape leaves the field, and gives up nothing of a long text.
    let field = |window: &Harness<App>| {
        let field = window.query_by_role_and_label(Role::MultilineTextInput, "Introduction");
        field.and_then(|field| field.value())
    };
    window.until("the field", |window| field(window).is_some());
    window.harness.get_by_role_and_label(Role::MultilineTextInput, "Introduction").type_text("And in verse.");
    window.harness.step();
    window.harness.step();
    window.key(Modifiers::NONE, Key::Escape);
    window.wait();
    assert!(field(&window.harness).is_some_and(|text| text.contains("And in verse.")));
    window.fill("Introduction", "You run in my Boite.");
    window.reach("Save");
    window.until("the edit", |_| edits().get("agent.intro").is_some_and(|text| text == "You run in my Boite."));
    window.see("Edited · 1");
    window.reach("Reset");
    window.reach("Confirm: Reset");
    window.until("no edit", |_| edits().is_empty());
    window.see("You run in Boite");
    // An empty one is left out, and one press gives them all back.
    window.reach_first("Edit");
    window.wait();
    window.key(Modifiers::COMMAND, Key::A);
    window.key(Modifiers::NONE, Key::Backspace);
    window.reach("Save");
    window.see("Left out: agents do not get this block.");
    window.reach("Reset all");
    #[cfg(unix)]
    core.stalled(|| {
        window.click("Confirm: Reset all");
        // Another change would start from the edits that are on their way out.
        window.until("one that waits", |window| {
            let reset = window.query_by_role_and_label(Role::Button, "Reset");
            reset.is_some_and(|reset| reset.accesskit_node().is_disabled())
        });
    });
    #[cfg(not(unix))]
    window.reach("Confirm: Reset all");
    window.until("their own texts", |_| edits().is_empty());
    // What Boite writes by itself is only read.
    window.reach("Coordination");
    window.see("Boite writes this text itself.");
}
