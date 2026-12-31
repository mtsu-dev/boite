//! The menu of what the list shows and how.

use super::{Sidebar, pieces::GROUP_WORKING};
use crate::{
    app::{HOME, Order, Seat, View},
    card, cut,
    habits::Control,
    menu,
    order::Display,
    pages::{Page, roster},
    phone,
    sheet::{Look, Setter, press},
    store::Store,
    texts::{ADD_PROJECT, ALL_MACHINES, ALL_PROJECTS, PROJECTS, Text, VIEW},
    theme::{Face, RADIUS_MD, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{ProjectId, projects::Project};
use egui::{
    Id, Popup, PopupCloseBehavior, Rect, Response, Role, Sense, Stroke, StrokeKind, TextFormat, Ui, WidgetInfo, pos2,
    vec2,
};

const RECENT: Text = Text("Recent", "Récent");
const SORT: Text = Text("Sort by", "Trier par");
const LATEST: Text = Text("Last activity", "Dernière activité");
const OWN: Text = Text("Custom order", "Ordre personnel");
const FILTER: Text = Text("Filter by project", "Filtrer par projet");
const MACHINES: Text = Text("Filter machines", "Filtrer les machines");
/// The machine a person sits at.
const YOURS: Text = Text("{} (you)", "{} (vous)");
const SHOWS: Text = Text("Display", "Affichage");
const WORKING: Text = Text("Folds conversations at work", "Replie les conversations au travail");
const SHOW_DONE: Text = Text("Done conversations", "Conversations terminées");
const DONE: Text = Text("Lists conversations marked done", "Affiche les conversations marquées terminées");
const GROUP_IDLE: Text = Text("Inactive projects", "Projets inactifs");
const IDLE: Text = Text("Folds projects at rest", "Replie les projets au repos");
const AFTER_WORK: Text = Text("After work", "Fin de travail");
const ON: Text = Text("{} on", "Actives\u{a0}: {}");

/// How wide it is inside its edge, and how high at most.
const WIDE: f32 = 244.0;
const TALL: f32 = 628.0;
/// A line, then the hair that parts it from the next one.
const LINE: f32 = 32.0;
const HAIR: f32 = 1.0;
/// How much taller a line is for a finger.
const FINGER: f32 = 12.0;
/// Where the text of a line begins, and where that of one with a sign does.
const LEFT: f32 = 10.0;
const INSET: f32 = 36.0;
const LABEL: f32 = 12.0;

impl Sidebar {
    /// The menu of what the list shows and how, under its button.
    pub fn options(&mut self, button: &Response, view: &View, orders: &mut Vec<Order>) {
        self.tells(button, view);
        // It ends with its button, but never leaves the window.
        let left = (button.rect.right() - WIDE - 12.0).max(12.0);
        let menu = Popup::menu(button).at_position(pos2(left, button.rect.bottom() + 7.0));
        // It stays while a person tries what it offers.
        let menu = menu.close_behavior(PopupCloseBehavior::CloseOnClickOutside);
        menu::staged(menu, |ui| {
            ui.set_width(menu::wide(ui, WIDE));
            ui.spacing_mut().item_spacing.y = 0.0;
            let most = TALL.min(ui.ctx().content_rect().height() - 80.0);
            menu::tall(ui, most).show(ui, |ui| self.choices(ui, view, orders));
        });
    }

    /// The button is lit while its menu is open, and has a dot while something is hidden.
    fn tells(&self, button: &Response, view: &View) {
        let theme = view.set.theme;
        let painter = button.ctx.layer_painter(button.layer_id);
        let center = button.rect.center();
        if Popup::is_id_open(&button.ctx, Popup::default_response_id(button)) {
            let edge = Theme::hairline(theme.edge);
            painter.rect(button.rect, RADIUS_MD, theme.surface_3, edge, StrokeKind::Inside);
            let sign = view.set.icon(icon::FILTER, 16.0, theme.foreground);
            painter.galley(center - sign.size() / 2.0, sign, theme.foreground);
        }
        if self.is_filtered(view) {
            let dot = center + vec2(8.5, -8.5);
            painter.circle_filled(dot, 5.5, theme.background);
            painter.circle_filled(dot, 3.5, theme.foreground);
        }
    }

    fn choices(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let (categories, machines) = (self.display().categories, self.listable(view));
        let (one, set, words) = (self.only(view), view.set, view.set.words);
        let display = &mut self.kept.display;
        label(ui, set, words.say(VIEW));
        for (recent, name) in [(false, words.say(PROJECTS)), (true, words.say(RECENT))] {
            if choice(ui, set, display.recent == recent, (None, name)) {
                display.recent = recent;
            }
        }
        rule(ui, set);
        if display.recent {
            filter(ui, view, (&machines, &mut display.only));
        } else {
            label(ui, set, words.say(SORT));
            for (own, name) in [(false, LATEST), (true, OWN)] {
                if choice(ui, set, display.own_order == own, (None, words.say(name))) {
                    display.own_order = own;
                }
            }
        }
        rule(ui, set);
        if view.machines.is_several() {
            self.each_machine(ui, view, one);
            rule(ui, set);
        }
        let display = &mut self.kept.display;
        label(ui, set, words.say(SHOWS));
        // The categories stand where the inactive ones would.
        folds(ui, set, display, !categories);
        rule(ui, set);
        let project = view.project().and_then(|id| view.store.project(id)).filter(|project| project.repository);
        if let Some(project) = project {
            let after = after(ui, set, project);
            menu::further(ui, set, &after, |ui| {
                menu::head(ui, set, &project.name);
                card::after_work(ui, set, project, orders);
            });
            rule(ui, set);
        }
        let archived = words.say(Page::Archived.name());
        if line(ui, set, (Some(icon::ARCHIVE), archived), (Some(icon::CHEVRON_RIGHT), false)).clicked() {
            orders.push(Order::Setting(Page::Archived, None));
            ui.close();
        }
        if view.store.shows(Control::AddProject)
            && line(ui, set, (Some(icon::FOLDER_PLUS), words.say(ADD_PROJECT)), (None, false)).clicked()
        {
            orders.push(Order::Browse(None));
            ui.close();
        }
    }

    /// The one machine whose projects are listed, or all of them.
    fn each_machine(&mut self, ui: &mut Ui, view: &View, one: Option<Seat>) {
        let (set, words, all) = (view.set, view.set.words, view.machines);
        label(ui, set, words.say(MACHINES));
        if choice(ui, set, one.is_none(), (Some(icon::LAYERS), words.say(ALL_MACHINES))) {
            self.machine = None;
        }
        for (seat, store) in all.all() {
            let name = all.name(seat);
            let name = if seat == HOME { words.fill(YOURS, name) } else { name.into() };
            let sign = Some(roster::sign_of(all, seat));
            if ui.push_id(seat, |ui| choice(ui, set, one == Some(seat), (sign, &name))).inner {
                self.machine = Some(seat);
                self.kept.display.only.take_if(|id| store.project(*id).is_none());
            }
        }
    }
}

/// The one project whose conversations are listed, or all of them.
fn filter(ui: &mut Ui, view: &View, (machines, only): (&[(Seat, &Store)], &mut Option<ProjectId>)) {
    let (set, words) = (view.set, view.set.words);
    let all = || machines.iter().flat_map(|(seat, store)| store.projects.iter().map(|project| (*seat, project)));
    let one = only.and_then(|id| all().find(|(_, project)| project.id == id)).map(|(_, project)| &*project.name);
    label(ui, set, words.say(FILTER));
    let name = one.unwrap_or(words.say(ALL_PROJECTS));
    let by = line(ui, set, (Some(icon::FOLDER), name), (Some(icon::CHEVRON_DOWN), false));
    menu::further(ui, set, &by, |ui| {
        menu::tall(ui, 320.0).show(ui, |ui| {
            if menu::choice(ui, set, one.is_none(), words.say(ALL_PROJECTS), None) {
                *only = None;
            }
            for (seat, project) in all().filter(|(_, project)| project.archived != Some(true)) {
                let on = *only == Some(project.id);
                let place = view.machines.tells(seat).then(|| view.machines.name(seat));
                if ui.push_id(project.id, |ui| menu::choice(ui, set, on, &project.name, place)).inner {
                    *only = Some(project.id);
                }
            }
        });
    });
}

/// What the list folds away, or shows as well.
fn folds(ui: &mut Ui, set: &Setter, display: &mut Display, has_idle: bool) {
    let idle = has_idle && !display.recent;
    let all = [
        (&mut display.group_working, GROUP_WORKING, WORKING, true),
        (&mut display.done, SHOW_DONE, DONE, true),
        (&mut display.group_idle, GROUP_IDLE, IDLE, idle),
    ];
    for (on, name, says, _) in all.into_iter().filter(|(.., shown)| *shown) {
        let (name, theme) = (set.words.say(name), set.theme);
        let said = set.line(name, Theme::text(Face::Text, TEXT_BODY, theme.foreground), WIDE);
        let about = TextFormat { line_height: Some(15.5), ..Theme::text(Face::Text, LABEL, theme.muted) };
        let about = set.text(set.words.say(says), about, menu::wide(ui, WIDE) - 58.0);
        let place = room(ui, 30.0 + about.size().y);
        let pressed = press(ui, ui.scope_id().with(name), place, name, Look::Bare, theme);
        pressed.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, *on, name));
        ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_description(set.words.say(says)));
        let left = place.left() + LEFT;
        ui.painter().galley(pos2(left, place.top() + 14.0 - said.size().y / 2.0), said, theme.foreground);
        ui.painter().galley(pos2(left, place.top() + 24.0), about, theme.muted);
        switch(ui, theme, pressed.id, pos2(place.right() - LEFT - 14.0, place.center().y), *on);
        if pressed.clicked() {
            *on = !*on;
        }
    }
}

