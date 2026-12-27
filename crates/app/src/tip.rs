//! The explanation behind a small `i`: it shows under the pointer, and a press keeps it open.

use crate::{
    pages::policy::MANAGED,
    sheet::Setter,
    texts::Text,
    theme::{Face, TEXT_META, Theme, icon},
};
use egui::{Label, Popup, Pos2, Rect, Role, Sense, Ui, WidgetInfo, vec2};

const ABOUT: Text = Text("About {}", "À propos\u{a0}: {}");
/// The room of the mark and of the air before it.
pub const ROOM: f32 = 26.0;
const WIDE: f32 = 320.0;

/// What is said of something. In the tip of a card, a line says of which of its settings.
pub type Said<'a> = [(&'a str, &'a str)];

/// An `i` whose room begins at `left`, about what stands before it.
pub fn show(ui: &Ui, set: &Setter, left: Pos2, topic: &str, said: &Said) {
    mark(ui, set, left, (icon::INFO, topic), said);
}

/// The same behind a lock, on what the administrator of the machine decided.
pub fn lock(ui: &Ui, set: &Setter, left: Pos2, why: &str) {
    mark(ui, set, left, (icon::LOCK, set.words.say(MANAGED)), &[("", why)]);
}

fn mark(ui: &Ui, set: &Setter, left: Pos2, (sign, topic): (char, &str), said: &Said) {
    let place = Rect::from_center_size(left + vec2(ROOM - 12.0, 0.0), vec2(24.0, 24.0));
    let button = ui.interact(place, ui.scope_id().with(("about", topic)), Sense::click());
    let name = set.words.fill(ABOUT, topic);
    button.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
    ui.ctx().accesskit_node_builder(button.id, |node| {
        let lines =
            said.iter().map(|(of, text)| if of.is_empty() { text.to_string() } else { format!("{of}: {text}") });
        node.set_description(lines.collect::<Vec<_>>().join("\n"));
    });
    let is_open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&button));
    if is_open {
        ui.painter().circle_filled(place.center(), 12.0, set.theme.surface_3);
    }
    let ink = if is_open || button.hovered() { set.theme.foreground } else { set.theme.muted };
    let mark = set.icon(sign, 14.0, ink);
    ui.painter().galley(place.center() - mark.size() / 2.0, mark, ink);
    let bubble = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        for (of, text) in said {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let line = |face, text: &str| set.text(text, Theme::text(face, TEXT_META, set.theme.foreground), WIDE);
                if !of.is_empty() {
                    ui.add(Label::new(line(Face::Title, of)).selectable(false));
                }
                ui.add(Label::new(line(Face::Text, text)).selectable(false));
            });
        }
    };
    Popup::menu(&button).gap(4.0).show(bubble);
    button.on_hover_ui(bubble);
}
