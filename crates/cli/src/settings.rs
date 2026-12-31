//! `boite settings`: the owner reads them all. An agent reads those it may ask about, and asks a person with a card.

mod mochi;

pub use mochi::{create, mochi, picture, request as request_mochi};

use crate::{
    boite::{Boite, Said},
    usage,
};
use anyhow::{Context, Result, bail};
use api::{
    Empty,
    settings::{AppSeen, Client, Get, Language, Read, Readable, Reading, Request, RequestParams, SettingAsk},
    threads::AboutParams,
};
use serde_json::{Map, Value, json};

/// Its pages, as a wrong one is told.
const PAGES: &str = "general, appearance, keyboard, voice, accounts, plugins, brain, usage, limits, task-manager, \
                     resources, machines, advanced, experiments";

/// What each of them does, as the app says it in English: a line of this file is the name of one and its text.
const HELP: &str = include_str!("../../../packages/contracts/src/setting-help.ts");

fn is_page(name: &str) -> bool {
    PAGES.split(", ").any(|page| page == name)
}

fn help() -> Map<String, Value> {
    let lines = HELP.lines().filter(|line| line.starts_with("  \""));
    let entries = lines.filter_map(|line| serde_json::from_str(&format!("{{{}}}", line.trim_end_matches(','))).ok());
    entries.flat_map(|entry: Map<String, Value>| entry).collect()
}

pub async fn list(boite: Boite) -> Result<Said> {
    let wanted = boite.args.words.first().map(String::as_str);
    if boite.args.words.len() > 1 {
        usage!("settings expects a key, a page, request <key> <value> or open <page>");
    }
    if boite.agent.is_none() && boite.thread.is_none() {
        return all(&boite, wanted).await;
    }
    let reading = read(&boite, wanted, "settings").await?;
    let rows = reading.settings.iter().map(line);
    match wanted {
        None => Said::new([app(reading.app.as_ref())].into_iter().chain(rows), &reading),
        Some(name) if is_page(name) => Said::new(rows, &reading),
        Some(_) => Said::new(rows, &reading.settings.first()),
    }
}

/// Every setting there is, for the owner.
async fn all(boite: &Boite, wanted: Option<&str>) -> Result<Said> {
    let mut all = api::to_value(&boite.call::<Get>(Empty {}).await?)?;
    let all = all.as_object_mut().context("the settings are not an object")?;
    if let Some(name) = wanted {
        all.retain(|key, _| key == name);
        if all.is_empty() {
            bail!("there is no setting {name}: boite settings lists them");
        }
    }
    Said::new(all.iter().map(|(name, value)| format!("{name} {value}")), all)
}

/// Those an agent may ask about, or only the ones of a page, or one.
async fn read(boite: &Boite, wanted: Option<&str>, called: &str) -> Result<Reading> {
    let mut reading = boite.call::<Read>(AboutParams { thread_id: boite.thread }).await?;
    if let Some(name) = wanted {
        let is_page = is_page(name);
        reading.settings.retain(|setting| if is_page { setting.page == name } else { setting.key == name });
        if reading.settings.is_empty() && !is_page {
            usage!("{called}: unknown key or page {name}; pages: {PAGES}; boite settings lists the keys");
        }
    }
    Ok(reading)
}

fn line(Readable { key, value, page, section, label, sensitive }: &Readable) -> String {
    let label = label.as_ref().map(|label| format!(" {}", json!(label))).unwrap_or_default();
    format!("{key} {value} {page}#{section}{label}{}", if *sensitive { " (sensitive)" } else { "" })
}

fn app(app: Option<&AppSeen>) -> String {
    let Some(AppSeen { language, device, client }) = app else {
        return "app: no Boite app has reported yet; experiments are unknown and names are the keys".into();
    };
    let place = match (client, device) {
        (Some(Client::Shell), None) => "the desktop app".into(),
        (Some(Client::Shell), Some(device)) => format!("the desktop app on {}", json!(device)),
        (_, None) => "the web app".into(),
        (_, Some(device)) => format!("the web app on a {device}"),
    };
    let language = match language {
        Language::Fr => "French",
        Language::En => "English",
    };
    format!("app: {place} speaks {language}; quoted names are what the user sees there, experiments are that app's own")
}

