//! What a person does over a page, and with the keyboard in it, told to the page in its own points.

use super::keys;
use crate::web::ground;
use egui::{
    Context, Event, EventFilter, Id, ImeEvent, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, Rect, Vec2,
    output::IMEOutput, pos2, vec2,
};
use page::Ask;

/// While the keyboard is in a page, none of these leads from it to another place of ours.
const ALL: EventFilter = EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };

#[derive(Default)]
pub struct Hands {
    /// The pointer is over it, and where it was last.
    over: bool,
    at: [f32; 2],
    /// The buttons that went down in it.
    down: Vec<PointerButton>,
    /// The button that led it back or forth, until it comes up.
    stepped: Option<PointerButton>,
    /// The keys that went down in it: where they are, and what they were.
    keys: Vec<(u16, u32)>,
    held: Modifiers,
    /// The window went behind another one while the page had the keyboard.
    away: bool,
    /// Where the person pressed last: what an input method shows goes there.
    pressed: Option<Pos2>,
}

impl Hands {
    pub const fn is_over(&self) -> bool {
        self.over
    }

    /// Whether a button that went down in it still is.
    pub fn presses(&self) -> bool {
        !self.down.is_empty()
    }

    fn mask(&self, keys: Modifiers) -> u32 {
        self.down.iter().fold(keys::held(keys), |all, button| all | keys::button(*button).1)
    }

    /// Tells the page what the pointer did in this frame. Says whether the keyboard goes to it, or away from it.
    pub fn over(&mut self, ctx: &Context, id: Id, place: Rect, holds: bool, tell: impl Fn(Ask)) -> Option<bool> {
        let floor = ctx.read_response(id);
        let (events, focused, at) =
            ctx.input(|input| (input.events.clone(), input.focused, input.pointer.latest_pos()));
        let is_in = |at: Pos2| place.contains(at) && floor.as_ref().is_some_and(|floor| floor.contains_pointer());
        let was = std::mem::replace(&mut self.over, at.is_some_and(is_in));
        if self.over {
            crate::pan::keep(ctx);
        }
        let scale = ctx.pixels_per_point();
        let mut takes = None;
        for event in &events {
            match event {
                Event::PointerMoved(to) if self.over || self.presses() => {
                    self.at = spot(*to, place, scale);
                    tell(Ask::Move(self.at, self.mask(self.held)));
                }
                Event::PointerButton { pos, button, pressed: true, modifiers } => {
                    takes = Some(is_in(*pos));
                    self.stepped = self.stepped.filter(|one| one != button);
                    if is_in(*pos) {
                        self.press(*pos, place, scale, (*button, *modifiers), &tell);
                    }
                }
                // It did it in the page, and not in our window as well, which hears it once it is released, wherever that is.
                Event::PointerButton { button, pressed: false, .. } if self.stepped == Some(*button) => {
                    self.stepped = None;
                    ctx.input_mut(|input| input.events.retain(|other| other != event));
                }
                Event::PointerButton { pos, button, pressed: false, modifiers } if self.down.contains(button) => {
                    let mask = self.mask(*modifiers);
                    tell(Ask::Press(spot(*pos, place, scale), keys::button(*button).0, false, mask));
                    self.down.retain(|one| one != button);
                }
                Event::MouseWheel { unit, delta, modifiers, .. } if self.over => {
                    let by = notches(*unit, *delta, place.height() * scale, scale);
                    tell(Ask::Wheel(self.at, [-by.x, -by.y], self.mask(*modifiers)));
                }
                _ => {}
            }
        }
        if was && !self.over && !self.presses() {
            tell(Ask::Leave);
        }
        takes = takes.or_else(|| self.leaves(ctx, id, holds, focused));
        if takes.is_some() && focused {
            self.away = false;
        }
        takes
    }

    fn press(
        &mut self,
        at: Pos2,
        place: Rect,
        scale: f32,
        (button, held): (PointerButton, Modifiers),
        tell: &impl Fn(Ask),
    ) {
        (self.at, self.pressed) = (spot(at, place, scale), Some(at));
        match button {
            PointerButton::Extra1 | PointerButton::Extra2 => {
                self.stepped = Some(button);
                tell(Ask::Step(button == PointerButton::Extra2));
            }
            _ => {
                tell(Ask::Move(self.at, self.mask(held)));
                // It has the keyboard before it hears of the press.
                tell(Ask::Hold(true));
                tell(Ask::Press(self.at, keys::button(button).0, true, self.mask(held)));
                self.down.push(button);
            }
        }
    }

    /// Whether the keyboard went elsewhere by itself, or comes back with the window.
    fn leaves(&mut self, ctx: &Context, id: Id, holds: bool, focused: bool) -> Option<bool> {
        if ctx.memory(|memory| memory.focused().is_some_and(|one| one != id)) {
            self.away = false;
            return holds.then_some(false);
        }
        if holds && !focused {
            self.away = true;
            self.keys.clear();
            return Some(false);
        }
        (self.away && focused).then_some(true)
    }

    /// Keeps the wheel over the page from what is around it: the page says itself what it leaves to that.
    pub fn rolls(&self, ctx: &Context) {
        if self.over {
            ctx.input_mut(|input| input.smooth_scroll_delta = Vec2::ZERO);
        }
    }

