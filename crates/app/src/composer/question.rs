//! What a person is asked over the window before something goes from the box, or changes under it.

use super::Composer;
use crate::{
    app::{Order, View},
    folders::{end, ends, room},
    sheet::{Look, Setter},
    theme::{Face, TEXT_BODY, TEXT_META, Theme},
};
use egui::{Frame, Id, Margin, Modal, Sense, Ui, vec2};

const WIDE: f32 = 440.0;

impl Composer {
    pub(super) fn asks(&mut self, ui: &Ui, view: &View, orders: &mut Vec<Order>) {
        let cold = self.cold.as_mut().filter(|cold| cold.asks);
        orders.extend(cold.and_then(|cold| cold.show(ui, view.set)).map(Order::Cold));
        let change = self.change.as_ref().and_then(|change| change.show(ui, view));
        orders.extend(change.map(Order::Change));
    }
}

/// Draws it, with its answers from the right. Says which was chosen, or that the person went without one.
pub fn show<W: Clone>(
    ui: &Ui,
    set: &Setter,
    name: &str,
    (title, body): (String, String),
    more: impl FnOnce(&mut Ui),
    answers: &[(&str, Look, W)],
) -> Option<Option<W>> {
    let theme = set.theme;
    let frame = Frame::popup(ui.style()).corner_radius(18).inner_margin(Margin::same(20)).fill(theme.overlay());
    let shown = Modal::new(Id::unique(name)).frame(frame).show(ui.ctx(), |ui| {
        let wide = WIDE.min(room(ui.ctx()).x);
        ui.set_width(wide);
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut say = |text: String, face, size, ink| {
            let said = set.text(text, Theme::text(face, size, ink), wide);
            let place = ui.allocate_response(vec2(wide, said.size().y), Sense::hover());
            place.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, said.text()));
            ui.painter().galley(place.rect.min, said.clone(), ink);
            ui.add_space(10.0);
        };
        say(title, Face::Title, TEXT_BODY, theme.foreground);
        say(body, Face::Text, TEXT_META, theme.muted);
        more(ui);
        ui.add_space(14.0);
        let (places, tall) = ends(set, &answers.iter().map(|(name, ..)| *name).collect::<Vec<_>>(), wide);
        let foot = ui.allocate_response(vec2(wide, tall), Sense::hover()).rect.right_bottom();
        let mut chosen = None;
        for ((name, look, wish), at) in answers.iter().zip(places) {
            let pressed = end(ui, set, foot + at, name, *look).1;
            chosen = chosen.or_else(|| pressed.then(|| wish.clone()));
        }
        chosen
    });
    let leaves = shown.should_close();
    shown.inner.map(Some).or_else(|| leaves.then_some(None))
}