/// The same with what each of them does, for `boite state settings`.
pub async fn explained(boite: &Boite, wanted: Option<&str>) -> Result<Said> {
    let reading = read(boite, wanted, "state settings").await?;
    let help = help();
    let mut value = json!(reading);
    let mut lines = vec![];
    for (setting, value) in reading.settings.iter().zip(value["settings"].as_array_mut().into_iter().flatten()) {
        lines.push(line(setting));
        if let Some(text) = help.get(&setting.key) {
            lines.push(format!("    {}", text.as_str().unwrap_or_default()));
            value["help"] = text.clone();
        }
    }
    if let Some(page) = wanted.filter(|_| lines.is_empty()) {
        lines.push(format!("settings: page {page} has no setting an agent reads"));
    }
    Said::new(lines, &value)
}

/// What comes after a card, whatever it asks to change.
pub const NEXT: &str = "Keep working. The outcome arrives as a message quoting your reason; without one, nothing \
                        changed. A subagent that has ended gets none: if it goes on later, it checks for itself.";

/// A word that is no JSON is a text.
fn typed(text: String) -> Value {
    serde_json::from_str(&text).unwrap_or(Value::String(text))
}

pub fn reason(boite: &Boite) -> Result<String> {
    match boite.args.text("--why") {
        Some(why) if !why.trim().is_empty() => Ok(why.into()),
        _ => usage!("{} needs --why <text>, the reason the user reads on the card", boite.called),
    }
}

pub async fn request(boite: Boite) -> Result<Said> {
    let reason = reason(&boite)?;
    let key = boite.word(0, "a setting key (boite settings lists them)")?.into();
    let value = typed(boite.text(1, "settings request needs a value after the key")?);
    let machine = boite.args.text("--machine").map(str::to_string);
    ask(&boite, reason, |asked| RequestParams { key: Some(key), value: Some(value), machine, ..asked }).await
}

pub async fn open(boite: Boite) -> Result<Said> {
    let reason = reason(&boite)?;
    let place = boite.word(0, &format!("a page: {PAGES}"))?;
    let (page, section) = place.split_once('#').unwrap_or((place, ""));
    if boite.args.words.len() > 1 || section.contains('#') {
        usage!("settings open takes one page, with an optional #card");
    }
    let (page, section) = (Some(page.into()), Some(section.into()).filter(|section: &String| !section.is_empty()));
    ask(&boite, reason, |asked| RequestParams { page, section, ..asked }).await
}

async fn ask(boite: &Boite, reason: String, about: impl FnOnce(RequestParams) -> RequestParams) -> Result<Said> {
    let nothing = RequestParams {
        thread_id: boite.thread()?,
        reason,
        key: None,
        value: None,
        page: None,
        section: None,
        plugin: None,
        machine: None,
    };
    let asked = about(nothing);
    let answer = boite.call::<Request>(asked).await?;
    let mut lines = vec![format!("requested: {}", answer.question_id)];
    match &answer.setting {
        SettingAsk::Change { key, value, previous, machine, .. } => {
            let place = machine.as_ref().map(|machine| format!(" on {}", machine.name)).unwrap_or_default();
            lines.push(format!("change: {key} {previous} -> {value}{place}"));
            let card = if value.is_boolean() {
                "card: the switch itself, in the chat"
            } else {
                "card: Apply in the chat, or open Settings at the setting"
            };
            lines.push(card.into());
        }
        SettingAsk::Open { page, section, .. } => {
            let section = section.as_ref().map(|section| format!("#{section}")).unwrap_or_default();
            lines.push(format!("card: opens Settings at {page}{section}"));
        }
        SettingAsk::Bot { bot, .. } => lines.push(format!("card: creates the mochi {}", bot.name)),
    }
    lines.push(NEXT.into());
    Said::new(lines, &answer)
}

/// What `HELP` is read as holds for all of it.
#[cfg(test)]
mod tests {
    #[test]
    fn every_setting_is_explained() {
        let help = super::help();
        assert_eq!(help.len(), super::HELP.lines().filter(|line| line.starts_with("  \"")).count());
        assert!(help["warmProcessMinutes"].as_str().is_some_and(|text| text.starts_with("How long an agent stays")));
    }
}
