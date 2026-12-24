//! An agent makes a mochi. Nothing exists until the person agrees on a card, unless the settings let it.

use super::{
    Mochi, all,
    profile::{self, first_rights},
    words::text,
};
use crate::{
    asks::{self, Draw},
    error::{Error, Result, refuse},
    providers::models,
    router::Ctx,
    settings::settings,
    store::{Tx, View},
    team,
};
use api::{
    ThreadId,
    mochis::{Bearings, CardParams, CreateAnswer, CreateParams, Created, Draft, Selection, Standing},
    questions::{QuestionAnswer, QuestionOption},
    settings::{BotCreation, Requested, SettingAsk},
    threads::{PermissionMode, Thread},
};
use serde_json::{Value, json};

pub async fn create(ctx: Ctx, asked: CreateParams) -> Result<CreateAnswer> {
    let parent = ctx.app.read(|view| view.get::<Thread>(asked.thread_id))?;
    if parent.archived {
        refuse!("an archived thread cannot create a mochi");
    }
    if asked.projects.is_some_and(|projects| !projects.is_empty()) {
        refuse!(
            "projects: mochis are no longer entrusted projects; a personal mochi reaches every active project, drafts aside, so create it without projects"
        );
    }
    let permission_mode = PermissionMode::BypassPermissions;
    let named = |given: Option<String>| given.filter(|given| !given.trim().is_empty());
    let selection = match (named(asked.model), named(asked.effort)) {
        (None, None) => {
            let Thread { provider_id, account_id, model, .. } = parent;
            Selection { provider_id, account_id, model, effort: None, permission_mode }
        }
        (model, effort) => profile::on(team::choose_for(ctx.app, &parent, model, effort, None).await?, permission_mode),
    };
    let bot = Bearings {
        name: text("name", &asked.name, 100, true)?,
        domain: text("domain", &asked.domain.unwrap_or_default(), 500, false)?,
        instructions: text("instructions", &asked.instructions.unwrap_or_default(), 32_000, false)?,
        selection,
    };
    let model = ctx.app.read(|view| called(view, &bot.selection))?;
    ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        refuse_taken(tx, &bot.name)?;
        Ok(match settings(tx)?.agent_bot_creation {
            BotCreation::Free => CreateAnswer::Made(Box::new(make(tx, bot)?)),
            BotCreation::Ask => CreateAnswer::Asked(Box::new(propose(tx, asked.thread_id, bot, model)?)),
        })
    })
}

/// The name of its model, as far as its agent has listed one.
fn called(view: &View, Selection { provider_id, account_id, model, .. }: &Selection) -> Result<String> {
    let Some(id) = model else { return Ok(provider_id.clone()) };
    let Ok(provider) = view.app.providers.get(provider_id) else { return Ok(id.clone()) };
    let known = models::known(view, &provider, *account_id)?;
    Ok(known.into_iter().find(|one| one.id == *id).map_or_else(|| id.clone(), |one| one.name))
}

fn refuse_taken(tx: &Tx, name: &str) -> Result<()> {
    let is_it = |mochi: &Mochi| {
        let Draft { name: other, status, .. } = &mochi.profile.own;
        *status != Standing::Archived && other.to_lowercase() == name.to_lowercase()
    };
    if let Some(Mochi { profile, .. }) = all(tx)?.into_iter().find(is_it) {
        let (id, name) = (profile.id, json!(profile.own.name));
        refuse!(
            { "field": "name" },
            "a mochi named {name} already exists ({id}); boite settings mochi --mochi {name} reads its settings"
        );
    }
    Ok(())
}

fn propose(tx: &mut Tx, thread: ThreadId, bot: Bearings, model: String) -> Result<Requested> {
    let name = &bot.name;
    let open =
        "SELECT data ->> '$.setting.bot.name' FROM questions WHERE thread = ?1 AND data ->> '$.setting.kind' = 'bot'";
    let open: Vec<String> = tx.all(open, [thread], |row| row.get(0))?;
    if open.iter().any(|other| other.to_lowercase() == name.to_lowercase()) {
        refuse!({ "field": "name" }, "a card asking to create the mochi \"{name}\" is already open in this thread");
    }
    let refuse = QuestionOption { id: "refuse".into(), label: "Decline".into(), description: None };
    let text = format!("Create the mochi \"{name}\", which runs with full access to this machine");
    let setting = SettingAsk::Bot { bot: Box::new(bot), projects: vec![], model };
    let card = Draw { text, options: vec![refuse], setting: Some(setting.clone()), ..Draw::default() };
    Ok(Requested { question_id: asks::draw(tx, thread, card)?, setting })
}

pub fn approve(tx: &mut Tx, asked: CardParams) -> Result<Created> {
    let CardParams { thread_id, question_id, .. } = asked;
    let is_open = !tx.get::<Thread>(thread_id)?.archived;
    let asked = if is_open { asks::asked(tx, thread_id, question_id)? } else { None };
    let Some(SettingAsk::Bot { bot, .. }) = asked else {
        let gone = format!("agents.create.approve: {question_id} is no open mochi card of thread {thread_id}");
        return Err(Error::Gone(gone, json!({ "field": "questionId" })));
    };
    // Somebody may have taken it since the card was drawn.
    refuse_taken(tx, &bot.name)?;
    let made = make(tx, *bot)?;
    let value = Some(json!({ "agentId": made.agent.id, "threadId": made.thread_id }));
    let applied = QuestionAnswer { option_ids: vec!["applied".into()], value, ..QuestionAnswer::default() };
    asks::answer_alone(tx, question_id, applied)?;
    Ok(made)
}

fn make(tx: &mut Tx, bot: Bearings) -> Result<Created> {
    let Bearings { name, domain, instructions, selection } = bot;
    let draft = Draft {
        name,
        domain,
        instructions,
        avatar: String::new(),
        selection,
        status: Standing::Active,
        pinned: None,
        notify: None,
        watch_minutes: None,
        rights: Some(first_rights()),
    };
    let Mochi { profile, session, .. } = profile::born(tx, draft, None)?;
    Ok(Created { agent: profile, thread_id: Some(session.thread_id) })
}

/// What the agent that proposed one reads once it was made.
pub fn approved(name: &str, made: &Value) -> String {
    let id = |of: &str| made[of].as_str().unwrap_or("id unknown");
    let (id, thread) = (id("agentId"), id("threadId"));
    format!(
        "approved: the mochi \"{name}\" exists ({id}); its conversation is {thread}, and boite send {thread} <text> writes to it"
    )
}

/// The same when the person does not want it.
pub fn declined(name: &str) -> String {
    format!("declined: the user did not create the mochi \"{name}\"; nothing was created")
}
