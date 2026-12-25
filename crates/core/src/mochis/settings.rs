//! What an agent may read of the settings of a mochi, and the card on which it asks a person to change one.
//!
//! The card is like those about [the settings of Boite](crate::settings): it changes nothing by itself, and closes once
//! what it is about is not what it was when the agent asked, wherever the person changed it. A value is tried on the
//! mochi before its card is drawn, so that nobody is asked for what cannot be.

use super::{
    Mochi, all, allowed, alone, builtin, of_thread, pass, pictures, profile, route_named, routines, schedule,
    words::{start, text},
};
use crate::{
    App, asks,
    asks::Draw,
    error::{Error, Result, refuse},
    router::Ctx,
    store::{Db, Tx},
    team,
};
use api::{
    MochiId, ThreadId,
    designs::Number,
    mochi_settings::{ApplyParams, Ask, Key, ReadParams, Reading, RequestParams, Requested, Setting},
    mochis::{Choice, Config, Draft, Notify, Profile, Selection, Standing},
    questions::{QuestionAnswer, QuestionOption},
    team::ModelChoice,
    threads::Thread,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// A mochi, and when its morning brief comes, which one of its routines says.
#[derive(Clone)]
struct State {
    mochi: Mochi,
    morning: Option<String>,
}

/// The mochi that an agent names, or its own: the one whose conversation this is, or that it works for.
pub fn meant(db: &Db, thread: ThreadId, named: Option<&str>) -> Result<Mochi> {
    let mut live = all(db)?;
    live.retain(|mochi| mochi.profile.own.status != Standing::Archived);
    let names = |none: &str| {
        let names: Vec<_> = live.iter().map(Mochi::name).collect();
        if names.is_empty() { none.to_string() } else { names.join(", ") }
    };
    let Some(wanted) = named.map(str::trim).filter(|name| !name.is_empty()) else {
        let root = db.get::<Thread>(thread)?.parent_thread_id.unwrap_or(thread);
        let Some(own) = of_thread(db, pass::reader(db, root)?)? else {
            let names = names("there are no mochis yet");
            refuse!("agent: this thread is no mochi's conversation; name one: {names}");
        };
        return Ok(own);
    };
    if let Some(mochi) = live.iter().find(|mochi| mochi.profile.id.to_string() == wanted) {
        return Ok(mochi.clone());
    }
    let is_named = |mochi: &&Mochi| mochi.name().to_lowercase() == wanted.to_lowercase();
    match live.iter().filter(is_named).collect::<Vec<_>>()[..] {
        [mochi] => Ok(mochi.clone()),
        [] => refuse!("agent: no mochi {wanted:?}; the mochis are {}", names("none yet")),
        ref several => {
            let ids: Vec<_> = several.iter().map(|mochi| mochi.profile.id.to_string()).collect();
            refuse!("agent: {} mochis are named {wanted:?}; name it by id: {}", ids.len(), ids.join(", "))
        }
    }
}

pub async fn read(ctx: Ctx, asked: ReadParams) -> Result<Reading> {
    let (state, thread) = ctx.app.read(|view| {
        let state = State::of(view, meant(view, asked.thread_id, asked.agent.as_deref())?)?;
        let thread = view.get::<Thread>(state.mochi.thread())?;
        Ok((state, thread))
    })?;
    let models = team::known(ctx.app, &thread, |known| !known.choices.is_empty()).await?;
    let (levels, is_granted) =
        ctx.app.read(|view| Ok((team::levels(view, &thread)?, allowed::granted(view, state.mochi.profile.id)?)))?;
    let choice = |id: &str, label: &str| Choice { id: id.into(), label: label.into() };
    let choices = |key| match key {
        Key::Status => Some(["active", "paused", "archived"].map(|status| choice(status, status)).into()),
        Key::Model => {
            // Those of its own agent come first, the older ones too: it may run on one.
            let is_own = |it: &&ModelChoice| it.provider_id == thread.provider_id;
            let others = models.choices.iter().filter(|it| !is_own(it));
            let all = models.all().filter(is_own).chain(others).filter(|it| is_granted(it.account_id));
            Some(all.map(|it| choice(&format!("{}/{}", it.provider_id, it.model), &it.name)).collect())
        }
        Key::Effort => Some(levels.iter().map(|level| choice(&level.id, &level.label)).collect())
            .filter(|all: &Vec<_>| !all.is_empty()),
        _ => None,
    };
    let settings = Key::ALL.map(|key| Setting { key, value: state.value(key), choices: choices(key) }).into();
    let Mochi { profile, .. } = state.mochi;
    Ok(Reading { agent_id: profile.id, agent_name: profile.own.name, settings })
}

impl State {
    fn of(db: &Db, mochi: Mochi) -> Result<Self> {
        let morning = routines::brief_at(db, mochi.profile.id)?;
        Ok(Self { mochi, morning })
    }

    fn value(&self, key: Key) -> Value {
        let (own, config) = (&self.mochi.profile.own, self.mochi.config());
        match key {
            Key::Name => json!(own.name),
            Key::Domain => json!(own.domain),
            Key::Instructions => json!(own.instructions),
            Key::Avatar => json!(own.avatar),
            Key::Status => json!(own.status),
            Key::Model => json!(own.selection.model.as_ref().map(|_| named(&own.selection))),
            Key::Effort => json!(own.selection.effort),
            Key::AutoMemory => json!(config.auto_memory != Some(false)),
            Key::NightlyTidy => json!(config.nightly_tidy != Some(false)),
            Key::AddProjects => json!(config.add_projects == Some(true)),
            Key::Subagents => json!(config.subagents.enabled),
            Key::DailyBudget => json!(config.daily_budget_usd.map(Number)),
            Key::Notify => json!(own.notify.unwrap_or(Notify::WhenNeeded)),
            Key::Watch => json!(own.watch_minutes),
            Key::MorningBrief => json!(self.morning),
            Key::Alone => json!(own.rights.clone().unwrap_or_default().alone),
            Key::Projects | Key::EventWakes => Value::Null,
        }
    }

    /// The same with another value for one of them, if a person could give it. `route` is what it would run on.
    fn with(mut self, tx: &Tx, key: Key, wanted: Value, route: Option<Selection>) -> Result<Self> {
        let (own, config) = (self.mochi.profile.own.clone(), self.mochi.config());
        let own = match key {
            Key::Name => Draft { name: self.free_name(tx, read_as(key, wanted)?)?, ..own },
            Key::Domain => Draft { domain: read_as(key, wanted)?, ..own },
            Key::Instructions => Draft { instructions: read_as(key, wanted)?, ..own },
            Key::Avatar => Draft { avatar: pictures::checked(tx.app, &read_as::<String>(key, wanted)?, &own)?, ..own },
            Key::Status => Draft { status: read_as(key, wanted)?, ..own },
            Key::Notify => Draft { notify: read_as(key, wanted)?, ..own },
            Key::Watch => Draft { watch_minutes: within(key, wanted, profile::is_watch)?, ..own },
            Key::Alone => alone::with(own, &read_as::<String>(key, wanted)?)?,
            Key::Model => return self.on(tx, route.unwrap_or(own.selection)),
            Key::Effort => Draft { selection: route.unwrap_or(own.selection.clone()), ..own },
            Key::MorningBrief => {
                self.morning = brief_time(&wanted)?;
                return Ok(self);
            }
            Key::AutoMemory => return self.set(tx, Config { auto_memory: read_as(key, wanted)?, ..config }),
            Key::NightlyTidy => return self.set(tx, Config { nightly_tidy: read_as(key, wanted)?, ..config }),
            Key::Projects | Key::EventWakes => refuse!("{}", key.retired().unwrap_or_default()),
            Key::AddProjects if self.mochi.profile.builtin.is_some() => {
                refuse!("addProjects: a built-in mochi adds no projects")
            }
            Key::AddProjects => return self.set(tx, Config { add_projects: read_as(key, wanted)?, ..config }),
            Key::DailyBudget => {
                return self.set(tx, Config { daily_budget_usd: within(key, wanted, profile::is_budget)?, ..config });
            }
            Key::Subagents => {
                let subagents = api::team::Config { enabled: read_as(key, wanted)?, ..config.subagents.clone() };
                return self.set(tx, Config { subagents, ..config });
            }
        };
        builtin::refuse_words(&self.mochi, &own)?;
        self.mochi.profile.own = profile::checked(tx, own, Some(&self.mochi))?;
        Ok(self)
    }

    fn set(mut self, tx: &Tx, config: Config) -> Result<Self> {
        let config = profile::checked_config(tx, &self.mochi, config)?;
        self.mochi.profile.own.selection = config.default_route.clone();
        self.mochi.config = Some(config);
        Ok(self)
    }

    /// On another model. That its person applies the card is that they allow it.
    fn on(mut self, tx: &Tx, route: Selection) -> Result<Self> {
        let name = named(&route);
        if !allowed::is_granted(tx, self.mochi.profile.id, route.account_id)? {
            refuse!("model: {name} runs on an account the owner has not granted {}", self.mochi.name());
        }
        let Some(mut config) = self.mochi.config.clone() else {
            let own = Draft { selection: route, ..self.mochi.profile.own.clone() };
            self.mochi.profile.own = profile::checked(tx, own, Some(&self.mochi))?;
            return Ok(self);
        };
        if !allowed::allows(tx, &self.mochi, &config, &route)? {
            let is_free = |id: &String| config.allowed_routes.iter().all(|known| known.id != *id);
            let ids = std::iter::once(name.clone()).chain((2..).map(|n| format!("{name}-{n}")));
            let id = ids.into_iter().find(is_free).unwrap_or_default();
            config.allowed_routes.push(route_named(&id, route.model.as_deref().unwrap_or(&name), &route));
        }
        config.default_route = route;
        self.set(tx, config)
    }

    fn free_name(&self, db: &Db, name: String) -> Result<String> {
        let name = name.trim();
        for other in all(db)?.iter().map(|other| &other.profile) {
            let is_other = other.id != self.mochi.profile.id && other.own.status != Standing::Archived;
            if is_other && other.own.name.to_lowercase() == name.to_lowercase() {
                refuse!("name: another mochi is named {:?} ({})", other.own.name, other.id);
            }
        }
        Ok(name.into())
    }
}

/// A model with the agent that runs it.
fn named(route: &Selection) -> String {
    format!("{}/{}", route.provider_id, route.model.as_deref().unwrap_or_default())
}

fn word(key: Key) -> String {
    json!(key).as_str().unwrap_or_default().into()
}

fn read_as<T: DeserializeOwned>(key: Key, wanted: Value) -> Result<T> {
    serde_json::from_value(wanted).map_err(|_| unfit(key))
}

/// A number that a person could give, or null. The refusal names the setting that was asked for, which the check of the
/// whole mochi calls otherwise.
fn within<T: DeserializeOwned + Copy>(key: Key, wanted: Value, is_fit: fn(T) -> bool) -> Result<Option<T>> {
    let wanted = read_as::<Option<T>>(key, wanted)?;
    if wanted.is_none_or(is_fit) { Ok(wanted) } else { Err(unfit(key)) }
}

fn unfit(key: Key) -> Error {
    let expected = match key {
        Key::AutoMemory | Key::NightlyTidy | Key::AddProjects | Key::Subagents => "true or false",
        Key::Status => "active, paused, archived",
        Key::Notify => "when-needed, each-step, morning-only",
        Key::Effort => "a reasoning level or null",
        Key::Model => "a model id",
        Key::Avatar => pictures::EXPECTED,
        Key::DailyBudget => "dollars a day from 0.01 to 10000, or null for no cap",
        Key::Watch => {
            "minutes from 5 to 1440 between two runs of its watching routines, or null to let each keep its own"
        }
        Key::Name | Key::Domain | Key::Instructions | Key::Alone => "a text",
        Key::MorningBrief | Key::Projects | Key::EventWakes => "another value",
    };
    Error::Invalid(format!("{}: expected {expected}", word(key)))
}

fn brief_time(wanted: &Value) -> Result<Option<String>> {
    let time = match wanted {
        Value::Null | Value::Bool(false) => return Ok(None),
        wanted => wanted.as_str().unwrap_or_default().trim(),
    };
    let padded = format!("{time:0>5}");
    match time {
        "off" => Ok(None),
        _ if schedule::is_time(&padded) => Ok(Some(padded)),
        _ => refuse!("morningBrief: expected the local time it runs at, as HH:mm (09:00), or off"),
    }
}

/// What it would run on, for the two settings that say it: the agents know what they have.
async fn route(app: &'static App, mochi: &Mochi, key: Key, wanted: &Value) -> Result<Option<Selection>> {
    if key != Key::Model && key != Key::Effort {
        return Ok(None);
    }
    let own = mochi.profile.own.selection.clone();
    let wanted = read_as::<Option<String>>(key, wanted.clone())?.unwrap_or_default().trim().to_string();
    let (model, effort) = match (key, wanted.is_empty()) {
        (Key::Model, true) => refuse!("model: expected a model id"),
        (Key::Model, false) => (Some(wanted), None),
        (_, true) => return Ok(Some(Selection { effort: None, ..own })),
        (_, false) => (None, Some(wanted)),
    };
    let thread = app.read(|view| view.get::<Thread>(mochi.thread()))?;
    let chosen = team::choose_for(app, &thread, model.clone(), effort, None).await?;
    let effort = match own.effort {
        // A level that the other model does not have is left: it thinks as hard as it does by itself.
        Some(level) if key == Key::Model => {
            team::choose_for(app, &thread, model, Some(level), None).await.ok().and_then(|kept| kept.effort)
        }
        None if key == Key::Model => None,
        _ => chosen.effort.clone(),
    };
    Ok(Some(Selection { effort, ..profile::on(chosen, own.permission_mode) }))
}

pub async fn request(ctx: Ctx, asked: RequestParams) -> Result<Requested> {
    let ReadParams { thread_id, agent } = asked.about.clone();
    let mochi = ctx.app.read(|view| meant(view, thread_id, agent.as_deref()))?;
    let route = route(ctx.app, &mochi, asked.key, &asked.value).await?;
    ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| propose(tx, asked, mochi.profile.id, route))
}

