//! What stands one under another in a conversation has its room, and none of it is what only an agent reads.

use super::{Core, Window};
use api::{threads, turns};
use egui_kittest::kittest::Queryable;
use serde_json::json;

/// The room between two texts of these words, from the end of the first to the top of the other.
fn between(window: &Window, over: &str, under: &str) -> f32 {
    let place = |text| window.harness.get_by_label(text).rect();
    place(under).top() - place(over).bottom()
}

#[test]
fn what_belongs_together_stands_closer_than_two_turns() {
    let Some(core) = Core::paced("stands", 0) else { return };
    let thread = core.conversation("Bread", "/say It is warm.");
    core.rests(thread);
    core.call::<turns::Start>(json!({ "threadId": thread, "prompt": "/say It is cut." }));
    core.rests(thread);
    let mut window = core.window();
    window.click("Bread");
    window.see("It is cut.");
    window.wait();
    // Over the first answer stands the line of what is new.
    let (answer, turn) =
        (between(&window, "/say It is cut.", "It is cut."), between(&window, "It is warm.", "/say It is cut."));
    // A bubble keeps 14 points around its words, and a turn ends on a line.
    assert!((56.0..66.0).contains(&answer), "an answer is {answer} under its prompt");
    assert!((84.0..110.0).contains(&turn), "the next prompt is {turn} under an answer");
}

#[test]
fn a_summary_is_a_line_and_not_a_command() {
    let Some(core) = Core::paced("summed", 0) else { return };
    let thread = core.conversation("Bread", "/context 1700\nIt is warm.");
    core.rests(thread);
    core.call::<threads::Compact>(json!({ "threadId": thread }));
    let mut window = core.window();
    window.click("Bread");
    window.see("Older messages summarized to make room");
    assert!(!window.says("/compact"), "it is what the agent was told");
    assert!(window.harness.query_by_label("Summarizing older messages to make room").is_none(), "it is over");
}
