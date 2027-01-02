//! A conversation that begins: where it works, who answers in it, and what it has before anybody chose.

use super::{UNTITLED, one, place::Place, request::Request, row, selection};
use crate::{
    App, context,
    drafts::ready::{self, Claim},
    error::{Error, Result},
    plugins, projects,
    providers::{Provider, models},
    router::{Caller, Ctx, Rest},
    store::{Db, Tx, View},
    talk,
    telemetry::Fact,
    turns, words,
    worktrees::{self, Hurry},
};
use api::{
    Audience::Watchers,
    Json, ThreadId, Time,
    accounts::Account,
    agent::Pick,
    projects::Project,
    threads::{CreateParams, Created, PermissionMode, Thread, ThreadStatus, TitleSource},
};
use futures_util::{FutureExt, future};
use serde_json::json;
use std::sync::Arc;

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
    let project = check(ctx, &asked, like).await?;
    let is_person = matches!(ctx.caller, Caller::Owner | Caller::Paired(..));
    let hurry: Hurry = is_person.then(|| future::ready(()).boxed());
    let (place, _sending) = match ready::claim(ctx, &asked).await? {
        Claim::Sent(id) => return ctx.app.read(|view| again(view, id)),
        Claim::Ready(place, sending) => (place, Some(sending)),
        Claim::Nothing => (Place::make(ctx.app, &project, &asked, hurry).await?, None),
    };
    let made = ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        let thread = add(tx, (asked, like), &place)?;
        if let Some(request) = &request {
            request.remember(tx, place.thread)?;
        }
        then(tx, place.thread)?;
        place.taken(tx)?;
        Ok(thread)
    });
    match (&made, place.made()) {
        (Err(_), _) => ready::give_up(ctx.app, place).await,
        (Ok(_), Some(own)) => worktrees::confirm(ctx.app, project, place.thread, &own.start),
        (Ok(_), _) => {}
    }
    made
}

/// The same for a client. Its first prompt starts once it has the conversation, as if it had asked for that next.
pub async fn create_for(ctx: Ctx, mut asked: CreateParams) -> Result<(Json<Thread>, Rest)> {
    let (first, mut rest) = (asked.first.take(), None);
    let made = create(ctx, asked, None, |_, thread| {
        rest = first.map(|first| turns::start_first(ctx, first.of(thread)).boxed());
        Ok(())
    })
    .await?;
    Ok((made, rest))
}

/// The project of a new conversation, once all that was chosen for it fits.
pub async fn check(ctx: Ctx, asked: &CreateParams, like: Option<&Thread>) -> Result<Project> {
    let own = || {
        let provider = ctx.app.providers.get(&asked.provider_id).ok()?;
        ctx.app.read(|view| models::start(view, &provider, asked.account_id)).ok()?
    };
    let model = asked.model.clone().or_else(own);
    let pick = Pick { model, effort: asked.effort.clone(), speed: asked.speed.clone() };
    selection::learn(ctx.app, asked.account_id, &pick).await?;
    let project = ctx.app.read(|view| {
        let (_, provider, _) = choice(view, view.app, asked, like)?;
        context::resolve(&provider, asked.context.clone())?;
        view.get::<Project>(asked.project_id)
    })?;
    projects::there_is(ctx.app, &project).await?;
    Ok(project)
}

fn request(asked: &CreateParams) -> Result<Option<Request>> {
    let Some(id) = &asked.client_request_id else { return Ok(None) };
    let what = CreateParams { client_request_id: None, preparation_id: None, subscribe: false, ..asked.clone() };
    Request::new("create", id, &what).map(Some)
}

/// The conversation that a request made the time before.
fn again(view: &View, id: ThreadId) -> Result<Json<Thread>> {
    one(view, id).map_err(|_| {
        let data = json!({ "says": "thread-deleted", "field": "clientRequestId", "threadId": id, "reason": "deleted" });
        Error::Because("The conversation of this request was deleted since.".into(), data)
    })
}

/// The account, the agent and the model that somebody chose for a new conversation, or why they do not fit.
fn choice(db: &Db, app: &App, asked: &CreateParams, like: Option<&Thread>) -> Result<(Account, Arc<Provider>, Pick)> {
    let account = db.get::<Account>(asked.account_id)?;
    let provider = app.providers.get(&asked.provider_id)?;
    if account.provider_id != asked.provider_id {
        let message = format!("The account {} is not one of {}.", account.label, provider.name);
        return Err(Error::Because(
            message,
            json!({
                "says": "account-provider", "account": account.label, "name": provider.name,
                "accountId": account.id, "providerId": provider.id
            }),
        ));
    }
    let model = match &asked.model {
        Some(model) => Some(model.clone()),
        None => models::start(db, &provider, account.id)?,
    };
    let pick = Pick { model, effort: asked.effort.clone(), speed: asked.speed.clone() };
    let pick = selection::check(db, &provider, account.id, pick, like)?;
    Ok((account, provider, pick))
}

fn add(tx: &mut Tx, (asked, like): (CreateParams, Option<&Thread>), place: &Place) -> Result<Json<Thread>> {
    let as_asked = as_asked(tx, tx.app, tx.now, (&asked, like), place)?;
    let thread = Thread { created_by: plugins::actor(tx), ..as_asked };
    let row = open_new(tx, &thread)?;
    if let Some(client) = tx.client.filter(|_| asked.subscribe) {
        tx.then(move |app| app.hub.lock().watch(client, Watchers(thread.id)));
    }
    Ok(row)
}

/// The conversation that somebody asks for, in its place.
pub fn as_asked(
    db: &Db,
    app: &App,
    now: Time,
    (asked, like): (&CreateParams, Option<&Thread>),
    place: &Place,
) -> Result<Thread> {
    let (account, provider, pick) = choice(db, app, asked, like)?;
    let title = asked.title.as_ref().filter(|title| !words::is_blank(title));
    let own = place.made();
    Ok(Thread {
        id: place.thread,
        project_id: Some(asked.project_id),
        incognito: asked.incognito,
        // Whoever creates one names it after its first prompt, as this core does: that is nobody's choice of a title.
        title: title.cloned().unwrap_or_else(|| UNTITLED.into()),
        model: pick.model,
        effort: pick.effort,
        speed: pick.speed,
        permission_mode: asked.permission_mode.unwrap_or_default(),
        context_mode: context::resolve(&provider, asked.context.clone())?,
        branch: own.map(|made| made.branch.clone()),
        branch_naming_pending: asked.worktree.as_ref().is_some_and(|worktree| worktree.branch.is_none()),
        worktree_start: own.map(|made| made.start.clone()),
        ..blank(now, &account, place.cwd.clone())
    })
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
