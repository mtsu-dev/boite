//! What is dragged, under the pointer: the row or the head as it was taken, and under it what comes of it there.

use crate::{
    app::View,
    card::tile,
    cut, logo,
    motion::{self, Comes},
    sheet::Setter,
    texts::Text,
    theme::{Face, RADIUS_LG, RADIUS_MD, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{ProjectId, projects::Project, threads::Thread};
use egui::{Area, Color32, Id, Pos2, Rect, Sense, StrokeKind, Ui, Vec2, emath::TSTransform, pos2, vec2};

pub(super) const TALL: f32 = 38.0;
/// The widest one, and that of one whose row is out of sight.
const WIDE: (f32, f32) = (360.0, 296.0);

pub(super) enum Ghost<'a> {
    /// A conversation and, while it is held, the project that would take it and what is said as long as none does.
    Thread(&'a Thread, Option<(Option<ProjectId>, Text)>),
    Project(&'a Project),
    Category(&'a str),
}

/// How far from its corner it was taken, and how wide it is.
pub(super) fn taken(ui: &Ui, lift: Id, at: Pos2) -> (Pos2, Vec2, f32) {
    let taken = ui.ctx().read_response(lift).map(|taken| taken.rect);
    let wide = taken.map_or(WIDE.1, |taken| taken.width()).min(WIDE.0);
    let from = ui.input(|input| input.pointer.press_origin()).zip(taken).map(|(from, taken)| from - taken.min);
    let from = from.unwrap_or(vec2(20.0, TALL / 2.0));
    let from = vec2(from.x.clamp(0.0, wide - 20.0), from.y.clamp(0.0, TALL));
    (at - from, from, wide)
}

/// Draws it with its corner there, this wide. `lifted` says how far it is above the list: it is larger there.
pub(super) fn show(ui: &Ui, view: &View, ghost: &Ghost, (at, wide, lifted): (Pos2, f32, f32)) {
    motion::comes(ui.ctx(), Id::unique("dragged"), Comes::AtOnce);
    let area = Area::new(Id::unique("dragged")).order(egui::Order::Tooltip).interactable(false).constrain(false);
    let shown = area.fixed_pos(at).show(ui.ctx(), |ui| {
        let place = ui.allocate_exact_size(vec2(wide, TALL), Sense::hover()).0;
        let (set, theme) = (view.set, view.set.theme);
        let middle = place.center().y;
        let grip = |left: f32| {
            let grip = set.icon(icon::GRIP, 12.0, theme.subtle);
            ui.painter().galley(pos2(place.left() + left, middle - grip.size().y / 2.0), grip, theme.subtle);
        };
        match ghost {
            Ghost::Thread(thread, hint) => {
                let to = hint.and_then(|(to, _)| view.store.project(to?));
                card(ui, theme, place, RADIUS_MD);
                let agent = view.store.agent(&thread.provider_id);
                logo::show(ui, set, &thread.provider_id, agent, pos2(place.left() + 16.0, middle), 12.0);
                name(ui, set, place.with_min_x(place.left() + 30.0), (&thread.title, Face::Text));
                if let Some((_, elsewhere)) = hint {
                    self::hint(ui, set, place, to.map(|to| &*to.name), elsewhere);
                }
            }
            Ghost::Project(project) => {
                card(ui, theme, place, RADIUS_LG);
                grip(8.0);
                tile(ui, set, project, pos2(place.left() + 33.0, middle));
                name(ui, set, place.with_min_x(place.left() + 46.0), (&project.name, Face::Title));
            }
            Ghost::Category(category) => {
                card(ui, theme, place, RADIUS_LG);
                grip(8.0);
                name(ui, set, place.with_min_x(place.left() + 26.0), (category, Face::Title));
            }
        }
    });
    let (scale, held) = (1.0 + 0.03 * lifted, at + vec2(wide * 0.2, TALL / 2.0));
    let larger = TSTransform::new(held.to_vec2() * (1.0 - scale), scale);
    ui.ctx().transform_layer_shapes(shown.response.layer_id, larger);
}

fn card(ui: &Ui, theme: &Theme, place: Rect, round: u8) {
    ui.painter().add(theme.shadow().as_shape(place, round));
    ui.painter().rect(place, round, theme.card, Theme::hairline(theme.muted), StrokeKind::Inside);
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
