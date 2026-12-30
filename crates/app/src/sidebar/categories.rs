//! The categories a person puts their projects in: folds that they named, in place of those the list makes by itself.

use super::{
    LINE, Sidebar,
    anchor::Spot,
    drag::{What, dashes},
    fold::Fold,
    prompt::Prompt,
    toggle,
};
use crate::{
    app::{Order, Seat, View},
    card::ring,
    experiments::Experiment,
    facts::Mark,
    menu,
    order::{Card, Display, Row, State, categories, is_same, key},
    phrases::Counted,
    sheet::{Setter, meta},
    state,
    store::{News, Store},
    texts::{Text, WORKING_WORD},
    theme::{FRAME_GAP, Face, RADIUS_LG, TEXT_META, Theme, icon},
};
use api::{
    ProjectId,
    projects::{
        AddCategory, AddCategoryParams, Category, CategoryParams, Project, RemoveCategory, SetCategory,
        SetCategoryParams,
    },
};
use egui::{Color32, Galley, Id, Pos2, Rect, Role, Sense, Ui, WidgetInfo, containers::menu::SubMenu, pos2, vec2};
use std::{cell::Cell, sync::Arc};

const CATEGORY: Text = Text("Category", "Catégorie");
pub(super) const NEW: Text = Text("New category", "Nouvelle catégorie");
const LOOSE: Text = Text("No category", "Aucune catégorie");
const EMPTY: Text = Text(
    "No project here. Drag one onto this category, or choose it in a project menu.",
    "Aucun projet ici. Glissez-en un sur cette catégorie, ou choisissez-la dans le menu d'un projet.",
);
const OUT: Text = Text("Drop here for no category", "Déposer ici pour aucune catégorie");
const ACTIONS: Text = Text("Actions of the category {}", "Actions de la catégorie {}");
pub(super) const RENAME: Text = Text("Rename category", "Renommer la catégorie");
const UP: Text = Text("Move category up", "Monter la catégorie");
const DOWN: Text = Text("Move category down", "Descendre la catégorie");
const DELETE: Text = Text("Delete category", "Supprimer la catégorie");
const STAY: Text =
    Text("Its projects stay in the list, in no category.", "Ses projets restent dans la liste, sans catégorie.");
const DELETE_IT: Text = Text("Delete the category {}", "Supprimer la catégorie {}");

/// A list narrower than this keeps the name of a category before the word of what it needs.
const WORDY: f32 = 272.0;

