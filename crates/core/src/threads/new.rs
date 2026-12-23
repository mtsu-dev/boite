//! A conversation that begins: where it works, who answers in it, and what it has before anybody chose.

use super::{UNTITLED, one, request::Request, row, selection};
use crate::{
    App, context,
    error::{Error, Result},
    incognito, plugins, projects,
    providers::Provider,
    router::Ctx,
    store::{Db, Tx, View},
    talk,
    telemetry::Fact,
    worktrees::{self, Made, New},
};
use api::{
    Audience::Watchers,
    Json, ThreadId, Time,
    accounts::Account,
    agent::Pick,
    projects::{Project, ProjectKind},
    threads::{CreateParams, Created, PermissionMode, Thread, ThreadStatus, TitleSource},
};
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// Makes a conversation, and does `then` with it in the same change. One that goes on on the model of another, `like`,
/// may do so once nobody lists that model any more.
pub async fn create(
    ctx: Ctx,
    asked: CreateParams,
    like: Option<&Thread>,
    then: impl FnOnce(&mut Tx, ThreadId) -> Result<()>,
) -> Result<Json<Thread>> {
    let request = request(&asked)?;
    // The same may come again while a worktree is made for the first.
    let _turn = match &request {
        Some(request) => Some(ctx.app.creating.lock(request.id().into()).await),
        None => None,
    };
    if let Some(request) = &request
        && let Some(made) =
            ctx.app.read(|view| request.made::<ThreadId>(view)?.map(|id| again(view, id)).transpose())?
    {
        return Ok(made);
    }
    let own = || ctx.app.providers.get(&asked.provider_id).ok()?.default_model();
    let model = asked.model.clone().or_else(own);
    let pick = Pick { model, effort: asked.effort.clone(), speed: asked.speed.clone() };
    selection::learn(ctx.app, asked.account_id, &pick).await?;
    let project = ctx.app.read(|view| {
        choice(view, view.app, &asked, like)?;
        view.get::<Project>(asked.project_id)
    })?;
    projects::there_is(ctx.app, &project).await?;
    let add = |tx: &mut Tx, asked, cwd, own: Option<&Made>| {
        let thread = add(tx, (asked, like), cwd, own)?;
        let id = thread.read()?.id;
        if let Some(request) = &request {
            request.remember(tx, id)?;
        }
        then(tx, id)?;
        Ok(thread)
    };
    if asked.incognito {
        let cwd = incognito::folder(ctx.app, &project, &asked)?;
        return ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| add(tx, asked, cwd, None));
    }
    let Some(worktree) = &asked.worktree else {
        let title = asked.title.as_deref().unwrap_or(UNTITLED);
        let cwd = match asked.cwd.as_deref().filter(|cwd| !cwd.is_empty()) {
            Some(cwd) => within(&project, cwd)?,
            None => projects::folder_of(&project, title)?,
        };
        return ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| add(tx, asked, cwd, None));
    };
    if let Some(cwd) = &asked.cwd {
        let message = "cwd and worktree exclude each other: a worktree is the working directory";
        return Err(Error::Because(message.into(), json!({ "cwd": cwd })));
    }
    if project.kind == Some(ProjectKind::Drafts) {
        let message = "A draft has no worktree: its folder is not a git repository.";
        return Err(Error::Because(message.into(), json!({ "projectId": project.id })));
    }
    let new = New { branch: worktree.branch.clone(), start: None };
    worktrees::add(ctx, &project, new, |tx, made| add(tx, asked, made.path.clone(), Some(made))).await
}

fn request(asked: &CreateParams) -> Result<Option<Request>> {
    let Some(id) = &asked.client_request_id else { return Ok(None) };
    let what = CreateParams { client_request_id: None, subscribe: false, ..asked.clone() };
    Request::new("create", id, &what).map(Some)
}

/// The conversation that a request made the time before.
fn again(view: &View, id: ThreadId) -> Result<Json<Thread>> {
    one(view, id).map_err(|_| {
        let data = json!({ "field": "clientRequestId", "threadId": id, "reason": "deleted" });
        Error::Because("The conversation of this request was deleted since.".into(), data)
    })
}

/// Where a client wants the agent: in the project, for this is what may be worked in, and links do not lead out of it.
fn within(project: &Project, cwd: &str) -> Result<String> {
    let wrong = |why: &str| {
        let data = json!({
            "field": "cwd", "cwd": cwd, "projectPath": project.path, "expected": "a folder inside the project",
        });
        Error::Because(format!("cwd: {cwd} {why}."), data)
    };
    let folder = Path::new(&project.path).join(cwd);
    let real = host::real(&folder).map_err(|_| wrong("does not exist"))?;
    if !real.is_dir() {
        return Err(wrong("is not a folder"));
    }
    let root = host::real(&project.path).map_err(|_| wrong("has no project any more"))?;
    if !real.starts_with(root) {
        return Err(wrong("is not inside the project"));
    }
    // As it was named, for an agent finds its sessions by that.
    Ok(folder.components().collect::<PathBuf>().to_string_lossy().into())
}

