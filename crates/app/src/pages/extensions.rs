//! What people add to Boite: the extensions that are there and those that can be, on cards, with one more dialog for
//! each. What a person asked of one is said on it until the core answered, and so is what the core refused.

mod add;
mod card;
mod consent;
mod draws;
mod gear;
mod runs;
mod set;
mod told;

use super::policy;
use crate::{
    app::Order,
    facts::{Facts, Mark},
    form::{Field, Form},
    sheet::Look,
    texts::{SHOW, Text},
    theme::icon,
};
use add::Adding;
use api::{
    ById, Empty, Method,
    plugins::{Cancel, CheckParams, CheckUpdates, EnabledParams, InspectParams, List, Origin, Plugin, SetEnabled},
    policy::Rule,
};
use consent::Consent;
use draws::{brought, chips, detail, dialog, head, labelled};
use egui::{Sense, pos2, vec2};
use gear::Gear;
use std::collections::HashMap;
use told::{Filter, has_files};

pub const INTRO: Text = Text(
    "Plugins add agent commands, skills, slash commands, desktop apps and gateways. The switch on a card turns one off without uninstalling it; the gear holds its settings and details. A program a plugin downloads is checked against the SHA-256 its manifest publishes. That program runs on this machine with your rights: install only from a publisher you trust.",
    "Les extensions ajoutent des commandes d'agent, des compétences, des commandes slash, des apps et des passerelles. L'interrupteur d'une carte en désactive une sans la désinstaller\u{a0}; l'engrenage ouvre ses réglages et ses détails. Un programme téléchargé est vérifié contre le SHA-256 publié par son manifeste. Ce programme s'exécute sur cette machine avec vos droits\u{a0}: n'installez que depuis un éditeur de confiance.",
);
const SEARCH: Text = Text("Search plugins", "Chercher une extension");
const FROM_URL: Text = Text("From a URL", "Depuis une URL");
const FILTERS: [(Filter, Text); 3] = [
    (Filter::All, Text("All", "Toutes")),
    (Filter::On, Text("On", "Activées")),
    (Filter::Off, Text("Off", "Désactivées")),
];
const NO_MATCH: Text = Text("No plugin matches.", "Aucune extension ne correspond.");
const NONE_ON: Text = Text("No plugin is on.", "Aucune extension n'est activée.");
const NONE_OFF: Text = Text("No plugin is off.", "Aucune extension n'est désactivée.");

/// A card is no narrower.
const NARROWEST: f32 = 270.0;

/// What a card asks for.
enum Wish {
    Open,
    Turn,
    Install,
    Cancel,
}

/// From this width on, the search, the filters and the button are on one line.
const ONE_LINE: f32 = 640.0;

/// Something that was asked of the core for one extension, and how to know what became of it.
struct Act {
    mark: Mark,
    ended: fn(&Facts, Mark) -> Option<Option<String>>,
}

/// Those that go on by extension, and what the core refused last of each.
#[derive(Default)]
struct Acts {
    goes: HashMap<String, Act>,
    refused: HashMap<String, String>,
}

impl Acts {
    /// Asks something. What is asked of the same one meanwhile would cross it.
    fn ask<M: Method<Params: Clone + Sync>>(&mut self, orders: &mut Vec<Order>, id: &str, params: M::Params) -> Mark {
        let mark = Mark::next();
        let ended = |facts: &Facts, mark| facts.to::<M>(mark).map(|answer| answer.err().map(String::from));
        self.goes.insert(id.into(), Act { mark, ended });
        orders.push(Order::learn_to::<M>(mark, params));
        mark
    }

    fn is_busy(&self, id: &str) -> bool {
        self.goes.contains_key(id)
    }

    fn refusal(&self, id: &str) -> Option<&str> {
        self.refused.get(id).map(|reason| &**reason)
    }

