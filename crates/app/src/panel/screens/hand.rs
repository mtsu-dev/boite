//! What a person does on a screen once they have its mouse and its keyboard.

use super::keys::{Keys, name};
use crate::pan;
use api::screens::{Act, Point};
use egui::{
    Context, Event, Id, ImeEvent, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, Rect, Response, Ui, Vec2,
};
use std::mem;

/// Two Escapes this close together give everything back. One alone goes to the program.
const TWICE: f64 = 0.6;
/// The most notches that go at once, and letters.
const NOTCHES: f32 = 16.0;
const LETTERS: usize = 250;

/// The screen, when it has the keyboard.
pub fn screen() -> Id {
    Id::unique("agent screen")
}

/// Whether the keyboard is on a screen, which has every key.
pub fn is_on_screen(ctx: &Context) -> bool {
    ctx.memory(|memory| memory.has_focus(screen()))
}

/// What is down, and what is not whole yet.
#[derive(Default)]
pub struct Hand {
    keys: Vec<String>,
    /// Those of them that egui told by what they do: it may not say that they came up.
    named: Vec<String>,
    buttons: Vec<PointerButton>,
    at: Point,
    /// How far the wheel went since its last whole notch.
    turned: Vec2,
    escaped: Option<f64>,
}

/// The pixel of a screen of this `size` that is there in its picture.
fn pixel(place: Rect, size: Vec2, at: Pos2) -> Point {
    let last = (size - Vec2::splat(1.0)).max(Vec2::ZERO);
    let at = ((at - place.min) / place.size() * size).clamp(Vec2::ZERO, last);
    Point { x: at.x as u32, y: at.y as u32 }
}

const fn number(button: PointerButton) -> Option<u8> {
    match button {
        PointerButton::Primary => Some(1),
        PointerButton::Middle => Some(2),
        PointerButton::Secondary => Some(3),
        PointerButton::Extra1 | PointerButton::Extra2 => None,
    }
}

/// A text in as many parts as it needs.
pub fn written(text: &str) -> Vec<Act> {
    let letters: Vec<char> = text.chars().filter(|letter| !letter.is_control()).collect();
    letters.chunks(LETTERS).map(|part| Act::Text { text: part.iter().collect() }).collect()
}

impl Hand {
    /// What was done since the last frame, and whether the person gives everything back.
    pub fn does(&mut self, ui: &Ui, held: &Response, place: Rect, size: Vec2) -> (Vec<Act>, bool) {
        let ctx = ui.ctx();
        if held.contains_pointer() {
            pan::keep(ctx);
            crate::zoom::Own::Wheel.keep(ctx);
        }
        let mut done = self.points(ui, held, place, size);
        let (now, focused) = ui.input(|input| (input.time, input.focused));
        let gives_back = held.has_focus() && self.types(&Keys::taken(ctx), now, &mut done);
        // What comes up in another window, or in a field of this one, is not heard here.
        if gives_back || !focused || !held.has_focus() {
            self.lift(&mut done);
        }
        (done, gives_back)
    }

    fn points(&mut self, ui: &Ui, held: &Response, place: Rect, size: Vec2) -> Vec<Act> {
        let (events, is_down) = ui.input(|input| (input.events.clone(), input.pointer.any_down()));
        // Something else may be drawn over the picture, which has the pointer then.
        let takes = held.contains_pointer() || held.is_pointer_button_down_on() || held.clicked();
        let mut done = Vec::new();
        for event in events {
            match event {
                Event::PointerMoved(at) if !self.buttons.is_empty() || takes && place.contains(at) => {
                    self.at = pixel(place, size, at);
                    done.push(Act::Move(self.at));
                }
                Event::PointerButton { pos, button, pressed: true, .. } if takes && place.contains(pos) => {
                    let Some(number) = number(button) else { continue };
                    held.request_focus();
                    self.at = pixel(place, size, pos);
                    self.buttons.push(button);
                    done.push(Act::Button { button: number, down: true, at: self.at });
                }
                Event::PointerButton { pos, button, pressed: false, .. } if self.buttons.contains(&button) => {
                    self.at = pixel(place, size, pos);
                    self.lets_go(|one| one == button, &mut done);
                }
                Event::MouseWheel { unit, delta, .. } if held.contains_pointer() => {
                    self.turned -= match unit {
                        MouseWheelUnit::Line => delta,
                        MouseWheelUnit::Point => delta / 100.0,
                        MouseWheelUnit::Page => delta * 3.0,
                    };
                }
                _ => {}
            }
        }
        if !is_down {
            self.lets_go(|_| true, &mut done);
        }
        // The pointer may have come up over there, which only hears of whole notches.
        let whole = self.turned.clamp(Vec2::splat(-NOTCHES), Vec2::splat(NOTCHES));
        let (dx, dy) = (whole.x as i32, whole.y as i32);
        if (dx, dy) != (0, 0) {
            self.turned = Vec2::new(self.turned.x.fract(), self.turned.y.fract());
            done.push(Act::Scroll { at: self.at, dx, dy });
        }
        done
    }

    fn lets_go(&mut self, which: impl Fn(PointerButton) -> bool, done: &mut Vec<Act>) {
        for button in self.buttons.extract_if(.., |button| which(*button)).filter_map(number) {
            done.push(Act::Button { button, down: false, at: self.at });
        }
    }

