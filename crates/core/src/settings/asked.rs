//! What an agent may read of the settings, and the card on which it asks a person to change one.
//!
//! The card is a question like those of `boite ask`, about a [setting](SettingAsk). It changes nothing: the person
//! does, there or on the page of the setting, and either is `settings.set`. The card closes by itself once the setting
//! is not what it was when the agent asked. It may be one of [another machine](there) of the group.

use super::{
    check, experiments, settings,
    there::{self, Stand},
};
use crate::{
    asks::{self, Draw},
    error::{Error, Result, refuse},
    group::Member,
    mochis,
    plugins::source,
    router::{Ctx, Routes},
    store::{Db, Tx},
};
use api::{
    ThreadId,
    plugins::InspectParams,
    questions::{QuestionAnswer, QuestionOption},
    settings::{PluginAsk, Read, Readable, Reading, Request, RequestParams, Requested, SettingAsk},
    team::Machine,
};
use serde::Serialize;
use serde_json::{Map, Value, json};

/// The settings an agent may read and ask about: the page and the card of each, and whether a person changes it only
/// there, beside what it says of itself. No credential, no account and no browser profile: those are no agent's to read.
const ASKABLE: [(&str, &str, &str, bool); 42] = [
    ("asyncQuestions", "general", "conversations", false),
    ("shortAnswers", "general", "conversations", false),
    ("toolSummaries", "general", "conversations", false),
    ("titleModel", "general", "conversations", false),
    ("threadDoneRetentionDays", "general", "archived", true),
    ("threadDeletionRetentionDays", "general", "archived", true),
    ("transcriptStorage", "general", "transcripts", true),
    ("worktreeStorage", "general", "worktrees", true),
    ("storageCleanup", "general", "worktrees", true),
    ("focusGuard", "general", "quiet", true),
    ("muteAgents", "general", "quiet", true),
    ("agentCpuCapPercent", "resources", "limits", false),
    ("agentMemoryBudgetPercent", "resources", "limits", false),
    ("threadMemoryCapMb", "resources", "limits", false),
    ("memoryReserveMb", "resources", "limits", false),
    ("memoryProtection", "resources", "limits", true),
    ("reapOrphans", "resources", "tasks", false),
    ("autoUpdateHarnesses", "accounts", "agent-updates", false),
    ("autoInstallUpdates", "machines", "updates", false),
    ("listenOnLan", "advanced", "phone", true),
    ("publicUrl", "advanced", "phone", true),
    ("browserOrigins", "advanced", "origins", true),
    ("warmProcessMinutes", "advanced", "execution", false),
    ("autoCompact", "advanced", "auto-compact", false),
    ("compactionByType", "advanced", "auto-compact", false),
    ("compactionSummary", "advanced", "auto-compact", false),
    ("autoResumeLimitedThreads", "limits", "limit-resume", false),
    ("cacheKeepalive", "advanced", "cache-keepalive", false),
    ("backgroundCompaction", "advanced", "background-compaction", false),
    ("deviceStream", "experiments", "device-stream", false),
    ("codexComputerUse", "experiments", "codex-computer-use", false),
    ("dexterPointer", "experiments", "dexter-pointer", false),
    ("decisionsNote", "experiments", "decisions-note", false),
    ("incidents", "experiments", "incidents", false),
    ("panelApps", "experiments", "panel-apps", false),
    ("remoteAccess", "experiments", "remote-access", true),
    ("discordPresence", "general", "discord-presence", false),
    ("groupThreads", "machines", "machines", false),
    ("groupBots", "machines", "machines", false),
    ("agentBotCreation", "general", "agents-alone", false),
    ("coordinationReach", "general", "agents-alone", false),
    ("contacts", "experiments", "contacts", true),
];

/// Those a card can point at.
const PAGES: [&str; 14] = [
    "general",
    "appearance",
    "keyboard",
    "voice",
    "accounts",
    "plugins",
    "brain",
    "usage",
    "limits",
    "task-manager",
    "resources",
    "machines",
    "advanced",
    "experiments",
];

pub fn routes(routes: &mut Routes) {
    routes.read::<Read>(|view, _| {
        let values = values(&settings(view)?)?;
        let readable = |&(key, page, section, sensitive): &_| Readable {
            key: String::from(key),
            value: value(&values, key),
            page: String::from(page),
            section: String::from(section),
            sensitive,
        };
        Ok(Reading { app: None, settings: askable().map(readable).collect() })
    });
    routes.call::<Request, _>(request);
}