/// The project whose rules for finished work are a step away, and how many of them are on.
fn after(ui: &mut Ui, set: &Setter, project: &Project) -> Response {
    let (theme, words) = (set.theme, set.words);
    let place = room(ui, 48.0);
    let name = words.say(AFTER_WORK);
    let pressed = press(ui, ui.scope_id().with(name), place, name, Look::Bare, theme);
    let middle = place.center().y;
    card::tile(ui, set, project, pos2(place.left() + 18.0, middle));
    let sign = set.icon(icon::CHEVRON_RIGHT, 14.0, theme.muted);
    ui.painter().galley(pos2(place.right() - 17.0, middle) - sign.size() / 2.0, sign, theme.muted);
    let on = [project.auto_archive_merged_pr, project.auto_remove_worktrees];
    let on = on.iter().filter(|on| **on != Some(false));
    let on = words.fill(ON, on.count());
    ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_description(format!("{}, {on}", project.name)));
    let on = set.line(on, Theme::text(Face::Text, TEXT_META, theme.muted), WIDE);
    let right = place.right() - 34.0 - on.size().x;
    ui.painter().galley(pos2(right, middle - on.size().y / 2.0), on, theme.muted);
    for (said, size, ink, at) in
        [(name, TEXT_BODY, theme.foreground, middle - 10.0), (&*project.name, TEXT_META, theme.muted, middle + 10.0)]
    {
        let said = set.line(said, Theme::text(Face::Text, size, ink), f32::INFINITY);
        let room = Rect::from_x_y_ranges(place.left() + INSET..=right - 8.0, at - 10.0..=at + 10.0);
        cut::line(ui, said, room);
    }
    pressed
}

