//! What the app that came before this window left for when the core is there. Each part is placed once, as soon as what it
//! needs is known.

use super::{App, HOME, Seat, Shown};
use crate::kept::{Carried, DISMISSED, FOLDS, Left, OLD_STARS, PRESENCE, STARS, is_local};
use api::{
    Time,
    core::CoreInfo,
    projects::{Archive, ArchiveParams},
    settings::Set,
};
use serde_json::{Value, json};
use std::collections::HashSet;

impl App {
    /// The app was on this computer, whatever machine is in front now.
    pub(super) fn settle_carried(&mut self, ctx: &egui::Context) {
        let nothing = |app: &mut Self| {
            let carried = &app.composer.drafts.carried;
            carried.is_empty() && !carried.is_placed()
        };
        if self.at(HOME, nothing).unwrap_or(true) {
            return;
        }
        self.at(HOME, Self::settle_own);
        let mut answered = Vec::new();
        self.each(|app| {
            let is_other = app.hub.seat != HOME && app.store.is_heard();
            if is_other && std::mem::take(&mut app.composer.drafts.carried.has_boxes) {
                answered.push(app.hub.seat);
            }
        });
        answered.into_iter().for_each(|seat| self.settle_there(seat));
        let mut writes = false;
        self.each(|app| writes |= app.composer.drafts.is_kept_soon());
        self.at(HOME, |app| {
            let carried = &mut app.composer.drafts.carried;
            // Not before the cores have what came in the boxes: until then the next opening places it again.
            if carried.is_placed() && !writes {
                let _ = carried.write();
                // This frame was drawn without it.
                ctx.request_repaint();
            }
        });
    }

    /// What waited for another machine, which says what it has for the first time.
    fn settle_there(&mut self, seat: Seat) {
        let Some(mut carried) = self.at(HOME, |app| std::mem::take(&mut app.composer.drafts.carried)) else { return };
        if !carried.is_empty() {
            self.at(seat, |app| app.place_there(&mut carried));
        }
        self.at(HOME, |app| app.composer.drafts.carried = carried);
    }

    fn place_there(&mut self, carried: &mut Carried) {
        let Some(core) = self.store.info.clone() else { return };
        let threads: HashSet<_> = self.store.threads.iter().map(|thread| thread.id).collect();
        let has = |thread| threads.contains(&thread);
        let who = carried.who(&core, &has);
        let later = carried.later_there(&who);
        self.sidebar.kept.put_off.extend(later.into_iter().map(|release| format!("{}/{release}", core.core_id)));
        carried.show_there(&who, &mut self.sidebar.kept);
        if let Some(project) = carried.latest_there(&who) {
            self.sidebar.kept.latest.entry(core.core_id.clone()).or_insert(project);
        }
        carried.aside_there(&who, |texts| self.composer.drafts.aside.add(texts).is_ok());
        self.archive_carried(carried.archives_there(&who));
        self.put_boxes(carried.boxes_there(&who));
    }

    fn settle_own(&mut self) {
        if self.composer.drafts.carried.is_empty() || !self.store.connected {
            return;
        }
        self.put_off();
        if !self.store.categories.is_empty() {
            self.shut_categories();
        }
        // Those of the core come beside that of the window.
        if self.store.settings.len() > 1 && !self.store.accounts.is_empty() {
            self.set_carried();
        }
        // Once, and not at each frame for what is of other machines and stays. A draft of a conversation that is not heard
        // of yet would be taken for one that is gone.
        let is_heard = self.store.listed && self.store.heard[2];
        if is_heard && std::mem::take(&mut self.composer.drafts.carried.has_boxes) {
            let (archives, boxes) = (self.composer.drafts.carried.archives(), self.composer.drafts.carried.boxes());
            self.archive_carried(archives);
            self.put_boxes(boxes);
        }
    }

