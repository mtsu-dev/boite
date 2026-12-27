//! The lines that fold and unfold a part of the list.

use crate::{
    motion::glide,
    sheet::{Look, Setter, meta, press},
    texts::Text,
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
};
use egui::{Align2, Color32, Id, Pos2, Rect, Response, Sense, StrokeKind, Ui, epaint::TextShape, pos2, vec2};
use std::f32::consts::FRAC_PI_2;

pub const SHOW_LESS: Text = Text("Show less", "Voir moins");
/// Where what a line says begins without a sign: after its caret.
pub const INDENT: f32 = 29.0;
/// The air at both ends of a line, and between what is on it.
const INSET: f32 = 10.0;
const GAP: f32 = 7.0;
/// How wide a figure of a count is.
const FIGURE: f32 = 8.7;

/// The line over a part of the list: what it is called, its sign, and how many it has.
#[derive(Clone, Copy)]
pub struct Fold<'a> {
    pub id: Id,
    pub name: &'a str,
    /// What it is known by to who cannot see it.
    pub said: &'a str,
    pub sign: Option<(char, Color32)>,
    pub count: usize,
    /// What it gathers.
    pub tip: Option<Text>,
}

impl Fold<'_> {
    /// Draws it, with room before its count for something this wide.
    pub fn show(&self, ui: &Ui, set: &Setter, (place, badge): (Rect, f32), open: bool) -> Response {
        let (theme, middle) = (set.theme, place.center().y);
        let pressed = press(ui, self.id, place, self.said, Look::Bare, theme);
        ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(open));
        let ink = if pressed.hovered() { theme.foreground } else { theme.muted };
        caret(ui, set, (self.id, 12.0), pos2(place.left() + INSET + 6.0, middle), (open, ink));
        let mut left = place.left() + INDENT;
        if let Some((sign, ink)) = self.sign {
            let sign = set.icon(sign, 14.0, ink);
            ui.painter().galley(pos2(left, middle - sign.size().y / 2.0), sign, ink);
            left += 14.0 + GAP;
        }
        let right = self.ends(place);
        tell(ui, set, self.count, pos2(right, middle), theme.subtle);
        let room = right - badge - GAP - left;
        let name = set.line(self.name, Theme::text(Face::Text, TEXT_META, ink), room.max(0.0));
        ui.painter().galley(pos2(left, middle - name.size().y / 2.0), name, ink);
        match self.tip {
            Some(tip) => pressed.on_hover_text(set.words.say(tip)),
            None => pressed,
        }
    }

    /// Where its count begins.
    pub fn ends(&self, place: Rect) -> f32 {
        place.right() - INSET - figures(self.count)
    }
}

/// The room of a count: each of its figures is as wide as any other, so nothing beside it moves when it changes.
pub fn figures(count: usize) -> f32 {
    FIGURE * count.to_string().len() as f32
}

/// Draws a count from here, in the middle of this height.
pub fn tell(ui: &Ui, set: &Setter, count: usize, at: Pos2, ink: Color32) {
    for (nth, figure) in count.to_string().chars().enumerate() {
        let figure = meta(set, figure, ink);
        let center = at + vec2(FIGURE * (nth as f32 + 0.5), 0.0);
        ui.painter().galley(center - figure.size() / 2.0, figure, ink);
    }
}

/// The caret of a fold, which turns as it opens.
pub fn caret(ui: &Ui, set: &Setter, (id, size): (Id, f32), center: Pos2, (open, ink): (bool, Color32)) {
    let turned = glide(ui.ctx(), id.with("caret"), if open { FRAC_PI_2 } else { 0.0 });
    let sign = set.icon(icon::CHEVRON_RIGHT, size, ink);
    let at = center - sign.size() / 2.0;
    ui.painter().add(TextShape::new(at, sign, ink).with_angle_and_anchor(turned, Align2::CENTER_CENTER));
}

/// The bar that shows the rest of a list where it is, or folds it again. Its margins take the press too: there is no
/// dead strip between the last row and it.
pub fn more(ui: &Ui, set: &Setter, id: Id, place: Rect, (open, name): (bool, &str)) -> bool {
    let theme = set.theme;
    let around = ui.interact(place, id.with("around"), Sense::CLICK);
    let bar = Rect::from_min_max(place.min + vec2(8.0, 4.0), place.max - vec2(8.0, 6.0));
    let pressed = press(ui, id, bar, name, Look::Drawn, theme);
    ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(open));
    let over = pressed.hovered() || around.hovered();
    let (ground, edge, ink) =
        if over { (theme.active, theme.edge, theme.foreground) } else { (theme.hover, theme.border, theme.muted) };
    ui.painter().rect(bar, RADIUS_MD, ground, Theme::hairline(edge), StrokeKind::Inside);
    let sign = set.icon(if open { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN }, 14.0, ink);
    let name = set.line(name, Theme::text(Face::Medium, TEXT_META, ink), bar.width() - 36.0);
    let left = bar.center().x - (name.size().x + 6.0 + sign.size().x) / 2.0;
    // The chevron leans the way the rows will go.
    let lean = glide(ui.ctx(), id.with("lean"), if over { 1.0 } else { 0.0 }) * if open { -1.0 } else { 1.0 };
    let middle = bar.center().y;
    let after = pos2(left + name.size().x + 6.0, middle - sign.size().y / 2.0 + lean);
    ui.painter().galley(pos2(left, middle - name.size().y / 2.0), name, ink);
    ui.painter().galley(after, sign, ink);
    pressed.clicked() || around.clicked()
}
