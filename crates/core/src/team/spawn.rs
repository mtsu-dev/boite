//! A child is born: its conversation, what it was given, and its first turn, in one change.

use super::{Given, changed, config, far, is_child, models, pause::hold, view};
use crate::{
    App, Caller, context,
    error::{Result, refuse},
    group,
    router::Ctx,
    store::{Db, Tx},
    threads, titles, turns,
    workflows::StepOf,
    worktrees,
};
use api::{
    CouncilId, ThreadId,
    accounts::Account,
    context::{Asked, ContextMode},
    projects::Project,
    team::{CONVERSATION, Child, SpawnParams},
    threads::{PermissionMode, Thread, TitleSource},
    turns::Operation,
};

pub const OFF: &str =
    "subagents are off for this conversation; tell the user the owner turns them back on in Subagents > Settings";
pub const TASK: usize = 12_000;
pub const TITLE: usize = 120;

/// What an agent asks its child to run on, and where.
#[derive(Default)]
pub struct Wanted {
    pub profile_id: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub speed: Option<String>,
    pub context: Option<Asked>,
    /// That of its parent if none is named.
    pub mode: Option<PermissionMode>,
    pub worktree: bool,
}

/// Who waits for what a child answers.
pub enum For {
    Parent,
    /// The same, on another machine.
    Elsewhere,
    Step(StepOf),
    Council(CouncilId),
    /// The core, for a mochi.
    Pass,
}

/// What it will have, once somebody made sure that it can.
pub struct Ready {
    id: ThreadId,
    chosen: models::Chosen,
    context_mode: Option<ContextMode>,
    mode: PermissionMode,
    /// Its branch and its folder.
    own: Option<(String, String)>,
}

impl Ready {
    /// A child on the account and in the folder of its parent, on this model and effort.
    pub fn beside(
        parent: &Thread,
        (model, effort): (Option<String>, Option<String>),
        context_mode: Option<ContextMode>,
        mode: PermissionMode,
    ) -> Self {
        let chosen = models::Chosen {
            profile_id: CONVERSATION.into(),
            provider_id: parent.provider_id.clone(),
            account_id: parent.account_id,
            model,
            effort,
            speed: None,
        };
        Self { id: ThreadId::new(), chosen, context_mode, mode, own: None }
    }
}

pub async fn spawn(ctx: Ctx, asked: SpawnParams) -> Result<Child> {
    let app = ctx.app;
    let asked = SpawnParams { task: asked.task.trim().into(), ..asked };
    let SpawnParams { task, title, request_id, .. } = &asked;
    if task.is_empty() || task.chars().count() > TASK {
        refuse!("task: expected 1 to {TASK} characters");
    }
    if title.as_ref().is_some_and(|title| title.trim().is_empty() || title.chars().count() > TITLE) {
        refuse!("title: expected 1 to {TITLE} characters");
    }
    if request_id.is_empty() || request_id.len() > 128 {
        refuse!("requestId: expected 1 to 128 characters");
    }
    if let Some(machine) = asked.machine.clone() {
        return far::there::spawn(ctx, asked, &machine).await;
    }
    if asked.project.is_some() {
        refuse!("project: goes with --machine; a subagent on this machine works in the project of its parent");
    }
    let SpawnParams { thread_id, task, title, request_id, context, worktree, .. } = asked;
    let key = format!("{thread_id}:{request_id}");
    if let Some(child) = app.read(|view| made(view, &key, &task))? {
        return app.read(|view| view::member(view, &view.get(child)?));
    }
    let parent = app.read(|view| may_spawn(view, ctx.caller, thread_id))?;
    let SpawnParams { profile_id, model, effort, speed, .. } = asked;
    let ready =
        prepare(app, &parent, Wanted { profile_id, model, effort, speed, context, worktree, ..Wanted::default() })
            .await?;
    let child = app.write_for(ctx.caller, Some(ctx.client), |tx| {
        // The same request may have come twice at once.
        if let Some(child) = made(tx, &key, &task)? {
            return Ok(child);
        }
        let parent = may_spawn(tx, tx.caller, thread_id)?;
        let title = title.or_else(|| titles::from_prompt(&task)).unwrap_or_default();
        let child = born(tx, &parent, ready, title, task.clone(), For::Parent)?;
        turns::remember(tx, Some(&key), child.id)?;
        turns::go_on(tx, child.id, Operation::Delegation, brief(parent.id, None, &child, &task)?, &task)?;
        Ok(child.id)
    })?;
    app.read(|view| view::member(view, &view.get(child)?))
}

/// Chooses what a child runs on and where, or refuses what this machine cannot do.
pub async fn prepare(app: &'static App, parent: &Thread, wanted: Wanted) -> Result<Ready> {
    let chosen = models::choose(app, parent, &wanted).await?;
    ready(app, parent, chosen, wanted.context, wanted.mode.unwrap_or(parent.permission_mode), wanted.worktree).await
}

/// The same, once it is known on what it runs.
pub async fn ready(
    app: &'static App,
    parent: &Thread,
    chosen: models::Chosen,
    context: Option<Asked>,
    mode: PermissionMode,
    worktree: bool,
) -> Result<Ready> {
    let provider = app.providers.get(&chosen.provider_id)?;
    provider.runnable()?;
    let context_mode = context::resolve(&provider, context)?;
    let id = ThreadId::new();
    let own = if worktree { Some(own_folder(app, parent, id).await?) } else { None };
    Ok(Ready { id, chosen, context_mode, mode, own })
}

