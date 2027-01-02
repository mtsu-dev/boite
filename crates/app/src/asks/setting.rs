//! The card of an agent that asks for another value of a setting, or to have its person look at a page of them, and
//! what stays of it once it is over.

use super::{
    Body,
    card::{Card, FEW, arrow, short},
};
use crate::{
    app::{HOME, Order, Reached, Seat, View},
    ask::Ask,
    mochis::approval,
    pages::{
        Page,
        changes::{Change, changes},
        found::Place,
        names, policy,
    },
    sheet::{Look, Sheet},
    store::{News, Store},
    texts::{APPLY, DISMISS, PREVIEW, REFUSE, Text},
    words::Words,
};
use api::{
    QuestionId,
    messages::Part,
    mochi_settings::{self, Key},
    plugins::InspectParams,
    questions::{Question, QuestionAnswer},
    settings::{self, PluginAsk, SettingAsk},
    team::Machine,
};
use serde_json::Value;

const SUGGESTED: Text = Text("Suggested setting", "Réglage suggéré");
const SENSITIVE: Text = Text("Sensitive setting", "Réglage sensible");
const SENSITIVE_HINT: Text = Text(
    "Check this one before changing it: it guards this computer, its history or its files.",
    "Vérifiez celui-ci avant de le changer\u{a0}: il protège cet ordinateur, son historique ou ses fichiers.",
);
const LOOK_AT: Text = Text("Look in Settings", "À voir dans les Réglages");
const ADDS: Text = Text("Plugin to add", "Extension à ajouter");
const SHOW: Text = Text("Show in Settings", "Voir dans Réglages");
const OPENS: Text = Text("Open Settings", "Ouvrir les Réglages");
const NO_SWITCH: Text = Text(
    "This version of Boite has no switch for this experiment.",
    "Cette version de Boite n'a pas d'interrupteur pour cette expérience.",
);
const AWAY: Text =
    Text("{} is not connected here: change it from {}.", "{} n'est pas connectée ici\u{a0}: changez-le depuis {}.");
const GUEST: Text = Text(
    "Only the computer running Boite can change this setting.",
    "Seul l'ordinateur qui fait tourner Boite peut changer ce réglage.",
);
const ELSEWHERE: Text = Text(
    "This is in the Settings of the computer running Boite.",
    "C'est dans les Réglages de l'ordinateur qui fait tourner Boite.",
);
const ALREADY: Text = Text("This setting already has this value.", "Ce réglage a déjà cette valeur.");
const APPLIED: Text = Text("Applied: {}", "Appliqué\u{a0}: {}");
const OTHERWISE: Text = Text("Set otherwise: {}", "Réglé autrement\u{a0}: {}");
const REFUSED: Text = Text("Refused: {}", "Refusé\u{a0}: {}");
const OPENED: Text = Text("Settings opened: {}", "Réglages ouverts\u{a0}: {}");
const PREVIEWED: Text = Text("Preview opened: {}", "Aperçu ouvert\u{a0}: {}");
const DISMISSED: Text = Text("Dismissed: {}", "Ignoré\u{a0}: {}");
const CLOSED: Text = Text("Closed without an answer: {}", "Fermé sans réponse\u{a0}: {}");
const MADE: Text = Text("Mochi created: {}", "Mochi créé\u{a0}: {}");

/// Nothing for a question of another kind.
pub fn show(view: &View, asked: &Question, width: f32) -> Option<(Sheet, Option<Body>)> {
    let words = view.set.words;
    let pick = |option: &str| Order::Pick(option.into());
    match asked.setting.as_ref()? {
        SettingAsk::Change { key, value, previous, sensitive, machine, .. } => {
            let key = &*names::current(key);
            let card = Card::new(view.set, words.say(if *sensitive { SENSITIVE } else { SUGGESTED }), width);
            let mut facts = Card::under(view.set, width);
            facts.line(&asked.text, true);
            for Change { name, was, is } in changes(words, view.store, key, previous, value) {
                facts.becomes(&name, was.as_deref(), &is);
            }
            let mut foot = Card::under(view.set, width);
            let place = Place::of(key);
            let machine_name = machine.as_ref().map(|machine| &*machine.name);
            let trail: Vec<_> = place.map(|place| place.trail(words)).into_iter().collect();
            let trail: Vec<_> = trail.iter().map(|part| &**part).chain(machine_name).collect();
            if !trail.is_empty() {
                foot.line(&trail.join(" › "), false);
            }
            let applies = applies(view, asked.id, (key, value), machine.as_ref());
            match &applies {
                Err(why) => foot.note(why),
                Ok(_) if *sensitive => foot.note(words.say(SENSITIVE_HINT)),
                Ok(_) => {}
            }
            let apply = applies.ok().map(|order| (APPLY, Look::Primary, Order::Apply(asked.id, order.into())));
            let leads = place.filter(|place| machine.is_none() && changes_there(view, place.page));
            let leads = leads.map(|place| (SHOW, Look::Outline, Order::Setting(place.page, place.goal)));
            let foot = foot.foot([apply, leads, Some((REFUSE, Look::Outline, pick("refuse")))]);
            let (card, facts) = card.with(facts, &foot);
            Some((card, Some(facts)))
        }
        SettingAsk::Open { page, section, plugin } => {
            let (title, opens) = if plugin.is_some() { (ADDS, PREVIEW) } else { (LOOK_AT, OPENS) };
            let card = Card::new(view.set, words.say(title), width);
            let mut facts = Card::under(view.set, width);
            facts.line(&asked.text, true);
            let place = Place::named(page, section.as_deref());
            if let Some(plugin) = plugin {
                facts.line(&address(words, plugin), false);
            }
            facts.line(&way(words, view.store, page, section.as_deref()), false);
            let mut foot = Card::under(view.set, width);
            let opens = place.page.is_there(view).then(|| (opens, Look::Primary, pick("open")));
            if opens.is_none() {
                foot.note(words.say(ELSEWHERE));
            }
            let foot = foot.foot([opens, Some((DISMISS, Look::Outline, pick("refuse")))]);
            let (card, facts) = card.with(facts, &foot);
            Some((card, Some(facts)))
        }
        SettingAsk::Bot { .. } => None,
    }
}

