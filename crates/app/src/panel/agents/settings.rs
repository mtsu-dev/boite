//! What the agent of a conversation may start: whether it may at all, on which models, and those suggested to it.

use crate::{
    app::{Order, View},
    choices, effort,
    effort::Levels,
    form::{self, CONTROL, Field, Form, Written, button_wide},
    logo,
    models::Picker,
    sheet::{Look, icon_button, press},
    texts::{EFFORT, Text},
    theme::{Face, TEXT_BODY, Theme, icon},
};
use api::{
    RunId,
    composer::Choice,
    team::{Config, MemberParams, Profile, ResumeTeam},
    threads::PermissionMode,
};
use egui::{Id, Rect, Ui, pos2, vec2};
use std::collections::HashMap;

const ENABLED: Text =
    Text("Let this conversation start subagents", "Autoriser cette conversation à lancer des sous-agents");
const ANY_MODEL: Text = Text("Let the agent choose the model", "Laisser l'agent choisir le modèle");
const ANY_MODEL_HINT: Text = Text(
    "For each task the agent picks a model and how hard it thinks, for example Codex for a code review. Off, subagents use this conversation's model or the models below.",
    "Pour chaque tâche, l'agent choisit un modèle et son niveau de réflexion, par exemple Codex pour une revue de code. Désactivé, les sous-agents utilisent le modèle de cette conversation ou les modèles ci-dessous.",
);
const PAUSE_ALL: Text = Text("Pause subagents", "Mettre les sous-agents en pause");
const RESUME_ALL: Text = Text("Resume subagents", "Reprendre les sous-agents");
const SUGGESTED: Text = Text("Suggested models", "Modèles suggérés");
const SUGGESTED_HINT: Text = Text(
    "The agent sees these by name. Add one to suggest a model and reasoning level for a kind of task.",
    "L'agent les voit par leur nom. Ajoutez-en un pour suggérer un modèle et un niveau de réflexion pour un type de tâche.",
);
const ADD_ONE: Text = Text("Add a model", "Ajouter un modèle");
const ITS_NAME: Text = Text("Model for the subagent", "Modèle du sous-agent");
const TAKE_AWAY: Text = Text("Remove this model", "Retirer ce modèle");
/// The longest name the core takes.
const NAME: usize = 80;

#[derive(Default)]
pub struct Settings {
    pub is_open: bool,
    written: Written,
    pickers: HashMap<String, Picker>,
    /// How tall all of it was when it was last drawn.
    tall: Option<f32>,
}

impl Settings {
    /// Over the list, as tall as it needs and never most of the panel. Gives where it ends, and the settings when
    /// they were changed.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &View,
        place: Rect,
        (config, refused): (&Config, Option<&str>),
        orders: &mut Vec<Order>,
    ) -> (f32, Option<Config>) {
        let tall = self.tall.unwrap_or(340.0).min(place.height() * 0.6);
        let place = place.with_max_y(place.top() + tall);
        let mut changed = None;
        let Self { written, pickers, tall, .. } = self;
        form::page(ui, *view, (place, f32::INFINITY, "subagents"), (written, orders), |form| {
            let top = form.ui.cursor().top();
            changed = all(form, pickers, config, refused);
            *tall = Some(form.ui.cursor().top() - top + 64.0);
        });
        ui.painter().hline(place.x_range(), place.bottom(), Theme::hairline(view.set.theme.border));
        (place.bottom(), changed)
    }
}

fn all(
    form: &mut Form,
    pickers: &mut HashMap<String, Picker>,
    config: &Config,
    refused: Option<&str>,
) -> Option<Config> {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let mut changed = None;
    form.card("", |form| {
        if let Some(refused) = refused {
            form.note(refused, theme.danger);
        }
        if form.switch(words.say(ENABLED), words.say(super::list::MAY_START), config.enabled) {
            changed = Some(Config { enabled: !config.enabled, paused: false, ..config.clone() });
        }
        if !config.enabled {
            return;
        }
        let any = config.any_model != Some(false);
        if form.switch(words.say(ANY_MODEL), words.say(ANY_MODEL_HINT), any) {
            changed = Some(Config { any_model: Some(!any), ..config.clone() });
        }
        let name = words.say(if config.paused { RESUME_ALL } else { PAUSE_ALL });
        let rect = form.room(CONTROL + 24.0);
        let place = rect.with_max_x(rect.left() + button_wide(form.view.set, name));
        if form::button(form.ui, form.view.set, place, ("", name), Look::Outline) {
            match form.view.shown.thread().filter(|_| config.paused) {
                // Their workflows go on with them, which the settings alone would not do.
                Some(thread_id) => {
                    form.orders.push(Order::tell::<ResumeTeam>(MemberParams { thread_id, agent_id: None }));
                }
                None => changed = Some(Config { paused: true, ..config.clone() }),
            }
        }
    });
    if config.enabled {
        form.card(words.say(SUGGESTED), |form| {
            form.note(words.say(SUGGESTED_HINT), theme.muted);
            for (nth, own) in config.profiles.iter().enumerate() {
                let picker = pickers.entry(own.id.clone()).or_default();
                form.part(&own.id, true, |form| match profile(form, picker, own) {
                    Some(Change::Is(own)) => {
                        let mut config = config.clone();
                        config.profiles[nth] = own;
                        changed = Some(config);
                    }
                    Some(Change::Gone) => {
                        let mut config = config.clone();
                        config.profiles.remove(nth);
                        changed = Some(config);
                    }
                    None => {}
                });
            }
            changed = add(form, config).or(changed.take());
        });
    }
    changed
}

