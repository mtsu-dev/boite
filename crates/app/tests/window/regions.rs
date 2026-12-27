//! The keys that go from one region of the window to the next.

use super::{Core, Window};
use app::App;
use egui::{Key, Modifiers, accesskit::Role, vec2};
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
