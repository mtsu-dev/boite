//! The card by which an agent proposes a mochi. Nothing exists until the person agrees.

use super::{
    Mochi,
    profile::{self, first_rights, text},
};
use crate::{
    asks::{self, Draw},
    error::{Error, Result, refuse},
    router::Ctx,
    store::{Row, Tx, View},
    team, turns,
};
use api::{
    ProjectId, ThreadId,
    mochis::{AskedCreation, Bearings, CardParams, CreateParams, Created, Draft, ProjectOf, Selection, Standing},
    projects::{Project, ProjectKind},
    questions::QuestionOption,
    settings::SettingAsk,
    threads::{PermissionMode, Thread},
    turns::Operation,
};

pub async fn create(ctx: Ctx, asked: CreateParams) -> Result<AskedCreation> {
    let parent = ctx.app.read(|view| view.get::<Thread>(asked.thread_id))?;
    if parent.archived {
        refuse!("an archived thread cannot create a mochi");
    }
    let mut selection = Selection {
        provider_id: parent.provider_id.clone(),
        account_id: parent.account_id,
        model: parent.model.clone(),
        effort: None,
        permission_mode: PermissionMode::BypassPermissions,
    };
    let named = |given: &Option<String>| given.clone().filter(|given| !given.trim().is_empty());
    let (model, effort) = (named(&asked.model), named(&asked.effort));
    if model.is_some() || effort.is_some() {
        let chosen = team::choose_for(ctx.app, &parent, model, effort, None).await?;
        selection = Selection {
            provider_id: chosen.provider_id,
            account_id: chosen.account_id,
            model: chosen.model,
            effort: chosen.effort,
            ..selection
        };
    }
    let projects = ctx.app.read(|view| projects(view, asked.projects.as_deref().unwrap_or_default()))?;
    let bot = Bearings {
        name: text("name", &asked.name, 100, true)?,
        domain: text("domain", &asked.domain.unwrap_or_default(), 500, false)?,
        instructions: text("instructions", &asked.instructions.unwrap_or_default(), 32_000, false)?,
        project_ids: projects.iter().map(|project| project.id).collect(),
        selection,
    };
    let model = bot.selection.model.clone().unwrap_or_else(|| bot.selection.provider_id.clone());
    let projects = projects.into_iter().map(|project| project.name).collect();
    ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| propose(tx, asked.thread_id, bot, projects, model))
}

/// Projects by their id or their name.
fn projects(view: &View, asked: &[String]) -> Result<Vec<Project>> {
    let all = view.rows::<Project>("ORDER BY rowid", [])?;
    let is_open = |project: &&Project| project.archived != Some(true) && project.kind != Some(ProjectKind::Drafts);
    let mut found: Vec<Project> = vec![];
    for asked in asked.iter().map(|asked| asked.trim()) {
        let id = asked.parse::<ProjectId>().ok();
        let is_it = |project: &&Project| Some(project.id) == id || project.name.eq_ignore_ascii_case(asked);
        let Some(project) = all.iter().filter(is_open).find(is_it) else {
            return Err(Error::missing(<Project as Row>::NAME, asked));
        };
        if found.iter().all(|other| other.id != project.id) {
            found.push(project.clone());
        }
    }
    Ok(found)
}

fn propose(
    tx: &mut Tx,
    thread: ThreadId,
    bot: Bearings,
    projects: Vec<String>,
    model: String,
) -> Result<AskedCreation> {
    let name = &bot.name;
    let open = "SELECT 1 FROM questions WHERE thread = ?1 AND data ->> '$.setting.bot.name' = ?2";
    if tx.one::<i64>(open, (thread, name))?.is_some() {
        refuse!("a card asking to create the mochi \"{name}\" is already open in this thread");
    }
    let refuse = QuestionOption { id: "refuse".into(), label: "Decline".into(), description: None };
    let text = format!("Create the mochi \"{name}\", which runs with full access to this machine");
    let setting = SettingAsk::Bot { bot: Box::new(bot), projects, model };
    let card = Draw { text, options: vec![refuse], setting: Some(setting.clone()), ..Draw::default() };
    Ok(AskedCreation { question_id: asks::draw(tx, thread, card)?, setting })
}

pub fn approve(tx: &mut Tx, asked: CardParams) -> Result<Created> {
    let Some(SettingAsk::Bot { bot, .. }) = asks::agreed(tx, asked.thread_id, asked.question_id)? else {
        refuse!("This card creates no mochi.");
    };
    let Bearings { name, domain, instructions, selection, project_ids } = *bot;
    let draft = Draft {
        name,
        domain,
        instructions,
        avatar: String::new(),
        selection,
        status: Standing::Active,
        project_ids: Some(project_ids.into_iter().map(ProjectOf::Here).collect()),
        pinned: None,
        notify: None,
        watch_minutes: None,
        rights: Some(first_rights()),
    };
    let Mochi { profile, session, .. } = profile::born(tx, draft)?;
    let (id, name, thread) = (profile.id, &profile.own.name, session.thread_id);
    let told = format!(
        "approved: the mochi \"{name}\" exists ({id}); its conversation is {thread}, and boite send {thread} <text> writes to it"
    );
    turns::go_on(tx, asked.thread_id, Operation::Event, told, "Mochi created")?;
    Ok(Created { agent: profile, thread_id: Some(thread) })
}

/// What the agent that proposed one reads when the person does not want it.
pub fn declined(name: &str) -> String {
    format!("declined: the user did not create the mochi \"{name}\"; nothing was created")
}
