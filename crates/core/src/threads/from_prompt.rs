//! `boite new`: a conversation out of a prompt and the name of a project. What was not chosen is as in the one before.

use super::{new::create as add, request::Request};
use crate::{
    error::{Error, Result, refuse},
    order,
    providers::{Provider, models::known},
    router::Ctx,
    store::{Db, View},
    turns, words,
};
use api::{
    TurnId,
    accounts::{Account, AccountStatus},
    projects::Project,
    threads::{CreateParams, FromPrompt, FromPromptParams, PermissionMode, Thread, TitleSource},
    turns::{StartParams, Turn},
};
use std::sync::Arc;

pub async fn create(ctx: Ctx, mut asked: FromPromptParams) -> Result<FromPrompt> {
    let app = ctx.app;
    let request = Request::new("prompt", &asked.client_request_id, &asked)?;
    // A client that lost its answer may ask again while the first is still being made.
    let _turn = app.creating.lock(request.id().into()).await;
    if let Some(turn) = app.read(|view| request.made(view))? {
        return app.read(|view| answer(view, turn));
    }
    // The title of a new conversation is a guess at its first words, unless it was given.
    let is_named = asked.title.is_some();
    let new = app.read(|view| {
        let project = project(view, &asked.project)?;
        let base = base(view, &asked, &project)?;
        choose(view, &mut asked, &project, base)
    })?;
    let mut made = None;
    add(ctx, new, None, |tx, thread_id| {
        if is_named {
            tx.edit(thread_id, |thread: &mut Thread| thread.title_source = TitleSource::User)?;
        }
        let first = StartParams {
            thread_id,
            prompt: asked.prompt,
            attachments: vec![],
            attachment_ids: vec![],
            preview_references: vec![],
            expected_selection_version: None,
            client_request_id: Some(asked.client_request_id),
        };
        let turn = turns::start(tx, first)?.id;
        made = Some(turn);
        request.remember(tx, turn)
    })
    .await?;
    let turn = made.ok_or_else(|| Error::missing("turn", "of this prompt"))?;
    app.read(|view| answer(view, turn))
}

fn answer(view: &View, turn: TurnId) -> Result<FromPrompt> {
    let turn = view.get::<Turn>(turn)?;
    let thread = view.get::<Thread>(turn.thread_id)?;
    let project = thread.project_id.map(|id| view.get::<Project>(id)).transpose()?;
    let project = project.map(|project| project.name).unwrap_or_default();
    Ok(FromPrompt { thread: super::one(view, thread.id)?, turn, project })
}

pub fn project(db: &Db, asked: &str) -> Result<Project> {
    let mut found =
        db.rows::<Project>("WHERE id = ?1 OR data ->> 'path' = ?1 OR data ->> 'name' = ?1 COLLATE NOCASE", [asked])?;
    match found.len() {
        0 => refuse!("There is no project {asked} in Boite. Add its folder first."),
        1 => Ok(found.remove(0)),
        _ => refuse!("Several projects are named {asked}. Give the folder of the one you mean."),
    }
}

/// The conversation whose choices are taken again: the one that was named, or the last of the project, or the last.
fn base(db: &Db, asked: &FromPromptParams, project: &Project) -> Result<Option<Thread>> {
    if let Some(source) = asked.source_thread_id {
        return db.get(source).map(Some);
    }
    let last = "WHERE id = (SELECT id FROM threads INDEXED BY threads_placed WHERE parent IS NULL
        ORDER BY project = ?1 DESC, updated DESC LIMIT 1)";
    Ok(db.rows::<Thread>(last, [project.id])?.pop())
}

fn choose(db: &View, asked: &mut FromPromptParams, project: &Project, base: Option<Thread>) -> Result<CreateParams> {
    let named = asked.model.take();
    let own = named.is_none();
    // `codex/gpt-6` names the agent too.
    let agent = |name: &String| name.split_once('/').and_then(|(id, _)| db.app.providers.get(id).ok());
    let agent = named.as_ref().and_then(agent);
    let model = match &agent {
        Some(agent) => named.map(|name| name[agent.id.len() + 1..].to_string()),
        None => named.or_else(|| base.as_ref()?.model.clone()),
    };
    if model.as_deref() == Some("") {
        refuse!({ "field": "model" }, "--model needs a model after the provider");
    }
    let agent = match (agent, &base) {
        (Some(agent), _) => Some(agent),
        (None, Some(base)) => Some(db.app.providers.get(&base.provider_id)?),
        (None, None) => None,
    };
    let account = account(db, agent.as_deref(), model.as_deref(), base.as_ref())?;
    let title = || words::start(asked.prompt.trim().lines().next().unwrap_or_default(), 80);
    Ok(CreateParams {
        project_id: project.id,
        provider_id: account.provider_id,
        account_id: account.id,
        title: Some(asked.title.take().unwrap_or_else(title)),
        cwd: None,
        worktree: asked.worktree.unwrap_or_default().then(Default::default),
        model,
        effort: asked.effort.take().or_else(|| base.as_ref().filter(|_| own)?.effort.clone()),
        speed: asked.speed.take(),
        permission_mode: Some(base.map_or(PermissionMode::Default, |base| base.permission_mode)),
        incognito: false,
        context: asked.context.take(),
        client_request_id: None,
        preparation_id: None,
        subscribe: false,
        first: None,
    })
}

/// The account of the conversation before, or else one that is signed in, of the agent or of one that has the model.
fn account(db: &View, agent: Option<&Provider>, model: Option<&str>, base: Option<&Thread>) -> Result<Account> {
    let ready = db.app.providers.available();
    let has = |provider: &Arc<Provider>, account: &Account| -> Result<bool> {
        let Some(model) = model else { return Ok(true) };
        Ok(known(db, provider, account.id)?.iter().any(|known| known.id == model))
    };
    let mut fit = vec![];
    for account in db.rows::<Account>("ORDER BY rowid", [])? {
        let is_fit = match agent {
            Some(agent) => account.provider_id == agent.id,
            None => match ready.iter().find(|provider| provider.id == account.provider_id) {
                Some(provider) => has(provider, &account)?,
                None => false,
            },
        };
        if is_fit && account.status != AccountStatus::Unauthenticated {
            fit.push(account);
        }
    }
    let rank = |account: &Account| {
        let is_base = base.is_some_and(|base| base.account_id == account.id);
        (!is_base, account.status != AccountStatus::Ok, account.isolation_dir.is_some())
    };
    order::by_key(&mut fit, rank);
    if fit.is_empty() {
        let what = match (agent, model) {
            (Some(agent), _) => format!(" for {}", agent.id),
            (None, Some(model)) => format!(" for model {model}"),
            (None, None) => String::new(),
        };
        refuse!("no usable account{what}; sign in to an installed agent in Accounts");
    }
    Ok(fit.remove(0))
}