/// Whether its person changes a setting of this conversation's machine on this page. That of the machines is of this
/// computer.
fn changes_there(view: &View, page: Page) -> bool {
    !view.store.guest && (page != Page::Machines || view.seat == HOME)
}

/// What gives the setting that value, or why nothing does here.
fn applies(
    view: &View,
    asked: QuestionId,
    (key, value): (&str, &Value),
    machine: Option<&Machine>,
) -> Result<Order, String> {
    let words = view.set.words;
    // Each app switches these by itself, and tells the core.
    if key.starts_with("experiment.") {
        let own = names::experiment(key).ok_or_else(|| words.say(NO_SWITCH).to_string())?;
        let tried = view.store.settings.get("window").and_then(|window| window.get("experiments"));
        let tried = || tried.and_then(Value::as_array).into_iter().flatten();
        let is_on = *value == Value::Bool(true);
        // Another window may have asked, where it is not so: no news of a change would ever close the card.
        if tried().any(|one| one == own) == is_on {
            return Err(words.say(ALREADY).into());
        }
        let rest = tried().filter(|one| *one != own).cloned();
        let on = is_on.then(|| own.into());
        return Ok(Order::Set("window.experiments", rest.chain(on).collect()));
    }
    let seat = machine.map_or(Some(view.seat), |machine| view.machines.seat(&machine.core_id));
    let is_there = |seat: &Seat| machine.is_none() || view.machines.reached(*seat) == Reached::Ready;
    let there = seat.filter(is_there).and_then(|seat| if seat == view.seat { Some(*view) } else { view.at(seat) });
    let Some(there) = there else {
        return Err(words.fill(AWAY, machine.map_or("", |machine| &machine.name)));
    };
    if there.store.guest {
        return Err(words.say(GUEST).into());
    }
    if let Some(why) = policy::holds(&there, key) {
        return Err(why);
    }
    // It was changed there while this machine did not hear it.
    if there.store.settings.get(key) == Some(value) {
        return Err(words.say(ALREADY).into());
    }
    // The card is of this machine, whichever one refuses.
    let here = view.seat;
    let sets = Ask::of::<settings::Set>([(key.to_string(), value.clone())].into_iter().collect(), move |answer| {
        answer.map_or_else(
            |problem| News::Then(Order::NotApplied(asked, problem.message).on(here).into()),
            |_| News::Done,
        )
    });
    Ok(if there.seat == here { Order::Ask(sets) } else { Order::Ask(sets).on(there.seat) })
}

/// Where the answer to a card leads.
pub fn goes(asked: &Question, option: &str) -> Option<Order> {
    let Some(SettingAsk::Open { page, section, plugin }) = asked.setting.as_ref().filter(|_| option == "open") else {
        return None;
    };
    let Some(plugin) = plugin else {
        let place = Place::named(page, section.as_deref());
        return Some(Order::Setting(place.page, place.goal));
    };
    // The page of a file says of itself which branch it is of.
    let (url, at) = match &plugin.page {
        Some(page) => (page, None),
        None => (&plugin.url, plugin.at.clone()),
    };
    Some(Order::Preview(InspectParams { url: url.clone(), at }.into()))
}

