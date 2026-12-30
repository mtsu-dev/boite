//! A finger on a conversation takes it along, and lets it run on. egui does that for the pages that it scrolls itself.

use egui::{Id, Rect, Sense, Ui};

/// What is left of a speed after a second, in powers of e: a page slows down like that under iOS and Android.
const SLOWS: f32 = 2.0;
/// Slower than that, in points a second, it stands.
const STANDS: f32 = 12.0;

#[derive(Default)]
pub(super) struct Finger {
    /// How fast it runs on, in points a second.
    speed: f32,
}

impl Finger {
    /// How far the page goes in this frame. It is asked before anything is drawn on the page, which then has its presses.
    pub(super) fn takes(&mut self, ui: &Ui, view: Rect, page: Id) -> f32 {
        if !ui.input(egui::InputState::has_touch_screen) {
            return 0.0;
        }
        let held = ui.interact(view, page.with("finger"), Sense::DRAG);
        let (touched, by, speed, spent) = ui.input(|input| {
            let pointer = &input.pointer;
            (input.any_touches(), pointer.delta().y, pointer.velocity().y, input.stable_dt.min(0.1))
        });
        if held.dragged() {
            self.speed = 0.0;
            // A mouse beside that screen lights the words.
            return if touched { by } else { 0.0 };
        }
        if held.drag_stopped() {
            self.speed = speed;
        }
        if self.speed.abs() < STANDS {
            self.speed = 0.0;
            return 0.0;
        }
        ui.ctx().request_repaint();
        run(&mut self.speed, spent)
    }
}

/// How far it runs in this long.
fn run(speed: &mut f32, spent: f32) -> f32 {
    let was = *speed;
    *speed *= (-SLOWS * spent).exp();
    (was - *speed) / SLOWS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_as_far_at_any_pace() {
        let far = |frames: u32| {
            let mut speed = 1000.0;
            (0..frames).map(|_| run(&mut speed, 1.0 / frames as f32)).sum::<f32>()
        };
        assert!((far(30) - far(120)).abs() < 0.1, "{} {}", far(30), far(120));
        assert!((far(60) - 432.3).abs() < 0.5, "{}", far(60));
    }
}
