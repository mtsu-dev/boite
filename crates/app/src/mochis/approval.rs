//! The card on which a person approves a mochi that an agent asked for, or another value for one of its settings.

use crate::{
    app::{Order, View},
    asks::card::{Card, short},
    choices,
    sheet::{Look, Sheet},
    store::Store,
    texts::{APPLY, NONE, PAUSED, REFUSE, SWITCHED_OFF, SWITCHED_ON, Text},
    words::Words,
};
use api::{
    mochi_settings::{Apply, ApplyParams, Ask, Key},
    mochis::{Approve, CardParams},
    questions::Question,
    settings::SettingAsk,
};
use serde_json::Value;

const CREATES: Text =
    Text("This conversation asks to create the mochi {}.", "Cette conversation demande à créer le mochi {}.");
const FULL_ACCESS: Text = Text(
    "This mochi runs with full access to this machine.",
    "Ce mochi fonctionne avec un accès complet à cette machine.",
);
const CHANGES: Text = Text("Suggested change to {}", "Changement suggéré pour {}");
const RETIRED: Text = Text(
    "This setting no longer exists: a mochi reaches every active project and wakes for the conversations it follows. Nothing to apply.",
    "Ce réglage n'existe plus\u{a0}: un mochi accède à tous les projets actifs et se réveille pour les conversations qu'il suit. Rien à appliquer.",
);
/// Nothing for a question of another kind.
pub fn show(view: &View, asked: &Question, width: f32) -> Option<Sheet> {
    let (set, words) = (view.set, view.set.words);
    let (thread_id, question_id) = (asked.thread_id, asked.id);
    let refuse = |name| Some((name, Look::Outline, Order::Pick("refuse".into())));
    if let Some(SettingAsk::Bot { bot, model, .. }) = &asked.setting {
        let or_none = |text: &str| if text.is_empty() { words.say(NONE).into() } else { text.to_string() };
        let mut card = Card::new(set, &words.fill(CREATES, &bot.name), width);
        for (key, value) in [(Key::Name, &bot.name), (Key::Domain, &bot.domain), (Key::Model, model)] {
            card.fact(words.say(name(key)), &or_none(value));
        }
        card.note(words.say(FULL_ACCESS));
        let agree = Order::tell::<Approve>(CardParams { thread_id, question_id, value: None });
        let agree = (Text("Approve", "Approuver"), Look::Primary, agree);
        return Some(card.foot([Some(agree), refuse(Text("Decline", "Refuser"))]));
    }
    let ask = asked.agent_setting.as_ref()?;
    let mut card = Card::new(set, &words.fill(CHANGES, &ask.agent_name), width);
    if ask.key.retired().is_some() {
        card.note(words.say(RETIRED));
        return Some(card.foot([refuse(REFUSE)]));
    }
    let said = |value| short(words, said(words, view.store, ask, value), usize::MAX);
    card.fact(words.say(name(ask.key)), &said(&ask.previous));
    card.fact(words.say(Text("becomes", "devient")), &said(&ask.value));
    card.note(&asked.text);
    let agree = Order::tell::<Apply>(ApplyParams { thread_id, question_id, value: None });
    Some(card.foot([Some((APPLY, Look::Primary, agree)), refuse(REFUSE)]))
}

pub const fn name(key: Key) -> Text {
    match key {
        Key::Name => Text("Name", "Nom"),
        Key::Domain => Text("Role", "Rôle"),
        Key::Instructions => Text("Instructions", "Instructions"),
        Key::Avatar => Text("Picture", "Image"),
        Key::Status => Text("Status", "État"),
        Key::Model => Text("Model", "Modèle"),
        Key::Effort => Text("Reasoning effort", "Niveau de raisonnement"),
        Key::AutoMemory => Text("Update memory after each task", "Mettre à jour la mémoire après chaque tâche"),
        Key::NightlyTidy => Text("Tidy memory at night", "Ranger la mémoire chaque nuit"),
        Key::AddProjects => Text("Add projects", "Ajouter des projets"),
        Key::Subagents => Text("Subagents", "Sous-agents"),
        Key::DailyBudget => Text("Daily budget for its own wakes", "Budget quotidien de ses réveils"),
        Key::Notify => Text("Notify me", "Me prévenir"),
        Key::Watch => Text("Watch pace", "Rythme de veille"),
        Key::MorningBrief => super::sheet::MORNING,
        Key::Alone => Text("Does alone", "Fait seul"),
        Key::Projects | Key::EventWakes => Text("Projects", "Projets"),
    }
}

/// A value, as a person reads it.
pub fn said(words: &Words, store: &Store, ask: &Ask, value: &Value) -> String {
    match (ask.key, value) {
        (Key::DailyBudget, Value::Null) => words.say(Text("No cap", "Sans limite")).into(),
        (Key::MorningBrief, Value::Null) | (_, Value::Bool(false)) => words.say(SWITCHED_OFF).into(),
        (Key::Effort, Value::Null) => words.say(Text("Default", "Par défaut")).into(),
        (Key::Watch, Value::Null) => words.say(Text("Each routine's own pace", "Le rythme de chaque routine")).into(),
        (_, Value::Null) => String::new(),
        (_, Value::Bool(true)) => words.say(SWITCHED_ON).into(),
        (Key::DailyBudget, dollars) => words.fill(Text("${} a day", "{}\u{a0}$ par jour"), dollars),
        (Key::Watch, minutes) => format!("{minutes} min"),
        (Key::Effort, Value::String(effort)) => choices::effort(words, store, effort),
        (Key::Model, Value::String(model)) => {
            let (agent, id) = model.split_once('/').unwrap_or(("", model));
            let known = store.provider(agent);
            let model = known.and_then(|known| known.models.iter().find(|one| one.id == id));
            known.zip(model).map_or(id.into(), |(agent, model)| format!("{}, {}", agent.short_name, model.name))
        }
        (Key::Status, Value::String(status)) => words
            .say(match status.as_str() {
                "active" => Text("Active", "Actif"),
                "paused" => PAUSED,
                _ => crate::texts::ARCHIVED,
            })
            .into(),
        (Key::Notify, mode) => super::sheet::notifies(words, mode),
        (_, Value::Array(all)) => all.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n"),
        (_, Value::String(text)) => text.clone(),
        (_, other) => other.to_string(),
    }
}
