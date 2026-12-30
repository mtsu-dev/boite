//! What comes into the window does so in a fraction of a second, once, and then no frame is drawn.

use super::{Core, Window, speed::left_alone};
use egui::{Event, Id, Key, Modifiers, MouseWheelUnit, Shape, TouchPhase, pos2, vec2};
use egui_kittest::kittest::Queryable;
use std::time::Duration;

/// How strong a text is that says this, the weakest of them.
fn strength(shape: &Shape, text: &str) -> Option<f32> {
    match shape {
        Shape::Vec(all) => all.iter().filter_map(|one| strength(one, text)).reduce(f32::min),
        Shape::Text(one) if one.galley.text().contains(text) => Some(one.opacity_factor),
        _ => None,
    }
}

impl Window<'_> {
    fn strength(&self, text: &str) -> Option<f32> {
        self.harness.output().shapes.iter().filter_map(|one| strength(&one.shape, text)).reduce(f32::min)
    }

    /// Whether the system of the person asks for no motion: all is in its place at once then.
    fn is_still(&self) -> bool {
        self.harness.ctx.data(|data| data.get_temp(Id::unique("still"))).unwrap_or(false)
    }

    /// Waits for it, and sees it come.
    #[track_caller]
    fn comes(&mut self, text: &str) {
        for _ in 0..600 {
            if self.strength(text).is_some() {
                break;
            }
            let _ = self.woken.recv_timeout(Duration::from_millis(20));
            self.harness.step();
        }
        self.rises(text);
    }

    /// Sees it on its way, then in its place.
    #[track_caller]
    fn rises(&mut self, text: &str) {
        let first = self.strength(text).unwrap_or_else(|| panic!("{text} never came"));
        assert_eq!(first < 1.0, !self.is_still(), "{text} is there with {first} of its strength");
        // The answer may say it too, and rises a little after the question.
        let is_there = (0..30).any(|_| {
            self.harness.step();
            self.strength(text) == Some(1.0)
        });
        assert!(is_there, "{text} is still on its way");
    }

    #[track_caller]
    fn rests(&mut self) {
        let frames = left_alone(self, Duration::from_secs(1));
        assert!(frames <= 1, "{frames} frames were drawn of what is in its place");
    }
}

#[test]
fn a_message_rises_as_it_comes_and_one_that_was_there_does_not() {
    let Some(core) = Core::paced("comes-said", 0) else { return };
    let thread = core.conversation("Count", "One bike");
    core.rests(thread);
    let mut window = core.window();
    window.see("Count");
    window.harness.get_all_by_label("Count").next().unwrap().click();
    for _ in 0..600 {
        let _ = window.woken.recv_timeout(Duration::from_millis(20));
        window.harness.step();
        if let Some(strong) = window.strength("One bike") {
            assert_eq!(strong, 1.0, "what was said before comes as if it was new");
            break;
        }
    }
    window.wait();
    core.goes_on(thread, "Two bikes");
    window.comes("Two bikes");
    assert_eq!(window.strength("One bike"), Some(1.0));
    window.rests();
}

#[test]
fn what_waits_rises_over_the_box() {
    let Some(core) = Core::paced("comes-waits", 0) else { return };
    core.conversation("Count", "Hello\n/pause 60000");
    let mut window = core.window();
    window.click("Count");
    window.see("Hello");
    window.write("And the red ones?");
    // The box said it too until now: what is looked at begins with what can be heard of it.
    for _ in 0..600 {
        if window.harness.query_all_by_label_contains("And the red ones?").next().is_some() {
            break;
        }
        let _ = window.woken.recv_timeout(Duration::from_millis(20));
        window.harness.step();
    }
    window.rises("And the red ones?");
}

#[test]
fn the_way_to_the_end_rises_over_the_conversation() {
    let Some(core) = Core::paced("comes-jump", 0) else { return };
    let long = (0..300).fold("/say ".to_string(), |all, nth| format!("{all}Bike {nth} of the shelf.  "));
    let thread = core.conversation("Count", &long);
    core.rests(thread);
    let mut window = core.window();
    window.click("Count");
    // It opens where the reading stopped, and the way to the end comes with it: only one that comes later is looked at.
    window.see("1 new message");
    window.hit("1 new message", |window| window.query_by_label("1 new message").map(|link| link.rect()));
    window.gone("1 new message");
    window.wait();
    window.harness.event(Event::PointerMoved(pos2(800.0, 300.0)));
    window.harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, 600.0),
        phase: TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    window.comes("Jump to newest");
    window.rests();
}

#[test]
fn a_page_of_the_panel_fades_into_the_place_of_another_and_not_with_the_panel() {
    let Some(core) = Core::paced("comes-panel", 0) else { return };
    let thread = core.conversation("Count", "One bike");
    core.rests(thread);
    let mut window = core.window();
    window.click("Count");
    window.see("One bike");
    window.click("Panel");
    window.see("Open a panel");
    assert_eq!(window.strength("Open a panel"), Some(1.0), "it comes with the panel, and once more by itself");
    // Its letter, since nothing is being written.
    window.key(Modifiers::NONE, Key::F);
    window.comes("Filter files");
    // The core may still have something to say of these files.
    window.wait();
    window.rests();
}