/// One more, on what a new conversation would run on.
fn add(form: &mut Form, config: &Config) -> Option<Config> {
    let (words, store) = (form.view.set.words, form.view.store);
    let choice = choices::first(store)?;
    let known = choices::model(store, &choice)?;
    let model = known.id.clone();
    let effort = choices::chosen_effort(known, &choice).map(str::to_owned);
    let name = words.say(ADD_ONE);
    let rect = form.room(CONTROL + 24.0);
    let place = rect.with_max_x(rect.left() + button_wide(form.view.set, name));
    if !form::button(form.ui, form.view.set, place, ("", name), Look::Outline) {
        return None;
    }
    let taken = |nth: usize| {
        let name = words.fill(super::list::MODEL_NUMBER, nth);
        config.profiles.iter().any(|own| own.name == name)
    };
    let nth = (config.profiles.len() + 1..).find(|nth| !taken(*nth))?;
    let mut config = config.clone();
    config.profiles.push(Profile {
        id: format!("agent-{}", RunId::new()),
        name: words.fill(super::list::MODEL_NUMBER, nth),
        provider_id: choice.provider_id,
        account_id: choice.account_id,
        model,
        effort,
    });
    Some(config)
}

enum Change {
    Is(Profile),
    Gone,
}

/// Its name, the way to take it away, and under them its model and how long it thinks.
fn profile(form: &mut Form, picker: &mut Picker, own: &Profile) -> Option<Change> {
    let (view, set, words) = (form.view, form.view.set, form.view.set.words);
    let rect = form.room(2.0 * CONTROL + 32.0);
    let row = Rect::from_min_size(rect.min + vec2(0.0, 12.0), vec2(rect.width(), CONTROL));
    let field = Field { wide: 0.0, ..Field::default() };
    let written = form.write(row.with_max_x(row.right() - 44.0), words.say(ITS_NAME), &own.name, field);
    let name: Option<String> = written.map(|name| name.trim().chars().take(NAME).collect());
    if icon_button(form.ui, set, row.right_center() - vec2(18.0, 0.0), icon::TRASH, 15.0, words.say(TAKE_AWAY), true) {
        return Some(Change::Gone);
    }
    let now = Choice {
        provider_id: own.provider_id.clone(),
        account_id: own.account_id,
        permission_mode: PermissionMode::Default,
        model: Some(own.model.clone()),
        effort: own.effort.clone(),
        speed: None,
    };
    if !view.store.asked.contains(&own.provider_id) && view.store.account(&own.provider_id).is_some() {
        form.orders.push(Order::Models(own.provider_id.clone(), false));
    }
    let mut asked = Vec::new();
    models(form, picker, own, &now, row.translate(vec2(0.0, CONTROL + 8.0)), &mut asked);
    let mut chosen = None;
    for order in asked {
        match order {
            Order::Choose(choice) => chosen = Some(choice),
            other => form.orders.push(other),
        }
    }
    let mut next = own.clone();
    if let Some(name) = name.filter(|name| !name.is_empty()) {
        next.name = name;
    }
    if let Some(choice) = chosen {
        // One that names no model is the one its agent takes by itself, which a suggestion has to name.
        let named = choice.model.clone().or_else(|| Some(choices::model(view.store, &choice)?.id.clone()));
        next.model = named.unwrap_or(next.model);
        (next.provider_id, next.account_id, next.effort) = (choice.provider_id, choice.account_id, choice.effort);
    }
    (next != *own).then_some(Change::Is(next))
}

/// The model and the effort, each a button whose card opens under it.
fn models(form: &Form, picker: &mut Picker, own: &Profile, now: &Choice, row: Rect, asked: &mut Vec<Order>) {
    let (view, set, theme) = (form.view, form.view.set, form.view.set.theme);
    let known = choices::model(view.store, now);
    let name = known.map_or(&*own.model, |model| &model.name);
    let ink = theme.foreground;
    let words = |text: &str, room: f32| set.line(text, Theme::text(Face::Text, TEXT_BODY, ink), room);
    let button = |id: Id, left: f32, name: &str, said: &egui::Galley, before: f32| {
        let place = Rect::from_min_size(pos2(left, row.top()), vec2(said.size().x + before + 14.0, CONTROL));
        press(form.ui, id, place, name, Look::Outline, theme)
    };
    let effort = known.and_then(|model| Some((model, Levels::of(model, now)?)));
    let share = if effort.is_some() { 0.62 } else { 1.0 };
    let said = words(name, row.width() * share - 48.0);
    let id = form.ui.scope_id();
    let model = button(id.with("model"), row.left(), &format!("{}: {name}", set.words.say(ITS_NAME)), &said, 36.0);
    logo::show(
        form.ui,
        set,
        &own.provider_id,
        view.store.agent(&own.provider_id),
        model.rect.left_center() + vec2(20.0, 0.0),
        16.0,
    );
    form.ui.painter().galley(model.rect.left_center() + vec2(36.0, -said.size().y / 2.0), said, ink);
    picker.under(form.ui, &view, &model, now, asked);
    if let Some((known, levels)) = effort {
        let name = levels.name(&view, levels.at);
        let left = model.rect.right() + 8.0;
        let said = words(name, (row.right() - left - 28.0).max(0.0));
        let thinks = button(id.with("effort"), left, &format!("{}: {name}", set.words.say(EFFORT)), &said, 14.0);
        form.ui.painter().galley(thinks.rect.left_center() + vec2(14.0, -said.size().y / 2.0), said, ink);
        effort::card(form.ui, &view, &thinks, known, now, asked);
    }
}
