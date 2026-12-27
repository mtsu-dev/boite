//! What hides conversations of the list, in words above it, each a press away from gone.

use super::Sidebar;
use crate::{
    app::View,
    cut,
    sheet::{Look, press},
    texts::Text,
    theme::{Face, TEXT_META, Theme, icon},
};
use api::ProjectId;
use egui::{Rect, Role, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};

const FILTERS: Text = Text("Filter", "Filtrer");
const REMOVE: Text = Text("Remove the {} filter", "Retirer le filtre {}");

/// How high one is, the air over the first, between two and under the last.
const TALL: f32 = 28.0;
const TOP: f32 = 1.5;
const AIR: f32 = 6.0;
const UNDER: f32 = 6.5;

impl Sidebar {
    /// The project that alone is listed, which only the recent ones know.
    fn only_project(&self, view: &View) -> Option<(ProjectId, String)> {
        let one = self.kept.display.only.filter(|_| self.kept.display.recent)?;
        self.listable(view).iter().find_map(|(_, store)| store.project(one)).map(|found| (one, found.name.clone()))
    }

    /// Whether something is hidden by a filter.
    pub(super) fn is_filtered(&self, view: &View) -> bool {
        self.only_project(view).is_some() || self.only(view).is_some()
    }

    /// The filters that are on, at the top of `area`. Says what is left of it.
    pub(super) fn chips(&mut self, ui: &mut Ui, view: &View, area: Rect) -> Rect {
        let project = self.only_project(view).map(|(_, name)| name);
        let machine = self.only(view).map(|seat| view.machines.name(seat).to_owned());
        if project.is_none() && machine.is_none() {
            return area;
        }
        let mut at = area.min + vec2(0.0, TOP);
        let mut own = ui.new_child(UiBuilder::new().max_rect(area).id_salt("filters"));
        own.ctx().accesskit_node_builder(own.unique_id(), |node| {
            node.set_role(Role::Group);
            node.set_label(view.set.words.say(FILTERS));
        });
        for (name, is_project) in [(project, true), (machine, false)] {
            let Some(name) = name else { continue };
            let (place, gone) = chip(&mut own, view, (at, area), &name, is_project);
            at = pos2(place.right() + AIR, place.top());
            match (gone, is_project) {
                (true, true) => self.kept.display.only = None,
                (true, false) => self.machine = None,
                _ => {}
            }
        }
        area.with_min_y(at.y + TALL + UNDER)
    }
}

/// One of them, on the next line when this one has no room left. Says where it is, and whether it was pressed.
fn chip(ui: &mut Ui, view: &View, (at, area): (egui::Pos2, Rect), name: &str, is_project: bool) -> (Rect, bool) {
    let (set, theme) = (view.set, view.set.theme);
    let said = set.line(name, Theme::text(Face::Medium, TEXT_META, theme.foreground), f32::INFINITY);
    let wide = (said.size().x + 37.0).min(area.width());
    let fits = at.x + wide <= area.right() + 0.5;
    let at = if fits { at } else { pos2(area.left(), at.y + TALL + AIR) };
    let place = Rect::from_min_size(at, vec2(wide, TALL));
    let whole = set.words.fill(REMOVE, name);
    let pressed = press(ui, ui.unique_id().with(is_project), place, &whole, Look::Drawn, theme);
    pressed.widget_info(|| WidgetInfo::labeled(Role::Button, true, &whole));
    let (ground, ink) = if pressed.hovered() { (theme.surface_3, theme.foreground) } else { (theme.card, theme.muted) };
    ui.painter().rect(place, TALL / 2.0, ground, Theme::hairline(theme.border), StrokeKind::Inside);
    let cross = set.icon(icon::CLOSE, 14.0, ink);
    ui.painter().galley(pos2(place.right() - 14.0, place.center().y) - cross.size() / 2.0, cross, ink);
    let room = place.with_min_x(place.left() + 11.0).with_max_x(place.right() - 25.0);
    cut::line(ui, said, room);
    let gone = pressed.on_hover_text(whole).clicked();
    (place, gone)
}
