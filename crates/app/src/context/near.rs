//! The card of the ring opens under the pointer as under a press, and goes a moment after the pointer left them both. One
//! that was opened by a press stays.

use egui::{Event, Id, InputState, Popup, Response, Ui};
use std::time::Duration;

/// How long the pointer may be away from both.
const AWAY: f64 = 0.18;

/// Opens it, or puts it away. Comes before it is drawn.
pub fn follow(ui: &Ui, button: &Response) {
    let (ctx, card, left) = (ui.ctx(), Popup::default_response_id(button), Id::unique("away from the ring"));
    if button.clicked() {
        return ctx.data_mut(|data| data.remove::<f64>(left));
    }
    // What comes under a pointer that rests was not asked for.
    let came = |input: &InputState| input.events.iter().any(|event| matches!(event, Event::PointerMoved(_)));
    let (now, moves) = ui.input(|input| (input.time, came(input)));
    if !Popup::is_id_open(ctx, card) {
        if button.hovered() && moves && !Popup::is_any_open(ctx) {
            Popup::open_id(ctx, card);
            ctx.data_mut(|data| data.insert_temp(left, now));
        }
        return;
    }
    // One that a press opened has no time here.
    let Some(since) = ctx.data(|data| data.get_temp::<f64>(left)) else { return };
    let place = ctx.read_response(card).map_or(button.rect, |card| card.rect.union(button.rect));
    if ui.input(|input| input.pointer.latest_pos()).is_some_and(|at| place.expand(4.0).contains(at)) {
        ctx.data_mut(|data| data.insert_temp(left, now));
    } else if now - since > AWAY {
        Popup::close_id(ctx, card);
    } else {
        ctx.request_repaint_after(Duration::from_secs_f64(AWAY));
    }
}
