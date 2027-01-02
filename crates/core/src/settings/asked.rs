//! What an agent may read of the settings, and the card on which it asks a person to change one.
//!
//! The card is a question like those of `boite ask`, about a [setting](SettingAsk). It changes nothing: the person
//! does, there or on the page of the setting, and either is `settings.set`. The card closes by itself once the setting
//! is not what it was when the agent asked. It may be one of [another machine](there) of the group.

use super::{
    RETIRED, apps, check, experiments, settings, storage,
    there::{self, BUILDS, Stand},
};
use crate::{
    App,
    asks::{self, Draw},
    builds,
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
    questions::{Question, QuestionAnswer, QuestionOption},
    settings::{AppSeen, PluginAsk, Read, Readable, Reading, Request, RequestParams, Requested, SettingAsk},
    team::Machine,
};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::sync::Arc;

/// The settings an agent may read and ask about: the page and the card of each, and whether a person changes it only
/// there, beside what it says of itself. No credential, no account and no browser profile: those are no agent's to read.
const ASKABLE: [(&str, &str, &str, bool); 40] = [
    ("asyncQuestions", "general", "conversations", false),
    ("toolSummaries", "general", "conversations", false),
    ("titleModel", "general", "conversations", false),
    ("conversationStorage", "general", "conversation-storage", true),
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
    ("groupBuilds", "machines", "machines", false),
    ("agentBotCreation", "general", "agents-alone", false),
    ("coordinationReach", "general", "agents-alone", false),
    ("contacts", "experiments", "contacts", true),
];

/// What those that are more than a word or a number are like, and the other words that they take.
const FORMS: [(&str, &str, &str); 6] = [
    (
        "autoCompact",
        r#"{"tokens":200000,"moments":["cache-expiry"]}"#,
        "tokens is 1000 to 10000000 or null, and the moments are turn-end, background and cache-expiry",
    ),
    (
        "compactionByType",
        r#"{"bot":{"autoCompact":{"tokens":200000,"moments":[]},"backgroundCompaction":true}}"#,
        "the types are agent, subagent and bot, and autoCompact may be null",
    ),
    ("cacheKeepalive", r#"{"hours":1}"#, "hours is 1 to 24, and null turns it off"),
    ("titleModel", r#"{"providerId":"claude","model":"haiku"}"#, "null leaves the choice to Boite"),
    (
        "worktreeStorage",
        r#"{"mode":"project","directory":null}"#,
        "the modes are project and shared, and shared needs the absolute path of a directory",
    ),
    (
        "storageCleanup",
        r#"{"worktreeKeepWhen":"uncommitted-changes","worktreeIdleDays":14,"scratchFolders":[]}"#,
        "worktreeKeepWhen is uncommitted-changes or any-local-files",
    ),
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
        let (app, seen) = {
            let apps = view.app.apps.lock();
            (apps.last(), apps.seen())
        };
        read(&settings(view)?, app.as_deref(), seen)
    });
    routes.call::<Request, _>(request);
}

fn read(settings: &impl Serialize, app: Option<&apps::App>, seen: Option<AppSeen>) -> Result<Reading> {
    let values = values(settings)?;
    let label = |key: &str| app.and_then(|app| app.labels.get(key).cloned());
    let mut settings: Vec<_> = askable()
        .map(|&(key, page, section, sensitive)| Readable {
            key: key.into(),
            value: value(&values, key),
            page: page.into(),
            section: section.into(),
            label: label(key),
            sensitive,
        })
        .collect();
    // Those that the app switches by itself, once one said how they stand there.
    settings.extend(app.into_iter().flat_map(|app| experiments::switches().map(move |id| (app, id))).map(
        |(app, id)| {
            let key = format!("experiment.{id}");
            let (value, label) = (json!(app.has(id)), label(&key));
            Readable { key, value, page: "experiments".into(), section: id.into(), label, sensitive: false }
        },
    ));
    Ok(Reading { app: seen, settings })
}

/// Whether an app may tell what it calls this: a setting, an experiment or a page.
pub fn is_named(key: &str) -> bool {
    let is_experiment = key.strip_prefix("experiment.").is_some_and(experiments::exists);
    is_experiment || PAGES.contains(&key) || ASKABLE.iter().any(|(name, ..)| *name == key)
}

/// Those that this build has and this machine can do.
fn askable() -> impl Iterator<Item = &'static (&'static str, &'static str, &'static str, bool)> {
    let has_fleet = builds::has_fleet();
    ASKABLE.iter().filter(move |(key, ..)| experiments::runs(key) && (has_fleet || *key != BUILDS))
}

