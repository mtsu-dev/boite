//! The Whip: thrown, cracked, dropped, and counted by the core.

use super::{
    Core, Window,
    read::apart,
    speed::{frame, left_alone, told},
};
use api::{
    Time,
    whips::{Stats, StatsParams, Tally},
};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, accesskit::Role, pos2};
use egui_kittest::kittest::Queryable;
use std::time::Duration;

const THROW: &str = "Throw the whip";
const DROP: &str = "Drop the whip";

impl Core {
    fn cracks(&self) -> Tally {
        let edges = vec![Time(0), Time(i64::from(i32::MAX) * 1000)];
        self.runtime.block_on(self.client.call::<Stats>(&StatsParams { edges })).unwrap()
    }
}

impl Window<'_> {
    /// Whether the whip asked for a frame while the last one was drawn. News of the core asks for some of its own.
    fn swings(&mut self) -> bool {
        self.harness.run_steps(2);
        self.harness.ctx.repaint_causes().iter().any(|cause| cause.file.contains("whip"))
    }

    fn point(&mut self, to: Pos2) {
        self.harness.event(Event::PointerMoved(to));
        self.harness.step();
    }

    /// As a quick hand does, until the core counted as many.
    fn flick(&mut self, core: &Core, many: u64) {
        let start = std::time::Instant::now();
        while core.cracks().total < many {
            assert!(start.elapsed() < super::STUCK, "it never cracks");
            for nth in 0..12_u8 {
                self.point(pos2(if nth % 2 == 0 { 1000.0 } else { 240.0 }, 500.0));
            }
        }
    }
}

#[test]
fn a_person_cracks_the_whip_over_a_conversation() {
    // A crack has a sound.
    if !apart("whip::a_person_cracks_the_whip_over_a_conversation") {
        return;
    }
    let Some(core) = Core::paced("whip", 0) else { return };
    let thread = core.conversation("Bikes", "Hello");
    core.rests(thread);
    let mut window = core.window();
    window.click("Bikes");
    window.see("Hello");
    assert!(window.harness.query_by_label(THROW).is_none(), "it is there before anybody wants it");
    window.page("Appearance");
    window.flip("Whip");
    window.click("Back to conversations");
    window.see("Hello");
    window.click(THROW);
    window.see(DROP);
    window.flick(&core, 2);
    let tally = core.cracks();
    assert_eq!((tally.threads[0].thread_id, tally.unattributed), (thread, 0));

    // It hangs still, and needs no frame for that.
    window.point(pos2(640.0, 300.0));
    assert!(window.swings());
    window.harness.run_steps(200);
    assert!(!window.swings(), "it asks for frames while it hangs still");
    window.see(DROP);
    // Escape is for the rope alone.
    window.key(Modifiers::NONE, Key::Escape);
    window.see(THROW);

    // A press lets go of it, and does nothing to what is under the pointer.
    window.click(THROW);
    window.see(DROP);
    window.harness.step();
    let under = window.harness.get_by_label("Settings").rect().center();
    window.point(under);
    for pressed in [true, false] {
        let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
        window.harness.event(Event::PointerButton { pos: under, button, pressed, modifiers });
        window.harness.step();
    }
    window.see(THROW);
    assert!(window.harness.query_by_label("Back to conversations").is_none());
    window.harness.run_steps(60);
    assert!(!window.swings(), "nothing of it is left");

    // The tally is a part of what was spent, and leads to the conversation.
    let counted = core.cracks().total;
    window.page("Usage");
    window.see("Tokens, last 30 days");
    window.click("Show the Whip tally");
    window.see(&format!("{counted} cracks in 30 days"));
    window.see("Favourite target");
    assert!(window.harness.query_by_label("Tokens").is_none(), "what it does not count is still offered");
    window.part("7 days");
    window.see(&format!("{counted} cracks in 7 days"));
    window.click("Bikes");
    window.see("Hello");
}

#[test]
fn a_crack_over_no_conversation_counts_and_the_switch_takes_the_whip_away() {
    // A crack has a sound.
    if !apart("whip::a_crack_over_no_conversation_counts_and_the_switch_takes_the_whip_away") {
        return;
    }
    let Some(core) = Core::paced("whipless", 0) else { return };
    let mut window = core.window();
    window.page("Appearance");
    window.flip("Whip");
    window.click("Back to conversations");
    // It is at the foot of the list, which stays away until there is something to list or a person wants it. Before the
    // core said that there is nothing, the list is there.
    window.see("Work in a folder of mine");
    window.gone(THROW);
    window.key(Modifiers::COMMAND, Key::S);
    window.click(THROW);
    window.see(DROP);
    window.flick(&core, 1);
    let tally = core.cracks();
    assert_eq!((tally.threads.len(), tally.unattributed), (0, tally.total));
    window.key(Modifiers::NONE, Key::Escape);
    window.page("Appearance");
    window.flip("Whip");
    window.click("Back to conversations");
    window.gone(THROW);
}

/// What the looks cost: a page under the grain, the rope in a quick hand and hanging, a scene that moves, and one that
/// went still because nobody moved.
#[test]
#[ignore = "a measure, not a check"]
fn speed_of_the_looks() {
    // A crack has a sound.
    if !apart("whip::speed_of_the_looks") {
        return;
    }
    let Some(core) = Core::paced("speed-looks", 0) else { return };
    core.rests(core.conversation("Bikes", "Hello"));
    let mut window = core.window();
    window.page("Plugins");
    println!("the extensions");
    left_alone(&mut window, Duration::from_secs(10));
    let moves = |window: &mut Window, what: &str| {
        let mut taken = Vec::new();
        for nth in 0..300_u16 {
            let x = if nth / 4 % 2 == 0 { 1000.0 } else { 240.0 };
            window.harness.event(Event::PointerMoved(pos2(x, 400.0 + f32::from(nth % 7))));
            frame(window, &mut taken);
        }
        told(what, taken);
    };
    window.reach("Appearance");
    window.see("Theme");
    moves(&mut window, "a page in the dark theme");
    window.take(Role::RadioButton, "Grain");
    window.wait();
    moves(&mut window, "the same under the grain");
    left_alone(&mut window, Duration::from_secs(5));

    window.flip("Whip");
    window.click("Back to conversations");
    window.click("Bikes");
    window.see("Hello");
    moves(&mut window, "a conversation");
    window.click(THROW);
    window.see(DROP);
    moves(&mut window, "the same under the whip");
    window.harness.run_steps(200);
    left_alone(&mut window, Duration::from_secs(5));
    window.key(Modifiers::NONE, Key::Escape);

    window.switch("New conversation background");
    window.click("New conversation");
    window.wait();
    println!("a scene, until it is still");
    left_alone(&mut window, Duration::from_secs(40));
    println!("and then");
    assert!(left_alone(&mut window, Duration::from_secs(10)) <= 1);
}
