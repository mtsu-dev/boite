//! A mochi that an agent makes for its person: at once where that is allowed, or by a card. Nothing exists then until
//! the person agrees.

use super::{
    Mochi, all,
    profile::{self, first_rights},
    words::text,
};
use crate::{
    asks::{self, Draw},
    error::{Result, refuse},
    router::Ctx,
    settings::settings,
    store::{Db, Tx},
    team, turns,
};
use api::{
    ThreadId,
    mochis::{Bearings, CardParams, CreateParams, Created, Draft, Selection, Standing, Wanted},
    questions::QuestionOption,
    settings::{BotCreation, Requested, SettingAsk},
    threads::{PermissionMode, Thread},
    turns::Operation,
};

pub async fn create(ctx: Ctx, asked: CreateParams) -> Result<Wanted> {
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
    let model = bot.selection.model.clone().unwrap_or_else(|| bot.selection.provider_id.clone());
    ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        refuse_taken(tx, &bot.name)?;
        if settings(tx)?.agent_bot_creation == BotCreation::Free {
            return Ok(Wanted::Made(Box::new(make(tx, bot)?)));
        }
        propose(tx, asked.thread_id, bot, model).map(Box::new).map(Wanted::Asked)
    })
}

fn refuse_taken(db: &Db, name: &str) -> Result<()> {
    let is_so = |mochi: &Mochi| {
        let own = &mochi.profile.own;
        own.status != Standing::Archived && own.name.to_lowercase() == name.to_lowercase()
    };
    let Some(Mochi { profile, .. }) = all(db)?.into_iter().find(is_so) else { return Ok(()) };
    let name = &profile.own.name;
    refuse!(
        { "field": "name" },
        "a mochi named {name:?} already exists ({}); boite settings mochi --mochi {name:?} reads its settings",
        profile.id
    )
}

fn propose(tx: &mut Tx, thread: ThreadId, bot: Bearings, model: String) -> Result<Requested> {
    let name = &bot.name;
    let open = "SELECT 1 FROM questions WHERE thread = ?1 AND lower(data ->> '$.setting.bot.name') = ?2";
    if tx.one::<i64>(open, (thread, name.to_lowercase()))?.is_some() {
        refuse!({ "field": "name" }, "a card asking to create the mochi \"{name}\" is already open in this thread");
    }
    let refuse = QuestionOption { id: "refuse".into(), label: "Decline".into(), description: None };
    let text = format!("Create the mochi \"{name}\", which runs with full access to this machine");
    let setting = SettingAsk::Bot { bot: Box::new(bot), projects: vec![], model };
    let card = Draw { text, options: vec![refuse], setting: Some(setting.clone()), ..Draw::default() };
    Ok(Requested { question_id: asks::draw(tx, thread, card)?, setting })
}

pub fn approve(tx: &mut Tx, asked: CardParams) -> Result<Created> {
    let Some(SettingAsk::Bot { bot, .. }) = asks::agreed(tx, asked.thread_id, asked.question_id)? else {
        refuse!("This card creates no mochi.");
    };
    refuse_taken(tx, &bot.name)?;
    let created = make(tx, *bot)?;
    let (id, name, Some(thread)) = (created.agent.id, &created.agent.own.name, created.thread_id) else {
        return Ok(created);
    };
    let told = format!(
        "approved: the mochi \"{name}\" exists ({id}); its conversation is {thread}, and boite send {thread} <text> writes to it"
    );
    turns::go_on(tx, asked.thread_id, Operation::Event, told, "Mochi created")?;
    Ok(created)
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

/// What the agent that proposed one reads when the person does not want it.
pub fn declined(name: &str) -> String {
    format!("declined: the user did not create the mochi \"{name}\"; nothing was created")
}
