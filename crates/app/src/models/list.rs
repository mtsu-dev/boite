//! The models of an agent, in the picker.

use super::Picker;
use crate::{
    app::{Order, View},
    choices,
    effort::Levels,
    logo, phone,
    sheet::{Look, icon_button, press},
    texts::{EFFORT, Text},
    theme::{CONTROL_HEAD, Face, RADIUS_MD, RADIUS_SM, TEXT_META, Theme, icon},
};
use api::{
    composer::Choice,
    providers::{Model, Provider},
};
use egui::{Color32, Rect, Sense, Ui, pos2, vec2};

const FAVORITE: Text = Text("Add to favorites", "Ajouter aux favoris");
const UNFAVORITE: Text = Text("Remove from favorites", "Retirer des favoris");
const NO_FAVORITES: Text =
    Text("Star a model to find it here.", "Mettez une étoile à un modèle pour le retrouver ici.");
const NO_MODELS: Text = Text("No model matches", "Aucun modèle ne correspond");
const NO_MODELS_AT_ALL: Text = Text(
    "The agent has not listed any models. Refresh to retry.",
    "L'agent n'a renvoyé aucun modèle. Actualisez pour réessayer.",
);
const OLD_MODELS: Text = Text("Legacy models", "Anciens modèles");
const NO_LEVELS: Text = Text("This model has no effort levels", "Ce modèle n'a pas de niveaux d'effort");
const LINE: f32 = 34.0;
/// The same for a finger.
const FINGER: f32 = 48.0;

fn high(ui: &Ui) -> f32 {
    if phone::is_on(ui.ctx()) { FINGER } else { LINE }
}

/// A model in a list, and what is said of it there.
struct Entry<'a> {
    agent: &'a Provider,
    id: &'a str,
    name: &'a str,
    /// The model itself, when its agent still has it.
    model: Option<&'a Model>,
    on: bool,
}

impl Picker {
    /// The models: those with a star, or those of an agent that answer what is looked for.
    pub(super) fn list(
        &mut self,
        ui: &mut Ui,
        view: &View,
        (agent, choice): (&Provider, &Choice),
        entered: bool,
        orders: &mut Vec<Order>,
    ) {
        let words = view.set.words;
        let used = choices::model(view.store, choice).map(|model| &model.id);
        if self.starred {
            for star in &view.store.favorites {
                let Some(agent) = view.store.provider(&star.provider_id.0) else {
                    continue;
                };
                let model = agent.models.iter().find(|model| model.id == star.model.id.0);
                let on = agent.id == choice.provider_id && Some(&star.model.id.0) == used;
                self.entry(
                    ui,
                    view,
                    choice,
                    &Entry { agent, id: &star.model.id.0, name: &star.model.name.0, model, on },
                    orders,
                );
            }
            if view.store.favorites.is_empty() {
                note(ui, view, words.say(NO_FAVORITES));
            }
            return;
        }
        let query = self.query.trim().to_lowercase();
        let current = |model: &Model| agent.id == choice.provider_id && Some(&model.id) == used;
        let found =
            |model: &&Model| model.name.to_lowercase().contains(&query) || model.id.to_lowercase().contains(&query);
        let (old, new): (Vec<_>, Vec<_>) =
            agent.models.iter().filter(found).partition(|model| model.legacy && !current(model));
        if entered && let Some(first) = new.first().or(old.first()) {
            self.take(view, choice, agent, first, orders);
            ui.close();
        }
        self.accounts(ui, view, (agent, choice), orders);
        if new.is_empty() && old.is_empty() {
            note(ui, view, if agent.models.is_empty() { words.say(NO_MODELS_AT_ALL) } else { words.say(NO_MODELS) });
        }
        let shown = if self.old || !query.is_empty() { old.len() } else { 0 };
        for model in &new {
            self.entry(
                ui,
                view,
                choice,
                &Entry { agent, id: &model.id, name: &model.name, model: Some(model), on: current(model) },
                orders,
            );
        }
        if !old.is_empty() && query.is_empty() {
            self.old ^= older(ui, view, self.old);
        }
        for model in old.iter().take(shown) {
            self.entry(
                ui,
                view,
                choice,
                &Entry { agent, id: &model.id, name: &model.name, model: Some(model), on: false },
                orders,
            );
        }
    }

