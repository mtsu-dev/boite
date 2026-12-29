//! What a person does in the page they watch, as a browser names it.

use api::browser::{Gesture, Point, PointerAction};
use egui::{Context, Event, EventFilter, Id, ImeEvent, Key, Modifiers, PointerButton, Pos2, Rect, Response, Ui, Vec2};

/// How far a press goes before it is no click any more.
const FAR: f32 = 8.0;
/// How soon and how near another click makes two of them.
const SOON: f64 = 0.45;
const NEAR: f32 = 6.0;
/// Two Escapes this close together give the keyboard back to the window. One alone goes to the page.
const TWICE: f64 = 0.6;
/// The most characters that go at once.
const TEXT: usize = 2000;

/// Something done in the page since the last frame.
pub enum Done {
    Did(Gesture),
    /// The selected text is wanted for the clipboard, and taken out of the page or not.
    Copy {
        cut: bool,
    },
}

/// What a person writes in, on the page.
pub fn page() -> Id {
    Id::unique("browser page")
}

/// Whether the keyboard is in the page, which has every key.
pub fn is_in_page(ctx: &Context) -> bool {
    ctx.memory(|memory| memory.has_focus(page()))
}

/// Where a point of the window is in the picture, from 0 to 1.
pub fn point(place: Rect, at: Pos2) -> Point {
    let part = ((at - place.min) / place.size()).clamp(Vec2::ZERO, Vec2::splat(1.0));
    Point { x: part.x.into(), y: part.y.into() }
}

/// The mouse and the keyboard of a person, from one frame to the next.
#[derive(Default)]
pub struct Hand {
    press: Option<Press>,
    /// Where they clicked last, when, and how many times in a row.
    clicked: Option<(Pos2, f64, u32)>,
    /// When Escape went to the page last, with nothing pressed since.
    escaped: Option<f64>,
}

/// The button that is down. The page hears of it once the mouse moves: a click goes there whole.
struct Press {
    from: Pos2,
    at: Pos2,
    shift: bool,
    is_down: bool,
}

/// What the mouse did, in the order it did it.
enum Mouse {
    To(Pos2),
    Pressed(Pos2, bool),
    Let(Pos2),
}

impl Mouse {
    const fn of(event: &Event) -> Option<Self> {
        match event {
            Event::PointerMoved(at) => Some(Self::To(*at)),
            Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers } => {
                Some(if *pressed { Self::Pressed(*pos, modifiers.shift) } else { Self::Let(*pos) })
            }
            _ => None,
        }
    }
}

impl Hand {
    /// `scrolls` unless the wheel moves the picture itself.
    pub fn does(&mut self, ui: &Ui, held: &Response, place: Rect, size: (u32, u32), scrolls: bool) -> Vec<Done> {
        let mut done: Vec<_> = self.points(ui, held, place, size).into_iter().map(Done::Did).collect();
        let by = ui.input(|input| input.smooth_scroll_delta());
        if let Some(at) = held.hover_pos().filter(|_| scrolls && by != Vec2::ZERO) {
            let by = -by * (size.0 as f32 / place.width());
            done.push(Done::Did(Gesture::Scroll { x: by.x.into(), y: by.y.into(), at: Some(point(place, at)) }));
        }
        if held.has_focus() {
            let filter = EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(held.id, filter));
            done.extend(self.types(ui, held));
        }
        done
    }

    fn points(&mut self, ui: &Ui, held: &Response, place: Rect, (width, height): (u32, u32)) -> Vec<Gesture> {
        let (all, is_down, now) = ui.input(|input| {
            let all: Vec<_> = input.events.iter().filter_map(Mouse::of).collect();
            (all, input.pointer.primary_down(), input.time)
        });
        let goes = |action, at, buttons| Gesture::Pointer { action, at: point(place, at), width, height, buttons };
        let (mut done, mut over) = (Vec::new(), None);
        // Something else may be drawn over the page, which has this one then.
        let takes = held.is_pointer_button_down_on() || held.clicked() || held.drag_stopped();
        for one in all {
            match one {
                Mouse::Pressed(at, shift) if takes && place.contains(at) => {
                    held.request_focus();
                    self.press = Some(Press { from: at, at, shift, is_down: false });
                }
                Mouse::Pressed(..) => {}
                Mouse::To(at) => match &mut self.press {
                    Some(press) => {
                        press.at = at;
                        if !press.is_down && press.from.distance(at) > FAR {
                            press.is_down = true;
                            done.push(goes(PointerAction::Down, press.from, None));
                        }
                        if press.is_down {
                            done.push(goes(PointerAction::Move, at, Some(1)));
                        }
                    }
                    None => over = Some(at),
                },
                Mouse::Let(at) => {
                    if let Some(press) = self.press.take() {
                        done.extend(self.ends(Press { at, ..press }, place, (width, height), now));
                    }
                }
            }
        }
        // The window may not have heard that it was let go.
        if let Some(press) = self.press.take_if(|_| !is_down) {
            done.extend(self.ends(press, place, (width, height), now));
        }
        if let Some(at) = over.filter(|at| !is_down && held.contains_pointer() && place.contains(*at)) {
            done.push(goes(PointerAction::Move, at, Some(0)));
        }
        done
    }

    /// The button is up: that was a click, or the end of a way.
    fn ends(&mut self, press: Press, place: Rect, (width, height): (u32, u32), now: f64) -> Vec<Gesture> {
        let Press { from, at, shift, is_down } = press;
        let goes = |action, at| Gesture::Pointer { action, at: point(place, at), width, height, buttons: None };
        if is_down {
            return vec![goes(PointerAction::Up, at)];
        }
        if from.distance(at) > FAR {
            return vec![goes(PointerAction::Down, from), goes(PointerAction::Up, at)];
        }
        // Two take the word that is there, and three its paragraph.
        let before = self.clicked.filter(|(last, when, _)| now - when < SOON && last.distance(at) <= NEAR);
        let count = before.map_or(1, |(.., count)| (count + 1).min(3));
        self.clicked = Some((at, now, count));
        vec![Gesture::Tap { at: point(place, at), width, height, count: Some(count), shift }]
    }

    fn types(&mut self, ui: &Ui, held: &Response) -> Vec<Done> {
        let mut done = Vec::new();
        let (events, now) = ui.input(|input| (input.events.clone(), input.time));
        for event in &events {
            if matches!(event, Event::Key { key: Key::Escape, pressed: true, modifiers: Modifiers::NONE, .. }) {
                if self.escaped.take().is_some_and(|before| now - before < TWICE) {
                    held.surrender_focus();
                    break;
                }
                self.escaped = Some(now);
            } else if matches!(event, Event::Text(_) | Event::Key { pressed: true, .. }) {
                self.escaped = None;
            }
            done.extend(typed(event));
        }
        done
    }
}