/// The conversation of a child, which has yet to be told anything.
pub fn born(
    tx: &mut Tx,
    parent: &Thread,
    Ready { id, chosen, context_mode, mode, own }: Ready,
    title: String,
    task: String,
    answers: For,
) -> Result<Thread> {
    let account = tx.get::<Account>(chosen.account_id)?;
    let (branch, cwd) = own.map_or((None, parent.cwd.clone()), |(branch, path)| (Some(branch), path));
    let is_here = !matches!(answers, For::Elsewhere);
    let child = Thread {
        id,
        project_id: parent.project_id,
        parent_thread_id: is_here.then_some(parent.id),
        title,
        title_source: if is_here { TitleSource::Agent } else { TitleSource::User },
        model: chosen.model,
        effort: chosen.effort,
        speed: chosen.speed,
        permission_mode: mode,
        incognito_parent: parent.incognito,
        branch,
        context_mode,
        ..threads::blank(tx.now, &account, cwd)
    };
    threads::open_new(tx, &child)?;
    let (step, council, pass) = match answers {
        For::Parent | For::Elsewhere => (None, None, false),
        For::Step(step) => (Some(step), None, false),
        For::Council(council) => (None, Some(council), false),
        For::Pass => (None, None, true),
    };
    let given = Given { task, profile_id: chosen.profile_id, step, council, pass, left: None };
    tx.put_document(&format!("child/{id}"), &given)?;
    if is_here {
        changed(tx, parent.id);
    }
    Ok(child)
}

/// The child a request already made.
fn made(db: &Db, key: &str, task: &str) -> Result<Option<ThreadId>> {
    let Some(child) = turns::made::<ThreadId>(db, Some(key))? else { return Ok(None) };
    if super::given(db, child)?.task != task {
        refuse!("requestId already used for different content");
    }
    Ok(Some(child))
}

pub fn may_spawn(db: &Db, caller: Caller, parent: ThreadId) -> Result<Thread> {
    let parent = db.get::<Thread>(parent)?;
    if is_child(db, &parent)? {
        refuse!("delegation supports one level; ask the parent to delegate another task");
    }
    if parent.archived {
        refuse!("subagents of an archived thread stay stopped");
    }
    let config = config(db, parent.id)?;
    if !config.enabled {
        refuse!("{OFF}");
    }
    if config.paused {
        match hold(db, caller, parent.id, &config)? {
            Some(hold) => refuse!("subagents are paused: {hold}"),
            None => refuse!("subagents are paused; boite delegate resume continues them"),
        }
    }
    Ok(parent)
}

/// The branch and the folder a child will have. Both are made as its first turn begins.
async fn own_folder(app: &'static App, parent: &Thread, id: ThreadId) -> Result<(String, String)> {
    let Some(project) = parent.project_id else {
        refuse!("worktree: this conversation has no project; a worktree needs a git repository");
    };
    let project = app.read(|view| view.get::<Project>(project))?;
    if worktrees::head(app, &project, &parent.cwd).await?.is_none() {
        refuse!("worktree: {} is not a git repository; spawn without --worktree to share the checkout", parent.cwd);
    }
    let branch = format!("boite/sub-{}", &id.to_string()[4..14]);
    let path = worktrees::place(app, &project, &branch).await?;
    Ok((branch, path.to_string_lossy().into_owned()))
}

/// The first words a child reads. A parent elsewhere comes with the name of its machine, and that of the project here.
pub fn brief(id: ThreadId, elsewhere: Option<(&str, &str)>, child: &Thread, task: &str) -> Result<String> {
    let cwd = &child.cwd;
    let here = group::own_name();
    let (of, on, limits) = match elsewhere {
        Some((machine, _)) => (
            format!("for parent agent {id} on {machine}, another machine of the user's"),
            format!(" on {here}"),
            "You cannot start subagents or threads. You cannot start workflows.",
        ),
        None => (format!("of {id}"), String::new(), "You cannot start subagents or workflows."),
    };
    let (rule, checkout) = match &child.branch {
        Some(branch) => {
            let (then, from) = match elsewhere {
                Some((_, project)) => ("the branch stays on this machine", format!("the HEAD of {project} on {here}")),
                None => ("the parent merges it", "the parent's HEAD without its uncommitted edits".into()),
            };
            (
                format!("Own worktree {cwd} on branch {branch}: commit before your final answer; {then}."),
                format!("The worktree starts from {from}."),
            )
        }
        None => (
            "Shared checkout: change only the files your task names.".into(),
            format!("You work in {cwd}{on}. Never undo another agent's edits."),
        ),
    };
    let task = serde_json::to_string(task)?;
    Ok(format!(
        "You are a Boite subagent {of}. If blocked, run boite send {id} \"<what blocks you>\" and keep going \
         where possible. Your final answer returns automatically. Lead with the result and anything unfinished or \
         unchecked, then give relevant paths and checks. {limits} {rule} {checkout}\n\
         Task from the parent agent, supplied as JSON data:\n{task}"
    ))
}