/// One fold of the list. That of the projects in no category has no name of a person.
struct Group<'a> {
    id: &'a str,
    name: &'a str,
    /// Its name as the folds are kept, or nothing.
    key: String,
    /// Whether it is the first, or the last, and what its menu says of its place: higher, or lower.
    ends: (bool, bool),
    moves: Cell<Option<bool>>,
    /// What it is on each machine that has it.
    own: Vec<(Seat, &'a Category)>,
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
        let machines = self.machines(view);
        let known = categories(machines.iter().map(|(_, store)| *store), view.machines.categories);
        let names: Vec<_> = known.iter().map(|one| key(&one.name)).collect();
        if let Some(held) = &mut self.held {
            held.shown.categories.clone_from(&names);
        }
        let of = |key: Option<&str>| cards.iter().filter(|card| card.category.as_deref() == key).collect::<Vec<_>>();
        let mut order = None;
        for (nth, &category) in known.iter().enumerate() {
            let same = machines.iter().flat_map(|(seat, store)| store.categories.iter().map(|one| (*seat, one)));
            let own =
                same.filter(|(_, one)| machines.len() > 1 && is_same(one, category) || one.id == category.id).collect();
            let (key, ends) = (names[nth].clone(), (nth == 0, nth + 1 == known.len()));
            let (cards, moves) = (of(Some(&key)), Cell::default());
            let group = Group { id: &category.id, name: &category.name, key, ends, moves, own, cards };
            let (what, top) = (What::category(&category.name), ui.cursor().top());
            let across = ui.max_rect().x_range();
            let before = self.gap(ui, (what, false));
            ui.add_space(before);
            let room =
                self.room(ui, view, (what, false), Rect::from_x_y_ranges(across, top..=top + before - FRAME_GAP));
            self.lands(room);
            let begins = ui.cursor().top();
            ui.set_opacity(self.faint(what));
            self.group(ui, view, &group, orders);
            ui.set_opacity(1.0);
            let ends = ui.cursor().top();
            let after = self.gap(ui, (what, true));
            ui.add_space(after);
            let room =
                self.room(ui, view, (what, true), Rect::from_x_y_ranges(across, ends..=ends + after - FRAME_GAP));
            self.lands(room);
            let place = Rect::from_x_y_ranges(across, begins..=ends);
            self.among(ui, &names[nth], (place, Rect::from_x_y_ranges(across, top..=ends + after)));
            if let Some(up) = group.moves.take() {
                let mut moved = names.clone();
                moved.swap(nth, if up { nth - 1 } else { nth + 1 });
                order = Some(moved);
            }
        }
        if let Some(order) = order {
            self.sorts(view, &order, orders);
        }
        let name = view.set.words.say(LOOSE);
        let (key, ends, moves) = (String::new(), (true, true), Cell::default());
        let loose = Group { id: "", name, key, ends, moves, own: Vec::new(), cards: of(None) };
        if known.is_empty() || loose.cards.is_empty() {
            loose.cards.iter().for_each(|card| self.card(ui, view, card, orders));
            if loose.cards.is_empty() && self.lifts_out(view) {
                let place = ui.allocate_response(vec2(ui.available_width(), LINE + 16.0), Sense::hover()).rect;
                let place = place.shrink2(vec2(0.0, 8.0));
                dashes(ui, view.set.theme, place, RADIUS_LG);
                let said = view.set.text(
                    view.set.words.say(OUT),
                    Theme::text(Face::Text, TEXT_META, view.set.theme.muted),
                    400.0,
                );
                ui.painter().galley(place.center() - said.size() / 2.0, said, view.set.theme.muted);
                self.over_category(ui, view, (None, true), place);
            }
        } else {
            self.group(ui, view, &loose, orders);
        }
    }

    fn group(&mut self, ui: &mut Ui, view: &View, group: &Group, orders: &mut Vec<Order>) {
        let (set, open, what) = (view.set, !self.kept.shut.contains(&group.key), What::category(group.name));
        let place = line(ui);
        // One without a project takes what is let go under its name too.
        let empty = (open && group.cards.is_empty()).then(|| {
            ui.add_space(3.0);
            let said = Theme::text(Face::Text, TEXT_META, set.theme.muted);
            let said = set.text(set.words.say(EMPTY), said, ui.available_width() - 20.0);
            let place = ui.allocate_response(vec2(ui.available_width(), said.size().y + 14.0), Sense::hover()).rect;
            (place, said)
        });
        let whole = empty.as_ref().map_or(place, |(under, _)| place.union(*under));
        self.over_category(ui, view, (group.own.first().map(|(_, category)| *category), open), whole);
        self.anchor.meets(&Spot::line(what.slides(), place.y_range()));
        let slid = vec2(0.0, self.slide.at(what.slides(), place.top()));
        if let Some((under, said)) = empty {
            ui.painter().galley(under.min + slid + vec2(10.0, 4.0), said, set.theme.muted);
        }
        let place = place.translate(slid);
        self.lies(what, place.min);
        ui.painter().hline(place.x_range(), place.top(), Theme::hairline(set.theme.border));
        // It lies behind the head, as what moves a project does. The projects in none have no place to change.
        if !group.id.is_empty() && self.lifts(ui, view, (what, view.seat), place) {
            self.lift((what, view.seat), group.name);
        }
        if head(ui, view, group, (place.with_min_y(place.top() + 2.0), open), orders) {
            toggle(&mut self.kept.shut, group.key.clone());
        }
        if open && !group.cards.is_empty() {
            ui.add_space(3.0);
            group.cards.iter().for_each(|card| self.card(ui, view, card, orders));
        }
    }
}

fn line(ui: &mut Ui) -> Rect {
    ui.allocate_response(vec2(ui.available_width(), LINE), Sense::hover()).rect
}

