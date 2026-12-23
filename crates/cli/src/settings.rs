//! `boite settings`: the owner reads them all. An agent reads those it may ask about, and asks a person with a card.

use crate::boite::{Boite, Said};
use anyhow::{Context, Result, bail};
use api::{
    Empty,
    settings::{Get, Read, Readable, Request, RequestParams, SettingAsk},
    threads::ThreadParams,
};
use serde_json::Value;

pub async fn list(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let wanted = boite.args.words.first();
    let unknown = |name: &str| format!("there is no setting {name}: boite settings lists them");
    if let Some(thread_id) = boite.agent {
        let mut reading = boite.call::<Read>(ThreadParams { thread_id }).await?;
        if let Some(name) = wanted {
            reading.settings.retain(|setting| setting.key == *name || setting.page == *name);
            if reading.settings.is_empty() {
                bail!(unknown(name));
            }
        }
        return Said::new(reading.settings.iter().map(line), &reading);
    }
    let mut all = serde_json::to_value(boite.call::<Get>(Empty {}).await?)?;
    let all = all.as_object_mut().context("the settings are not an object")?;
    if let Some(name) = wanted {
        all.retain(|key, _| key == name);
        if all.is_empty() {
            bail!(unknown(name));
        }
    }
    Said::new(all.iter().map(|(name, value)| format!("{name} {value}")), all)
}

fn line(Readable { key, value, page, section, sensitive }: &Readable) -> String {
    format!("{key} {value} {page}#{section}{}", if *sensitive { " (sensitive)" } else { "" })
}

/// What comes after a card, whatever it asks to change.
pub const NEXT: &str =
    "Keep working. The outcome arrives as a message quoting your reason; without one, nothing changed.";

/// The value that was typed after the name of a setting. A word that is no JSON is a text.
pub fn typed(boite: &Boite) -> Result<Value> {
    let typed = boite.rest(1, "a value")?;
    Ok(serde_json::from_str(&typed).unwrap_or(Value::String(typed)))
}

pub fn reason(boite: &Boite) -> Result<String> {
    let why = boite.args.text("--why").map(Into::into);
    why.context("this needs --why \"<reason>\", which the user reads on the card")
}

pub async fn request(boite: Boite) -> Result<Said> {
    let (key, value) = (boite.word(0, "a setting: boite settings lists them")?.into(), typed(&boite)?);
    let machine = boite.args.text("--machine").map(str::to_string);
    ask(&boite, |asked| RequestParams { key: Some(key), value: Some(value), machine, ..asked }).await
}

pub async fn open(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let place = boite.word(0, "a page, such as general or machines#updates")?;
    let (page, section) = place.split_once('#').map_or((place, None), |(page, section)| (page, Some(section.into())));
    let page = Some(page.into());
    ask(&boite, |asked| RequestParams { page, section, ..asked }).await
}

async fn ask(boite: &Boite, about: impl FnOnce(RequestParams) -> RequestParams) -> Result<Said> {
    let (reason, thread_id) = (reason(boite)?, boite.thread()?);
    let nothing = RequestParams {
        thread_id,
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
    let card = match &answer.setting {
        SettingAsk::Change { key, value, previous, machine, .. } => {
            let place = machine.as_ref().map(|machine| format!(" on {}", machine.name)).unwrap_or_default();
            format!("change: {key} {previous} -> {value}{place}")
        }
        SettingAsk::Open { page, section, .. } => {
            let section = section.as_ref().map(|section| format!("#{section}")).unwrap_or_default();
            format!("card: opens Settings at {page}{section}")
        }
        SettingAsk::Bot { bot, .. } => format!("card: creates the mochi {}", bot.name),
    };
    Said::new([format!("requested: {}", answer.question_id), card, NEXT.into()], &answer)
}