/// The name of the lines that follow.
fn label(ui: &mut Ui, set: &Setter, name: &str) {
    let (said, name) = (name, set.line(name, Theme::text(Face::Title, LABEL, set.theme.muted), WIDE));
    let place = room(ui, 28.0);
    phone::says(ui, said, place, said);
    ui.painter().galley(pos2(place.left() + LEFT, place.top() + 15.0 - name.size().y / 2.0), name, set.theme.muted);
}

fn rule(ui: &mut Ui, set: &Setter) {
    let place = ui.allocate_response(vec2(menu::wide(ui, WIDE), 12.0), Sense::hover()).rect;
    ui.painter().hline(place.x_range(), place.top() + 5.5, Theme::hairline(set.theme.border));
}

/// One of several, on its own ground when it is the one. Says whether it was pressed.
fn choice(ui: &mut Ui, set: &Setter, on: bool, (sign, name): (Option<char>, &str)) -> bool {
    let line = line(ui, set, (sign, name), (on.then_some(icon::CHECK), on));
    line.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, name));
    line.clicked()
}

fn line(ui: &mut Ui, set: &Setter, (sign, name): (Option<char>, &str), (end, lit): (Option<char>, bool)) -> Response {
    let (theme, place) = (set.theme, room(ui, LINE + if phone::is_on(ui.ctx()) { FINGER } else { 0.0 }));
    if lit {
        ui.painter().rect_filled(place, RADIUS_MD, theme.active);
    }
    let pressed = press(ui, ui.scope_id().with(name), place, name, Look::Bare, theme);
    let middle = place.center().y;
    for (sign, size, x) in [(sign, 16.0, place.left() + 18.0), (end, 14.0, place.right() - 17.0)] {
        if let Some(sign) = sign {
            let sign = set.icon(sign, size, theme.muted);
            ui.painter().galley(pos2(x, middle) - sign.size() / 2.0, sign, theme.muted);
        }
    }
    let left = place.left() + if sign.is_some() { INSET } else { LEFT };
    let name = set.line(name, Theme::text(Face::Text, TEXT_BODY, theme.foreground), f32::INFINITY);
    cut::line(ui, name, place.with_min_x(left).with_max_x(place.right() - 32.0));
    pressed
}

fn room(ui: &mut Ui, tall: f32) -> Rect {
    let place = ui.allocate_response(vec2(menu::wide(ui, WIDE), tall + HAIR), Sense::hover()).rect;
    place.with_max_y(place.bottom() - HAIR)
}

/// How a line stands: its knob goes to the other side.
fn switch(ui: &Ui, theme: &Theme, id: Id, center: egui::Pos2, on: bool) {
    let way = crate::motion::turn(ui.ctx(), id, on);
    let place = Rect::from_center_size(center, vec2(28.0, 16.0));
    let rim = Stroke::new(1.0, theme.switch_rim.lerp_to_gamma(theme.foreground, way));
    let fill = theme.foreground.gamma_multiply(way);
    ui.painter().rect(place, 8, fill, rim, StrokeKind::Inside);
    let knob = place.left_center() + vec2(8.0 + 12.0 * way, 0.0);
    ui.painter().circle_filled(knob, 4.0, theme.subtle.lerp_to_gamma(theme.background, way));
}