fn propose(tx: &mut Tx, asked: RequestParams, id: MochiId, route: Option<Selection>) -> Result<Requested> {
    let RequestParams { about: ReadParams { thread_id, .. }, key, value, reason } = asked;
    let reason = text("reason", &reason, 500, true)?;
    let before = State::of(tx, tx.get(id)?)?;
    let (name, word) = (before.mochi.name().to_string(), word(key));
    if key == Key::Alone {
        alone::propose(tx, thread_id, &before.mochi, value.as_str().unwrap_or_default())?;
    }
    let previous = before.value(key);
    let value = before.with(tx, key, value, route)?.value(key);
    if value == previous {
        refuse!("{name}'s {word} is already {}", capped(previous.to_string()));
    }
    let is_same = |ask: &Ask| ask.agent_id == id && ask.key == key;
    if asks::questions(tx, Some(thread_id))?.iter().filter_map(|open| open.agent_setting.as_ref()).any(is_same) {
        refuse!({ "field": "key" }, "a card asking about {name}'s {word} is already open in this thread");
    }
    let model_refs = (key == Key::Model).then_some(true);
    let setting = Ask { agent_id: id, agent_name: name, key, value, previous, model_refs };
    // That it was applied is for the core to say.
    let refuse = QuestionOption { id: "refuse".into(), label: "Refuse".into(), description: None };
    let card = Draw { text: reason, options: vec![refuse], agent_setting: Some(setting.clone()), ..Draw::default() };
    Ok(Requested { question_id: asks::draw(tx, thread_id, card)?, setting })
}

