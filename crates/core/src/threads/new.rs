//! A conversation that begins: where it works, who answers in it, and what it has before anybody chose.

use super::{UNTITLED, row};
use crate::{
    context,
    error::{Result, refuse},
    incognito, projects,
    router::Ctx,
    store::Tx,
    telemetry::Fact,
    worktrees::{self, Made, New},
};
use api::{
    Audience::Watchers,
    Json, ThreadId, Time,
    accounts::Account,
    projects::Project,
    threads::{CreateParams, Created, PermissionMode, Thread, ThreadStatus, TitleSource},
};

/// Makes a conversation, and does `then` with it in the same change.
pub async fn create(
    ctx: Ctx,
    asked: CreateParams,
    then: impl FnOnce(&mut Tx, ThreadId) -> Result<()>,
) -> Result<Json<Thread>> {
    let add = |tx: &mut Tx, asked, cwd, own: Option<&Made>| {
        let thread = add(tx, asked, cwd, own)?;
        then(tx, thread.read()?.id)?;
        Ok(thread)
    };
    let project = ctx.app.read(|view| view.get::<Project>(asked.project_id))?;
    if asked.incognito {
        let cwd = incognito::folder(ctx.app, &project, &asked)?;
        return ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| add(tx, asked, cwd, None));
    }
    let Some(worktree) = &asked.worktree else {
        let cwd = asked.cwd.clone().map_or_else(|| projects::folder_of(&project), Ok)?;
        return ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| add(tx, asked, cwd, None));
    };
    if asked.cwd.is_some() {
        refuse!("A conversation with a worktree works in that, and nowhere else.");
    }
    let new = New { branch: worktree.branch.clone(), title: asked.title.clone(), start: None };
    worktrees::add(ctx, &project, new, |tx, made| add(tx, asked, made.path.clone(), Some(made))).await
}

pub(super) fn add(tx: &mut Tx, asked: CreateParams, cwd: String, own: Option<&Made>) -> Result<Json<Thread>> {
    let account = tx.get::<Account>(asked.account_id)?;
    let provider = tx.app.providers.get(&asked.provider_id)?;
    if account.provider_id != asked.provider_id {
        refuse!("The account {} is not one of {}.", account.label, provider.name);
    }
    let title = asked.title.filter(|title| !title.trim().is_empty());
    let made_up = asked.worktree.is_some_and(|worktree| worktree.branch.is_none());
    let thread = Thread {
        project_id: Some(asked.project_id),
        incognito: asked.incognito,
        // Whoever creates one names it after its first prompt, as this core does: that is nobody's choice of a title.
        title: title.unwrap_or_else(|| UNTITLED.into()),
        model: asked.model.or_else(|| provider.default_model()),
        effort: asked.effort,
        speed: asked.speed,
        permission_mode: asked.permission_mode.unwrap_or_default(),
        context_mode: context::resolve(&provider, asked.context)?,
        branch: own.map(|made| made.branch.clone()),
        branch_naming_pending: made_up,
        worktree_start: own.map(|made| made.start.clone()),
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
        context: None,
        open_questions: 0,
        unread: false,
        archived: false,
        pinned: false,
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
        activity_controls: None,
        background_wait: None,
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

/// Writes a new conversation, and has every sidebar show it.
pub fn open_new(tx: &mut Tx, thread: &Thread) -> Result<Json<Thread>> {
    tx.put(thread)?;
    created(tx, thread)
}

/// Has every sidebar show a conversation the journal has.
pub(super) fn created(tx: &mut Tx, thread: &Thread) -> Result<Json<Thread>> {
    let row = row(tx, thread)?;
    tx.emit(&Created(row.clone()));
    let (app, agent) = (tx.app, thread.provider_id.clone());
    tx.live(move |_| _ = app.telemetry.count(&Fact::Thread(&agent)));
    Ok(row)
}
