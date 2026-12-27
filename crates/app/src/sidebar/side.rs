//! The edge of the list, which a person pulls to make it wider.

use super::Sidebar;
use crate::{app::View, desk::bar, edge::pull, texts::Text, theme::FRAME_GAP};
use egui::{Id, Rect, Ui, vec2};

const RESIZE: Text = Text(
    "Resize the sidebar, double-click to reset",
    "Redimensionner la barre latérale, double-clic pour réinitialiser",
);
/// Between what holds the buttons above it, and what leaves room for a conversation.
const LEAST: f32 = 208.0;
const MOST: f32 = 440.0;

impl Sidebar {
    pub fn edge(&mut self, ui: &Ui, view: &View, column: Rect) {
        let center = column.right_center() + vec2(FRAME_GAP / 2.0, 0.0);
        let grip = Rect::from_center_size(center, vec2(FRAME_GAP, column.height()));
        let pulled = pull(ui, view.set.theme, Id::unique("list edge"), grip, view.set.words.say(RESIZE));
        if pulled.back {
            self.kept.wide = None;
        } else if pulled.by != 0.0 {
            // The page after it gets what the list gives. The lights of macOS are above it as well.
            let least = LEAST + bar::room(view.set.ctx)[0];
            self.kept.wide = Some((self.kept.side() - pulled.by).clamp(least, MOST));
        }
    }
}