fn values(settings: &impl Serialize) -> Result<Map<String, Value>> {
    let Value::Object(values) = api::to_value(&settings)? else { unreachable!("settings are an object") };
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
        return no(format!("reason must hold 1 to {LONGEST} characters"), json!({ "field": "reason" }));
    }
    let setting = match (asked.key, asked.value, asked.page, asked.plugin) {
        (Some(key), Some(value), None, None) => change(tx, asked.thread_id, &key, value, there)?,
        (None, None, Some(page), None) => open(page, asked.section)?,
        (None, None, Some(page), Some(plugin)) if page == "plugins" => preview(tx, asked.thread_id, &plugin)?,
        (None, None, Some(_), Some(_)) => {
            let told = json!({ "field": "page", "expected": ["plugins"] });
            return no("a plugin card opens the plugins page".into(), told);
        }
        (Some(_), None, None, None) => return no("a change needs a value".into(), json!({ "field": "value" })),
        _ => {
            let told = json!({ "field": "key", "expected": "key or page" });
            return no("settings.request takes a key and a value, or a page".into(), told);
        }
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

/// The refusal of a request, with what is wrong in it for whoever acts on that.
fn no<T>(why: String, told: Value) -> Result<T> {
    Err(Error::Because(why, told))
}

/// The setting that a request is about, which an app calls by another name when it is an experiment.
fn named(asked: &str) -> String {
    asked.strip_prefix("experiment.").map_or_else(|| asked.into(), in_one_word)
}

fn change(
    tx: &Tx,
    thread: ThreadId,
    asked: &str,
    wanted: Value,
    there: Option<&(Member, Stand)>,
) -> Result<SettingAsk> {
    let name = named(asked);
    let app = tx.app.apps.lock().last();
    let is_apps = |id: &&str| experiments::exists(id);
    let experiment = asked.strip_prefix("experiment.").filter(is_apps).map(String::from);
    let found = ASKABLE.iter().find(|(key, ..)| *key == name);
    let ([key, page, section], sensitive, wanted, previous, app) = match (found, experiment) {
        (Some(&(key, page, section, sensitive)), _) => {
            if let Some(why) = experiments::lacks(key) {
                return no(why, json!({ "field": "key", "key": key, "reason": "experiment-off" }));
            }
            // Another machine said so of itself.
            if key == BUILDS && there.is_none() && !builds::has_fleet() {
                let why = "this machine has no fleet, so it cannot run the builds of other machines";
                return no(why.into(), json!({ "field": "key", "key": key }));
            }
            let read = check::read(&Map::from_iter([(key.into(), wanted)]));
            let wanted = read.or_else(|wrong| {
                let form = FORMS.iter().find(|(name, ..)| *name == key);
                let form = form.map(|(_, like, rest)| format!("; it is written like {like}, where {rest}"));
                let message = wrong.message + &form.unwrap_or_default();
                no(message, json!({ "field": "value", "setting": wrong.field }))
            })?;
            let previous = match there {
                Some((_, stand)) => json!(stand.value),
                None => value(&values(&settings(tx)?)?, key),
            };
            ([key, page, section].map(String::from), sensitive, value(&values(&wanted)?, key), previous, None)
        }
        (None, Some(id)) => {
            if !wanted.is_boolean() {
                return no(
                    "an experiment is true or false".into(),
                    json!({ "field": "value", "expected": "true or false" }),
                );
            }
            let app = switched(&id, app)?;
            let previous = json!(app.has(&id));
            ([asked.into(), "experiments".into(), id], false, wanted, previous, Some(app.id.clone()))
        }
        (None, None) => {
            let own = askable().map(|(key, ..)| String::from(*key));
            let keys: Vec<_> = own.chain(experiments::switches().map(|id| format!("experiment.{id}"))).collect();
            let why = format!("{asked} is not a setting an agent may ask about; the keys are {}", keys.join(", "));
            return no(why, json!({ "field": "key", "expected": keys }));
        }
    };
    let machine = there.map(|(there, _)| there::machine(there));
    let place = on(machine.as_ref());
    if wanted == previous {
        return no(format!("{key} is already {previous}{place}"), json!({ "field": "value", "key": key }));
    }
    let is_same = |setting: &SettingAsk| match setting {
        SettingAsk::Change { key: open, machine: at, .. } => (*open == key || named(open) == key) && *at == machine,
        _ => false,
    };
    if asks::questions(tx, Some(thread))?.iter().filter_map(|open| open.setting.as_ref()).any(is_same) {
        let why = format!("a card asking about {key}{place} is already open in this thread");
        return no(why, json!({ "field": "key", "key": key }));
    }
    Ok(SettingAsk::Change { key, value: wanted, previous, page, section, sensitive, app, machine })
}

/// The app whose switch of an experiment is asked for, if this build has one.
fn switched(id: &str, app: Option<Arc<apps::App>>) -> Result<Arc<apps::App>> {
    let told = json!({ "field": "key", "key": format!("experiment.{id}") });
    match (experiments::has_no_switch(id), app) {
        (Some(why), _) => no(why, told),
        (None, Some(app)) => Ok(app),
        (None, None) => no("no Boite app has reported its experiments yet; ask the user to open the app".into(), told),
    }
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
        return no(format!("{page} is not a Settings page"), json!({ "field": "page", "expected": PAGES }));
    }
    let is_letter = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    if section.as_ref().is_some_and(|name| name.is_empty() || name.len() > 64 || !name.chars().all(is_letter)) {
        let told = json!({ "field": "section", "expected": "such as limits or provider-claude" });
        return no("section must be a card anchor of lowercase words joined by dashes".into(), told);
    }
    Ok(SettingAsk::Open { page, section, plugin: None })
}

