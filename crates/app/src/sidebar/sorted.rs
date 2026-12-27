//! A category that a person drags to another place among the others.

use crate::{
    app::{Order, Seat},
    order::is_same,
    sheet::Setter,
    store::Store,
    theme::{Face, TEXT_BODY, Theme},
};
use api::projects::{Category, OrderCategories, OrderParams};
use egui::{Area, CursorIcon, Frame, Id, PointerButton, Rect, Sense, Ui, vec2};

/// The one that is dragged, and the one it would stand before, or after.
#[derive(Default)]
pub(super) struct Sorted {
    lifted: Option<String>,
    to: Option<(String, bool)>,
}

impl Sorted {
    pub fn is_dragged(&self) -> bool {
        self.lifted.is_some()
    }

    /// Whether it is this one, on its way.
    pub fn is(&self, id: &str) -> bool {
        self.lifted.as_deref() == Some(id)
    }

    /// Begins with the name of a category under the mouse. The projects in none have no place to change.
    pub fn lifts(&mut self, ui: &Ui, id: &str, place: Rect) {
        let lift = Id::unique(("category", id)).with("lift");
        if !id.is_empty()
            && (ui.rect_contains_pointer(place) || ui.ctx().is_being_dragged(lift))
            && ui.interact(place, lift, Sense::DRAG).drag_started_by(PointerButton::Primary)
        {
            self.lifted = Some(id.into());
        }
    }

    /// Shows with a line that it would land beside this one, if that changes anything.
    pub fn over(&mut self, ui: &Ui, theme: &Theme, (all, id): (&[&Category], &str), place: Rect) {
        let Some(lifted) = &self.lifted else { return };
        let at = ui.input(|input| input.pointer.latest_pos());
        let Some(at) = at.filter(|at| place.contains(*at) && ui.clip_rect().contains(*at)) else { return };
        let after = at.y > place.center().y;
        self.to = None;
        if moved(all, lifted, (id, after)).is_some() {
            let line = if after { place.bottom() } else { place.top() };
            let line = Rect::from_x_y_ranges(place.x_range().shrink(6.0), line - 1.0..=line + 1.0);
            ui.painter().rect_filled(line, 1, theme.foreground);
            self.to = Some((id.into(), after));
        }
    }

    /// Its name goes under the pointer. Released, every machine gives its own categories the new order.
    pub fn drop_it(
        &mut self,
        ui: &Ui,
        set: &Setter,
        all: &[&Category],
        machines: &[(Seat, &Store)],
        orders: &mut Vec<Order>,
    ) {
        let Some(lifted) = &self.lifted else { return };
        if let Some(at) = ui.input(|input| input.pointer.latest_pos().filter(|_| input.pointer.primary_down())) {
            let name = all.iter().find(|one| one.id == *lifted).map(|one| &*one.name);
            if let Some(name) = name.filter(|_| ui.input(|input| input.pointer.is_decidedly_dragging())) {
                ui.set_cursor_icon(CursorIcon::Grabbing);
                let area = Area::new(Id::unique("dragged")).order(egui::Order::Tooltip).interactable(false);
                area.fixed_pos(at + vec2(12.0, 8.0)).show(ui.ctx(), |ui| {
                    Frame::popup(ui.style()).show(ui, |ui| {
                        let ink = set.theme.foreground;
                        let name = set.line(name, Theme::text(Face::Medium, TEXT_BODY, ink), 260.0);
                        let place = ui.allocate_exact_size(name.size(), Sense::hover()).0;
                        ui.painter().galley(place.min, name, ink);
                    });
                });
            }
            return;
        }
        let to = self.to.take().and_then(|(target, after)| moved(all, lifted, (&target, after)));
        self.lifted = None;
        let Some(order) = to else { return };
        for (seat, store) in machines {
            let place = |own: &&Category| {
                order.iter().position(|one| own.id == one.id || is_same(own, one)).unwrap_or(order.len())
            };
            let mut own: Vec<_> = store.categories.iter().collect();
            own.sort_by_key(place);
            if own.iter().zip(&store.categories).any(|(one, was)| one.id != was.id) {
                let category_ids = own.into_iter().map(|one| one.id.clone()).collect();
                orders.push(Order::tell::<OrderCategories>(OrderParams { category_ids }).on(*seat));
            }
        }
    }
}

/// The order once this one stands before the other, or after it, unless it does already.
fn moved<'a>(all: &[&'a Category], id: &str, (target, after): (&str, bool)) -> Option<Vec<&'a Category>> {
    let from = all.iter().position(|one| one.id == id)?;
    let mut order = all.to_vec();
    let own = order.remove(from);
    let at = order.iter().position(|one| one.id == target)? + usize::from(after);
    order.insert(at, own);
    (at != from).then_some(order)
}
