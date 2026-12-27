//! How full a conversation is, what fills it, how long it is remembered, and the way to make room.

use super::Core;
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::{self, NodeT, Queryable};

/// The pointer over the ring is enough to read what it holds, and its card goes with it unless it was pressed.
#[test]
fn the_card_of_the_ring_comes_with_the_pointer() {
    let Some(core) = Core::paced("near-ring", 0) else { return };
    let thread = core.conversation("A long one", "/context 1700\nMany words");
    core.rests(thread);
    let mut window = core.window();
    window.click("A long one");
    window.see("Context: 15% left");
    let says = || kittest::By::new().role(Role::Button).label_contains("Context: 15% left");
    let ring = |window: &egui_kittest::Harness<app::App>| window.query(says()).map(|ring| ring.rect());
    window.until("the ring", |window| ring(window).is_some());
    let at = ring(&window.harness).unwrap().center();
    let goes = |window: &mut super::Window, to| {
        window.harness.event(egui::Event::PointerMoved(to));
        window.harness.step();
    };
    goes(&mut window, at);
    window.see("300 tokens available");
    let away = egui::pos2(at.x, 120.0);
    goes(&mut window, away);
    window.gone("300 tokens available");
    window.hit("the ring", ring);
    window.see("300 tokens available");
    goes(&mut window, away);
    window.wait();
    window.see("300 tokens available");
}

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
    window.see("Context: 15% left, Prompt cache warm, about 2\u{a0}h left");
    window.harness.get_by_label_contains("% left").focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::Enter);
    for said in [
        "1,700 / 2,000 tokens",
        "300 tokens available",
        "Messages sent 1",
        "Compactions 0",
        "Cache lifetime 2\u{a0}h",
        "Read last turn 5,000",
    ] {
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
        !says("1,700") && (says("% left") || says("The new size is not measured yet"))
    });
}