    /// A model with its star and, under the one in use, its levels of effort.
    fn entry(&mut self, ui: &mut Ui, view: &View, choice: &Choice, entry: &Entry, orders: &mut Vec<Order>) {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let place = ui.allocate_response(vec2(ui.available_width(), high(ui)), Sense::hover()).rect;
        if ui.is_rect_visible(place) {
            let is_phone = phone::is_on(ui.ctx());
            let star = pos2(place.right() - if is_phone { 22.0 } else { 15.0 }, place.center().y);
            let line = place.with_max_x(place.right() - CONTROL_HEAD);
            let id = ui.scope_id().with((&entry.agent.id, entry.id));
            let pressed = press(ui, id, line, entry.name, Look::Drawn, theme);
            if entry.on || pressed.hovered() || ui.rect_contains_pointer(place) {
                ui.painter().rect_filled(place, RADIUS_SM, if entry.on { theme.accent_soft } else { theme.hover });
            }
            let sign = pos2(place.left() + 15.0, place.center().y);
            if self.starred {
                logo::show(ui, set, &entry.agent.id, &entry.agent.name, sign, 16.0);
            } else if entry.on {
                let check = set.icon(icon::CHECK, 14.0, theme.accent_text);
                ui.painter().galley(sign - check.size() / 2.0, check, theme.accent_text);
            }
            let name = set.line(
                entry.name,
                Theme::text(Face::Text, phone::grown(ui.ctx()).1, theme.foreground),
                line.width() - 56.0,
            );
            ui.painter().galley(pos2(place.left() + 30.0, sign.y - name.size().y / 2.0), name, theme.foreground);
            if !entry.on && entry.model.is_some_and(|model| model.effort.is_some()) {
                let zap = set.icon(icon::ZAP, 12.0, theme.muted);
                ui.painter().galley(pos2(line.right() - 14.0, sign.y - zap.size().y / 2.0), zap, theme.muted);
            }
            let marked = view.store.favorite(&entry.agent.id, entry.id);
            let (mark, does) =
                if marked { (icon::STAR_FILLED, words.say(UNFAVORITE)) } else { (icon::STAR, words.say(FAVORITE)) };
            ui.push_id(id, |ui| {
                if icon_button(ui, set, star, mark, 14.0, does, true) {
                    orders.push(Order::Star(entry.agent.id.clone(), entry.id.into(), entry.name.into()));
                }
            });
            if pressed.on_hover_text(entry.id).clicked()
                && let Some(model) = entry.model
            {
                self.take(view, choice, entry.agent, model, orders);
                if self.asks.is_none() {
                    ui.close();
                }
            }
        }
        if let Some(model) = entry.model.filter(|_| entry.on) {
            levels(ui, view, model, choice, orders);
        }
    }
}

/// The levels of effort of the model in use, each a small button.
pub(super) fn levels(ui: &mut Ui, view: &View, model: &Model, choice: &Choice, orders: &mut Vec<Order>) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let Some(levels) = Levels::of(model, choice) else {
        return note(ui, view, words.say(NO_LEVELS));
    };
    let line = ui.allocate_response(vec2(ui.available_width(), high(ui)), Sense::hover()).rect;
    let is_phone = phone::is_on(ui.ctx());
    let middle = if is_phone { line.center().y } else { line.top() + 15.0 };
    // Half of its height, and the air at its sides.
    let (half, air) = if is_phone { (22.0, 14.0) } else { (13.0, 10.0) };
    let zap = set.icon(icon::ZAP, 12.0, theme.muted);
    ui.painter().galley(pos2(line.left() + 30.0, middle - zap.size().y / 2.0), zap, theme.muted);
    let of = set.line(words.say(EFFORT), Theme::text(Face::Text, TEXT_META, theme.muted), f32::INFINITY);
    let mut left = line.left() + 46.0 + of.size().x + 8.0;
    ui.painter().galley(pos2(line.left() + 46.0, middle - of.size().y / 2.0), of, theme.muted);
    for (at, level) in levels.all.iter().enumerate() {
        let on = levels.at == Some(at);
        let name = words.level(level);
        let said = set.line(name, Theme::text(Face::Medium, TEXT_META, theme.foreground), f32::INFINITY);
        let place = Rect::from_min_size(pos2(left, middle - half), vec2(said.size().x + 2.0 * air, 2.0 * half));
        left = place.right() + 2.0;
        if on {
            ui.painter().rect_filled(place, RADIUS_MD, theme.accent_soft);
        }
        if press(ui, ui.scope_id().with(("level", at)), place, name, Look::Bare, theme).clicked() {
            orders.push(Order::Choose(Choice { effort: Some(level.id.clone()), ..choice.clone() }));
        }
        ui.painter().galley(place.center() - said.size() / 2.0, said, theme.foreground);
    }
}

/// The line that opens and closes the older models.
fn older(ui: &mut Ui, view: &View, open: bool) -> bool {
    let (set, theme, name) = (view.set, view.set.theme, view.set.words.say(OLD_MODELS));
    let place = ui.allocate_response(vec2(ui.available_width(), high(ui)), Sense::hover()).rect;
    let pressed = press(ui, ui.scope_id().with(name), place, name, Look::Bare, theme);
    let said = set.line(name, Theme::text(Face::Text, TEXT_META, theme.muted), f32::INFINITY);
    ui.painter().galley(pos2(place.left() + 30.0, place.center().y - said.size().y / 2.0), said, theme.muted);
    let mark = set.icon(if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT }, 14.0, theme.muted);
    ui.painter().galley(pos2(place.right() - 24.0, place.center().y - mark.size().y / 2.0), mark, theme.muted);
    pressed.clicked()
}

fn note(ui: &mut Ui, view: &View, said: &str) {
    let ink = view.set.theme.subtle;
    let said = view.set.text(said, Theme::text(Face::Text, TEXT_META, ink), ui.available_width() - 38.0);
    let place = ui.allocate_response(vec2(ui.available_width(), said.size().y + 12.0), Sense::hover()).rect;
    ui.painter().galley(place.min + vec2(30.0, 4.0), said, Color32::PLACEHOLDER);
}