/// What a card proposes, or what its person made of it. Its mochi changes, which closes the card.
pub async fn apply(ctx: Ctx, asked: ApplyParams) -> Result<Profile> {
    let (ask, mochi) = ctx.app.read(|view| {
        let ask = asked_on(view, &asked)?;
        let mochi = view.get::<Mochi>(ask.agent_id)?;
        Ok((ask, mochi))
    })?;
    if let Some(why) = ask.key.retired() {
        ctx.app.write(|tx| asks::take_back(tx, asked.question_id))?;
        refuse!("{why}");
    }
    // A card about what it does alone holds the whole list, and proposes its last line.
    let proposed = match (ask.key, &ask.value) {
        (Key::Alone, Value::Array(lines)) => lines.last().cloned().unwrap_or_default(),
        (_, value) => value.clone(),
    };
    let value = asked.value.clone().unwrap_or(proposed);
    let route = route(ctx.app, &mochi, ask.key, &value).await?;
    ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        let Ask { agent_id, key, .. } = asked_on(tx, &asked)?;
        let before = tx.get::<Mochi>(agent_id)?;
        let State { mochi, morning } = State::of(tx, before.clone())?.with(tx, key, value, route)?;
        if key == Key::MorningBrief {
            routines::move_brief(tx, agent_id, morning.as_deref())?;
            return Ok(before.profile);
        }
        profile::rewrite(tx, before, mochi.profile.own, mochi.config)
    })
}