    /// Gives the page the keys of this frame, and leaves none of them to us.
    pub fn types(&mut self, ctx: &Context, page: &str, tell: impl Fn(Ask)) {
        let id = ground(page);
        ctx.memory_mut(|memory| {
            memory.request_focus(id);
            memory.set_focus_lock_filter(id, ALL);
        });
        let mut taken = Vec::new();
        ctx.input_mut(|input| {
            input.events.retain(|event| {
                let is_key = matches!(
                    event,
                    Event::Key { .. }
                        | Event::Text(_)
                        | Event::Copy
                        | Event::Cut
                        | Event::Paste(_)
                        | Event::PasteImage(_)
                        | Event::Ime(_)
                        | Event::ModifiersChanged(_)
                );
                if is_key {
                    taken.push(event.clone());
                }
                !is_key
            });
            self.held = input.modifiers;
        });
        let mut taken = taken.into_iter().peekable();
        while let Some(event) = taken.next() {
            match event {
                Event::Key { key, physical_key, pressed: true, modifiers, .. } => {
                    let text = taken.next_if(|next| matches!(next, Event::Text(text) if text.chars().count() == 1));
                    let letter = match &text {
                        Some(Event::Text(text)) => text.chars().next().map(keys::letter),
                        _ => keys::name(key, modifiers),
                    };
                    let place = keys::place(key, physical_key);
                    let Some(name) = letter else { continue };
                    self.keys.retain(|(one, _)| *one != place);
                    self.keys.push((place, name));
                    tell(Ask::Key(name, place, true, keys::held(modifiers)));
                }
                Event::Key { key, physical_key, pressed: false, modifiers, .. } => {
                    let place = keys::place(key, physical_key);
                    let known = self.keys.iter().position(|(one, _)| *one == place);
                    if let Some((_, name)) = known.map(|at| self.keys.remove(at)) {
                        tell(Ask::Key(name, place, false, keys::held(modifiers)));
                    }
                }
                Event::Copy => stroke(Key::C, &tell),
                Event::Cut => stroke(Key::X, &tell),
                Event::Paste(text) => {
                    tell(Ask::Paste(text));
                    stroke(Key::V, &tell);
                }
                Event::PasteImage(_) => stroke(Key::V, &tell),
                // A letter of no key that we know is a key of its own: the page hears it as soon as any other.
                Event::Text(text) if text.chars().count() == 1 => {
                    let name = text.chars().next().map_or(0, keys::letter);
                    for down in [true, false] {
                        tell(Ask::Key(name, 0, down, keys::held(self.held)));
                    }
                }
                Event::Text(text) | Event::Ime(ImeEvent::Commit(text)) => tell(Ask::Write(text)),
                _ => {}
            }
        }
        // An input method writes where the person pressed last.
        let at = self.pressed.or_else(|| Some(ctx.read_response(id)?.rect.left_bottom())).unwrap_or(pos2(0.0, 0.0));
        let caret = Rect::from_min_size(at, vec2(1.0, 18.0));
        ctx.output_mut(|output| {
            output.ime = Some(IMEOutput {
                purpose: egui::IMEPurpose::Normal,
                rect: caret,
                cursor_rect: caret,
                should_interrupt_composition: false,
            });
        });
    }
}

/// The same place in the points of the page.
fn spot(at: Pos2, place: Rect, scale: f32) -> [f32; 2] {
    let at = (at - place.min) * scale;
    [at.x, at.y]
}

/// How far the wheel went, in the notches of one. WebKit goes this many points for a notch in a page that tall.
fn notches(unit: MouseWheelUnit, by: Vec2, tall: f32, scale: f32) -> Vec2 {
    let notch = tall.max(1.0).powf(2.0 / 3.0);
    match unit {
        MouseWheelUnit::Point => by * scale / notch,
        MouseWheelUnit::Line => by,
        MouseWheelUnit::Page => by * tall / notch,
    }
}

/// A key with Ctrl, which egui tells by what it does.
pub fn stroke(key: Key, tell: &impl Fn(Ask)) {
    let (place, name) = (keys::place(key, None), keys::name(key, Modifiers::CTRL).unwrap_or_default());
    for down in [true, false] {
        tell(Ask::Key(name, place, down, keys::held(Modifiers::CTRL)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{RawInput, Sense};

    #[test]
    fn a_button_that_leads_back_does_it_once_wherever_it_comes_up() {
        let (ctx, id) = (Context::default(), Id::unique("page"));
        let place = Rect::from_min_size(pos2(100.0, 0.0), vec2(100.0, 100.0));
        let (inside, beside) = (pos2(150.0, 50.0), pos2(20.0, 50.0));
        let mut hands = Hands::default();
        // How often the page is led back, and how often our window hears the button come up.
        let mut frame = |at: Pos2, pressed: Option<bool>| {
            let button = PointerButton::Extra1;
            let press =
                pressed.map(|pressed| Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE });
            let events = [Event::PointerMoved(at)].into_iter().chain(press).collect();
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0)));
            let (led, mut heard) = (std::cell::Cell::new(0), 0);
            let mut frame = ctx.run_ui(RawInput { events, screen_rect, ..RawInput::default() }, |ui| {
                ui.interact(place, id, Sense::click_and_drag());
                hands.over(ui.ctx(), id, place, false, |ask| {
                    led.set(led.get() + usize::from(matches!(ask, Ask::Step(_))))
                });
                let is_up = |event: &&Event| matches!(event, Event::PointerButton { pressed: false, .. });
                heard = ui.input(|input| input.events.iter().filter(is_up).count());
            });
            frame.textures_delta.clear();
            (led.get(), heard)
        };
        for (down, up, wanted) in [(inside, inside, (1, 0)), (inside, beside, (1, 0)), (beside, inside, (0, 1))] {
            frame(down, None);
            let parts = [frame(down, Some(true)), frame(up, None), frame(up, Some(false))];
            let all = parts.into_iter().fold((0, 0), |all, part| (all.0 + part.0, all.1 + part.1));
            assert_eq!(all, wanted, "from {down:?} to {up:?}");
        }
    }
}
