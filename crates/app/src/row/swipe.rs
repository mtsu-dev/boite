//! What a finger uncovers at the end of a row as it slides it to the left: the two things most often done to a
//! conversation. One row is open at a time, and a press anywhere else closes it.

use super::id_of;
use crate::{
    app::{Order, View},
    menu::{PIN, UNPIN},
    motion::{SLIDE, takes},
    order::Row,
    sheet::{Look, press},
    texts::ARCHIVE,
    theme::{Face, TEXT_META, Theme, icon},
    undo,
};
use api::threads::{Pin, PinParams, Thread};
use egui::{Id, Rect, Ui, UiBuilder, pos2, vec2};

/// How wide each of the two is.
const WIDE: f32 = 76.0;
/// Past this the finger has chosen between a row and the list under it.
const SLOP: f32 = 8.0;

/// The row that a finger slid, how far it was as the finger came, and how far it is.
#[derive(Clone, Copy)]
struct Slid {
    row: Id,
    from: f32,
    by: f32,
    drags: bool,
}

fn key() -> Id {
    Id::unique("the row that slid")
}

/// How far to the left this row is.
pub fn by(ui: &Ui, row: &Row, rect: Rect) -> f32 {
    let (ctx, id) = (ui.ctx(), id_of(row));
    let mut slid = ctx.data(|data| data.get_temp::<Slid>(key())).filter(|slid| slid.row == id);
    let (pressed, down, moved) = ctx.input(|input| {
        let pointer = &input.pointer;
        let moved = pointer.press_origin().zip(pointer.latest_pos());
        (pointer.any_pressed(), pointer.any_down(), moved)
    });
    let here =
        |at| rect.intersect(ui.clip_rect()).contains(at) && ctx.layer_id_at(at).is_none_or(|on| on == ui.layer_id());
    let before = slid.map(|slid| (slid.by, slid.drags));
    if let Some((from, to)) = moved.filter(|_| down) {
        let way = to - from;
        if pressed && !here(from) {
            slid = slid.map(|slid| Slid { by: 0.0, ..slid });
        } else if let Some(slid) = slid.as_mut().filter(|slid| slid.drags) {
            slid.by = (slid.from - way.x).clamp(0.0, 2.0 * WIDE);
        } else if here(from) && way.x.abs() > SLOP && way.x.abs() > 2.0 * way.y.abs() {
            let from = slid.map_or(0.0, |slid| slid.by);
            slid = Some(Slid { row: id, from, by: from, drags: true });
        }
    } else if let Some(slid) = slid.as_mut().filter(|slid| slid.drags) {
        (slid.by, slid.drags) = (if slid.by > WIDE { 2.0 * WIDE } else { 0.0 }, false);
    }
    if let Some(slid) = slid.filter(|slid| before != Some((slid.by, slid.drags))) {
        ctx.data_mut(|data| data.insert_temp(key(), slid));
        ctx.request_repaint();
    }
    let (to, drags) = slid.map_or((0.0, false), |slid| (slid.by, slid.drags));
    ctx.animate_value_with_time(id.with("slides"), to, if drags { 0.0 } else { takes(ctx, SLIDE) })
}

pub fn close(ui: &Ui) {
    ui.data_mut(|data| data.remove::<Slid>(key()));
    ui.ctx().request_repaint();
}

/// The two that are behind it, as far as it uncovers them.
pub fn under(ui: &mut Ui, view: &View, thread: &Thread, (row, rect, by): (&Row, Rect, f32), orders: &mut Vec<Order>) {
    let (set, theme, id) = (view.set, view.set.theme, id_of(row));
    let mut ui = ui.new_child(UiBuilder::new().max_rect(rect));
    ui.shrink_clip_rect(rect.with_min_x(rect.right() - by));
    ui.painter().rect_filled(rect, 0, theme.surface_3);
    let (mark, does) = if thread.pinned { (icon::PIN_OFF, UNPIN) } else { (icon::PIN, PIN) };
    let pin = Order::tell::<Pin>(PinParams { thread_id: thread.id, pinned: Some(!thread.pinned) });
    let away = undo::put_away(view, thread, false);
    for (nth, (mark, does, order)) in [(mark, does, pin), (icon::ARCHIVE, ARCHIVE, away)].into_iter().enumerate() {
        let left = rect.right() - (2 - nth) as f32 * WIDE;
        let place = Rect::from_min_size(pos2(left, rect.top()), vec2(WIDE, rect.height()));
        let name = set.words.say(does);
        let pressed = press(&ui, id.with(("slid", nth)), place, name, Look::Bare, theme);
        let mark = set.icon(mark, 18.0, theme.foreground);
        let said = set.line(name, Theme::text(Face::Medium, TEXT_META, theme.foreground), WIDE - 12.0);
        // What a line has over and under its letters goes past the row before they do.
        let tall = said.size().y - 6.0;
        let top = place.center().y - (18.0 + 4.0 + tall) / 2.0 - (mark.size().y - 18.0) / 2.0;
        let under = place.center().y + (18.0 + 4.0 - tall) / 2.0 - 3.0;
        ui.painter().galley(pos2(place.center().x - mark.size().x / 2.0, top), mark, theme.foreground);
        ui.painter().galley(pos2(place.center().x - said.size().x / 2.0, under), said, theme.foreground);
        if pressed.clicked() {
            orders.push(order);
            close(&ui);
        }
    }
}
