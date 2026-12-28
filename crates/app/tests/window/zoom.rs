//! The size of all of the window: the keys, the wheel once a person chose what to hold, and what is kept of it.

use super::{Core, Window};
use api::{Empty, keybindings};
use egui::{Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, TouchPhase, accesskit::Role, vec2};
use egui_kittest::kittest::Queryable;
use serde_json::json;

impl Window<'_> {
    fn is_at(&mut self, percent: u16) {
        self.until(&format!("{percent} %"), |window| {
            (window.ctx.zoom_factor() - f32::from(percent) / 100.0).abs() < 0.001
        });
    }

    fn turn(&mut self, notches: f32, held: Modifiers) {
        self.harness.event(Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, notches),
            phase: TouchPhase::Move,
            modifiers: held,
            source: MouseWheelSource::Unknown,
        });
        self.harness.step();
    }
}

#[test]
fn the_keys_walk_the_steps_from_anywhere_and_it_stays() {
    let Some(core) = Core::paced("larger", 0) else { return };
    core.rests(core.conversation("Bikes", "Hello"));
    let mut window = core.window();
    window.click("Bikes");
    window.see("Hello");
    // The keyboard is in the composer, which writes none of it.
    window.key(Modifiers::COMMAND, Key::Equals);
    window.is_at(110);
    window.until("it is kept", |_| core.kept()["look"]["zoom"] == 110);
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Plus);
    window.is_at(125);
    // The page of it walks the same steps.
    window.page("Appearance");
    window.reach("Larger");
    window.is_at(150);
    window.key(Modifiers::COMMAND, Key::Minus);
    window.key(Modifiers::COMMAND, Key::Minus);
    window.is_at(110);
    drop(window);

    let mut window = core.window();
    window.is_at(110);
    window.key(Modifiers::COMMAND, Key::Num0);
    window.is_at(100);
    window.until("it is kept", |_| core.kept()["look"]["zoom"] == 100);
    for _ in 0..12 {
        window.key(Modifiers::COMMAND, Key::Minus);
    }
    window.is_at(50);
}

#[test]
fn the_wheel_does_it_with_what_a_person_chose_to_hold() {
    let Some(core) = Core::start("wheeled") else { return };
    let own = || {
        let known = core.runtime.block_on(core.client.call::<keybindings::Get>(&Empty {})).unwrap();
        json!(known.bindings)
    };
    let mut window = core.window();
    window.page("Keyboard");
    window.turn(1.0, Modifiers::COMMAND);
    // It is far down the page, which draws what is near only.
    window.see("Filter commands");
    window.harness.get_by_role_and_label(Role::TextInput, "Filter commands").focus();
    window.harness.step();
    window.harness.get_by_role_and_label(Role::TextInput, "Filter commands").type_text("wheel");
    window.reach("Interface size with the wheel, Not set");
    window.see("Hold the keys and turn the wheel");
    assert_eq!(window.harness.ctx.zoom_factor(), 1.0, "nobody chose it yet");
    // Alone it scrolls, and a key is no wheel: the line says so and goes on listening.
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::F9);
    window.see("This one runs on the wheel");
    window.turn(1.0, Modifiers::ALT);
    window.until("it is chosen", |_| own() == json!({ "zoom-wheel": "alt+wheel" }));
    // The core knows it before the window has its answer.
    window.see("Interface size with the wheel, Alt+Wheel");
    window.turn(1.0, Modifiers::ALT);
    window.is_at(110);
    window.turn(-1.0, Modifiers::ALT);
    window.is_at(100);
    window.turn(1.0, Modifiers::COMMAND);
    window.page("Appearance");
    let says = "Alt+Wheel";
    window.until(says, |window| window.query_all_by_label_contains(says).next().is_some());
    assert_eq!(window.harness.ctx.zoom_factor(), 1.0, "another key does it");
}
