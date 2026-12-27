//! The card on which a person approves a mochi that an agent asked for, or another value for one of its settings.

use crate::{
    app::{Order, View},
    choices,
    sheet::{Look, Setter, Sheet},
    texts::{NONE, PAUSED, Text},
    theme::{Face, RADIUS_SM, TEXT_BODY, TEXT_META, TEXT_TITLE, Theme},
    words::Words,
};
use api::{
    mochi_settings::{Apply, ApplyParams, Ask, Key},
    mochis::{Approve, CardParams},
    questions::Question,
    settings::SettingAsk,
};
use egui::{Color32, Rect, Vec2, pos2, vec2};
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
/// How much of a text shows.
const LETTERS: usize = 900;

struct Card {
    asks: String,
    facts: Vec<(&'static str, String)>,
    /// What else the person must know.
    note: String,
    refuse: Text,
    agree: Option<(Text, Order)>,
}

/// Nothing for a question of another kind.
pub fn show(view: &View, asked: &Question, width: f32) -> Option<Sheet> {
    let (set, words) = (view.set, view.set.words);
    let (thread_id, question_id) = (asked.thread_id, asked.id);
    if let Some(SettingAsk::Bot { bot, model, .. }) = &asked.setting {
        let or_none = |text: &str| {
            if text.is_empty() { words.say(NONE).into() } else { text.to_string() }
        };
        let facts = [(Key::Name, &bot.name), (Key::Domain, &bot.domain), (Key::Model, model)];
        let agree = Order::tell::<Approve>(CardParams { thread_id, question_id, value: None });
        let card = Card {
            asks: words.fill(CREATES, &bot.name),
            facts: facts.map(|(key, value)| (words.say(name(key)), or_none(value))).into(),
            note: words.say(FULL_ACCESS).into(),
            refuse: Text("Decline", "Refuser"),
            agree: Some((Text("Approve", "Approuver"), agree)),
        };
        return Some(card.draw(set, width));
    }
    let ask = asked.agent_setting.as_ref()?;
    let retired = ask.key.retired().is_some();
    let agree = Order::tell::<Apply>(ApplyParams { thread_id, question_id, value: None });
    let facts = [
        (words.say(name(ask.key)), said(view, ask, &ask.previous)),
        (words.say(Text("becomes", "devient")), said(view, ask, &ask.value)),
    ];
    let card = Card {
        asks: words.fill(CHANGES, &ask.agent_name),
        facts: if retired { Vec::new() } else { facts.into() },
        note: if retired { words.say(RETIRED).into() } else { asked.text.clone() },
        refuse: Text("Refuse", "Refuser"),
        agree: (!retired).then_some((crate::texts::APPLY, agree)),
    };
    Some(card.draw(set, width))
}

impl Card {
    fn draw(self, set: &Setter, width: f32) -> Sheet {
        let (theme, words) = (set.theme, set.words);
        let wide = width - 52.0;
        let mut sheet = Sheet::default();
        // The button that folds it is at the end of its first line.
        let title = set.text(self.asks, Theme::text(Face::Title, TEXT_TITLE, theme.foreground), width - 80.0);
        sheet.fill(Rect::from_center_size(pos2(22.0, 26.0), Vec2::splat(6.0)), 3, theme.live, Color32::TRANSPARENT);
        let mut top = 14.0 + title.size().y + 10.0;
        sheet.text(pos2(38.0, 14.0), title);
        for (name, value) in self.facts {
            let name = set.line(name, Theme::text(Face::Text, TEXT_META, theme.muted), 190.0);
            let value = set.text(value, Theme::text(Face::Text, TEXT_BODY, theme.foreground), wide - 200.0);
            let below = top + value.size().y.max(20.0) + 4.0;
            sheet.text(pos2(38.0, top + 1.0), name);
            sheet.text(pos2(238.0, top), value);
            top = below;
        }
        let note = set.text(self.note, Theme::text(Face::Text, TEXT_META, theme.muted), wide - 24.0);
        let ground = Rect::from_min_size(pos2(38.0, top + 4.0), vec2(wide, note.size().y + 14.0));
        sheet.fill(ground, RADIUS_SM, theme.live_soft, Color32::TRANSPARENT);
        sheet.text(ground.min + vec2(12.0, 7.0), note);
        let middle = ground.bottom() + 27.0;
        let mut right = width - 14.0;
        if let Some((agree, order)) = self.agree {
            right = sheet.button(set, right, middle, words.say(agree), Look::Primary, order) - 8.0;
        }
        sheet.button(set, right, middle, words.say(self.refuse), Look::Outline, Order::Pick("refuse".into()));
        let line = Rect::from_min_size(pos2(14.0, middle + 26.0), vec2(width - 28.0, 1.0));
        sheet.fill(line, 0, theme.border, Color32::TRANSPARENT);
        sheet
    }
}

const fn name(key: Key) -> Text {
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
fn said(view: &View, ask: &Ask, value: &Value) -> String {
    let words = view.set.words;
    let text = match (ask.key, value) {
        (Key::DailyBudget, Value::Null) => words.say(Text("No cap", "Sans limite")).into(),
        (Key::MorningBrief, Value::Null) | (_, Value::Bool(false)) => words.say(Text("Off", "Désactivé")).into(),
        (Key::Effort, Value::Null) => words.say(Text("Default", "Par défaut")).into(),
        (Key::Watch, Value::Null) => words.say(Text("Each routine's own pace", "Le rythme de chaque routine")).into(),
        (_, Value::Null) => String::new(),
        (_, Value::Bool(true)) => words.say(Text("On", "Activé")).into(),
        (Key::DailyBudget, dollars) => words.fill(Text("${} a day", "{}\u{a0}$ par jour"), dollars),
        (Key::Watch, minutes) => format!("{minutes} min"),
        (Key::Effort, Value::String(effort)) => choices::effort(view, effort),
        (Key::Model, Value::String(model)) => {
            let (agent, id) = model.split_once('/').unwrap_or(("", model));
            let known = view.store.provider(agent);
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
    };
    short(words, text)
}

/// The first letters of a text, with how many there are after them.
fn short(words: &Words, text: String) -> String {
    match text.char_indices().nth(LETTERS) {
        _ if text.is_empty() => words.say(NONE).into(),
        Some((end, _)) => {
            let rest = text[end..].chars().count();
            format!(
                "{}\n{}",
                &text[..end],
                words.fill(Text("and {} more characters", "et {} caractères de plus"), rest)
            )
        }
        None => text,
    }
}
