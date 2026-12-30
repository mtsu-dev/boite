//! The keys that go from one region of the window to the next.

use super::{Core, Window, cards::keeps, clicks::SORTED};
use app::App;
use egui::{Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, TouchPhase, accesskit::Role, pos2, vec2};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};

/// Whether this has the keyboard.
fn has(window: &Harness<App>, role: Role, name: &str) -> bool {
    let held = window.query_by(|node| node.is_focused());
    held.is_some_and(|held| {
        let held = held.accesskit_node();
        // A text that is only read is a value.
        held.role() == role && held.label().or_else(|| held.value()).unwrap_or_default().contains(name)
    })
}

impl Window<'_> {
    fn arrives(&mut self, with: Modifiers, role: Role, name: &str) {
        self.key(with, Key::F6);
        self.until(&format!("the keyboard on {role:?} {name}"), |window| has(window, role, name));
        // It stays there.
        self.harness.run_steps(3);
        assert!(has(&self.harness, role, name));
    }

    /// Goes from region to region until the keyboard is there.
    #[track_caller]
    fn comes_to(&mut self, name: &str) {
        let mut met = Vec::new();
        for _ in 0..4 {
            self.key(Modifiers::NONE, Key::F6);
            self.harness.run_steps(4);
            if has(&self.harness, Role::Button, name) {
                return;
            }
            met.extend(self.harness.query_by(|node| node.is_focused()).map(|node| node.accesskit_node().label()));
        }
        panic!("the keyboard never comes to {name}, but to {met:?}");
    }

    /// Turns the wheel to the head of the list, where this is.
    fn goes_up(&mut self, name: &str) {
        self.harness.event(Event::PointerMoved(pos2(150.0, 150.0)));
        let (unit, phase, source) = (MouseWheelUnit::Point, TouchPhase::Move, MouseWheelSource::Wheel);
        let (delta, modifiers) = (vec2(0.0, 9000.0), Modifiers::NONE);
        self.harness.event(Event::MouseWheel { unit, delta, phase, source, modifiers });
        self.until(name, |window| window.query_by_role_and_label(Role::Button, name).is_some());
        self.points_away();
    }
}

#[test]
fn the_keyboard_goes_from_region_to_region() {
    let Some(core) = Core::paced("regions", 0) else { return };
    for title in ["One", "Two", "Three", "Four", "Five", "Six"] {
        core.rests(core.conversation(title, &format!("{title} is said")));
    }
    let (next, before) = (Modifiers::NONE, Modifiers::SHIFT);
    let mut window = core.window();
    window.click("Six");
    window.see("Six is said");
    window.key(Modifiers::COMMAND | Modifiers::ALT, Key::B);
    window.see("Open a panel");
    // After the last region, it begins again with the first.
    window.arrives(next, Role::Button, "Six");
    window.arrives(next, Role::Label, "Latest message");
    window.arrives(next, Role::MultilineTextInput, "");
    window.arrives(next, Role::Button, "Subagents");
    window.key(Modifiers::NONE, Key::F);
    window.see("This conversation's folder is empty");
    window.arrives(next, Role::Button, "Files");
    window.arrives(next, Role::Button, "Six");
    window.arrives(next, Role::Label, "Latest message");
    window.arrives(next, Role::MultilineTextInput, "");
    window.arrives(before, Role::Label, "Latest message");
    window.arrives(before, Role::Button, "Six");
    window.arrives(before, Role::Button, "Files");
    window.arrives(before, Role::MultilineTextInput, "");
    // What covers the window keeps it.
    window.key(Modifiers::COMMAND, Key::K);
    window.until("the search", |window| has(window, Role::TextInput, ""));
    window.key(next, Key::F6);
    window.harness.run_steps(3);
    assert!(has(&window.harness, Role::TextInput, ""));
    window.key(Modifiers::NONE, Key::Escape);
    window.until("the box", |window| has(window, Role::MultilineTextInput, ""));
    // The one on screen can be under the foot of the list, where nothing is drawn.
    window.harness.set_size(vec2(1280.0, 300.0));
    for _ in 0..5 {
        window.key(Modifiers::ALT, Key::ArrowDown);
    }
    window.see("One is said");
    window.arrives(before, Role::Label, "Latest message");
    window.arrives(before, Role::Button, "One");
    let row = window.harness.query_by(|node| node.is_focused()).unwrap().rect();
    assert!(row.top() > 40.0 && row.bottom() <= 260.0, "{row:?}");
}

#[test]
fn the_keyboard_goes_to_what_a_mochi_has_in_hand() {
    let Some(core) = keeps("regions-mochi", SORTED) else { return };
    let basil = core.mochi("Basil", None);
    core.mochis_rest();
    core.quiet("Garden", 7);
    for nth in 0..7 {
        core.puts_on_desk(basil, core.titled(&format!("Garden {nth}")).id, true);
    }
    let stack = "Basil: 7 conversations";
    let mut window = core.window();
    // Its project is folded: the list has it under the mochi alone.
    window.click("Garden");
    window.press(stack);
    window.press("Garden 6");
    window.wait();
    // Its row is out of sight, where nothing is drawn.
    window.harness.set_size(vec2(1280.0, 300.0));
    window.goes_up(stack);
    window.comes_to("Garden 6");
    let row = window.harness.query_by(|node| node.is_focused()).unwrap().rect();
    assert!(row.top() > 40.0 && row.bottom() <= 260.0, "{row:?}");
    // Folded again, that line stands for it.
    window.goes_up(stack);
    window.press(stack);
    window.comes_to(stack);
}
