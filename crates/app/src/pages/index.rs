//! The list of the settings on a phone: each family is a card of lines that lead to a page, with what it holds now.

use super::{FAMILIES, Page, Pages, found, home};
use crate::{
    app::{Order, Shown, View},
    form::{self, Form},
    phone,
    sheet::{Look, press},
    theme::{Face, RADIUS_LG, TEXT_META, Theme, icon},
};
use egui::{Id, Rect, ScrollArea, Sense, Shape, Ui, UiBuilder, epaint::RectShape, pos2, vec2};
use std::mem;

/// How tall a line is, for a finger, and the field over them all.
const LINE: f32 = 48.0;
const FIELD: f32 = 40.0;
/// Between the head and the field, and from there to the first name.
const OVER: f32 = 16.0;

/// What a phone lists. The archive is a line of the general page, and it has no keys to set.
fn is_listed(page: Page, view: &View) -> bool {
    !matches!(page, Page::Home | Page::Keyboard) && page.over().is_none() && page.is_there(view)
}

impl Pages {
    pub(super) fn index(&mut self, ui: &mut Ui, view: &View, area: Rect, orders: &mut Vec<Order>) {
        phone::over_settings(ui, view, orders);
        let area = area.shrink2(vec2(4.0, 0.0)).with_min_y(area.top() + phone::HEAD);
        if self.is_seeking() {
            let field = Rect::from_min_size(area.min + vec2(0.0, OVER), vec2(area.width(), FIELD));
            self.search(ui, view, field, orders);
            let place = (area.with_min_y(field.bottom()), f32::INFINITY, "settings found");
            let hears = mem::take(&mut self.hears);
            return form::page(ui, *view, place, (&mut self.written, orders), |form| {
                found::show(form, (&self.sought, hears), &mut self.at);
            });
        }
        ui.scope_builder(UiBuilder::new().max_rect(area).id_salt("pages"), |ui| {
            ui.set_clip_rect(area.expand2(vec2(16.0, 0.0)));
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(OVER);
                let field = ui.allocate_exact_size(vec2(ui.available_width(), FIELD), Sense::hover()).0;
                self.search(ui, view, field, orders);
                for (family, pages) in FAMILIES {
                    let pages: Vec<_> = pages.iter().filter(|page| is_listed(**page, view)).collect();
                    if let Some(family) = family {
                        card(ui, view, view.set.words.say(family), &pages, orders);
                    }
                }
                ui.add_space(24.0);
            });
        });
    }
}

fn card(ui: &mut Ui, view: &View, family: &str, pages: &[&Page], orders: &mut Vec<Order>) {
    let (set, theme) = (view.set, view.set.theme);
    let head = set.line(family, Theme::text(Face::Title, TEXT_META, theme.foreground), 300.0);
    let room = ui.allocate_exact_size(vec2(ui.available_width(), 49.0), Sense::hover()).0;
    ui.painter().galley(room.left_bottom() + vec2(4.0, -18.0 - head.size().y / 2.0), head, theme.foreground);
    let ground = ui.painter().add(Shape::Noop);
    let top = ui.cursor().min;
    for (nth, page) in pages.iter().enumerate() {
        let place = ui.allocate_exact_size(vec2(ui.available_width(), LINE), Sense::hover()).0;
        if nth > 0 {
            ui.painter().hline(place.x_range(), place.top(), Theme::hairline(theme.border));
        }
        if line(ui, view, place, **page) {
            orders.push(Order::Setting(**page, None));
        }
    }
    let all = Rect::from_min_max(top, pos2(top.x + ui.available_width(), ui.cursor().top()));
    ui.painter().set(ground, RectShape::filled(all, RADIUS_LG, theme.surface_2));
}

/// Its sign, its name, what it holds now when that fits a word, and that it leads somewhere. Says whether it was pressed.
fn line(ui: &Ui, view: &View, place: Rect, page: Page) -> bool {
    let (set, theme) = (view.set, view.set.theme);
    let name = set.words.say(page.name());
    let value = match page {
        Page::Machines => Some(view.machines.name(view.seat).to_string()),
        Page::Voice | Page::Appearance => home::status(view, page).map(|(said, _)| said),
        _ => None,
    };
    let said = value.as_ref().map_or_else(|| name.into(), |value| format!("{name}, {value}"));
    let pressed = press(ui, Id::unique(("settings line", page)), place, &said, Look::Bare, theme);
    let middle = place.center().y;
    let center = |x: f32, mark: std::sync::Arc<egui::Galley>| {
        ui.painter().galley(pos2(x, middle) - mark.size() / 2.0, mark, theme.muted);
    };
    center(place.left() + 24.0, set.icon(page.icon(), 16.0, theme.foreground));
    center(place.right() - 24.0, set.icon(icon::CHEVRON_RIGHT, 18.0, theme.muted));
    let mut right = place.right() - 42.0;
    if let Some(value) = value {
        let value = set.line(value, Theme::text(Face::Text, 13.0, theme.muted), 150.0);
        right -= value.size().x;
        ui.painter().galley(pos2(right, middle - value.size().y / 2.0), value, theme.muted);
        if page == Page::Machines {
            right -= 12.0;
            let ink = if view.store.connected { theme.success } else { theme.faint };
            ui.painter().circle_filled(pos2(right + 3.0, middle), 3.0, ink);
        }
    }
    let left = place.left() + 44.0;
    let name = set.line(name, Theme::text(Face::Text, 15.0, theme.foreground), right - left - 12.0);
    ui.painter().galley(pos2(left, middle - name.size().y / 2.0), name, theme.foreground);
    pressed.clicked()
}

/// A card of lines that lead elsewhere, over the general settings.
pub(super) fn leads(form: &mut Form) {
    let view = form.view;
    form.card("", |form| {
        let pages = [Page::Conversations, Page::Notices, Page::Archived, Page::Worktrees];
        for (nth, page) in pages.into_iter().filter(|page| page.is_there(&view)).enumerate() {
            let place = form.ui.allocate_exact_size(vec2(form.ui.available_width(), LINE), Sense::hover()).0;
            if nth > 0 {
                form.ui.painter().hline(place.x_range(), place.top(), Theme::hairline(view.set.theme.border));
            }
            if line(form.ui, &view, place, page) {
                form.orders.push(Order::Setting(page, None));
            }
        }
    });
}

/// Limits and what was spent are two parts of one page there.
pub(super) fn parts(form: &mut Form, page: Page) {
    let words = form.view.set.words;
    let all = [Page::Limits, Page::Usage].map(|page| (page, words.say(page.name()).to_string()));
    let track = form.ui.allocate_exact_size(vec2(form.ui.available_width(), 46.0), Sense::hover()).0;
    form.ui.add_space(12.0);
    if let Some(other) = form.tabs_over(track, words.say(Page::Usage.name()), &all, page) {
        form.orders.push(Order::Show(Shown::Settings(other)));
    }
}
