//! What pastes in a field that the window draws. A browser gives what was copied to a press on something of its own alone,
//! and shows no menu over what it knows nothing of: an unseen button of the page is under each word that says it.

use super::{is_touched, pasted, pasting};
use crate::{
    composer::field,
    sheet::Setter,
    texts::{PASTE, Text},
    theme::{Face, RADIUS_MD, TEXT_BODY, Theme, raised},
};
use egui::{
    Area, Context, Event, Id, Order, PointerButton, Pos2, Rect, Role, Sense, Ui, WidgetInfo, pos2,
    text_edit::TextEditState, vec2,
};
use std::cell::RefCell;

/// How tall it is for a finger, and how far from the field.
const TALL: f32 = 40.0;
const GAP: f32 = 8.0;

#[derive(Default)]
struct Asked {
    /// The field that had the keyboard at the last frame, and where the word is over it.
    field: Option<Id>,
    at: Option<Pos2>,
    text: Option<String>,
    laid: Option<Rect>,
}

thread_local!(static ASKED: RefCell<Asked> = RefCell::default());

/// Has a press there paste, for as long as this is said at each frame.
fn lays(ctx: &Context, asked: &mut Asked, place: Option<Rect>, name: &str) {
    if asked.laid != place {
        asked.laid = place;
        let place = place.map_or(Rect::ZERO, |place| place * ctx.zoom_factor());
        pasting(place.left(), place.top(), place.width(), place.height(), name);
    }
}

/// The same for a button that is drawn there. Says what was copied, once it is pressed.
pub fn on(ctx: &Context, place: Rect, name: &str) -> Option<String> {
    ASKED.with_borrow_mut(|asked| lays(ctx, asked, Some(place), name));
    pasted()
}

/// What was pasted, for the field that has the keyboard.
pub fn given() -> Option<Event> {
    ASKED.with_borrow_mut(|asked| asked.text.take()).map(Event::Paste)
}

/// Pastes what was copied in what has the keyboard, at the next frame.
#[cfg(target_os = "android")]
pub fn pastes(ctx: &Context) {
    ASKED.with_borrow_mut(|asked| asked.text = Some(super::copied()).filter(|text| !text.is_empty()));
    ctx.request_repaint();
}

/// Shows the word over a field that is held, or pressed again.
pub fn tend(ui: &Ui, set: &Setter) {
    let ctx = ui.ctx();
    ASKED.with_borrow_mut(|asked| {
        let focused = ctx.memory(egui::Memory::focused);
        let now = focused
            .filter(|id| is_touched() && (super::BOX || *id != field()) && TextEditState::load(ctx, *id).is_some());
        let read = now.and_then(|id| ctx.read_response(id));
        let had = std::mem::replace(&mut asked.field, now) == now;
        let (moves, at) = ctx.input(|input| {
            let writes =
                |event: &Event| matches!(event, Event::Text(_) | Event::Ime(_) | Event::Key { pressed: true, .. });
            (input.events.iter().any(writes) || input.pointer.any_pressed(), input.pointer.latest_pos())
        });
        let open = asked.at.take().filter(|_| had && !moves);
        if read.as_ref().is_some_and(egui::Response::long_touched) {
            crate::over::taps();
        }
        asked.at = match &read {
            Some(read) if read.long_touched() || had && open.is_none() && read.clicked_by(PointerButton::Primary) => {
                at.or(Some(read.rect.center()))
            }
            Some(_) => open,
            None => None,
        };
        let name = set.words.say(PASTE);
        let place = asked.at.zip(read).map(|(at, read)| word(ui, set, name, at, read.rect));
        lays(ctx, asked, place, name);
        if let Some(text) = pasted() {
            asked.at = None;
            asked.text = Some(text).filter(|text| !text.is_empty());
            ctx.request_repaint();
        }
        if asked.at.is_some() {
            // What the browser gives comes without waking the window.
            ctx.request_repaint_after_secs(0.1);
        }
    });
}

/// Draws it over the field, or under one that is at the top. Says where.
fn word(ui: &Ui, set: &Setter, name: &str, at: Pos2, field: Rect) -> Rect {
    let said = set.line(name, Theme::text(Face::Medium, TEXT_BODY, set.theme.foreground), f32::INFINITY);
    let size = vec2(said.size().x + 28.0, TALL);
    let all = ui.ctx().content_rect().shrink(GAP);
    let over = field.top() - GAP - size.y;
    let top = if over < all.top() { field.bottom() + GAP } else { over };
    let left = (at.x - size.x / 2.0).clamp(all.left(), (all.right() - size.x).max(all.left()));
    let place = Rect::from_min_size(pos2(left, top), size);
    Area::new(Id::unique("pasting")).order(Order::Tooltip).fixed_pos(place.min).show(ui.ctx(), |ui| {
        let (place, told) = ui.allocate_exact_size(size, Sense::hover());
        told.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
        ui.painter().add(raised(ui.style()).corner_radius(RADIUS_MD).paint(place));
        ui.painter().galley(place.center() - said.size() / 2.0, said, set.theme.foreground);
    });
    place
}