fn asked_on(db: &Db, asked: &ApplyParams) -> Result<Ask> {
    let open = asks::questions(db, Some(asked.thread_id))?;
    let card = open.into_iter().find(|question| question.id == asked.question_id);
    match card.and_then(|question| question.agent_setting) {
        Some(ask) => Ok(ask),
        None => {
            let why = format!("{} is no open agent setting card of thread {}", asked.question_id, asked.thread_id);
            Err(Error::Gone(why, json!({ "field": "questionId" })))
        }
    }
}

/// Something of a mochi changed: the cards about what is not what it was close.
pub fn changed(tx: &mut Tx, id: MochiId) -> Result<()> {
    let now = State::of(tx, tx.get(id)?)?;
    let is_away = now.mochi.profile.own.status == Standing::Archived;
    for question in asks::questions(tx, None)? {
        let Some(ask) = question.agent_setting.filter(|ask| ask.agent_id == id) else { continue };
        let value = now.value(ask.key);
        if is_away && ask.value != "archived" {
            asks::take_back(tx, question.id)?;
        } else if ask.key.retired().is_none() && value != ask.previous {
            let outcome = if value == ask.value { "applied" } else { "changed" };
            let answer =
                QuestionAnswer { option_ids: vec![outcome.into()], value: Some(value), ..QuestionAnswer::default() };
            asks::answer_alone(tx, question.id, answer)?;
        }
    }
    Ok(())
}

