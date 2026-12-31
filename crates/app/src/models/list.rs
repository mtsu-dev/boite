//! The models of an agent, in the picker.

use super::Picker;
use crate::{
    app::{Order, View},
    choices, logo, phone,
    sheet::{Look, icon_button, press},
    texts::{Text, UNAVAILABLE},
    theme::{CONTROL_HEAD, Face, RADIUS_SM, TEXT_META, Theme, icon},
};
use api::{
    composer::Choice,
    providers::{Model, Provider},
};
use egui::{Color32, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};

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
const MODEL_GONE: Text = Text(
    "No longer offered by {}. Choose another model or remove this favorite.",
    "N'est plus proposé par {}. Choisissez un autre modèle ou retirez ce favori.",
);
const AGENT_UNAVAILABLE: Text =
    Text("{} is not available on this machine.", "{} n'est pas disponible sur cette machine.");
const FAVORITE_UNAVAILABLE: Text = Text(
    "This favorite is no longer offered by the account. Choose another model.",
    "Ce favori n'est plus proposé par le compte. Choisissez un autre modèle.",
);
const FAVORITE_AGENT_UNAVAILABLE: Text =
    Text("This agent is not available on this machine.", "Cet agent n'est pas disponible sur cette machine.");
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
    /// The id stored in the favorites (which may be an older alias).
    star_id: &'a str,
    star_name: &'a str,
    name: &'a str,
    /// The effort carried by an alias, when a favorite points to one.
    effort: Option<&'a str>,
    /// The model itself, when its agent said that it has it.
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
        let used = choices::model(view.store, choice);
        let used_id = used.map(|model| &model.id);
        let used_effort = used.and_then(|model| {
            choices::chosen_effort(model, choice)
                .or_else(|| model.effort.as_ref().and_then(|effort| effort.default.as_deref()))
        });
        if self.stars() {
            let has_exact_effort = view.store.favorites.iter().any(|star| {
                star.provider_id.0 == choice.provider_id
                    && view.store.provider(&star.provider_id.0).filter(|agent| agent.enabled).is_some_and(|agent| {
                        api::providers::resolve(&agent.models, &star.model.id.0).is_some_and(|(model, alias)| {
                            Some(&model.id) == used_id
                                && alias
                                    .and_then(|alias| alias.effort.as_deref())
                                    .is_some_and(|l| used_effort == Some(l))
                        })
                    })
            });
            let mut shown = 0usize;
            for star in &view.store.favorites {
                let Some(agent) = view.store.provider(&star.provider_id.0).filter(|agent| agent.enabled) else {
                    continue;
                };
                shown += 1;
                if !view.store.asked.contains(&agent.id) && view.store.account(&agent.id).is_some() {
                    orders.push(Order::Models(agent.id.clone(), false));
                }
                let resolved = api::providers::resolve(&agent.models, &star.model.id.0);
                let model = resolved.map(|(model, _)| model);
                let effort = resolved.and_then(|(_, alias)| alias?.effort.as_deref());
                let id = model.map_or(star.model.id.0.as_str(), |model| model.id.as_str());
                let name = model.map_or(star.model.name.0.as_str(), |model| model.name.as_str());
                let on = agent.id == choice.provider_id
                    && Some(id) == used_id.map(String::as_str)
                    && match effort {
                        Some(level) => used_effort == Some(level),
                        None => !has_exact_effort,
                    };
                self.entry(
                    ui,
                    view,
                    choice,
                    &Entry {
                        agent,
                        id,
                        star_id: &star.model.id.0,
                        star_name: &star.model.name.0,
                        name,
                        effort,
                        model,
                        on,
                    },
                    orders,
                );
            }
            if shown == 0 {
                note(ui, view, words.say(NO_FAVORITES));
            }
            return;
        }
        let query = self.query.trim().to_lowercase();
        let current = |model: &Model| agent.id == choice.provider_id && Some(&model.id) == used_id;
        let found = |model: &&Model| {
            model.name.to_lowercase().contains(&query)
                || model.id.to_lowercase().contains(&query)
                || model.aliases.iter().any(|alias| alias.id.to_lowercase().contains(&query))
        };
        let (old, new): (Vec<_>, Vec<_>) =
            agent.models.iter().filter(found).partition(|model| model.legacy && !current(model));
        if entered && let Some(first) = new.first().or(old.first()) {
            self.take(view, choice, agent, (&first.id, Some(first), None), orders);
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
                &Entry {
                    agent,
                    id: &model.id,
                    star_id: &model.id,
                    star_name: &model.name,
                    name: &model.name,
                    effort: None,
                    model: Some(model),
                    on: current(model),
                },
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
                &Entry {
                    agent,
                    id: &model.id,
                    star_id: &model.id,
                    star_name: &model.name,
                    name: &model.name,
                    effort: None,
                    model: Some(model),
                    on: false,
                },
                orders,
            );
        }
    }

    /// A model with its star. One press takes it: how long it thinks is set beside it, once it is chosen.
    fn entry(&mut self, ui: &mut Ui, view: &View, choice: &Choice, entry: &Entry, orders: &mut Vec<Order>) {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let place = ui.allocate_response(vec2(ui.available_width(), high(ui)), Sense::hover()).rect;
        if ui.is_rect_visible(place) {
            let is_phone = phone::is_on(ui.ctx());
            let star = pos2(place.right() - if is_phone { 22.0 } else { 15.0 }, place.center().y);
            let line = place.with_max_x(place.right() - CONTROL_HEAD);
            let id = ui.scope_id().with((&entry.agent.id, entry.star_id));
            // One with a star may be there no more, which only the whole list of its agent says.
            let is_there = (entry.model.is_some() || !view.store.whole.contains(&entry.agent.id))
                && entry.agent.available
                && entry.agent.enabled;
            let pressed = press(ui, id, line, entry.name, Look::Drawn, theme);
            if !is_there && pressed.hovered() {
                ui.set_cursor_icon(egui::CursorIcon::NotAllowed);
            }
            if entry.on || (is_there && (pressed.hovered() || ui.rect_contains_pointer(place))) {
                ui.painter().rect_filled(place, RADIUS_SM, if entry.on { theme.accent_soft } else { theme.hover });
            }
            let sign = pos2(place.left() + 15.0, place.center().y);
            if self.stars() {
                ui.scope(|ui| {
                    if !is_there {
                        ui.multiply_opacity(0.45);
                    }
                    logo::show(ui, set, &entry.agent.id, &entry.agent.name, sign, 16.0);
                });
            } else if entry.on {
                let check = set.icon(icon::CHECK, 14.0, theme.accent_text);
                ui.painter().galley(sign - check.size() / 2.0, check, theme.accent_text);
            }
            let right_taken = if !is_there {
                let badge = set.line(words.say(UNAVAILABLE), Theme::text(Face::Medium, TEXT_META, theme.subtle), 120.0);
                let width = badge.size().x + 12.0;
                let pill = Rect::from_center_size(pos2(line.right() - 4.0 - width / 2.0, sign.y), vec2(width, 18.0));
                ui.painter().rect_filled(pill, 9.0, theme.active);
                ui.painter().galley(pill.center() - badge.size() / 2.0, badge, theme.subtle);
                ui.interact(pill, id.with("unavailable"), Sense::empty())
                    .widget_info(|| WidgetInfo::labeled(Role::Label, true, words.say(UNAVAILABLE)));
                width + 12.0
            } else if entry.model.is_some_and(|model| model.effort.is_some()) {
                let zap = set.icon(icon::ZAP, 12.0, theme.muted);
                ui.painter().galley(pos2(line.right() - 14.0, sign.y - zap.size().y / 2.0), zap, theme.muted);
                22.0
            } else {
                6.0
            };
            let name_left = place.left() + 30.0;
            let room = (line.right() - right_taken - name_left).max(24.0);
            let ink = if is_there { theme.foreground } else { theme.subtle };
            let named = Theme::text(Face::Text, phone::grown(ui.ctx()).1, ink);
            let level = is_there.then_some(entry.effort).flatten().map(|level| {
                let known = entry
                    .model
                    .and_then(|model| model.effort.as_ref())
                    .and_then(|effort| effort.levels.iter().find(|one| one.id == level))
                    .map_or(level, |one| words.level(one));
                set.line(known, Theme::text(Face::Text, TEXT_META, theme.muted), 96.0)
            });
            let thinks = level.as_ref().map(|level| level.text().to_owned());
            let name_room = level.as_ref().map_or(room, |level| (room - level.size().x - 8.0).max(24.0));
            let name = set.line(entry.name, named, name_room);
            ui.scope(|ui| {
                if !is_there {
                    ui.multiply_opacity(0.6);
                }
                ui.painter().galley(pos2(name_left, sign.y - name.size().y / 2.0), name.clone(), ink);
            });
            if let Some(level) = level {
                let at = pos2(name_left + name.size().x + 8.0, sign.y - level.size().y / 2.0);
                ui.painter().galley(at, level, theme.muted);
            }
            let marked = self.stars() || view.store.favorite(&entry.agent.id, entry.id);
            let (mark, does) =
                if marked { (icon::STAR_FILLED, words.say(UNFAVORITE)) } else { (icon::STAR, words.say(FAVORITE)) };
            ui.push_id(id, |ui| {
                if icon_button(ui, set, star, mark, 14.0, does, true) {
                    orders.push(Order::Star(entry.agent.id.clone(), entry.star_id.into(), entry.star_name.into()));
                }
            });
            let tip = if is_there {
                entry.id.to_string()
            } else if !entry.agent.available || !entry.agent.enabled {
                format!("{}\n{}", words.fill(AGENT_UNAVAILABLE, &entry.agent.name), entry.star_id)
            } else {
                format!("{}\n{}", words.fill(MODEL_GONE, &entry.agent.name), entry.star_id)
            };
            let pressed = pressed.on_hover_text(tip);
            ui.ctx().accesskit_node_builder(pressed.id, |node| {
                // On Windows one that is said not to be takes no press.
                if entry.on {
                    node.set_selected(true);
                }
                if let Some(thinks) = thinks {
                    // Two with a star may have only this apart.
                    node.set_description(thinks);
                }
            });
            if pressed.clicked() {
                if is_there {
                    self.take(view, choice, entry.agent, (entry.id, entry.model, entry.effort), orders);
                    if self.asks.is_none() {
                        ui.close();
                    }
                } else if !entry.agent.available || !entry.agent.enabled {
                    orders.push(Order::Say(FAVORITE_AGENT_UNAVAILABLE));
                } else {
                    orders.push(Order::Say(FAVORITE_UNAVAILABLE));
                }
            }
        }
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
    let name = said;
    let said = view.set.text(said, Theme::text(Face::Text, TEXT_META, ink), ui.available_width() - 38.0);
    let place = ui.allocate_response(vec2(ui.available_width(), said.size().y + 12.0), Sense::hover());
    crate::menu::says(&place, name);
    ui.painter().galley(place.rect.min + vec2(30.0, 4.0), said, Color32::PLACEHOLDER);
}
