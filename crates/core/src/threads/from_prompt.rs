//! `boite new`: a conversation out of a prompt and the name of a project.

use super::{UNTITLED, new::add, request::Request};
use crate::{
    error::{Result, refuse},
    projects,
    store::{Db, Tx},
    titles::from_prompt,
    turns,
};
use api::{
    accounts::Account,
    projects::Project,
    threads::{CreateParams, FromPrompt, FromPromptParams, Thread},
    turns::StartParams,
};

pub fn create(tx: &mut Tx, asked: FromPromptParams) -> Result<FromPrompt> {
    let project = project(tx, &asked.project)?;
    let request = Request::new("prompt", &asked.client_request_id, &asked)?;
    if let Some(turn) = request.made(tx)? {
        let turn = tx.get::<api::turns::Turn>(turn)?;
        let thread = super::row(tx, &tx.get(turn.thread_id)?)?;
        return Ok(FromPrompt { thread, turn, project: project.name });
    }
    let base = base(tx, &asked, &project)?;
    let account = match &base {
        Some(base) => tx.get(base.account_id)?,
        None => ready_account(tx)?,
    };
    let own = asked.model.is_none();
    let new = CreateParams {
        project_id: project.id,
        provider_id: account.provider_id,
        account_id: account.id,
        title: asked.title.or_else(|| from_prompt(&asked.prompt)),
        cwd: None,
        model: asked.model.or_else(|| base.as_ref()?.model.clone()),
        effort: asked.effort.or_else(|| base.as_ref().filter(|_| own)?.effort.clone()),
        speed: asked.speed,
        permission_mode: base.map(|base| base.permission_mode),
        worktree: None,
        client_request_id: None,
        incognito: false,
        context: None,
        subscribe: false,
    };
    let title = new.title.as_deref().unwrap_or(UNTITLED);
    let cwd = projects::folder_of(&project, title)?;
    let thread = add(tx, new, cwd, None)?;
    let turn = turns::start(
        tx,
        StartParams {
            thread_id: thread.read()?.id,
            prompt: asked.prompt,
            attachments: vec![],
            attachment_ids: vec![],
            expected_selection_version: None,
            client_request_id: Some(asked.client_request_id.clone()),
        },
    )?;
    request.remember(tx, turn.id)?;
    let thread = super::row(tx, &tx.get(turn.thread_id)?)?;
    Ok(FromPrompt { thread, turn, project: project.name })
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
    let last = "WHERE parent IS NULL ORDER BY project = ?1 DESC, updated DESC LIMIT 1";
    Ok(db.rows::<Thread>(last, [project.id])?.pop())
}

fn ready_account(tx: &Tx) -> Result<Account> {
    let ready =
        |account: &Account| tx.app.providers.available().iter().any(|provider| provider.id == account.provider_id);
    match tx.rows::<Account>("ORDER BY rowid", [])?.into_iter().find(ready) {
        Some(account) => Ok(account),
        None => refuse!("No agent is ready on this machine. Install one, then sign in to it in Accounts."),
    }
}
