//! `boite settings mochi`: the settings of a mochi, its picture, and another mochi.

use super::{NEXT, reason, typed};
use crate::{
    boite::{Boite, Said, word},
    usage,
};
use anyhow::{Context, Result};
use api::{
    mochi_settings::{Ask, Key, Read, ReadParams, Reading, Request, RequestParams, Setting},
    mochis::{PutPicture, PutPictureParams, SetAvatar, SetAvatarParams},
};
use base64::prelude::{BASE64_STANDARD, Engine};
use serde_json::{Value, json};
use std::{fs, path::Path};

/// The largest picture, in bytes.
const PICTURE: usize = 512 * 1024;

/// Its own, or those of the one that `--mochi` names.
fn about(boite: &Boite) -> Result<ReadParams> {
    Ok(ReadParams { thread_id: boite.thread()?, agent: boite.args.value("--mochi")? })
}

fn keys() -> String {
    Key::ALL.iter().map(word).collect::<Vec<_>>().join(", ")
}

/// A setting that is a text can be very long: a list shows how it begins.
fn clipped(text: String, most: usize) -> String {
    let length = text.encode_utf16().count();
    if length <= most {
        return text;
    }
    let start: String = text.chars().take(most - 1).collect();
    format!("{start}\u{2026} ({length} characters)")
}

pub async fn mochi(boite: Boite) -> Result<Said> {
    let wanted = boite.args.words.first();
    if boite.args.words.len() > 1 {
        usage!("settings mochi expects a key, request <key> <value>, picture <image> or create <name>");
    }
    let mut reading = boite.call::<Read>(about(&boite)?).await?;
    if let Some(key) = wanted {
        reading.settings.retain(|setting| word(&setting.key) == *key);
        if reading.settings.is_empty() {
            usage!("settings mochi: unknown key {key}; the keys are {}", keys());
        }
    }
    let shown = |text: String, most| if wanted.is_some() { text } else { clipped(text, most) };
    let Reading { agent_id, agent_name, settings } = &reading;
    let mut lines = vec![format!("mochi: {agent_name} ({agent_id})")];
    for Setting { key, value, choices } in settings {
        lines.push(format!("{} {}", word(key), shown(value.to_string(), 160)));
        let choices = choices.iter().flatten();
        let choices: Vec<_> = choices
            .map(|one| if one.id == one.label { one.id.clone() } else { format!("{} ({})", one.label, one.id) })
            .collect();
        if !choices.is_empty() {
            lines.push(format!("    choices: {}", shown(choices.join(", "), 600)));
        }
    }
    if wanted.is_some() { Said::new(lines, &settings.first()) } else { Said::new(lines, &reading) }
}

/// The rules of a mochi, from a file.
fn rules(boite: &Boite) -> Result<Option<String>> {
    let file = boite.args.text("--instructions-file");
    file.map(|file| fs::read_to_string(file).with_context(|| format!("cannot read {file}"))).transpose()
}

/// The value that was typed for a setting: a text as it is, anything else as JSON.
async fn value(boite: &Boite, key: Key) -> Result<Value> {
    let count = boite.args.words.len();
    if let Some(file) = boite.args.text("--picture") {
        if key != Key::Avatar {
            usage!("--picture goes with settings mochi request avatar");
        }
        if count > 1 {
            usage!("settings mochi request avatar takes a value or --picture <path>, not both");
        }
        return Ok(put(boite, file).await?.into());
    }
    if key == Key::Instructions
        && let Some(rules) = rules(boite)?
    {
        if count > 1 {
            usage!("settings mochi request instructions takes the text or --instructions-file <path>, not both");
        }
        return Ok(rules.into());
    }
    if count < 2 {
        usage!("settings mochi request needs a value after the key");
    }
    let text = boite.args.words[1..].join(" ").trim().to_string();
    let is_text = matches!(key, Key::Name | Key::Domain | Key::Instructions | Key::Avatar | Key::Status | Key::Alone);
    Ok(if is_text { text.into() } else { typed(text) })
}

pub async fn request(boite: Boite) -> Result<Said> {
    let reason = reason(&boite)?;
    let key = boite.word(0, &format!("a key: {}", keys()))?;
    let Ok(key) = api::from_value(&json!(key)) else {
        usage!("settings mochi: unknown key {key}; the keys are {}", keys());
    };
    let value = value(&boite, key).await?;
    let answer = boite.call::<Request>(RequestParams { about: about(&boite)?, key, value, reason }).await?;
    let Ask { agent_name, key, value, previous, .. } = &answer.setting;
    let (previous, value) = (clipped(previous.to_string(), 160), clipped(value.to_string(), 160));
    let lines = [
        format!("requested: {}", answer.question_id),
        format!("change: {agent_name}'s {} {previous} -> {value}", word(key)),
        "card: Apply, or the user changes it in the mochi's settings".into(),
        NEXT.into(),
    ];
    Said::new(lines, &answer)
}