/// The account, the agent and the model that somebody chose for a new conversation, or why they do not fit.
fn choice(db: &Db, app: &App, asked: &CreateParams, like: Option<&Thread>) -> Result<(Account, Arc<Provider>, Pick)> {
    let account = db.get::<Account>(asked.account_id)?;
    let provider = app.providers.get(&asked.provider_id)?;
    if account.provider_id != asked.provider_id {
        let message = format!("The account {} is not one of {}.", account.label, provider.name);
        return Err(Error::Because(message, json!({ "accountId": account.id, "providerId": provider.id })));
    }
    let model = asked.model.clone().or_else(|| provider.default_model());
    let pick = Pick { model, effort: asked.effort.clone(), speed: asked.speed.clone() };
    let pick = selection::check(db, &provider, account.id, pick, like)?;
    Ok((account, provider, pick))
}

fn add(
    tx: &mut Tx,
    (asked, like): (CreateParams, Option<&Thread>),
    cwd: String,
    own: Option<&Made>,
) -> Result<Json<Thread>> {
    let (account, provider, pick) = choice(tx, tx.app, &asked, like)?;
    let title = asked.title.filter(|title| !title.trim().is_empty());
    let made_up = asked.worktree.is_some_and(|worktree| worktree.branch.is_none());
    let thread = Thread {
        project_id: Some(asked.project_id),
        incognito: asked.incognito,
        // Whoever creates one names it after its first prompt, as this core does: that is nobody's choice of a title.
        title: title.unwrap_or_else(|| UNTITLED.into()),
        model: pick.model,
        effort: pick.effort,
        speed: pick.speed,
        permission_mode: asked.permission_mode.unwrap_or_default(),
        context_mode: context::resolve(&provider, asked.context)?,
        branch: own.map(|made| made.branch.clone()),
        branch_naming_pending: made_up,
        worktree_start: own.map(|made| made.start.clone()),
        created_by: plugins::actor(tx),
        ..blank(tx.now, &account, cwd)
    };
    let row = open_new(tx, &thread)?;
    if let Some(client) = tx.client.filter(|_| asked.subscribe) {
        tx.then(move |app| app.hub.lock().watch(client, Watchers(thread.id)));
    }
    Ok(row)
}

/// A conversation as it begins, before anybody chose more than where it is and who answers.
pub fn blank(now: Time, account: &Account, cwd: String) -> Thread {
    Thread {
        id: ThreadId::new(),
        project_id: None,
        parent_thread_id: None,
        agent_session_id: None,
        council_id: None,
        fork_origin: None,
        title_source: TitleSource::Prompt,
        title_state: None,
        title: UNTITLED.into(),
        provider_id: account.provider_id.clone(),
        account_id: account.id,
        model: None,
        effort: None,
        speed: None,
        permission_mode: PermissionMode::default(),
        context_mode: None,
        cwd,
        branch: None,
        branch_naming_pending: false,
        worktree_start: None,
        worktree_removed: None,
        folder_gone: None,
        selection_version: 0,
        session_id: None,
        session_generation: 0,
        session_resume_at: None,
        status: ThreadStatus::Idle,
        running_since: None,
        request_since: None,
        waited: None,
        waiting_since: None,
        context: None,
        prompt_cache: None,
        open_questions: 0,
        unread: false,
        first_unread_message_id: None,
        archived: false,
        pinned: false,
        archive_reason: None,
        created_by: None,
        done_at: None,
        agent_done_at: None,
        archived_at: None,
        snoozed_until: None,
        wake: None,
        retry: None,
        recovery: None,
        background_work: None,
        pull_request_watches: vec![],
        incognito: false,
        incognito_parent: false,
        parent_is_bot: false,
        activity_controls: None,
        background_wait: None,
        interruption_read_at: None,
        subagent_questions: vec![],
        remote_subagents: None,
        machine_move: None,
        pending_move: None,
        move_note: None,
        last_user_message_at: None,
        created_at: now,
        updated_at: now,
        load: None,
        progress: None,
    }
}

/// Writes a new conversation, and has every sidebar show it. A project that was put away is back with it.
pub fn open_new(tx: &mut Tx, thread: &Thread) -> Result<Json<Thread>> {
    tx.put(thread)?;
    let row = created(tx, thread)?;
    talk::restore_project(tx, thread)?;
    Ok(row)
}

/// Has every sidebar show a conversation the journal has.
pub(super) fn created(tx: &mut Tx, thread: &Thread) -> Result<Json<Thread>> {
    let row = row(tx, thread)?;
    tx.emit(&Created(row.clone()));
    let (app, agent) = (tx.app, thread.provider_id.clone());
    tx.live(move |_| _ = app.telemetry.count(&Fact::Thread(&agent)));
    Ok(row)
}