/// How a card went, for its agent.
pub fn outcome(tx: &mut Tx, thread: ThreadId, ask: &Ask, answer: &QuestionAnswer) -> Result<String> {
    let what = format!("{}'s {}", ask.agent_name, word(ask.key));
    let is_many = ask.key == Key::Instructions;
    let shown = |value: &Value| capped(value.to_string());
    let now = shown(answer.value.as_ref().unwrap_or(&Value::Null));
    match answer.option_ids.first().map(String::as_str) {
        Some("applied") => Ok(format!("applied: {what} {} now {now}", if is_many { "are" } else { "is" })),
        Some("changed") => Ok(format!("changed: the user set {what} to {now}, not {}", shown(&ask.value))),
        _ => {
            if let (Key::Alone, Some(line)) = (ask.key, ask.value.as_array().and_then(|lines| lines.last())) {
                alone::refused(tx, thread, line.as_str().unwrap_or_default())?;
            }
            let stay = if is_many { "stay" } else { "stays" };
            Ok(format!("refused: {what} {stay} {}", shown(&ask.previous)))
        }
    }
}

/// The instructions of a mochi may be long, and its agent knows what it asked.
fn capped(value: String) -> String {
    const MOST: usize = 200;
    let long = value.chars().count();
    if long <= MOST { value } else { format!("{}... ({long} characters)", start(&value, MOST)) }
}