    /// Has a machine that answers go by the name it had in the app.
    pub(super) fn name_machine(&mut self, core: &CoreInfo) {
        self.at(HOME, |app| {
            let Some(name) = app.composer.drafts.carried.named(core) else { return };
            app.sidebar.kept.machines.entry(core.core_id.clone()).or_insert(name);
            let _ = app.composer.drafts.carried.write();
            app.remember();
        });
    }

    /// Before this computer says what it has: the first page is of the project the person was in, and the tabs are its own.
    pub(super) fn stood(&mut self) {
        if self.hub.seat != HOME {
            return;
        }
        self.sidebar.kept.tabs.are_of(&self.store.core);
        if let Some(project) = self.composer.drafts.carried.latest() {
            self.sidebar.kept.latest.entry(self.store.core.clone()).or_insert(project);
        }
    }

    /// The releases that the person put off, by the name of this machine.
    fn put_off(&mut self) {
        let carried = &mut self.composer.drafts.carried;
        let core = &self.store.core;
        let own = carried.take(DISMISSED).map(|version| format!("app@{version}"));
        let later = carried.later(is_local).into_iter();
        self.sidebar.kept.put_off.extend(own.into_iter().chain(later).map(|release| format!("{core}/{release}")));
    }

    /// The app knew the categories by their names.
    fn shut_categories(&mut self) {
        let Some(names) = self.composer.drafts.carried.take(FOLDS) else { return };
        let names: Vec<String> = serde_json::from_str(&names).unwrap_or_default();
        let shut = self.store.categories.iter().filter(|one| names.contains(&one.name.trim().to_lowercase()));
        self.sidebar.kept.shut.extend(shut.map(|one| one.id.clone()));
    }

    /// What the app kept on the device and the core keeps now.
    fn set_carried(&mut self) {
        let carried = &mut self.composer.drafts.carried;
        let mut set = serde_json::Map::new();
        if carried.take(PRESENCE).is_some() && !self.store.settings.contains_key("discordPresence") {
            set.insert("discordPresence".into(), true.into());
        }
        let read = |text: String| serde_json::from_str::<Value>(&text).unwrap_or_default();
        let (stars, old) = (carried.take(STARS).map(read), carried.take(OLD_STARS).map(read));
        let last = self.store.settings.get("modelFavorites").and_then(|stars| stars["at"].as_u64()).unwrap_or_default();
        let mut stars = stars.filter(|stars| stars["at"].as_u64() > Some(last));
        if let Some(old) = old.as_ref().and_then(Value::as_array).filter(|_| stars.is_none() && last == 0) {
            let label = |star: &Value| {
                let own = |account: &&api::accounts::Account| star["accountId"] == account.id.as_str();
                self.store.accounts.iter().find(own).map(|account| account.label.clone())
            };
            let one = |star: &Value| {
                let mut one = json!({ "providerId": star["providerId"], "model": star["model"] });
                label(star).into_iter().for_each(|label| one["account"] = label.into());
                one
            };
            stars = Some(json!({ "at": Time::now().0, "items": old.iter().map(one).collect::<Vec<_>>() }));
        }
        stars.into_iter().for_each(|stars| drop(set.insert("modelFavorites".into(), stars)));
        if !set.is_empty() {
            self.tell::<Set>(set.into_iter().collect());
        }
    }

    /// Does what the person asked for while the core was not there.
    fn archive_carried(&mut self, archives: Vec<(String, bool)>) {
        for (id, away) in archives {
            let project = id.parse().ok().and_then(|id| self.store.project(id));
            if let Some(project) = project.filter(|project| (project.archived == Some(true)) != away) {
                self.tell::<Archive>(ArchiveParams { project_id: project.id, archived: Some(away) });
            }
        }
    }

    fn put_boxes(&mut self, boxes: Vec<Left>) {
        let store = &self.store;
        let is_there = |shown: Shown| match shown {
            Shown::Thread(thread) => store.thread(thread).is_some(),
            _ => shown.draft().is_some_and(|project| project.is_none_or(|project| store.project(project).is_some())),
        };
        for left in boxes {
            self.composer.drafts.came(left, is_there);
        }
    }
}