/// The way to a page that an agent points at. That of an account says whose it is.
fn way(words: &Words, store: &Store, page: &str, section: Option<&str>) -> String {
    let trail = Place::named(page, section).trail(words);
    let provider = section.and_then(|section| store.provider(section.strip_prefix("provider-")?));
    match provider {
        Some(provider) => format!("{trail} › {}", provider.name),
        None => trail,
    }
}

/// Where a plugin is.
fn address(words: &Words, plugin: &PluginAsk) -> String {
    let bare = plugin.url.trim_start_matches("https://");
    let at = plugin.at.as_ref().map(|at| words.fill(Text(" at {}", " à {}"), at));
    format!("{bare}{}", at.unwrap_or_default())
}

/// What a card leaves in the conversation, and what it said. Nothing while it waits.
pub fn receipt(words: &Words, store: &Store, part: &Part) -> Option<(String, Option<String>)> {
    let Part::Question { text, answer: Some(answer), setting, agent_setting, .. } = part else { return None };
    let first = |answer: &QuestionAnswer| answer.option_ids.first().cloned().unwrap_or_default();
    let outcome = answer.as_ref().map(first);
    let outcome = outcome.as_deref();
    let verdict = match outcome {
        None => CLOSED,
        Some("applied") => APPLIED,
        Some("changed") => OTHERWISE,
        Some(_) => REFUSED,
    };
    let now = answer.as_ref().and_then(|answer| answer.value.as_ref());
    if let Some(ask) =
        agent_setting.as_ref().and_then(|ask| serde_json::from_value::<mochi_settings::Ask>(ask.clone()).ok())
    {
        let name = format!("{} › {}", ask.agent_name, words.say(approval::name(ask.key)));
        // The value of a picture is a code.
        if ask.key == Key::Avatar {
            return Some((words.fill(verdict, name), Some(text.clone())));
        }
        let said = |value: &Value| approval::said(words, store, &ask, value);
        // What it may do from now on comes after what it did already.
        let gist = |value: &Value| {
            let said = short(words, said(value), usize::MAX);
            let mut lines = said.lines();
            let line = if ask.key == Key::Alone { lines.last() } else { lines.next() };
            format!("{name} → {}", line.unwrap_or_default())
        };
        let is = match outcome {
            Some("applied") => gist(&ask.value),
            Some("changed") => now.map_or(name.clone(), gist),
            _ => name.clone(),
        };
        let more = format!("{text}\n{}", words.set_to(&name, &became(words, said(&ask.previous), said(&ask.value))));
        return Some((words.fill(verdict, is), Some(more)));
    }
    Some(match serde_json::from_value::<SettingAsk>(setting.clone()?).ok()? {
        SettingAsk::Change { key, value, previous, machine, .. } => {
            let key = names::current(&key);
            let what = |value| changes(words, store, &key, &previous, value);
            let whole = |all: &[Change]| {
                let one = |Change { name, was, is }: &Change| match was {
                    Some(was) => words.set_to(name, &became(words, was.clone(), is.clone())),
                    None => words.set_to(name, &short(words, is.clone(), FEW)),
                };
                all.iter().map(one).collect::<Vec<_>>()
            };
            let name = names::name(&key).map_or(&*key, |name| words.say(name));
            let is = match outcome {
                Some("applied") => Some(what(&value)),
                Some("changed") => now.map(what),
                _ => None,
            };
            // One of several parts has them all behind the sign at the end.
            let is = match is.as_deref() {
                Some([Change { name, is, .. }]) => format!("{name} → {is}"),
                _ => name.into(),
            };
            let place = Place::of(&key).map(|place| place.trail(words));
            let place: Vec<_> = place.into_iter().chain(machine.map(|machine| machine.name)).collect();
            let more = [text.clone()].into_iter().chain(whole(&what(&value))).chain([place.join(" › ")]);
            let more: Vec<_> = more.filter(|line| !line.is_empty()).collect();
            (words.fill(verdict, in_line(&is)), Some(more.join("\n")))
        }
        SettingAsk::Open { page, section, plugin } => {
            let what = match &plugin {
                Some(plugin) => address(words, plugin),
                None => way(words, store, &page, section.as_deref()),
            };
            let verdict = match outcome {
                None => CLOSED,
                Some("open") if plugin.is_some() => PREVIEWED,
                Some("open") => OPENED,
                Some(_) => DISMISSED,
            };
            (words.fill(verdict, what), Some(text.clone()))
        }
        SettingAsk::Bot { bot, .. } => {
            let verdict = if outcome == Some("applied") { MADE } else { verdict };
            (words.fill(verdict, &bot.name), None)
        }
    })
}

/// What a value was and what it is, as much as there is room for where nothing scrolls.
fn became(words: &Words, was: String, is: String) -> String {
    let (was, is) = (short(words, was, FEW), short(words, is, FEW));
    format!("{was}{}{is}", arrow(&was, &is))
}

/// The first line of what may have several.
fn in_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default()
}