/// Gives the core a picture, by which it is worn from then on.
async fn put(boite: &Boite, file: &str) -> Result<String> {
    let path = std::path::absolute(file)?;
    let shown = path.display();
    let Ok(about) = fs::metadata(&path) else { usage!("picture: no file at {shown}") };
    if !about.is_file() {
        usage!("picture: {shown} is not a file");
    }
    let bytes = fs::read(&path).with_context(|| format!("picture: cannot read {shown}"))?;
    if bytes.is_empty() || bytes.len() > PICTURE {
        let size = bytes.len();
        usage!(
            "picture: {shown} is {size} bytes; a mochi's picture is at most {PICTURE} (shrink it to about 256x256 first)"
        );
    }
    let kind = match &bytes[..] {
        [0x89, b'P', b'N', b'G', ..] => "png",
        [0xff, 0xd8, 0xff, ..] => "jpeg",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp",
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => "gif",
        _ => usage!("picture: {shown} is not a PNG, JPEG, WebP or GIF image"),
    };
    let data_url = format!("data:image/{kind};base64,{}", BASE64_STANDARD.encode(bytes));
    let asked = PutPictureParams { data_url, thread_id: Some(boite.thread()?) };
    Ok(boite.call::<PutPicture>(asked).await?.avatar)
}

pub async fn picture(boite: Boite) -> Result<Said> {
    let [wanted] = &boite.args.words[..] else {
        usage!(
            "settings mochi picture takes one image file, or a robot code, one or two characters or \"\" for the robot \
             its id draws"
        );
    };
    let is_file = !wanted.trim().is_empty() && Path::new(wanted).exists();
    let is_code = wanted.starts_with("bot:") || wanted.starts_with("img:");
    if !is_file && !is_code && wanted.contains(['.', '/', '\\']) {
        usage!("settings mochi picture: no file at {}", std::path::absolute(wanted)?.display());
    }
    let avatar = if is_file { put(&boite, wanted).await? } else { wanted.clone() };
    let ReadParams { thread_id, agent } = about(&boite)?;
    let worn = boite.call::<SetAvatar>(SetAvatarParams { thread_id, agent, avatar }).await?;
    let face = if worn.own.avatar.is_empty() { "the robot its id draws" } else { &worn.own.avatar };
    let lines = [
        format!("picture: {} ({}) now wears {face}", worn.own.name, worn.id),
        "The user sees it at once, in the mochi list and its conversation.".into(),
    ];
    Said::new(lines, &worn)
}

/// Makes another mochi, or asks the user to: which of the two is a setting of the machine.
pub async fn create(boite: Boite) -> Result<Said> {
    let [name] = &boite.args.words[..] else {
        usage!("settings mochi create takes one name; quote a name with spaces");
    };
    if boite.args.has("--project") {
        usage!("settings mochi create: projects need no assignment. Describe the work in the instructions.");
    }
    let mut asked = json!({ "threadId": boite.thread()?, "name": name });
    let instructions = rules(&boite)?.or(boite.args.value("--instructions")?);
    let options = ["domain", "model", "effort"].map(|name| (name, boite.args.text(&format!("--{name}"))));
    for (name, given) in options.into_iter().chain([("instructions", instructions.as_deref())]) {
        if let Some(given) = given {
            asked[name] = json!(given);
        }
    }
    let answer = boite.raw("agents.create", asked).await?;
    let text = |value: &Value| value.as_str().map(str::to_string);
    let runs_on = |bot: &Value| {
        let model = text(&bot["selection"]["model"]).unwrap_or_else(|| "default".into());
        format!("{}/{model}", text(&bot["selection"]["providerId"]).unwrap_or_default())
    };
    let name = |bot: &Value| text(&bot["name"]).unwrap_or_default();
    if let bot @ Value::Object(_) = &answer["agent"] {
        let effort = text(&bot["selection"]["effort"]).map(|effort| format!(" ({effort})")).unwrap_or_default();
        let mut lines = vec![
            format!("created: {} ({})", name(bot), text(&bot["id"]).unwrap_or_default()),
            format!("route: {}{effort}", runs_on(bot)),
        ];
        lines.extend(
            text(&answer["threadId"])
                .map(|thread| format!("conversation: {thread}; boite send {thread} <text> writes to it")),
        );
        lines.push("It introduces itself and schedules what its instructions call for.".into());
        return Said::new(lines, &answer);
    }
    let bot = &answer["setting"]["bot"];
    let lines = [
        format!("asked: {}", text(&answer["questionId"]).unwrap_or_default()),
        format!("card: the owner approves or declines the mochi {} ({}, full access)", name(bot), runs_on(bot)),
        "Nothing is created yet: the setting agentBotCreation is \"ask\" on this machine, so the owner approves each \
         mochi on its card. To create mochis without a card, ask with: boite settings request agentBotCreation free \
         --why \"<reason>\""
            .into(),
        "Keep working. The outcome arrives as a message (approved, declined); without one, nothing was created. A \
         subagent that has ended gets none: if it goes on later, it checks for itself."
            .into(),
    ];
    Said::new(lines, &answer)
}
