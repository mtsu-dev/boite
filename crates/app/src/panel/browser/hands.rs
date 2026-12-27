//! What a person does in the page they watch, as a browser names it.

use api::browser::{Gesture, Point};
use egui::{Context, Event, EventFilter, Id, Key, Modifiers, PointerButton, Pos2, Rect, Response, Ui, Vec2};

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

/// `scrolls` unless the wheel moves the picture itself.
pub fn gestures(ui: &Ui, held: &Response, place: Rect, (width, height): (u32, u32), scrolls: bool) -> Vec<Done> {
    let point = |at: Pos2| point(place, at);
    let mut done = Vec::new();
    if let Some(at) = held.interact_pointer_pos().filter(|_| held.clicked_by(PointerButton::Primary)) {
        held.request_focus();
        let count = if held.double_clicked() { 2 } else { 1 };
        let shift = ui.input(|input| input.modifiers.shift);
        done.push(Gesture::Tap { at: point(at), width, height, count: Some(count), shift });
    }
    let ends = ui.input(|input| input.pointer.press_origin().zip(input.pointer.latest_pos()));
    if held.drag_stopped()
        && let Some((from, to)) = ends
    {
        done.push(Gesture::Drag { from: point(from), to: point(to), width, height });
    }
    let by = ui.input(|input| input.smooth_scroll_delta());
    if let Some(at) = held.hover_pos().filter(|_| scrolls && by != Vec2::ZERO) {
        let scale = width as f32 / place.width();
        let by = (-by * scale).clamp(Vec2::splat(-2000.0), Vec2::splat(2000.0));
        done.push(Gesture::Scroll { x: by.x.into(), y: by.y.into(), at: Some(point(at)) });
    }
    let mut done: Vec<_> = done.into_iter().map(Done::Did).collect();
    if held.has_focus() {
        // Escape gives the keyboard back to the window.
        let filter = EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: false };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(held.id, filter));
        done.extend(ui.input(|input| input.events.iter().filter_map(typed).collect::<Vec<_>>()));
    }
    done
}

fn typed(event: &Event) -> Option<Done> {
    let did = match event {
        Event::Copy => return Some(Done::Copy { cut: false }),
        Event::Cut => return Some(Done::Copy { cut: true }),
        Event::Text(text) | Event::Paste(text) => Gesture::Text { text: text.clone() },
        Event::Key { key: Key::A, pressed: true, modifiers, .. } if modifiers.command => Gesture::SelectAll,
        Event::Key { key, pressed: true, modifiers, .. } => Gesture::Key { key: pressed(*key, *modifiers)? },
        _ => return None,
    };
    Some(Done::Did(did))
}

/// A key by its name in a browser. What it writes comes as text.
fn pressed(key: Key, held: Modifiers) -> Option<String> {
    let name = match key {
        Key::ArrowLeft => "ArrowLeft",
        Key::ArrowRight => "ArrowRight",
        Key::ArrowUp => "ArrowUp",
        Key::ArrowDown => "ArrowDown",
        Key::Enter | Key::Tab | Key::Backspace | Key::Delete | Key::Home | Key::End | Key::PageUp | Key::PageDown => {
            key.name()
        }
        _ if held.command => key.name(),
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
        assert_eq!(pressed(Key::A, Modifiers::COMMAND).as_deref(), Some("Control+a"));
        assert_eq!(pressed(Key::ArrowDown, held).as_deref(), Some("Control+Shift+ArrowDown"));
        assert_eq!(pressed(Key::PageUp, Modifiers::NONE).as_deref(), Some("PageUp"));
        assert_eq!(pressed(Key::A, Modifiers::NONE), None, "a letter comes as text");
    }
}