    fn lift(&mut self, done: &mut Vec<Act>) {
        self.named.clear();
        done.extend(mem::take(&mut self.keys).into_iter().map(|key| Act::Key { key, down: false }));
    }

    pub fn key(&mut self, key: String, down: bool, done: &mut Vec<Act>) {
        // One that is held comes again and again, and one may come up that went down elsewhere.
        if down == self.keys.contains(&key) {
            return;
        }
        if down {
            self.keys.push(key.clone());
        } else {
            self.keys.retain(|one| *one != key);
            self.named.retain(|one| *one != key);
        }
        done.push(Act::Key { key, down });
    }

    /// Says whether the person asked for the keyboard back.
    fn types(&mut self, events: &[Event], now: f64, done: &mut Vec<Act>) -> bool {
        for event in events {
            match event {
                Event::Key { key, physical_key, pressed, modifiers, .. } => {
                    // Nobody said yet which of them only repeat one that is held.
                    let is_held = self.keys.iter().any(|one| one == "Escape");
                    if *pressed && !(*key == Key::Escape && is_held) {
                        let is_out = *key == Key::Escape && *modifiers == Modifiers::NONE;
                        let before = mem::replace(&mut self.escaped, is_out.then_some(now));
                        if is_out && before.is_some_and(|before| now - before < TWICE) {
                            return true;
                        }
                    }
                    let Some(name) = name(*key, *physical_key) else { continue };
                    if !pressed {
                        self.comes_up(&name, done);
                    }
                    self.key(name, *pressed, done);
                }
                Event::Copy => self.named("c", done),
                Event::Cut => self.named("x", done),
                Event::Paste(_) | Event::PasteImage(_) => self.named("v", done),
                // What a key writes is its own business there. A phone writes without any.
                Event::Text(text) if self.keys.is_empty() => done.extend(written(text)),
                Event::Ime(ImeEvent::Commit(text)) => done.extend(written(text)),
                _ => {}
            }
        }
        false
    }

    /// A key that egui told by what it does with the one that is held beside it.
    fn named(&mut self, key: &str, done: &mut Vec<Act>) {
        self.named.push(key.into());
        self.key(key.into(), true, done);
    }

    /// What one that is held beside others takes up with it.
    fn comes_up(&mut self, name: &str, done: &mut Vec<Act>) {
        // A Mac never says which keys came up while Command was down.
        if name.starts_with("Super") {
            return self.lift(done);
        }
        if name.starts_with("Control") || name.starts_with("Shift") {
            for key in mem::take(&mut self.named) {
                self.key(key, false, done);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    fn press(key: Key, pressed: bool) -> Event {
        Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }
    }

    fn typed(hand: &mut Hand, now: f64, events: &[Event]) -> (Vec<(String, bool)>, bool) {
        let mut done = Vec::new();
        let gives_back = hand.types(events, now, &mut done);
        let keys = done.into_iter().map(|act| match act {
            Act::Key { key, down } => (key, down),
            Act::Text { text } => (text, true),
            other => panic!("{other:?}"),
        });
        (keys.collect(), gives_back)
    }

    #[test]
    fn a_hand_points_at_the_pixel_of_the_screen() {
        let (place, size) = (Rect::from_min_size(pos2(10.0, 20.0), vec2(320.0, 180.0)), vec2(1280.0, 720.0));
        assert_eq!(pixel(place, size, pos2(170.0, 110.0)), Point { x: 640, y: 360 });
        assert_eq!(pixel(place, size, pos2(900.0, 0.0)), Point { x: 1279, y: 0 }, "never past the last one");
    }

    #[test]
    fn a_key_is_held_until_it_comes_up() {
        let (mut hand, is) = (Hand::default(), |key: &str, down| (key.to_string(), down));
        let held = [press(Key::W, true), Event::Text("w".into()), press(Key::W, true)];
        assert_eq!(typed(&mut hand, 0.0, &held).0, [is("w", true)], "held, it is one");
        assert_eq!(typed(&mut hand, 1.0, &[press(Key::W, false), press(Key::E, false)]).0, [is("w", false)]);
        // Control with C is told as a copy, and the letter may never be told to come up.
        let copies = [press(Key::ControlLeft, true), Event::Copy];
        assert_eq!(typed(&mut hand, 2.0, &copies).0, [is("Control_L", true), is("c", true)]);
        let up = typed(&mut hand, 3.0, &[press(Key::ControlLeft, false)]).0;
        assert_eq!(up, [is("c", false), is("Control_L", false)]);
        assert_eq!(typed(&mut hand, 4.0, &[Event::Text("né".into())]).0, [is("né", true)], "a phone has no keys");
    }

    #[test]
    fn two_escapes_in_a_row_give_it_back_and_one_goes_there() {
        let mut hand = Hand::default();
        let escape = [press(Key::Escape, true), press(Key::Escape, true), press(Key::Escape, false)];
        let (done, gives_back) = typed(&mut hand, 0.0, &escape);
        assert!(done.len() == 2 && !gives_back);
        assert!(!typed(&mut hand, 2.0, &escape).1, "too late");
        assert!(!typed(&mut hand, 2.1, &[press(Key::A, true), press(Key::A, false)]).1);
        assert!(!typed(&mut hand, 2.2, &escape).1, "something else was typed between");
        assert!(typed(&mut hand, 2.5, &escape).1);
    }
}
