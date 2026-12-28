//! The size of all that the window shows, as `packages/ui/src/lib/zoom.ts` has it: Ctrl with plus, minus and zero, from
//! anywhere, and the wheel with what a person chose to hold on the page of the keys. Both walk the same steps.

use crate::{chords, pages::keyboard};
use egui::{Context, Event, Id, Key, Modifiers, MouseWheelUnit, Plugin, RawInput};
use std::mem;

/// Where it is kept, in percent.
pub const KEY: &str = "window.look.zoom";
pub const STEPS: [u16; 10] = [50, 67, 80, 90, WHOLE, 110, 125, 150, 175, 200];
pub const WHOLE: u16 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Smaller,
    /// Back to what it is at first.
    Whole,
    Larger,
}

/// The step after this one, or this one at an end.
pub fn step(now: u16, way: Way) -> u16 {
    match way {
        Way::Smaller => STEPS.into_iter().rev().find(|step| *step < now).unwrap_or(now),
        Way::Whole => WHOLE,
        Way::Larger => STEPS.into_iter().find(|step| *step > now).unwrap_or(now),
    }
}

/// Takes the keys and the wheel before anything else sees them: a terminal does not write them, and nothing scrolls.
#[derive(Default)]
pub struct Zoom {
    /// What is held for the wheel to change the size, once the person chose it.
    pub wheel: Option<Modifiers>,
    /// The page of the keys is on screen, which may listen for them.
    pub records: bool,
    ways: Vec<Way>,
    turn: Turn,
    /// What was held when the wheel turned for that page.
    turned: Option<Modifiers>,
}

impl Zoom {
    pub fn install(ctx: &Context) {
        // egui has steps of its own, which nothing would keep.
        ctx.options_mut(|options| options.zoom_with_keyboard = false);
        ctx.add_plugin(Self::default());
    }

    /// The size after what was asked for since the last time.
    pub fn walk(&mut self, now: u16) -> u16 {
        mem::take(&mut self.ways).into_iter().fold(now, step)
    }

    /// What was held when the wheel turned, for the page of the keys.
    pub fn recorded(&mut self) -> Option<Modifiers> {
        self.turned.take()
    }

    /// Whether it takes the event for itself.
    fn takes(&mut self, event: &Event, at: f64, [wheel, keys]: [bool; 2]) -> bool {
        match event {
            Event::Key { key, pressed: true, modifiers, .. } if !keys => {
                let way = way(*key, *modifiers);
                self.ways.extend(way);
                way.is_some()
            }
            Event::MouseWheel { unit, delta, modifiers, .. }
                if !wheel && self.wheel == Some(chords::own(*modifiers)) =>
            {
                let notches = match unit {
                    MouseWheelUnit::Line => delta.y,
                    MouseWheelUnit::Point => delta.y / 100.0,
                    MouseWheelUnit::Page => delta.y * 3.0,
                };
                self.ways.extend(self.turn.by(notches, at));
                true
            }
            _ => false,
        }
    }
}

impl Plugin for Zoom {
    fn debug_name(&self) -> &'static str {
        "zoom"
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        let listens = if self.records { keyboard::listens(ctx) } else { None };
        if let Some(for_the_wheel) = listens {
            input.events.retain(|event| match event {
                Event::MouseWheel { modifiers, .. } if for_the_wheel => {
                    self.turned = Some(chords::own(*modifiers));
                    false
                }
                _ => true,
            });
            return;
        }
        let at = input.time.unwrap_or_else(|| ctx.input(|input| input.time));
        let kept = [Own::Wheel, Own::Keys].map(|own| own.is_kept(ctx));
        input.events.retain(|event| !self.takes(event, at, kept));
    }
}

/// Shift may be held: on many keyboards plus is written with it.
fn way(key: Key, held: Modifiers) -> Option<Way> {
    if !(held.command || held.ctrl) || held.alt {
        return None;
    }
    match key {
        Key::Plus | Key::Equals => Some(Way::Larger),
        Key::Minus => Some(Way::Smaller),
        Key::Num0 => Some(Way::Whole),
        _ => None,
    }
}

/// The wheel, which turns at once by a step and then by one for each notch: a trackpad says many small ones.
#[derive(Default)]
struct Turn {
    is_larger: bool,
    turned: f32,
    last: Option<f64>,
}

/// How long it rests before it turns anew, in seconds.
const REST: f64 = 0.25;

impl Turn {
    fn by(&mut self, notches: f32, at: f64) -> Option<Way> {
        if notches == 0.0 {
            return None;
        }
        // Away from the person, as in a browser.
        let is_larger = notches > 0.0;
        let goes_on = self.last.replace(at).is_some_and(|last| at - last <= REST) && self.is_larger == is_larger;
        if goes_on {
            self.turned += notches.abs();
            if self.turned < 1.0 {
                return None;
            }
        }
        (self.is_larger, self.turned) = (is_larger, 0.0);
        Some(if is_larger { Way::Larger } else { Way::Smaller })
    }
}

/// What a part of the window has for itself: a picture under the pointer the wheel, the bar of a page the keys.
#[derive(Clone, Copy, Debug, Hash)]
pub enum Own {
    Wheel,
    Keys,
}

impl Own {
    fn id(self) -> Id {
        Id::unique("zoom").with(self)
    }

    /// Leaves them alone in the next frame.
    pub fn keep(self, ctx: &Context) {
        let now = ctx.cumulative_pass_nr();
        ctx.data_mut(|data| data.insert_temp(self.id(), now));
    }

    fn is_kept(self, ctx: &Context) -> bool {
        let now = ctx.cumulative_pass_nr();
        ctx.data(|data| data.get_temp::<u64>(self.id())).is_some_and(|at| now.saturating_sub(at) <= 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steps_end_where_they_end() {
        assert_eq!([Way::Smaller, Way::Whole, Way::Larger].map(|way| step(110, way)), [100, 100, 125]);
        assert_eq!((step(50, Way::Smaller), step(200, Way::Larger)), (50, 200));
        // One that another version kept is between two of them.
        assert_eq!((step(105, Way::Smaller), step(105, Way::Larger)), (100, 110));
    }

    #[test]
    fn plus_is_written_with_shift_or_not_and_never_with_alt() {
        let held = Modifiers::COMMAND;
        assert_eq!(way(Key::Equals, held), Some(Way::Larger));
        assert_eq!(way(Key::Plus, held | Modifiers::SHIFT), Some(Way::Larger));
        assert_eq!(way(Key::Num0, held | Modifiers::ALT), None);
        assert_eq!(way(Key::Minus, Modifiers::NONE), None);
    }

    #[test]
    fn one_notch_is_one_step_on_every_wheel() {
        let mut turn = Turn::default();
        assert_eq!(turn.by(1.0, 1.0), Some(Way::Larger));
        assert_eq!(turn.by(1.0, 1.1), Some(Way::Larger));
        // A trackpad: the first is a step, then ten tenths of a notch are another.
        let small: Vec<_> = (0..11).filter_map(|nth| turn.by(-0.101, 2.0 + f64::from(nth) * 0.01)).collect();
        assert_eq!(small, [Way::Smaller, Way::Smaller]);
        assert_eq!(turn.by(0.1, 2.12), Some(Way::Larger), "the other way is another turn");
        assert_eq!(turn.by(0.1, 2.5), Some(Way::Larger), "and so is one after a rest");
    }
}