/// Those that this build has.
fn askable() -> impl Iterator<Item = &'static (&'static str, &'static str, &'static str, bool)> {
    ASKABLE.iter().filter(|(key, ..)| experiments::runs(key))
}

fn values(settings: &impl Serialize) -> Result<Map<String, Value>> {
    let Value::Object(values) = serde_json::to_value(settings)? else { unreachable!("settings are an object") };
    Ok(values)
}

fn value(values: &Map<String, Value>, key: &str) -> Value {
    match values.get(key) {
        Some(value) => value.clone(),
        // Absent until somebody chooses, and off.
        None if key == "discordPresence" => json!(false),
        None => Value::Null,
    }
}

async fn request(ctx: Ctx, asked: RequestParams) -> Result<Requested> {
    let there = match &asked.machine {
        Some(machine) => Some(there::ask(ctx.app, machine, asked.key.as_deref()).await?),
        None => None,
    };
    let card = ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| draw(tx, asked, there.as_ref()))?;
    if let (Some((there, _)), SettingAsk::Change { key, .. }) = (there, &card.setting) {
        there::look_again(ctx.app, there, key.clone());
    }
    Ok(card)
}

fn draw(tx: &mut Tx, asked: RequestParams, there: Option<&(Member, Stand)>) -> Result<Requested> {
    const LONGEST: usize = 500;
    let reason = asked.reason.trim();
    if reason.is_empty() || reason.chars().count() > LONGEST {
        refuse!("The reason has 1 to {LONGEST} characters.");
    }
    let setting = match (asked.key, asked.value, asked.page, asked.plugin) {
        (Some(key), Some(value), None, None) => change(tx, asked.thread_id, &key, value, there)?,
        (None, None, Some(page), None) => open(page, asked.section)?,
        (None, None, Some(page), Some(plugin)) if page == "plugins" => preview(tx, asked.thread_id, &plugin)?,
        _ => return Err(Error::Invalid("settings.request: it takes a key and a value, or a page".into())),
    };
    // That it was applied is for the core to say.
    let options = match setting {
        SettingAsk::Change { .. } => &[("refuse", "Refuse")][..],
        SettingAsk::Open { .. } => &[("open", "Open Settings"), ("refuse", "Dismiss")],
        SettingAsk::Bot { .. } => unreachable!("only the mochis draw that card"),
    };
    let option = |&(id, label): &(&str, &str)| QuestionOption { id: id.into(), label: label.into(), description: None };
    let card = Draw {
        text: reason.into(),
        options: options.iter().map(option).collect(),
        setting: Some(setting.clone()),
        ..Draw::default()
    };
    Ok(Requested { question_id: asks::draw(tx, asked.thread_id, card)?, setting })
}

fn change(
    db: &Db,
    thread: ThreadId,
    asked: &str,
    wanted: Value,
    there: Option<&(Member, Stand)>,
) -> Result<SettingAsk> {
    // An app calls the switch of an experiment by another name.
    let name = asked.strip_prefix("experiment.").map_or_else(|| asked.into(), in_one_word);
    let Some(&(key, page, section, sensitive)) = askable().find(|(key, ..)| *key == name) else {
        let keys: Vec<_> = askable().map(|(key, ..)| *key).collect();
        refuse!("{asked} is not a setting an agent may ask about. Those are {}.", keys.join(", "));
    };
    let wanted = check::read(&Map::from_iter([(key.into(), wanted)])).map_err(|wrong| Error::Invalid(wrong.message))?;
    let wanted = value(&values(&wanted)?, key);
    let previous = match there {
        Some((_, stand)) => json!(stand.value),
        None => value(&values(&settings(db)?)?, key),
    };
    let machine = there.map(|(there, _)| there::machine(there));
    let place = on(machine.as_ref());
    if wanted == previous {
        refuse!("{key} is already {previous}{place}.");
    }
    let is_same = |setting: &SettingAsk| match setting {
        SettingAsk::Change { key: open, machine: at, .. } => open == key && *at == machine,
        _ => false,
    };
    if asks::questions(db, Some(thread))?.iter().filter_map(|open| open.setting.as_ref()).any(is_same) {
        refuse!("A card about {key}{place} already waits in this conversation.");
    }
    let [key, page, section] = [key, page, section].map(String::from);
    Ok(SettingAsk::Change { key, value: wanted, previous, page, section, sensitive, machine })
}

fn on(machine: Option<&Machine>) -> String {
    machine.map(|machine| format!(" on {}", machine.name)).unwrap_or_default()
}