    /// Hears what became of them. Says whether one of them ended.
    fn settle(&mut self, facts: &Facts) -> bool {
        let before = self.goes.len();
        let refused = &mut self.refused;
        self.goes.retain(|id, act| {
            let Some(ended) = (act.ended)(facts, act.mark) else { return true };
            match ended {
                Some(reason) => drop(refused.insert(id.clone(), reason)),
                None => drop(refused.remove(id)),
            }
            false
        });
        self.goes.len() < before
    }
}

#[derive(Default)]
pub struct Extensions {
    filter: Filter,
    acts: Acts,
    /// The looks for a newer version, which leave the rest of it to be used.
    looks: Acts,
    add: Adding,
    gear: Option<Gear>,
    consent: Option<Consent>,
    /// The offered ones were looked up once.
    is_looked: bool,
    /// Those of the page in the place they had first: none moves from under the pointer as it is installed.
    order: Vec<String>,
    /// The one that a card leads to, until it is read.
    pub wanted: Option<InspectParams>,
    /// Of when all of this is: it goes with the page, as the answers do.
    age: u64,
}

impl Extensions {
    pub fn show(&mut self, form: &mut Form) {
        let (words, theme, facts) = (form.view.set.words, form.view.set.theme, &form.view.store.facts);
        if self.age != facts.age {
            *self = Self { age: facts.age, wanted: self.wanted.take(), ..Self::default() };
        }
        if let Some(wanted) = self.wanted.take() {
            self.add.previews(form, wanted);
        }
        let is_added = self.add.settle(form);
        if self.acts.settle(facts) | self.looks.settle(facts) | is_added {
            form.orders.push(Order::learn::<List>(Empty {}));
        }
        let all = match facts.of::<List>() {
            None => return form.card("", |form| form.wait()),
            Some(Err(reason)) => return form.card("", |form| form.note(reason, theme.danger)),
            Some(Ok(all)) => all,
        };
        if !std::mem::replace(&mut self.is_looked, true) {
            let offered = |plugin: &&Plugin| {
                plugin.origin == Origin::Recommended && plugin.version.is_none() && plugin.updates.is_some()
            };
            all.iter().filter(offered).for_each(|plugin| self.look(form.orders, &plugin.id));
        }
        let sought = self.toolbar(form);
        if self.add.is_open
            && let Some(consent) = self.add.show(form, all)
        {
            self.consent = Some(consent);
        }
        self.place(all);
        let all: Vec<_> = self.order.iter().filter_map(|id| all.iter().find(|plugin| plugin.id == *id)).collect();
        let shown: Vec<_> = all.iter().filter(|plugin| told::meets(plugin, &sought, self.filter)).collect();
        if shown.is_empty() {
            let none = match self.filter {
                Filter::On if sought.is_empty() => NONE_ON,
                Filter::Off if sought.is_empty() => NONE_OFF,
                _ => NO_MATCH,
            };
            form.card("", |form| form.note(words.say(none), theme.muted));
        }
        let may = !policy::is_locked(&form.view, Rule::PluginsInstall);
        let mut asked = None;
        form.cells(shown.len(), (NARROWEST, 3, false), |form, nth| {
            let plugin = shown[nth];
            let id = &*plugin.id;
            let refused = self.acts.refusal(id);
            form.part(id, true, |form| {
                let wish = card::show(form, plugin, (self.acts.is_busy(id), may), refused);
                asked = asked.take().or(wish.map(|wish| (*plugin, wish)));
            });
        });
        if let Some((plugin, wish)) = asked {
            self.obey(form, plugin, wish);
        }
        self.dialogs(form, &all);
    }

    fn look(&mut self, orders: &mut Vec<Order>, id: &str) {
        self.looks.ask::<CheckUpdates>(orders, id, CheckParams { id: Some(id.into()) });
    }

