//! What a hand does on the picture of a screen: it touches, slides, turns the wheel and writes.

use super::acts::Todo;
use api::mobiles::{Act, Copy, Key as Button, Point};
use egui::{Context, Event, EventFilter, Id, Key, PointerButton, Pos2, Rect, Response, Ui, Vec2};

/// A finger that moved less than this only touched.
const APART: f32 = 8.0;
/// How long the wheel rests before what it turned is one slide, in seconds, and how long that takes.
const RESTS: f64 = 0.08;
const SLIDES: u32 = 150;
/// How far of the screen it goes at most.
const REACH: f32 = 0.6;

#[derive(Default)]
pub struct Hand {
    /// Where the finger came down, and when.
    down: Option<(Pos2, f64)>,
    /// How far the wheel turned, where, and when last.
    wheel: Option<(f32, Pos2, f64)>,
}

/// The screen, when it has the keyboard.
pub fn screen() -> Id {
    Id::unique("device screen")
}

/// Whether the keyboard writes on a device.
pub fn is_in_screen(ctx: &Context) -> bool {
    ctx.memory(|memory| memory.has_focus(screen()))
}

/// The pixel of a screen of this `size` that is there in its picture.
fn pixel(place: Rect, size: Vec2, at: Pos2) -> Point {
    let last = size - Vec2::splat(1.0);
    let at = ((at - place.min) / place.size() * size).clamp(Vec2::ZERO, last.max(Vec2::ZERO));
    Point { x: at.x as u32, y: at.y as u32 }
}

/// What the wheel turned is a finger that goes the other way from there.
fn slide(place: Rect, size: Vec2, (by, at): (f32, Pos2)) -> Act {
    let most = place.height().max(0.0) * REACH;
    let by = by.clamp(-most, most);
    // From where it can go all the way.
    let from = at.y.clamp(place.top() + (-by).max(0.0), place.bottom() - by.max(0.0));
    let ends = [from, from + by].map(|y| pixel(place, size, egui::pos2(at.x, y)));
    Act::Swipe { from: ends[0], to: ends[1], duration_ms: Some(SLIDES) }
}

impl Hand {
    /// What was done since the last frame on a screen of this `size`.
    pub fn does(&mut self, ui: &Ui, held: &Response, place: Rect, size: Vec2) -> Vec<Todo> {
        let mut done = Vec::new();
        let (now, turned) = ui.input(|input| (input.time, input.smooth_scroll_delta().y));
        // The frame in which it goes up knows no more of it.
        if let Some(from) = ui.input(|input| input.pointer.press_origin()).filter(|_| self.down.is_none()) {
            self.down = Some((from, now));
        }
        if let Some(at) = held.interact_pointer_pos().filter(|_| held.clicked_by(PointerButton::Primary)) {
            held.request_focus();
            done.push(Todo::Act(Act::Tap(pixel(place, size, at))));
        }
        let down = if ui.input(|input| input.pointer.any_down()) { None } else { self.down.take() };
        if held.drag_stopped()
            && let Some(((from, began), to)) = down.zip(ui.input(|input| input.pointer.latest_pos()))
        {
            held.request_focus();
            let to = if from.distance(to) <= APART { from } else { to };
            let lasted = ((now - began) * 1000.0).clamp(100.0, 2000.0) as u32;
            let (from, to) = (pixel(place, size, from), pixel(place, size, to));
            done.push(Todo::Act(Act::Swipe { from, to, duration_ms: Some(lasted) }));
        }
        if let Some(at) = held.hover_pos().filter(|_| turned != 0.0) {
            let before = self.wheel.map_or(0.0, |(by, ..)| by);
            self.wheel = Some((before + turned, at, now));
        }
        if let Some((by, at, last)) = self.wheel {
            if now - last >= RESTS {
                self.wheel = None;
                // A panel that closes has no room left to slide in.
                if place.is_positive() {
                    done.push(Todo::Act(slide(place, size, (by, at))));
                }
            } else {
                ui.ctx().request_repaint_after_secs((RESTS - (now - last)) as f32 + 0.005);
            }
        }
        if held.has_focus() {
            // Tab goes on to what is around it, as anywhere: Escape is the button of the device.
            let filter = EventFilter { tab: false, horizontal_arrows: true, vertical_arrows: true, escape: true };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(held.id, filter));
            done.extend(ui.input(|input| input.events.iter().flat_map(typed).collect::<Vec<_>>()));
        }
        done
    }
}

fn typed(event: &Event) -> Vec<Todo> {
    match event {
        Event::Copy => vec![Todo::Copy(Copy::Copy)],
        Event::Cut => vec![Todo::Copy(Copy::Cut)],
        Event::Text(text) | Event::Paste(text) if !text.is_empty() => Todo::write(text),
        Event::Key { key, pressed: true, modifiers, .. } if !modifiers.command && !modifiers.alt => {
            button(*key).map(|key| Todo::Act(Act::Key { key })).into_iter().collect()
        }
        _ => vec![],
    }
}

const fn button(key: Key) -> Option<Button> {
    Some(match key {
        Key::Escape => Button::Back,
        Key::Enter => Button::Enter,
        Key::Backspace => Button::Backspace,
        Key::Delete => Button::Delete,
        Key::ArrowUp => Button::Up,
        Key::ArrowDown => Button::Down,
        Key::ArrowLeft => Button::Left,
        Key::ArrowRight => Button::Right,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    #[test]
    fn a_hand_lands_on_the_pixel_it_points_at() {
        let (place, size) = (Rect::from_min_size(pos2(10.0, 20.0), vec2(100.0, 200.0)), vec2(1000.0, 2000.0));
        assert_eq!(pixel(place, size, pos2(60.0, 120.0)), Point { x: 500, y: 1000 });
        assert_eq!(pixel(place, size, pos2(500.0, 500.0)), Point { x: 999, y: 1999 }, "never past the last one");
        // The wheel goes down: the finger goes up, no further than most of the screen, from where there is room.
        let Act::Swipe { from, to, .. } = slide(place, size, (-500.0, pos2(60.0, 30.0))) else { panic!("a slide") };
        assert_eq!((from.y, to.y), (1200, 0));
    }
}
