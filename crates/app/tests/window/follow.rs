//! How the work of a conversation goes, from its row and from the title bar.

use super::Core;
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use std::fs;

const OF: &str = "Work details for The plan";

#[test]
fn the_work_of_a_conversation_opens_from_its_row() {
    let Some(core) = Core::paced("followed", 0) else { return };
    let calls = "/call\n".repeat(8);
    core.conversation("The plan", &format!("/tasks Count every bike; Oil the chains\n{calls}/hear"));
    core.conversation("The shed", "Hello");
    // Nobody asked for it.
    let mut window = core.window();
    window.click("The shed");
    window.hover("The plan");
    assert!(window.harness.query_by_label(OF).is_none());
    window.leaves();

    fs::write(core.folder.join("data/window.json"), r#"{ "toured": 8, "experiments": ["workDetails"] }"#).unwrap();
    let mut window = core.window();
    window.click("The shed");
    window.hover("The plan");
    window.click(OF);
    // It leads there, and says what goes on without a word more from the person.
    window.see("Steps and logs");
    window.see("1/2 tasks");
    window.see("Turn total ");
    window.see("Oil the chains");
    let steps = |window: &super::Window| window.harness.query_all_by_label_contains("fake_tool").count();
    let few = steps(&window);
    window.click("Show earlier steps");
    window.gone("Show earlier steps");
    assert!(steps(&window) > few, "{few} steps at first");
    window.key(Modifiers::NONE, Key::Escape);
    window.until("the end of the card", |window| window.query_all_by_label_contains("Steps and logs").next().is_none());
    // The same card is under the title.
    window.click(OF);
    window.see("Steps and logs");
    // The first measure of its agent makes the card longer, and what is under its edge cannot be clicked.
    window.see("CPU ");
    // Its last line is under its edge when it has more to say than room.
    window.turns_at(egui::pos2(998.0, 400.0), -600.0);
    window.click("Processes");
    window.until("the end of the card", |window| window.query_all_by_label_contains("Steps and logs").next().is_none());
    window.see("Hide the panel");
    window.click("Stop");
    window.gone(OF);
}