    /// What is looked for, which of them show, and the way to one that is not there.
    fn toolbar(&mut self, form: &mut Form) -> String {
        let (set, words) = (form.view.set, form.view.set.words);
        let row = form.ui.allocate_exact_size(vec2(form.ui.available_width(), 36.0), Sense::hover()).0;
        let mut right = row.right();
        let from = form.end(&mut right, row.center().y, (Some(icon::PLUS), words.say(FROM_URL)), Look::Outline);
        form.ui.ctx().accesskit_node_builder(from.id, |node| node.set_expanded(self.add.is_open));
        if let Some(why) = policy::lock(&form.view, &[Rule::PluginsInstall, Rule::PluginsRecommended]) {
            right -= crate::tip::ROOM;
            crate::tip::lock(form.ui, set, pos2(right, row.center().y), &why);
        }
        if from.clicked() {
            self.add.flip();
        }
        if std::mem::take(&mut self.add.ends) {
            from.request_focus();
        }
        right -= 4.0;
        let filters = FILTERS.map(|(filter, name)| (filter, words.say(name).to_string()));
        let is_wide = row.width() >= ONE_LINE;
        let mut chosen = None;
        if is_wide {
            chosen = form.tabs_end((&mut right, row.center().y), words.say(SHOW), &filters, self.filter);
        }
        let field = Field { hint: words.say(SEARCH), stays: true, sign: Some(icon::SEARCH), ..Field::default() };
        form.write(row.with_max_x(right), words.say(SEARCH), "", field);
        form.ui.add_space(if is_wide { 16.0 } else { 12.0 });
        if !is_wide {
            chosen = form.tabs(words.say(SHOW), &filters, self.filter);
        }
        self.filter = chosen.unwrap_or(self.filter);
        form.held(words.say(SEARCH)).unwrap_or_default().trim().into()
    }

    /// What is there comes first, then what can be. What is added while the page is open comes under what is there.
    fn place(&mut self, all: &[Plugin]) {
        self.order.retain(|id| all.iter().any(|plugin| plugin.id == *id));
        let is_first = self.order.is_empty();
        let (there, offered): (Vec<_>, Vec<_>) = all.iter().partition(|plugin| has_files(plugin));
        for plugin in there.into_iter().chain(offered) {
            if self.order.contains(&plugin.id) {
                continue;
            }
            let is_there = |id: &String| all.iter().any(|one| one.id == *id && has_files(one));
            let at = if is_first { None } else { self.order.iter().rposition(is_there).map(|last| last + 1) };
            self.order.insert(at.unwrap_or(if is_first { self.order.len() } else { 0 }), plugin.id.clone());
        }
    }

    fn obey(&mut self, form: &mut Form, plugin: &Plugin, wish: Wish) {
        let id = plugin.id.clone();
        match wish {
            Wish::Open => {
                let gear = Gear::new(form.orders, plugin);
                self.gear = Some(gear);
            }
            Wish::Turn => {
                let params = EnabledParams { enabled: !plugin.enabled, id: id.clone() };
                self.acts.ask::<SetEnabled>(form.orders, &id, params);
            }
            Wish::Install => self.consent = Some(Consent::install(plugin)),
            Wish::Cancel => drop(self.acts.ask::<Cancel>(form.orders, &id, ById { id: id.clone() })),
        }
    }

    /// The dialog of the one whose gear was pressed, and over it what one asks for.
    fn dialogs(&mut self, form: &mut Form, all: &[&Plugin]) {
        if let Some(gear) = &mut self.gear {
            let plugin = all.iter().find(|plugin| plugin.id == gear.id);
            let stays = plugin
                .is_some_and(|plugin| gear.show(form, plugin, (&mut self.acts, &mut self.looks), &mut self.consent));
            if !stays {
                self.gear = None;
            }
        }
        let Some(consent) = &mut self.consent else { return };
        let Some(answer) = consent.show(form) else { return };
        if let Some(granted) = answer {
            consent.goes(form.orders, granted, &mut self.acts, &mut self.add);
        }
        self.consent = None;
    }
}