/// `device-stream` is `deviceStream`.
fn in_one_word(name: &str) -> String {
    let mut parts = name.split('-');
    let first = parts.next().unwrap_or_default().to_string();
    parts.fold(first, |name, part| {
        let mut letters = part.chars();
        let capital = letters.next().map(|letter| letter.to_ascii_uppercase());
        name + &capital.into_iter().chain(letters).collect::<String>()
    })
}

fn open(page: String, section: Option<String>) -> Result<SettingAsk> {
    if !PAGES.contains(&&*page) {
        refuse!("{page} is not a page of the settings. Those are {}.", PAGES.join(", "));
    }
    let is_letter = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    if section.as_ref().is_some_and(|name| name.is_empty() || name.len() > 64 || !name.chars().all(is_letter)) {
        refuse!("The name of a card is made of lowercase words and dashes.");
    }
    Ok(SettingAsk::Open { page, section, plugin: None })
}

/// The card of a plugin. An address that its page would refuse never comes on one.
fn preview(db: &Db, thread: ThreadId, InspectParams { url, at }: &InspectParams) -> Result<SettingAsk> {
    let read = source::asked(url, at.as_deref())?;
    let is_same = |setting: &SettingAsk| match setting {
        SettingAsk::Open { plugin: Some(open), .. } => source::is_same(&open.url, &read.url),
        _ => false,
    };
    if asks::questions(db, Some(thread))?.iter().filter_map(|open| open.setting.as_ref()).any(is_same) {
        refuse!("A card about the plugin at {} already waits in this conversation.", read.url);
    }
    let page = read.has_path.then(|| url.trim().split(['?', '#']).next().unwrap_or_default().to_string());
    let plugin = PluginAsk { at: Some(read.at).filter(|at| at != "HEAD"), url: read.url, page };
    Ok(SettingAsk::Open { page: "plugins".into(), section: Some("plugins-add".into()), plugin: Some(plugin) })
}

/// The settings changed. Closes the cards about one that is not what it was.
pub fn changed(tx: &mut Tx) -> Result<()> {
    let values = values(&settings(tx)?)?;
    close(tx, None, |key| Some(value(&values, key)))
}

/// Closes the cards about the settings of one machine, which is this one if there is none, that are not what they were.
pub fn close(tx: &mut Tx, of: Option<&str>, now: impl Fn(&str) -> Option<Value>) -> Result<()> {
    for question in asks::questions(tx, None)? {
        let Some(SettingAsk::Change { key, value: wanted, previous, machine, .. }) = &question.setting else {
            continue;
        };
        if machine.as_ref().map(|machine| &*machine.core_id) != of {
            continue;
        }
        if let Some(now) = now(key).filter(|now| now != previous) {
            let outcome = if now == *wanted { "applied" } else { "changed" };
            let answer =
                QuestionAnswer { option_ids: vec![outcome.into()], value: Some(now), ..QuestionAnswer::default() };
            asks::answer_alone(tx, question.id, answer)?;
        }
    }
    Ok(())
}

/// How a card went, for its agent.
pub fn words(setting: &SettingAsk, answer: &QuestionAnswer) -> String {
    let outcome = answer.option_ids.first().map_or("refuse", String::as_str);
    let now = answer.value.as_ref().unwrap_or(&Value::Null);
    match setting {
        SettingAsk::Change { key, value, previous, machine, .. } => {
            let place = on(machine.as_ref());
            match outcome {
                "applied" => format!("applied: {key} is now {now}{place}"),
                "changed" => format!("changed: the user set {key} to {now}{place}, not {value}"),
                _ => format!("refused: {key} stays {previous}{place}"),
            }
        }
        SettingAsk::Open { plugin: Some(plugin), .. } => {
            let source = plugin.at.as_ref().map_or_else(|| plugin.url.clone(), |at| format!("{} at {at}", plugin.url));
            if outcome == "open" {
                let next = "installing it is their click there, and no message follows";
                format!("opened: the user is reading the preview of {source} in Settings > Plugins; {next}")
            } else {
                format!("dismissed: the user did not preview {source}")
            }
        }
        SettingAsk::Open { page, section, .. } => {
            let place = section.as_ref().map_or_else(|| page.clone(), |section| format!("{page}#{section}"));
            if outcome == "open" {
                format!("opened: the user opened Settings at {place}")
            } else {
                format!("dismissed: the user did not open Settings at {place}")
            }
        }
        SettingAsk::Bot { bot, .. } => mochis::declined(&bot.name),
    }
}
