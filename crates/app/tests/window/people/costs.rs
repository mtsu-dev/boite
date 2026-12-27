//! What the contacts cost while they move, and while nothing does.

use super::{
    super::{
        Window,
        speed::{frame, left_alone, told},
    },
    Pair,
};
use api::contacts::Say;
use egui::{Event, Modifiers, MouseWheelSource, MouseWheelUnit, TouchPhase, pos2, vec2};
use serde_json::json;
use std::time::Duration;

/// Goes up and down in it, then leaves it alone.
fn costs(window: &mut Window, what: &str) {
    window.wait();
    window.harness.event(Event::PointerMoved(pos2(640.0, 400.0)));
    let mut taken = Vec::new();
    for nth in 0..400 {
        window.harness.event(Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0.0, if nth % 200 < 100 { 60.0 } else { -60.0 }),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        });
        frame(window, &mut taken);
    }
    told(what, taken);
    println!("{what}, 20 s at rest: {} frames", left_alone(window, Duration::from_secs(20)));
}

#[test]
#[ignore = "a measure, not a check"]
fn speed_of_the_contacts() {
    let Some((pair, [ada_id, bob_id])) = Pair::met("speed-people") else { return };
    for nth in 0..80 {
        let text = format!("Message {nth}, about the colour of the shed and of what is in it");
        pair.bob.call::<Say>(json!({ "coreId": ada_id, "requestId": nth.to_string(), "text": text }));
    }
    pair.ada.opens(&bob_id, true);
    pair.bob_runs("threads ask --contact Ada --share May I see the shed?");
    pair.ada.wanted();
    let mut window = pair.ada.window();
    window.press("Contacts, ");
    window.press("Bob");
    // What he asks is over what he wrote, in a window of this width.
    window.click("Requests, 1");
    window.see("Message 79");
    costs(&mut window, "a contact");
    window.press("Activity, 1 needs you");
    window.see("May I see the shed?");
    costs(&mut window, "what is asked");
}