/// The card of a plugin. An address that its page would refuse never comes on one.
fn preview(db: &Db, thread: ThreadId, InspectParams { url, at }: &InspectParams) -> Result<SettingAsk> {
    // Its parameters are those of the plugin in this call.
    let read = source::asked(url, at.as_deref()).or_else(|wrong| {
        let mut wrong = wrong.problem();
        if let Some(Value::String(field)) = wrong.data.as_mut().and_then(|data| data.get_mut("field")) {
            field.insert_str(0, "plugin.");
        }
        no(wrong.message, wrong.data.unwrap_or_default())
    })?;
    let is_same = |setting: &SettingAsk| match setting {
        SettingAsk::Open { plugin: Some(open), .. } => source::is_same(&open.url, &read.url),
        _ => false,
    };
    if asks::questions(db, Some(thread))?.iter().filter_map(|open| open.setting.as_ref()).any(is_same) {
        refuse!({ "field": "plugin.url", "url": read.url }, "a card about the plugin at {} is already open in this thread", read.url);
    }
    let page = read.has_path.then(|| url.trim().split(['?', '#']).next().unwrap_or_default().to_string());
    let plugin = PluginAsk { at: Some(read.at).filter(|at| at != "HEAD"), url: read.url, page };
    Ok(SettingAsk::Open { page: "plugins".into(), section: Some("plugins-add".into()), plugin: Some(plugin) })
}

/// The settings changed. Closes the cards about one that is not what it was.
pub fn changed(tx: &mut Tx) -> Result<()> {
    let values = values(&settings(tx)?)?;
    close(tx, |setting| {
        let SettingAsk::Change { key, machine: None, .. } = setting else { return None };
        let name = named(key);
        // A card stays right when the fleet went since.
        let is_one = ASKABLE.iter().any(|(key, ..)| *key == name) && experiments::runs(&name);
        is_one.then(|| value(&values, &name))
    })
}

/// What waits about a setting that this version no longer has asks for nothing any more: one that went, or one that the
/// choice of [how long conversations stay](storage) took the place of.
pub fn start(app: &'static App) -> Result<()> {
    app.write(|tx| {
        let is_gone = |key: &str| storage::OLDER.contains(&key) || RETIRED.contains(&key);
        let is_older = |card: &Question| {
            let about = card.setting.as_ref();
            about.is_some_and(|about| matches!(about, SettingAsk::Change { key, .. } if is_gone(key)))
        };
        let older = asks::questions(tx, None)?.into_iter().filter(is_older);
        older.map(|card| card.id).try_for_each(|id| asks::take_back(tx, id))
    })
}

/// Closes the cards about a setting that is not what it was. `now` is what it is, where that is known.
pub fn close(tx: &mut Tx, now: impl Fn(&SettingAsk) -> Option<Value>) -> Result<()> {
    for question in asks::questions(tx, None)? {
        let Some(setting @ SettingAsk::Change { value: wanted, previous, .. }) = &question.setting else { continue };
        if let Some(now) = now(setting).filter(|now| now != previous) {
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
        SettingAsk::Bot { bot, .. } if outcome == "applied" => mochis::approved(&bot.name, now),
        SettingAsk::Bot { bot, .. } => mochis::declined(&bot.name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_that_is_shown_is_one_that_is_taken() {
        for (key, like, _) in FORMS {
            assert!(ASKABLE.iter().any(|(name, ..)| *name == key), "{key}");
            let wanted = api::json::read::<Value>(like).unwrap();
            let read = check::read(&Map::from_iter([(key.into(), wanted)]));
            assert_eq!(read.err().map(|wrong| wrong.message), None, "{key}");
        }
    }
}
