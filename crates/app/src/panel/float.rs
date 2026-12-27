//! The panel out of its side of the page: it floats over it, goes where a person brings it and is as large as they want.

use crate::{app::View, sheet::ring, texts::Text};
use egui::{CursorIcon, EventFilter, Id, Key, Modifiers, Rect, Role, Sense, Ui, Vec2, WidgetInfo, pos2, vec2};

const MOVE: Text = Text("Move the floating panel", "Déplacer le panneau flottant");
/// How far it stays from the edges of the page, and the smallest it is.
const INSET: f32 = 8.0;
const LEAST: Vec2 = vec2(360.0, 240.0);
/// How far around its edges the pointer takes them.
const EDGE: f32 = 6.0;
/// How far an arrow brings it.
const STEP: f32 = 16.0;

#[derive(Default)]
pub struct Float {
    pub on: bool,
    /// Where a person left it, until the window closes.
    at: Option<Rect>,
    /// Where it was when the pointer took it.
    from: Option<Rect>,
    within: Option<Rect>,
}

impl Float {
    /// Where it is on this page, and where it is when it has all of it.
    pub fn place(&mut self, page: Rect) -> (Rect, Rect) {
        let within = page.shrink(INSET);
        self.within = Some(within);
        let first =
            Rect::from_min_size(within.min + vec2(within.width() * 0.22, 24.0), within.size() * vec2(0.74, 0.84));
        (contained(self.at.unwrap_or(first), within), within)
    }

    /// Its title takes it elsewhere.
    pub fn title(&mut self, ui: &Ui, view: &View, ground: Rect, title: Rect) {
        self.hold(ui, view, ground, (title, Vec2::ZERO, CursorIcon::Grab), view.set.words.say(MOVE));
    }

    /// Its edges and its corners make it larger or smaller.
    pub fn edges(&mut self, ui: &Ui, view: &View, ground: Rect, name: &str) {
        for (x, y, cursor) in [
            (0.0, -1.0, CursorIcon::ResizeVertical),
            (1.0, 0.0, CursorIcon::ResizeHorizontal),
            (0.0, 1.0, CursorIcon::ResizeVertical),
            (-1.0, 0.0, CursorIcon::ResizeHorizontal),
            (-1.0, -1.0, CursorIcon::ResizeNwSe),
            (1.0, -1.0, CursorIcon::ResizeNeSw),
            (1.0, 1.0, CursorIcon::ResizeNwSe),
            (-1.0, 1.0, CursorIcon::ResizeNeSw),
        ] {
            let along = |side: f32, half: f32| if side == 0.0 { 2.0 * (half - EDGE) } else { EDGE };
            let half = ground.size() / 2.0;
            let corner = if x != 0.0 && y != 0.0 { EDGE } else { 0.0 };
            let size = vec2(along(x, half.x), along(y, half.y)) + Vec2::splat(corner);
            // An edge is taken from outside, a corner from its two sides.
            let out = if corner > 0.0 { half } else { half + Vec2::splat(EDGE / 2.0) };
            let grip = Rect::from_center_size(ground.center() + vec2(x, y) * out, size);
            self.hold(ui, view, ground, (grip, vec2(x, y), cursor), name);
        }
    }

    fn hold(
        &mut self,
        ui: &Ui,
        view: &View,
        ground: Rect,
        (grip, sides, cursor): (Rect, Vec2, CursorIcon),
        name: &str,
    ) {
        let Some(within) = self.within else { return };
        let id = Id::unique("floating panel").with((sides.x as i8, sides.y as i8));
        let held = ui.interact(grip, id, Sense::click_and_drag());
        held.widget_info(|| WidgetInfo::labeled(Role::Splitter, true, name));
        if held.drag_started() {
            self.from = Some(ground);
        }
        if held.hovered() || held.dragged() {
            let grabs = held.dragged() && cursor == CursorIcon::Grab;
            ui.set_cursor_icon(if grabs { CursorIcon::Grabbing } else { cursor });
        }
        let mut to = None;
        if let (Some(from), Some(by)) = (self.from, held.total_drag_delta()) {
            to = Some(pulled(from, by, sides, within));
        }
        if held.has_focus() {
            ring(ui, grip, view.set.theme);
            let keeps = EventFilter { horizontal_arrows: true, vertical_arrows: true, ..EventFilter::default() };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(id, keeps));
            let pressed = |key, by| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key)).then_some(by);
            let ways = [
                pressed(Key::ArrowLeft, vec2(-STEP, 0.0)),
                pressed(Key::ArrowRight, vec2(STEP, 0.0)),
                pressed(Key::ArrowUp, vec2(0.0, -STEP)),
                pressed(Key::ArrowDown, vec2(0.0, STEP)),
            ];
            let by = ways.into_iter().flatten().fold(Vec2::ZERO, |all, by| all + by);
            if by != Vec2::ZERO {
                to = Some(pulled(ground, by, sides, within));
            }
        }
        if let Some(to) = to.filter(|to| *to != ground) {
            self.at = Some(to);
            ui.ctx().request_repaint();
        }
        if sides != Vec2::ZERO && held.double_clicked() {
            self.at = None;
        }
    }
}

/// All of it stays on the page.
fn contained(rect: Rect, within: Rect) -> Rect {
    let size = rect.size().max(LEAST).min(within.size());
    Rect::from_min_size(rect.min.max(within.min).min(within.max - size), size)
}

/// It moves whole, or by the sides that are held: the others stay where they are, whatever the limit.
fn pulled(from: Rect, by: Vec2, sides: Vec2, within: Rect) -> Rect {
    if sides == Vec2::ZERO {
        return contained(from.translate(by), within);
    }
    let least = LEAST.min(within.size());
    let (mut min, mut max) = (from.min, from.max);
    if sides.x < 0.0 {
        min.x = (min.x + by.x).min(max.x - least.x).max(within.min.x);
    } else if sides.x > 0.0 {
        max.x = (max.x + by.x).max(min.x + least.x).min(within.max.x);
    }
    if sides.y < 0.0 {
        min.y = (min.y + by.y).min(max.y - least.y).max(within.min.y);
    } else if sides.y > 0.0 {
        max.y = (max.y + by.y).max(min.y + least.y).min(within.max.y);
    }
    Rect::from_min_max(pos2(min.x, min.y), pos2(max.x, max.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pulled_edge_leaves_the_others_where_they_are() {
        let within = Rect::from_min_max(pos2(8.0, 8.0), pos2(1008.0, 708.0));
        let from = Rect::from_min_max(pos2(200.0, 100.0), pos2(800.0, 600.0));
        let left = |x: f32| pulled(from, vec2(x, 50.0), vec2(-1.0, 0.0), within);
        assert_eq!(left(100.0), from.with_min_x(300.0));
        assert_eq!(left(900.0), from.with_min_x(440.0), "it is as narrow as it gets");
        assert_eq!(left(-900.0), from.with_min_x(8.0), "it ends where the page does");
        let corner = pulled(from, vec2(900.0, -900.0), vec2(1.0, -1.0), within);
        assert_eq!(corner, Rect::from_min_max(pos2(200.0, 8.0), pos2(1008.0, 600.0)));
        let moved = pulled(from, vec2(900.0, 900.0), Vec2::ZERO, within);
        assert_eq!((moved.max, moved.size()), (within.max, from.size()), "it moves whole and stays on the page");
    }
}
