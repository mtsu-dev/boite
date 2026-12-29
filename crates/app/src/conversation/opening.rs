//! A conversation on its way: the outline of one, for the page not to look empty.

use super::{Timeline, goes, wide};
use crate::{
    app::{Order, Shown},
    motion::{Arrival, arrive},
    said,
    sheet::{Setter, meta},
    store::Store,
    texts::Text,
    theme::{RADIUS_BUBBLE, Theme},
};
use api::ThreadId;
use egui::{Id, Rect, Role, Sense, Ui, WidgetInfo, accesskit::Live, pos2, vec2};

const OPENING: Text = Text("Loading the conversation", "Chargement de la conversation");
/// One that comes sooner shows no outline, in seconds.
const QUIET: f64 = 0.2;

impl Timeline {
    /// Draws it once it was waited for long enough. What the person just sent there is known already, and what begins with
    /// it has nothing else.
    pub fn wait(&mut self, ui: &Ui, set: &Setter, store: &Store, shown: Shown, orders: &mut Vec<Order>) {
        if let Some(since) = goes(ui.ctx(), store) {
            let view = ui.max_rect();
            let width = wide(ui, view);
            let sheet = said::going(set, &store.going, (width, self.wave), true);
            let at = pos2(view.center().x - width / 2.0, view.top() + said::TOP);
            let id = ui.scope_id().with("goes");
            return arrive((ui.ctx(), ui.layer_id()), Arrival::SAID, since, || sheet.draw(ui, id, at, orders));
        }
        let Some(thread) = shown.thread() else { return };
        let now = ui.input(|input| input.time);
        let since = self.since(thread, now);
        if now - since < QUIET {
            return ui.ctx().request_repaint_after_secs((QUIET - now + since) as f32);
        }
        let (theme, view) = (set.theme, ui.max_rect());
        let width = (view.width() - 48.0).min(Theme::column(ui.ctx()));
        let (left, right) = (view.center().x - width / 2.0, view.center().x + width / 2.0);
        let end = view.bottom() - 44.0;
        // They fade out over the words.
        let shape = |rect: Rect, corners: u8| {
            let ink = theme.active.gamma_multiply(((end - rect.bottom()) / 96.0).clamp(0.0, 1.0));
            ui.painter().rect_filled(rect, corners, ink);
        };
        let mut top = view.top() + 20.0;
        while top < end {
            let wide = (width * 0.46).min(340.0);
            shape(Rect::from_min_max(pos2(right - wide, top), pos2(right, top + 44.0)), RADIUS_BUBBLE);
            top += 68.0;
            for lines in [&[0.92, 0.84, 0.58][..], &[0.92, 0.4]] {
                for part in lines {
                    shape(Rect::from_min_size(pos2(left, top), vec2(width * part, 12.0)), 6);
                    top += 24.0;
                }
                top += 12.0;
            }
        }
        let said = meta(set, set.words.say(OPENING), theme.muted);
        let place = Rect::from_center_size(pos2(view.center().x, view.bottom() - 22.0), said.size());
        let told = ui.interact(place, Id::unique("opening"), Sense::hover());
        told.widget_info(|| WidgetInfo::labeled(Role::Label, true, set.words.say(OPENING)));
        ui.ctx().accesskit_node_builder(told.id, |node| node.set_live(Live::Polite));
        ui.painter().galley(place.min, said, theme.muted);
    }

    fn since(&mut self, thread: ThreadId, now: f64) -> f64 {
        match self.waits {
            Some((of, since)) if of == thread => since,
            _ => {
                self.waits = Some((thread, now));
                now
            }
        }
    }
}
