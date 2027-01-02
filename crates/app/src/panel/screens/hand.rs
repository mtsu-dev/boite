//! What a person does on a screen once they have its mouse and its keyboard.

use super::keys::{Keys, name};
use crate::pan;
use api::screens::{Act, Point};
use egui::{
    Context, Event, Id, ImeEvent, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, Rect, Response, TouchId,
    TouchPhase, Ui, Vec2,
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
    /// The keys drawn on the screen that are down, each with the finger on it, or the mouse.
    thumbs: Vec<(Option<TouchId>, &'static str)>,
    buttons: Vec<PointerButton>,
    /// The finger that is the mouse: others may hold the keys of a phone meanwhile.
    finger: Option<TouchId>,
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

/// Whether nothing covers it there.
fn is_on(what: &Response, at: Pos2) -> bool {
    what.interact_rect.contains(at) && what.ctx.layer_id_at(at).is_none_or(|layer| layer == what.layer_id)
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
        let (events, is_down, touches) =
            ui.input(|input| (input.events.clone(), input.pointer.any_down(), input.any_touches()));
        // egui makes a pointer of the first finger alone, which may be elsewhere.
        let by_fingers = touches || events.iter().any(|event| matches!(event, Event::Touch { .. }));
        // Something else may be drawn over the picture, which has the pointer then.
        let takes = held.contains_pointer() || held.is_pointer_button_down_on() || held.clicked();
        let mut done = Vec::new();
        for event in events {
            match event {
                Event::Touch { id, phase: TouchPhase::Start, pos, .. } if self.finger.is_none() && is_on(held, pos) => {
                    held.request_focus();
                    self.finger = Some(id);
                    self.at = pixel(place, size, pos);
                    self.buttons.push(PointerButton::Primary);
                    done.push(Act::Button { button: 1, down: true, at: self.at });
                }
                Event::Touch { id, phase, pos, .. } if self.finger == Some(id) => {
                    self.at = pixel(place, size, pos);
                    if phase == TouchPhase::Move {
                        done.push(Act::Move(self.at));
                    } else {
                        self.finger = None;
                        self.lets_go(|_| true, &mut done);
                    }
                }
                Event::PointerMoved(_) | Event::PointerButton { .. } if by_fingers => {}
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
        let is_held = if self.finger.is_some() { touches } else { is_down };
        if !is_held {
            self.finger = None;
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

    /// What the keyboard holds comes up.
    fn lift(&mut self, done: &mut Vec<Act>) {
        self.named.clear();
        done.extend(mem::take(&mut self.keys).into_iter().map(|key| Act::Key { key, down: false }));
    }

    fn key(&mut self, key: String, down: bool, done: &mut Vec<Act>) {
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

    /// A key drawn on the screen, down for as long as a finger is on it, wherever the others are. egui follows only the
    /// first one, and lets go of a button by itself when it is held for long.
    pub fn thumb(&mut self, button: &Response, key: &'static str, done: &mut Vec<Act>) {
        let holds = |hand: &Self| hand.thumbs.iter().any(|(_, held)| *held == key);
        let was_down = holds(self);
        // A screen reader clicks and holds nothing, and a touch may come and go within a frame.
        let mut came = button.clicked();
        let (events, is_pressed, touches) =
            button.ctx.input(|input| (input.events.clone(), input.pointer.any_down(), input.any_touches()));
        for event in events {
            match event {
                Event::Touch { id, phase: TouchPhase::Start, pos, .. } if is_on(button, pos) => {
                    self.thumbs.push((Some(id), key));
                    came = true;
                }
                Event::Touch { id, phase: TouchPhase::End | TouchPhase::Cancel, .. } => {
                    self.thumbs.retain(|held| *held != (Some(id), key));
                }
                Event::WindowFocused(false) => self.thumbs.retain(|(_, held)| *held != key),
                _ => {}
            }
        }
        let is_mouse = is_pressed && !touches;
        self.thumbs.retain(|(finger, held)| *held != key || if finger.is_some() { touches } else { is_mouse });
        if is_mouse && button.is_pointer_button_down_on() && !holds(self) {
            self.thumbs.push((None, key));
        }
        let is_down = holds(self);
        if !was_down && (is_down || came) {
            done.push(Act::Key { key: key.into(), down: true });
        }
        if !is_down && (was_down || came) {
            done.push(Act::Key { key: key.into(), down: false });
        }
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
    use TouchPhase::{End, Move, Start};
    use egui::{RawInput, Sense, TouchDeviceId, pos2, vec2};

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

    /// A window with the picture over two keys, one under the other, as a phone has them.
    struct Phone {
        ctx: Context,
        hand: Hand,
        time: f64,
        /// The finger that the pointer of egui follows, the first one.
        first: Option<u64>,
        done: Vec<Act>,
    }

    const PICTURE: Pos2 = pos2(100.0, 50.0);
    const LEFT: Pos2 = pos2(50.0, 125.0);
    const SPACE: Pos2 = pos2(50.0, 175.0);

    impl Phone {
        fn new() -> Self {
            let (ctx, hand) = (Context::default(), Hand::default());
            let mut phone = Self { ctx, hand, time: 0.0, first: None, done: Vec::new() };
            phone.frame(vec![]);
            phone
        }

        fn frame(&mut self, events: Vec<Event>) {
            let size = vec2(200.0, 200.0);
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, size));
            self.time += 1.0 / 60.0;
            let input = RawInput { screen_rect, time: Some(self.time), focused: true, events, ..RawInput::default() };
            let (hand, done) = (&mut self.hand, &mut self.done);
            let mut output = self.ctx.run_ui(input, |ui| {
                for (key, at) in [("Left", LEFT), ("space", SPACE)] {
                    let ground = Rect::from_center_size(at, vec2(80.0, 40.0));
                    hand.thumb(&ui.interact(ground, Id::unique(key), Sense::click()), key, done);
                }
                let place = Rect::from_center_size(PICTURE, vec2(200.0, 100.0));
                let held = ui.interact(place, screen(), Sense::click_and_drag());
                if held.clicked_elsewhere() {
                    held.surrender_focus();
                }
                done.extend(hand.does(ui, &held, place, place.size()).0);
            });
            output.textures_delta.clear();
        }

        /// What one finger does in a frame, as the window of a phone tells it: each of them, and the first as a mouse.
        fn finger(&mut self, id: u64, steps: &[(TouchPhase, Pos2)]) {
            let mut events = Vec::new();
            for (phase, pos) in steps.iter().copied() {
                events.push(Event::Touch { device_id: TouchDeviceId(0), id: TouchId(id), phase, pos, force: None });
                if *self.first.get_or_insert(id) != id {
                    continue;
                }
                let button = |pressed| Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                };
                match phase {
                    Start => events.extend([Event::PointerMoved(pos), button(true)]),
                    Move => events.push(Event::PointerMoved(pos)),
                    _ => {
                        events.extend([button(false), Event::PointerGone]);
                        self.first = None;
                    }
                }
            }
            self.frame(events);
        }

        fn rests(&mut self, seconds: f64) {
            for _ in 0..(seconds * 60.0) as u32 {
                self.frame(vec![]);
            }
        }

        /// In short, without the moves but the last.
        fn did(&mut self) -> Vec<String> {
            let acts = mem::take(&mut self.done).into_iter().map(|act| match act {
                Act::Key { key, down } => format!("{key} {down}"),
                Act::Button { button, down, at } => format!("{button} {down} {},{}", at.x, at.y),
                Act::Move(at) => format!("to {},{}", at.x, at.y),
                other => panic!("{other:?}"),
            });
            acts.collect()
        }
    }

    #[test]
    fn a_thumb_holds_a_key_while_another_finger_is_on_the_picture() {
        let mut phone = Phone::new();
        phone.finger(1, &[(Start, LEFT)]);
        phone.rests(2.0);
        assert_eq!(phone.did(), ["Left true"], "however long it is");
        phone.finger(2, &[(Start, PICTURE)]);
        phone.finger(2, &[(Move, PICTURE + vec2(20.0, 10.0))]);
        phone.finger(3, &[(Start, SPACE)]);
        phone.finger(3, &[(End, SPACE)]);
        phone.finger(2, &[(End, PICTURE + vec2(20.0, 10.0))]);
        let drags = ["1 true 100,50", "to 120,60", "space true", "space false", "1 false 120,60"];
        assert_eq!(phone.did(), drags);
        phone.finger(1, &[(End, LEFT)]);
        phone.rests(0.1);
        assert_eq!(phone.did(), ["Left false"]);
        // Nobody says that they came up once the window is behind another.
        phone.finger(1, &[(Start, LEFT)]);
        phone.finger(2, &[(Start, SPACE)]);
        phone.frame(vec![Event::WindowFocused(false)]);
        assert_eq!(phone.did(), ["Left true", "space true", "Left false", "space false"]);
    }

    #[test]
    fn a_finger_drags_on_the_picture_while_others_are_on_the_keys() {
        let mut phone = Phone::new();
        phone.finger(1, &[(Start, PICTURE)]);
        phone.finger(2, &[(Start, LEFT)]);
        phone.rests(1.0);
        phone.finger(2, &[(End, LEFT)]);
        phone.finger(1, &[(Move, PICTURE - vec2(20.0, 10.0))]);
        phone.finger(1, &[(End, PICTURE - vec2(20.0, 10.0))]);
        assert_eq!(phone.did(), ["1 true 100,50", "Left true", "Left false", "to 80,40", "1 false 80,40"]);
        // One that comes and goes within a frame was there.
        phone.finger(1, &[(Start, SPACE), (End, SPACE)]);
        phone.finger(1, &[(Start, PICTURE), (End, PICTURE)]);
        phone.rests(0.1);
        assert_eq!(phone.did(), ["space true", "space false", "1 true 100,50", "1 false 100,50"]);
    }

    #[test]
    fn a_mouse_and_a_screen_reader_press_the_keys_as_well() {
        let mut phone = Phone::new();
        let mouse = |pressed| {
            let button = PointerButton::Primary;
            vec![
                Event::PointerMoved(LEFT),
                Event::PointerButton { pos: LEFT, button, pressed, modifiers: Modifiers::NONE },
            ]
        };
        phone.frame(mouse(true));
        phone.rests(2.0);
        assert_eq!(phone.did(), ["Left true"]);
        phone.frame(mouse(false));
        phone.rests(0.1);
        assert_eq!(phone.did(), ["Left false"]);
        phone.frame(vec![Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Click,
            target_tree: egui::accesskit::TreeId::ROOT,
            target_node: Id::unique("space").accesskit_id(),
            data: None,
        })]);
        phone.rests(0.1);
        assert_eq!(phone.did(), ["space true", "space false"]);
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