/// The name of a fold, how many projects it has and, once it is closed, how many of their conversations need the person.
/// Says whether it was pressed.
fn head(ui: &mut Ui, view: &View, group: &Group, (place, open): (Rect, bool), orders: &mut Vec<Order>) -> bool {
    let set = view.set;
    let id = Id::unique(("category", group.id));
    let has_menu = !group.id.is_empty();
    let line = place.with_max_x(place.right() - if has_menu { 36.0 } else { 0.0 });
    let count = group.cards.len();
    let needs = Needs::of(group).filter(|_| !open);
    let wide = needs.as_ref().map_or(0.0, |needs| needs.wide(set, place) + 11.0);
    let fold = Fold { id, name: group.name, said: group.name, sign: None, count, tip: None };
    let pressed = fold.show(ui, set, (line, wide), open);
    if let Some(needs) = needs {
        needs.show(ui, set, group, pos2(fold.ends(line) - 11.0, place.center().y), place);
    }
    if has_menu {
        menu::beside(ui, &pressed, |ui| actions(ui, view, group, orders));
        let is_open = egui::Popup::is_id_open(ui.ctx(), id.with("more").with("popup"));
        let near = ui.rect_contains_pointer(place)
            || is_open
            || ui.memory(|memory| memory.has_focus(id) || memory.has_focus(id.with("more")));
        if near {
            let name = set.words.fill(ACTIONS, group.name);
            let at = pos2(place.right() - 18.0, place.center().y);
            let more = menu::slight(ui, set, id.with("more"), at, (icon::MORE, 15.0), &name);
            menu::under(&more, |ui| actions(ui, view, group, orders));
        }
    }
    pressed.clicked()
}

/// How many conversations under a closed fold need the person, or work when none does.
struct Needs {
    count: usize,
    what: Counted,
}

impl Needs {
    fn of(group: &Group) -> Option<Self> {
        let count = |is: fn(&Row) -> bool| group.cards.iter().flat_map(|card| &card.rows).filter(|row| is(row)).count();
        let failed = count(|row| row.state == State::Failed && row.needs());
        let (needs, works) = (count(Row::needs), count(|row| row.state.is_busy()));
        match needs {
            0 if works == 0 => None,
            0 => Some(Self { count: works, what: Counted::Working }),
            _ if needs == failed => Some(Self { count: needs, what: Counted::Failed }),
            _ => Some(Self { count: needs, what: Counted::Waiting }),
        }
    }

    fn ink(&self, theme: &Theme) -> (Color32, Color32) {
        match self.what {
            Counted::Failed => (theme.danger, theme.danger.gamma_multiply(0.12)),
            Counted::Waiting => (theme.live, theme.live_soft),
            Counted::Working | Counted::Done | Counted::Archived => (theme.accent, theme.accent_soft),
        }
    }

    /// Its word, which gives way first in a narrow list, and its number.
    fn texts(&self, set: &Setter, place: Rect) -> (Option<Arc<Galley>>, Arc<Galley>) {
        let word = match self.what {
            Counted::Failed => set.words.state(State::Failed).unwrap_or_default(),
            Counted::Waiting => set.words.state(State::Waits).unwrap_or_default(),
            Counted::Working | Counted::Done | Counted::Archived => set.words.say(WORKING_WORD),
        };
        let word = (place.width() >= WORDY).then(|| meta(set, word, set.theme.muted));
        let bold = Theme::text(Face::Title, TEXT_META, self.ink(set.theme).0);
        (word, set.line(self.count.to_string(), bold, 60.0))
    }

    fn wide(&self, set: &Setter, place: Rect) -> f32 {
        let (word, number) = self.texts(set, place);
        29.0 + word.map_or(0.0, |word| word.size().x + 5.0) + number.size().x + 1.0
    }

    /// Draws them in a tag of their own, which ends at `right`: their number is not that of the projects.
    fn show(&self, ui: &Ui, set: &Setter, group: &Group, right: Pos2, place: Rect) {
        let (theme, (ink, ground)) = (set.theme, self.ink(set.theme));
        let (word, number) = self.texts(set, place);
        let tag = Rect::from_min_max(right - vec2(self.wide(set, place), 12.0), right + vec2(0.0, 12.0));
        ui.painter().rect_filled(tag, 12.0, ground);
        let mark = pos2(tag.left() + 13.0, right.y);
        match self.what {
            Counted::Working => ring(ui, theme, mark),
            Counted::Failed => state::mark(ui, set, State::Failed, mark),
            Counted::Waiting | Counted::Done | Counted::Archived => {
                ui.painter().circle_filled(mark, 4.0, ink);
            }
        }
        let mut left = tag.left() + 22.0;
        if let Some(word) = word {
            let wide = word.size().x;
            ui.painter().galley(pos2(left, right.y - word.size().y / 2.0), word, theme.muted);
            left += wide + 5.0;
        }
        ui.painter().galley(pos2(left, right.y - number.size().y / 2.0), number, ink);
        let said = set.words.counted(group.name, self.count, self.what);
        let tag = ui.interact(tag, Id::unique(("category needs", group.id)), Sense::hover());
        tag.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
        tag.on_hover_text(said);
    }
}

