//! Where the conversation is, at its side: the bar and the button that goes to its end.

use super::{Place, Timeline};
use crate::{
    cut,
    motion::{Arrival, arrive, entered},
    sheet::{Look, Setter, meta, press},
    store::{Conversation, Message},
    texts::Text,
    theme::{Ground, Theme, icon},
};
use egui::{Color32, Mesh, Rect, Sense, StrokeKind, Ui, pos2, vec2};

const JUMP: Text = Text("Jump to newest", "Aller au plus récent");

/// From how far the pointer sees a bar that hides whole, and from how far it begins to.
const NEAR: std::ops::RangeInclusive<f32> = 20.0..=128.0;
/// A message nobody has seen yet is taken for this high.
const GUESS: f32 = 160.0;

impl Timeline {
    /// What goes on above fades at the top too. `end` is how high all that follows the last message is.
    pub(super) fn bar(&mut self, ui: &Ui, view: Rect, open: &Conversation, seen: &[(usize, f32)], end: f32) {
        let known = |(item, message): (usize, &Message)| {
            let guess = if self.shapes.1.shows(item) { GUESS } else { 0.0 };
            self.laid.get(&message.head.id).map_or(guess, |laid| laid.height)
        };
        let heights: Vec<f32> = open.messages.iter().enumerate().map(known).chain([end]).collect();
        let all: f32 = heights.iter().sum();
        let Some((first, top)) = seen.first() else {
            return;
        };
        cut::head(ui, view, if *first > 0 { f32::INFINITY } else { -top - 20.0 });
        if all <= view.height() {
            return;
        }
        let above = heights[..*first].iter().sum::<f32>() - top;
        let track =
            Rect::from_min_max(pos2(view.right() - 9.0, view.top() + 3.0), view.right_bottom() - vec2(3.0, 3.0));
        let size = (view.height() / all * track.height()).max(32.0);
        let free = track.height() - size;
        let thumb = track.top() + (above / (all - view.height())).clamp(0.0, 1.0) * free;
        let held = ui.interact(track, ui.scope_id().with("bar"), Sense::drag());
        // One that hides comes as the pointer nears it.
        let hides = ui.style().spacing.scroll.dormant_handle_opacity == 0.0 && !held.dragged();
        let from =
            ui.ctx().pointer_latest_pos().filter(|at| view.contains(*at)).map_or(f32::MAX, |at| view.right() - at.x);
        let near = egui::remap_clamp(from, NEAR, 1.0..=0.0);
        let shows = if hides { near * near * (3.0 - 2.0 * near) } else { 1.0 };
        let color = if held.dragged() {
            0.5
        } else if held.hovered() {
            0.36
        } else {
            0.22
        } * shows;
        let rect = Rect::from_min_size(pos2(track.left() + 1.0, thumb), vec2(6.0, size));
        ui.painter().rect_filled(rect, 2, Theme::of(ui.ctx()).foreground.gamma_multiply(color));
        if let Some(at) = held.interact_pointer_pos().filter(|_| held.dragged()) {
            let mut to = ((at.y - track.top() - size / 2.0) / free).clamp(0.0, 1.0) * (all - view.height());
            let item = heights
                .iter()
                .position(|height| {
                    to -= height;
                    to < 0.0
                })
                .unwrap_or(heights.len() - 1);
            // Whoever goes elsewhere is not taken to what they waited for.
            (self.place, self.goal) = (Place::At(item, -(to + heights[item])), None);
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn jump(&mut self, ui: &Ui, set: &Setter, view: Rect, open: &Conversation) {
        if self.place == Place::End {
            return;
        }
        // What goes on below fades away under it.
        let mut band = Mesh::default();
        for (above, alpha) in [(62.0, 0.0), (44.0, 1.0), (0.0, 1.0)] {
            for across in [view.left() + 1.0, view.right() - 10.0] {
                let at = pos2(across, view.bottom() - above);
                band.colored_vertex(at, set.theme.seen(set.ctx, Ground::Page, at).gamma_multiply(alpha));
            }
        }
        (0..4).for_each(|corner| band.add_triangle(corner, corner + 1, corner + 2));
        ui.painter().add(band);
        crate::web::spare(ui, view.with_min_y(view.bottom() - 62.0));
        let said = self.news(set, open).unwrap_or_else(|| set.words.say(JUMP).into());
        let name = meta(set, &said, set.theme.foreground);
        let size = vec2(name.size().x + 43.0, 26.0);
        let rect = Rect::from_center_size(pos2(view.center().x, view.bottom() - 22.0), size);
        let id = ui.scope_id().with("jump");
        let since = entered(ui.ctx(), id.with("since"));
        let pressed = arrive((ui.ctx(), ui.layer_id()), Arrival::BUTTON, since, || {
            ui.painter().rect(
                rect,
                13,
                set.theme.surface_2,
                Theme::hairline(set.theme.surface_2.blend(set.theme.edge)),
                StrokeKind::Inside,
            );
            let arrow = set.icon(icon::ARROW_DOWN, 14.0, set.theme.muted);
            ui.painter().galley(
                pos2(rect.left() + 10.0, rect.center().y - arrow.size().y / 2.0),
                arrow,
                Color32::PLACEHOLDER,
            );
            ui.painter().galley(
                pos2(rect.left() + 30.0, rect.center().y - name.size().y / 2.0),
                name,
                Color32::PLACEHOLDER,
            );
            press(ui, id, rect, &said, Look::Link, set.theme)
        });
        if pressed.clicked() {
            self.leaves_for_end();
        }
    }
}
