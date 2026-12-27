//! What is dragged, under the pointer: the row or the head as it was taken, and under it what comes of it there.

use crate::{
    app::View,
    card::tile,
    cut, logo,
    sheet::Setter,
    texts::Text,
    theme::{Face, RADIUS_LG, RADIUS_MD, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{ProjectId, projects::Project, threads::Thread};
use egui::{Area, Color32, Id, Pos2, Rect, Response, Sense, StrokeKind, Ui, pos2, vec2};

const TALL: f32 = 38.0;
/// The widest one, and that of one whose row is out of sight.
const WIDE: (f32, f32) = (360.0, 296.0);

pub(super) enum Ghost<'a> {
    /// A conversation, the project that would take it, and what is said as long as none does.
    Thread(&'a Thread, Option<ProjectId>, Text),
    /// A project, and whether it would land there.
    Project(&'a Project, bool),
}

/// Draws it where it was held. `taken` is the place it was taken from.
pub(super) fn show(ui: &Ui, view: &View, ghost: &Ghost, taken: Option<Response>, at: Pos2) {
    let wide = taken.as_ref().map_or(WIDE.1, |taken| taken.rect.width()).min(WIDE.0);
    let from = ui.input(|input| input.pointer.press_origin()).zip(taken).map(|(from, taken)| from - taken.rect.min);
    let from = from.unwrap_or(vec2(20.0, TALL / 2.0));
    let from = vec2(from.x.clamp(0.0, wide - 20.0), from.y.clamp(0.0, TALL));
    let area = Area::new(Id::unique("dragged")).order(egui::Order::Tooltip).interactable(false).constrain(false);
    area.fixed_pos(at - from).show(ui.ctx(), |ui| {
        let place = ui.allocate_exact_size(vec2(wide, TALL), Sense::hover()).0;
        match ghost {
            Ghost::Thread(thread, to, elsewhere) => {
                let (set, theme) = (view.set, view.set.theme);
                let to = to.and_then(|to| view.store.project(to));
                card(ui, theme, place, RADIUS_MD, to.is_some());
                let agent = view.store.agent(&thread.provider_id);
                logo::show(ui, set, &thread.provider_id, agent, pos2(place.left() + 16.0, place.center().y), 12.0);
                name(ui, set, place.with_min_x(place.left() + 30.0), (&thread.title, Face::Text));
                hint(ui, set, place, to.map(|to| &*to.name), elsewhere);
            }
            Ghost::Project(project, lands) => {
                let (set, theme) = (view.set, view.set.theme);
                card(ui, theme, place, RADIUS_LG, *lands);
                let grip = set.icon(icon::GRIP, 12.0, theme.subtle);
                let middle = place.center().y;
                ui.painter().galley(pos2(place.left() + 8.0, middle - grip.size().y / 2.0), grip, theme.subtle);
                tile(ui, set, project, pos2(place.left() + 33.0, middle));
                name(ui, set, place.with_min_x(place.left() + 46.0), (&project.name, Face::Title));
            }
        }
    });
}

fn card(ui: &Ui, theme: &Theme, place: Rect, round: u8, lands: bool) {
    ui.painter().add(theme.shadow().as_shape(place, round));
    let edge = if lands { theme.muted } else { theme.border };
    ui.painter().rect(place, round, theme.card, Theme::hairline(edge), StrokeKind::Inside);
}

fn name(ui: &Ui, set: &Setter, room: Rect, (name, face): (&str, Face)) {
    let name = set.line(name, Theme::text(face, TEXT_BODY, set.theme.foreground), f32::INFINITY);
    cut::line(ui, name, room.with_max_x(room.right() - 10.0));
}

/// The project that takes it, on the ink of what is sure, or where it can be put.
fn hint(ui: &Ui, set: &Setter, over: Rect, to: Option<&str>, elsewhere: &Text) {
    let theme = set.theme;
    let (ground, ink) =
        if to.is_some() { (theme.foreground, theme.background) } else { (theme.surface_3, theme.muted) };
    let signs = if to.is_some() { 32.0 } else { 0.0 };
    let said = to.unwrap_or(set.words.say(*elsewhere));
    let said = set.line(said, Theme::text(Face::Text, TEXT_META, ink), over.width() - 28.0 - signs);
    let from = over.left_bottom() + vec2(10.0, 8.0);
    let place = Rect::from_min_size(from, vec2(said.size().x + 18.0 + signs, 25.0));
    ui.painter().rect_filled(place, 12.5, ground);
    if to.is_some() {
        for (sign, left) in [(icon::ARROW_RIGHT, 9.0), (icon::FOLDER, 25.0)] {
            let sign = set.icon(sign, 12.0, ink);
            ui.painter().galley(pos2(place.left() + left, place.center().y - sign.size().y / 2.0), sign, ink);
        }
    }
    let at = pos2(place.left() + 9.0 + signs, place.center().y - said.size().y / 2.0);
    ui.painter().galley(at, said, Color32::PLACEHOLDER);
}