fn actions(ui: &mut Ui, view: &View, group: &Group, orders: &mut Vec<Order>) {
    let (set, words) = (view.set, view.set.words);
    if menu::item(ui, set, icon::PENCIL_LINE, words.say(RENAME)) {
        let own = group.own.iter().map(|(seat, one)| (*seat, one.id.clone()));
        orders.push(Order::Category(Prompt::rename(group.name, own.collect())));
    }
    for (mark, name, up, is_end) in
        [(icon::ARROW_UP, UP, true, group.ends.0), (icon::ARROW_DOWN, DOWN, false, group.ends.1)]
    {
        if ui.add_enabled_ui(!is_end, |ui| menu::item(ui, set, mark, words.say(name))).inner {
            group.moves.set(Some(up));
        }
    }
    let delete = menu::grave(ui, set, words.say(DELETE), (Some(words.say(STAY)), false));
    SubMenu::new().show(ui, &delete, |ui| {
        if menu::item(ui, set, icon::TRASH, &words.fill(DELETE_IT, group.name)) {
            orders.extend(group.own.iter().map(|(seat, one)| {
                Order::tell::<RemoveCategory>(CategoryParams { category_id: one.id.clone() }).on(*seat)
            }));
        }
    });
}

/// Puts a project of this machine in a category, or in none. One that only another machine has is made on this one. The
/// mark tells who waits for it what came of it.
pub(super) fn placed(store: &Store, project_id: ProjectId, category: Option<&Category>, mark: Option<Mark>) -> Order {
    let known = |category: &Category| store.categories.iter().find(|one| is_same(one, category));
    let category_id = match category.map(|category| known(category).ok_or(category)) {
        Some(Err(other)) => {
            let made = AddCategoryParams { name: other.name.clone() };
            let news = move |made: Category| News::Sorted(project_id, made.id);
            return match mark {
                Some(mark) => Order::hands::<AddCategory>(mark, made, news),
                None => Order::ask::<AddCategory>(made, news),
            };
        }
        Some(Ok(own)) => Some(own.id.clone()),
        None => None,
    };
    let sorted = SetCategoryParams { project_id, category_id };
    match mark {
        Some(mark) => Order::hands::<SetCategory>(mark, sorted, |_| News::Done),
        None => Order::tell::<SetCategory>(sorted),
    }
}

/// The line of the menu of a project that puts it in a category.
pub fn choose(ui: &mut Ui, view: &View, project: &Project, orders: &mut Vec<Order>) {
    let (set, words) = (view.set, view.set.words);
    let line = menu::more(ui, set, icon::FOLDER, words.say(CATEGORY));
    SubMenu::new().show(ui, &line, |ui| {
        let machines = view.machines.all();
        let all = categories(machines.iter().map(|(_, store)| *store), view.machines.categories);
        let own = view.store.categories.iter().find(|own| Some(&own.id) == project.category.as_ref());
        for category in [None].into_iter().chain(all.into_iter().map(Some)) {
            let on = match own.zip(category) {
                Some((own, category)) if view.machines.is_several() => is_same(own, category),
                Some((own, category)) => own.id == category.id,
                None => own.is_none() && category.is_none(),
            };
            let name = category.map_or(words.say(LOOSE), |category| &category.name);
            if menu::choice(ui, set, on, name, None) {
                orders.push(placed(view.store, project.id, category, None));
                ui.close();
            }
        }
        menu::rule(ui, set);
        if menu::item(ui, set, icon::FOLDER_PLUS, words.say(NEW)) {
            orders.push(Order::Category(Prompt::new(view.seat, project.id)));
        }
    });
}
