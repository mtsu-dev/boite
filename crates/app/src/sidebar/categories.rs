//! The categories a person puts their projects in: folds that they named, in place of those the list makes by itself.

use super::{LINE, Sidebar, pieces::fold, toggle};
use crate::{
    app::{Order, View},
    card::ring,
    experiments::Experiment,
    menu,
    naming::Named,
    order::{Card, Display, Row, State},
    phrases::Counted,
    sheet::Setter,
    texts::Text,
    theme::{Face, RADIUS_LG, TEXT_META, Theme, icon},
};
use api::{
    ProjectId,
    projects::{CategoryParams, OrderCategories, OrderParams, Project, RemoveCategory, SetCategory, SetCategoryParams},
};
use egui::{Id, Pos2, Rect, Role, Sense, Ui, WidgetInfo, containers::menu::SubMenu, pos2, vec2};

const CATEGORY: Text = Text("Category", "Catégorie");
const NEW: Text = Text("New category", "Nouvelle catégorie");
const LOOSE: Text = Text("No category", "Aucune catégorie");
const EMPTY: Text = Text(
    "No project here. Choose this category in a project menu.",
    "Aucun projet ici. Choisissez cette catégorie dans le menu d'un projet.",
);
const ACTIONS: Text = Text("Actions of the category {}", "Actions de la catégorie {}");
const RENAME: Text = Text("Rename category", "Renommer la catégorie");
const UP: Text = Text("Move category up", "Monter la catégorie");
const DOWN: Text = Text("Move category down", "Descendre la catégorie");
const DELETE: Text = Text("Delete category", "Supprimer la catégorie");
const STAY: Text =
    Text("Its projects stay in the list, in no category.", "Ses projets restent dans la liste, sans catégorie.");
const DELETE_IT: Text = Text("Delete the category {}", "Supprimer la catégorie {}");

/// One fold of the list. That of the projects in no category has no name of a person.
struct Group<'a> {
    id: &'a str,
    name: &'a str,
    cards: Vec<&'a Card>,
}

impl Sidebar {
    /// What the list shows. Its categories are tried out, and are of the own order of the person.
    pub(super) fn display(&self) -> Display {
        let kept = self.kept.display;
        let categories = kept.own_order && !kept.recent && self.kept.experiments.is_on(Experiment::Categories);
        Display { categories, group_idle: kept.group_idle && !categories, ..kept }
    }

    /// Whether the fold that a card is in is closed.
    pub(super) fn is_shut(&self, card: &Card) -> bool {
        self.display().categories && self.kept.shut.contains(card.category.as_deref().unwrap_or_default())
    }

    /// The cards in their folds. Those in none have a fold too, once there is one to set them apart from.
    pub(super) fn groups(&mut self, ui: &mut Ui, view: &View, cards: &[Card], orders: &mut Vec<Order>) {
        let known = &view.store.categories;
        let of = |id: Option<&str>| cards.iter().filter(|card| card.category.as_deref() == id).collect::<Vec<_>>();
        if matches!(self.naming.as_ref().map(|naming| &naming.what), Some(Named::NewCategory(_))) {
            let place = line(ui);
            self.name(ui, view.set, place, orders);
        }
        for category in known {
            let group = Group { id: &category.id, name: &category.name, cards: of(Some(&category.id)) };
            self.group(ui, view, &group, orders);
        }
        let loose = Group { id: "", name: view.set.words.say(LOOSE), cards: of(None) };
        if known.is_empty() || loose.cards.is_empty() {
            loose.cards.iter().for_each(|card| self.card(ui, view, card, orders));
        } else {
            self.group(ui, view, &loose, orders);
        }
    }

    fn group(&mut self, ui: &mut Ui, view: &View, group: &Group, orders: &mut Vec<Order>) {
        let (set, open) = (view.set, !self.kept.shut.contains(group.id));
        let place = line(ui);
        self.over_category(ui, view, (!group.id.is_empty()).then_some(group.id), place);
        ui.painter().hline(place.x_range(), place.top(), Theme::hairline(set.theme.border));
        if self.naming.as_ref().is_some_and(|naming| naming.what == Named::Category(group.id.into())) {
            self.name(ui, set, place, orders);
        } else if head(ui, view, group, (place, open), orders) {
            toggle(&mut self.kept.shut, group.id.into());
        }
        if !open {
            return;
        }
        group.cards.iter().for_each(|card| self.card(ui, view, card, orders));
        if group.cards.is_empty() {
            let said = Theme::text(Face::Text, TEXT_META, set.theme.suggestion);
            let said = set.text(set.words.say(EMPTY), said, ui.available_width() - 38.0);
            let place = ui.allocate_response(vec2(ui.available_width(), said.size().y + 12.0), Sense::hover()).rect;
            ui.painter().galley(place.min + vec2(29.0, 0.0), said, set.theme.suggestion);
        }
    }

    /// The field in which a category takes its name.
    fn name(&mut self, ui: &mut Ui, set: &Setter, place: Rect, orders: &mut Vec<Order>) {
        let place = place.shrink2(vec2(14.0, 7.0)).with_min_x(place.left() + 29.0);
        let font = egui::FontId::new(TEXT_META, Face::Text.into());
        if self.naming.as_mut().is_some_and(|naming| naming.field(ui, set, place, font, orders)) {
            self.naming = None;
        }
    }
}

fn line(ui: &mut Ui) -> Rect {
    ui.allocate_response(vec2(ui.available_width(), LINE), Sense::hover()).rect
}

