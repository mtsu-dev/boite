//! The menu of what the list shows and how.

use super::{Sidebar, pieces::GROUP_WORKING};
use crate::{
    app::{Order, View},
    card, menu,
    pages::Page,
    sheet::Setter,
    texts::{ALL_PROJECTS, DISPLAY, PROJECTS, RECENT, Text, VIEW},
    theme::icon,
};
use api::ProjectId;
use egui::{Response, ScrollArea, Ui, containers::menu::SubMenu};

const GROUP_IDLE: Text = Text("Inactive projects", "Projets inactifs");
const SHOW_DONE: Text = Text("Done conversations", "Conversations terminées");
const FILTER: Text = Text("Filter by project", "Filtrer par projet");
const AFTER_WORK: Text = Text("After work", "Fin de travail");

impl Sidebar {
    /// The menu of what the list shows and how, under its button.
    pub fn options(&mut self, button: &Response, view: &View, orders: &mut Vec<Order>) {
        let categories = self.display().categories;
        let (set, words, display) = (view.set, view.set.words, &mut self.kept.display);
        menu::under(button, |ui| {
            menu::head(ui, set, words.say(VIEW));
            for (recent, name) in [(false, words.say(PROJECTS)), (true, words.say(RECENT))] {
                if menu::choice(ui, set, display.recent == recent, name, None) {
                    display.recent = recent;
                }
            }
            menu::rule(ui, set);
            if display.recent {
                filter(ui, view, &mut display.only);
            } else {
                menu::head(ui, set, words.say(SORT));
                for (own, name) in [(false, LATEST), (true, OWN)] {
                    if menu::choice(ui, set, display.own_order == own, words.say(name), None) {
                        display.own_order = own;
                    }
                }
            }
            menu::rule(ui, set);
            menu::head(ui, set, words.say(DISPLAY));
            for (on, name, about) in [
                (&mut display.group_working, words.say(GROUP_WORKING), WORKING),
                (&mut display.done, words.say(SHOW_DONE), DONE),
            ] {
                option(ui, set, on, name, words.say(about));
            }
            // The categories stand where these would.
            if !categories && !display.recent {
                option(ui, set, &mut display.group_idle, words.say(GROUP_IDLE), words.say(IDLE));
            }
            menu::rule(ui, set);
            if menu::item(ui, set, icon::ARCHIVE, words.say(Page::Archived.name())) {
                orders.push(Order::Setting(Page::Archived, None));
            }
            let project = view.project().and_then(|id| view.store.project(id)).filter(|project| project.repository);
            if let Some(project) = project {
                let after = menu::more(ui, set, icon::PULL_MERGED, words.say(AFTER_WORK));
                SubMenu::new().show(ui, &after, |ui| {
                    menu::head(ui, set, &project.name);
                    card::after_work(ui, set, project, orders);
                });
            }
        });
    }
}

/// The one project whose conversations are listed, or all of them.
fn filter(ui: &mut Ui, view: &View, only: &mut Option<ProjectId>) {
    let (set, words) = (view.set, view.set.words);
    let one = only.and_then(|id| view.store.project(id)).map(|project| &*project.name);
    menu::head(ui, set, words.say(FILTER));
    let by = menu::more(ui, set, icon::FOLDER, one.unwrap_or(words.say(ALL_PROJECTS)));
    SubMenu::new().show(ui, &by, |ui| {
        ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            if menu::choice(ui, set, one.is_none(), words.say(ALL_PROJECTS), None) {
                *only = None;
            }
            for project in view.store.projects.iter().filter(|project| project.archived != Some(true)) {
                let on = *only == Some(project.id);
                if ui.push_id(project.id, |ui| menu::choice(ui, set, on, &project.name, None)).inner {
                    *only = Some(project.id);
                }
            }
        });
    });
}

fn option(ui: &mut Ui, set: &Setter, on: &mut bool, name: &str, about: &str) {
    if menu::choice(ui, set, *on, name, Some(about)) {
        *on = !*on;
    }
}

const SORT: Text = Text("Sort projects by", "Trier les projets par");
const LATEST: Text = Text("Latest activity", "Dernière activité");
const OWN: Text = Text("Own order", "Ordre personnel");
const WORKING: Text = Text("Folds the conversations at work", "Replie les conversations au travail");
const DONE: Text = Text("Shows the conversations marked done", "Affiche les conversations marquées terminées");
const IDLE: Text = Text("Folds the projects at rest", "Replie les projets au repos");
