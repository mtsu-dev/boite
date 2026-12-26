//! How full a conversation is, what fills it, how long it is remembered, and the way to make room.

use super::Core;
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::{NodeT, Queryable};

#[test]
fn the_ring_says_what_is_left_and_makes_room() {
    let Some(core) = Core::paced("ring", 0) else { return };
    let thread = core.conversation("A long one", "/cached 7200 5000\n/context 1700\nMany words");
    core.rests(thread);
    let mut window = core.window();
    window.click("A long one");
    window.see("Many words");
    window.gone("Stop");
    // Its button says both, and a key opens what it holds.
    window.see("15% context left, Prompt cache warm, about 2\u{a0}h left");
    window.harness.get_by_label_contains("% context left").focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::Enter);
    for said in ["1,700 / 2,000 tokens", "300 tokens available", "Messages sent 1", "Compactions 0", "Cache lifetime 2\u{a0}h", "Read last turn 5,000"] {
        window.see(said);
    }
    // What it was measured from is one press further.
    assert!(window.harness.query_by_label_contains("Last measurement").is_none());
    window.click("About the measurement");
    window.see("Last measurement");
    assert!(window.harness.query_by_label("What the agent sees").is_none(), "this agent does not note it");

    window.until("the way to make room", |window| {
        let button = window.query_by_role_and_label(Role::Button, "Compact context");
        button.is_some_and(|button| !button.accesskit_node().is_disabled())
    });
    window.click("Compact context");
    window.gone("Compact context");
    window.until("more room", |_| core.threads()[0].context.as_ref().is_some_and(|read| read.tokens < 1_700));
    // Its size is said again, or that nothing measured it yet.
    window.until("the ring", |window| {
        let says = |text| window.query_by_label_contains(text).is_some();
        !says("1,700") && (says("% context left") || says("The new size is not measured yet"))
    });
}