/// The name of a fold, how many projects it has and, once it is closed, how many of their conversations need the person.
/// Says whether it was pressed.
fn head(ui: &mut Ui, view: &View, group: &Group, (place, open): (Rect, bool), orders: &mut Vec<Order>) -> bool {
    let (set, theme) = (view.set, view.set.theme);
    let id = Id::unique(("category", group.id));
    let pressed = fold(ui, set, id, place, open, group.name);
    let mut right = pos2(place.right() - 14.0, place.center().y);
    if !group.id.is_empty() {
        let near = ui.rect_contains_pointer(place) || egui::Popup::is_id_open(ui.ctx(), id.with("more").with("popup"));
        if near {
            let name = set.words.fill(ACTIONS, group.name);
            let more = menu::small(ui, set, id.with("more"), pos2(place.right() - 20.0, right.y), icon::MORE, &name);
            menu::under(&more, |ui| actions(ui, view, group, orders));
        }
        right.x -= 24.0;
    }
    let count = set.line(group.cards.len().to_string(), Theme::text(Face::Text, TEXT_META, theme.muted), 60.0);
    right.x -= count.size().x;
    ui.painter().galley(right - vec2(0.0, count.size().y / 2.0), count, theme.muted);
    if !open {
        needs(ui, set, group, right - vec2(8.0, 0.0));
    }
    pressed
}

/// How many conversations under a closed fold need the person, or work when none does. It ends at `right`.
fn needs(ui: &Ui, set: &Setter, group: &Group, right: Pos2) {
    let count = |is: fn(&Row) -> bool| group.cards.iter().flat_map(|card| &card.rows).filter(|row| is(row)).count();
    let (failed, needs, works) =
        (count(|row| row.state == State::Failed && row.needs()), count(Row::needs), count(|row| row.state.is_busy()));
    let theme = set.theme;
    let (count, what, ink, ground) = match needs {
        0 if works == 0 => return,
        0 => (works, Counted::Working, theme.accent_text, theme.accent_soft),
        _ if needs == failed => (needs, Counted::Failed, theme.danger, theme.danger.gamma_multiply(0.12)),
        _ => (needs, Counted::Waiting, theme.live, theme.live_soft),
    };
    let number = set.line(count.to_string(), Theme::text(Face::Title, TEXT_META, ink), 60.0);
    let tag = Rect::from_min_max(right - vec2(number.size().x + 30.0, 10.0), right + vec2(0.0, 10.0));
    ui.painter().rect_filled(tag, RADIUS_LG, ground);
    let mark = pos2(tag.left() + 12.0, right.y);
    match what {
        Counted::Working => ring(ui, theme, mark),
        Counted::Waiting | Counted::Failed | Counted::Done | Counted::Archived => {
            ui.painter().circle_filled(mark, 4.0, ink);
        }
    }
    ui.painter().galley(pos2(tag.left() + 21.0, right.y - number.size().y / 2.0), number, ink);
    let said = set.words.counted(group.name, count, what);
    let tag = ui.interact(tag, Id::unique(("category needs", group.id)), Sense::hover());
    tag.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
    tag.on_hover_text(said);
}

fn actions(ui: &mut Ui, view: &View, group: &Group, orders: &mut Vec<Order>) {
    let (set, words) = (view.set, view.set.words);
    if menu::item(ui, set, icon::PENCIL, words.say(RENAME)) {
        orders.push(Order::Name(Named::Category(group.id.into()), group.name.into()));
    }
    let order: Vec<_> = view.store.categories.iter().map(|category| category.id.clone()).collect();
    let place = order.iter().position(|id| id == group.id).unwrap_or_default();
    for (mark, name, from) in [
        (icon::ARROW_UP, UP, place.checked_sub(1)),
        (icon::ARROW_DOWN, DOWN, (place + 1 < order.len()).then_some(place)),
    ] {
        // Two neighbors change places.
        if let Some(from) = from
            && menu::item(ui, set, mark, words.say(name))
        {
            let mut category_ids = order.clone();
            category_ids.swap(from, from + 1);
            orders.push(Order::tell::<OrderCategories>(OrderParams { category_ids }));
        }
    }
    let delete = menu::grave(ui, set, words.say(DELETE), Some(words.say(STAY)));
    SubMenu::new().show(ui, &delete, |ui| {
        if menu::item(ui, set, icon::TRASH, &words.fill(DELETE_IT, group.name)) {
            orders.push(Order::tell::<RemoveCategory>(CategoryParams { category_id: group.id.into() }));
        }
    });
}

/// Puts a project in a category, or in none.
pub(super) fn placed(project_id: ProjectId, category_id: Option<String>) -> Order {
    Order::tell::<SetCategory>(SetCategoryParams { project_id, category_id })
}

/// The line of the menu of a project that puts it in a category.
pub fn choose(ui: &mut Ui, view: &View, project: &Project, orders: &mut Vec<Order>) {
    let (set, words) = (view.set, view.set.words);
    let line = menu::more(ui, set, icon::FOLDER, words.say(CATEGORY));
    SubMenu::new().show(ui, &line, |ui| {
        let known = view.store.categories.iter().map(|category| (&*category.name, Some(&category.id)));
        for (name, id) in [(words.say(LOOSE), None)].into_iter().chain(known) {
            if menu::choice(ui, set, project.category.as_ref() == id, name, None) {
                orders.push(placed(project.id, id.cloned()));
                ui.close();
            }
        }
        menu::rule(ui, set);
        if menu::item(ui, set, icon::FOLDER_PLUS, words.say(NEW)) {
            orders.push(Order::Name(Named::NewCategory(project.id), String::new()));
        }
    });
}