fn typed(event: &Event) -> Vec<Done> {
    let press = |key: String| Gesture::Press { keys: vec![key] };
    let did = match event {
        Event::Copy => return vec![Done::Copy { cut: false }],
        Event::Cut => return vec![Done::Copy { cut: true }],
        Event::Text(text) | Event::Ime(ImeEvent::Commit(text)) => match letter(text) {
            Some(key) => press(key),
            None => return written(text),
        },
        Event::Paste(text) => return written(text),
        Event::Key { key: Key::A, pressed: true, modifiers, .. } if modifiers.command_only() => Gesture::SelectAll,
        Event::Key { key, pressed: true, modifiers, .. } => match pressed(*key, *modifiers) {
            Some(key) => press(key),
            None => return Vec::new(),
        },
        _ => return Vec::new(),
    };
    vec![Done::Did(did)]
}

/// The key of one letter: a page may listen to its keys, and not every one writes in a field.
fn letter(text: &str) -> Option<String> {
    let mut letters = text.chars();
    match (letters.next()?, letters.next()) {
        (' ', None) => Some("Space".into()),
        // What needs two units is on no keyboard.
        (one, None) if !one.is_whitespace() && one.len_utf16() == 1 => Some(one.into()),
        _ => None,
    }
}

/// A text as a whole, in as many parts as it needs.
fn written(text: &str) -> Vec<Done> {
    let letters: Vec<char> = text.chars().collect();
    let parts = letters.chunks(TEXT).map(|part| Gesture::Text { text: part.iter().collect() });
    parts.map(Done::Did).collect()
}

/// A key by its name in a browser. What it writes comes as text.
fn pressed(key: Key, held: Modifiers) -> Option<String> {
    let name = match key {
        Key::ArrowLeft => "ArrowLeft",
        Key::ArrowRight => "ArrowRight",
        Key::ArrowUp => "ArrowUp",
        Key::ArrowDown => "ArrowDown",
        Key::Escape | Key::Tab if held.command => return None,
        Key::Enter
        | Key::Tab
        | Key::Escape
        | Key::Backspace
        | Key::Delete
        | Key::Insert
        | Key::Home
        | Key::End
        | Key::PageUp
        | Key::PageDown => key.name(),
        // Some keyboards write with Alt, alone or with Control.
        _ if held.command && !held.alt && key.name().len() == 1 => key.name(),
        _ => return None,
    };
    let held = [(held.command, "Control+"), (held.alt, "Alt+"), (held.shift, "Shift+")];
    let held: String = held.into_iter().filter(|(on, _)| *on).map(|(_, name)| name).collect();
    Some(held + if name.len() == 1 { name.to_lowercase() } else { name.to_string() }.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_has_the_name_a_browser_gives_it() {
        let held = Modifiers::COMMAND | Modifiers::SHIFT;
        assert_eq!(pressed(Key::Z, held).as_deref(), Some("Control+Shift+z"));
        assert_eq!(pressed(Key::ArrowDown, held).as_deref(), Some("Control+Shift+ArrowDown"));
        assert_eq!(pressed(Key::PageUp, Modifiers::NONE).as_deref(), Some("PageUp"));
        assert_eq!(pressed(Key::Delete, Modifiers::NONE).as_deref(), Some("Delete"));
        assert_eq!(pressed(Key::ArrowLeft, Modifiers::ALT).as_deref(), Some("Alt+ArrowLeft"));
        assert_eq!(pressed(Key::A, Modifiers::NONE), None, "a letter comes as text");
        assert_eq!(
            pressed(Key::Num2, Modifiers::COMMAND | Modifiers::ALT),
            None,
            "this one writes an @ in Switzerland"
        );
        assert_eq!(letter("@").as_deref(), Some("@"));
        assert_eq!(letter(" ").as_deref(), Some("Space"));
        assert_eq!(letter("né"), None, "a word is no key");
    }
}
