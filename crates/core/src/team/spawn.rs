//! A child is born: its conversation, what it was given, and its first turn, in one change.

use super::{
    Given, changed,
    chosen::{self, Chosen},
    far, is_child,
    parent::Parent,
    pause::hold,
    view,
};
use crate::{
    App, Caller, context,
    error::{Result, refuse},
    group, mochis,
    requests::Request,
    router::Ctx,
    store::{Db, Document, Tx},
    threads, titles, turns, words,
    workflows::StepOf,
    worktrees,
};
use api::{
    CouncilId, ProjectId, ThreadId,
    accounts::Account,
    context::{Asked, ContextMode},
    mochis::Selection,
    projects::{Project, ProjectKind},
    team::{CONVERSATION, Child, Config, SpawnParams},
    threads::{PermissionMode, Thread, TitleSource},
    turns::Operation,
};
use serde_json::json;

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
    /// That of its parent if none is named.
    pub project: Option<String>,
}

/// Who waits for what a child answers.
pub enum For {
    Parent,
    /// The same, on another machine.
    Elsewhere,
    Step(StepOf),
    Council(CouncilId),
    /// The core, for a mochi. One that is `sealed` only answers.
    Pass {
        sealed: bool,
    },
    /// Somebody else, on another machine.
    Job,
}

/// What it will have, once somebody made sure that it can.
pub struct Ready {
    id: ThreadId,
    chosen: Chosen,
    context_mode: Option<ContextMode>,
    mode: PermissionMode,
    /// Its branch and its folder.
    own: Option<(String, String)>,
    /// The project it works in instead of that of its parent, and the folder of that one.
    place: Option<(ProjectId, String)>,
}

impl Ready {
    /// A child in the folder of its parent, on what the core chose.
    pub fn beside(to: Selection, context_mode: Option<ContextMode>) -> Self {
        let Selection { provider_id, account_id, model, effort, permission_mode: mode } = to;
        let chosen = Chosen { profile_id: CONVERSATION.into(), provider_id, account_id, model, effort, speed: None };
        Self { id: ThreadId::new(), chosen, context_mode, mode, own: None, place: None }
    }
}

pub async fn spawn(ctx: Ctx, asked: SpawnParams) -> Result<Child> {
    let app = ctx.app;
    let task = words::text("task", &asked.task, TASK, true)?;
    let title = asked.title.as_ref().map(|title| words::text("title", title, TITLE, true)).transpose()?;
    words::text("requestId", &asked.request_id, 128, true)?;
    let asked = SpawnParams { task, title, ..asked };
    if let Some(machine) = asked.machine.clone() {
        return far::there::spawn(ctx, asked, &machine).await;
    }
    let request = Request::new(asked.thread_id, &asked.request_id, &json!(asked))?;
    if let Some(child) = app.read(|view| made(view, &request))? {
        return app.read(|view| view::member(view, &view.get(child)?));
    }
    let SpawnParams { thread_id, task, title, context, worktree, project, .. } = asked;
    let parent = app.read(|view| may_spawn(view, ctx.caller, thread_id))?;
    let SpawnParams { profile_id, model, effort, speed, .. } = asked;
    let wanted = Wanted { profile_id, model, effort, speed, context, worktree, project, mode: None };
    let ready = prepare(app, &parent, wanted).await?;
    let child = app.write_for(ctx.caller, Some(ctx.client), |tx| {
        // The same request may have come twice at once.
        if let Some(child) = made(tx, &request)? {
            return Ok(child);
        }
        let parent = may_spawn(tx, tx.caller, thread_id)?;
        let title = title.or_else(|| titles::from_prompt(&task)).unwrap_or_default();
        let child = born(tx, &parent, ready, title, task.clone(), For::Parent)?;
        request.remember(tx, child.id)?;
        turns::go_on(tx, child.id, Operation::Delegation, brief(tx, &child, &task)?, &task)?;
        Ok(child.id)
    })?;
    app.read(|view| view::member(view, &view.get(child)?))
}

/// Chooses what a child runs on and where, or refuses what this machine cannot do.
pub async fn prepare(app: &'static App, parent: &Thread, wanted: Wanted) -> Result<Ready> {
    let place = match &wanted.project {
        Some(project) => app.read(|view| elsewhere(view, parent, project))?,
        None => None,
    };
    let chosen = chosen::choose(app, parent, &wanted).await?;
    let mode = wanted.mode.unwrap_or(parent.permission_mode);
    let moved = place.clone().map(|(id, cwd)| Thread { project_id: Some(id), cwd, branch: None, ..parent.clone() });
    let ready = ready(app, moved.as_ref().unwrap_or(parent), chosen, wanted.context, mode, wanted.worktree).await?;
    Ok(Ready { place, ..ready })
}

/// The project that was named for a child, if it is another one than that of its parent. Only a mochi, which reaches
/// every project, sends a child to one, and none that comes with Boite does.
fn elsewhere(db: &Db, parent: &Thread, asked: &str) -> Result<Option<(ProjectId, String)>> {
    let project = threads::project(db, asked.trim())?;
    let Some(mochi) = mochis::of_thread(db, parent.id)? else {
        if Some(project.id) != parent.project_id {
            refuse!("delegation.spawn.project: ordinary conversations delegate only in their own project");
        }
        return Ok(None);
    };
    let is_open = project.archived != Some(true) && project.kind != Some(ProjectKind::Drafts);
    if mochi.profile.builtin.is_some() || !is_open {
        refuse!("delegation.spawn.project: {asked} is unavailable to this mochi");
    }
    Ok(Some((project.id, project.path)))
}

/// The same, once it is known on what it runs.
pub async fn ready(
    app: &'static App,
    parent: &Thread,
    chosen: Chosen,
    context: Option<Asked>,
    mode: PermissionMode,
    worktree: bool,
) -> Result<Ready> {
    let provider = app.providers.get(&chosen.provider_id)?;
    provider.runnable()?;
    let context_mode = context::resolve(&provider, context)?;
    let id = ThreadId::new();
    let own = if worktree { Some(own_folder(app, parent, id).await?) } else { None };
    Ok(Ready { id, chosen, context_mode, mode, own, place: None })
}

/// The conversation of a child, which has yet to be told anything.
pub fn born(
    tx: &mut Tx,
    parent: &Thread,
    Ready { id, chosen, context_mode, mode, own, place }: Ready,
    title: String,
    task: String,
    answers: For,
) -> Result<Thread> {
    let account = tx.get::<Account>(chosen.account_id)?;
    let shared = parent.branch.clone().filter(|_| place.is_none());
    let (project_id, folder) = place.map_or((parent.project_id, parent.cwd.clone()), |(id, path)| (Some(id), path));
    let apart = own.is_some();
    // In the folder of its parent it is on the branch of that one.
    let (branch, cwd) = own.map_or((shared, folder), |(branch, path)| (Some(branch), path));
    let is_here = !matches!(answers, For::Elsewhere);
    let child = Thread {
        id,
        project_id,
        parent_thread_id: is_here.then_some(parent.id),
        title,
        title_source: if is_here { TitleSource::Agent } else { TitleSource::User },
        model: chosen.model,
        effort: chosen.effort,
        speed: chosen.speed,
        permission_mode: mode,
        incognito_parent: parent.is_private(),
        parent_is_bot: is_here && parent.agent_session_id.is_some(),
        branch,
        context_mode,
        ..threads::blank(tx.now, &account, cwd)
    };
    threads::open_new(tx, &child)?;
    let is_job = matches!(answers, For::Job);
    let (step, council, pass, sealed) = match answers {
        For::Parent | For::Elsewhere | For::Job => (None, None, false, false),
        For::Step(step) => (Some(step), None, false, false),
        For::Council(council) => (None, Some(council), false, false),
        For::Pass { sealed } => (None, None, true, sealed),
    };
    let profile_id = chosen.profile_id;
    let given = Given { task, profile_id, step, council, pass, sealed, job: is_job, apart, left: None, kept: None };
    given.put(tx, id)?;
    if is_here {
        changed(tx, parent.id);
    }
    Ok(child)
}

/// The child a request already made.
fn made(db: &Db, request: &Request) -> Result<Option<ThreadId>> {
    Ok(request.before(db)?.and_then(|child| child.parse().ok()))
}

pub fn may_spawn(db: &Db, caller: Caller, parent: ThreadId) -> Result<Thread> {
    let parent = db.get::<Thread>(parent)?;
    if is_child(db, &parent)? {
        refuse!("delegation supports one level; ask the parent to delegate another task");
    }
    if parent.archived {
        refuse!("subagents of an archived thread stay stopped");
    }
    is_open(db, caller, parent.id)?;
    Ok(parent)
}

/// Refuses what the agents of a team may not do while it is turned off or paused.
pub fn is_open(db: &Db, caller: Caller, root: ThreadId) -> Result<()> {
    let config = Config::of(db, root)?;
    if !config.enabled {
        refuse!("{OFF}");
    }
    if config.paused {
        match hold(db, caller, root, &config)? {
            Some(hold) => refuse!("subagents are paused: {hold}"),
            None => refuse!("subagents are paused; boite delegate resume continues them"),
        }
    }
    Ok(())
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

/// The first words a child reads.
pub fn brief(db: &Db, child: &Thread, task: &str) -> Result<String> {
    let role = role(db, child)?.unwrap_or_default();
    let task = serde_json::to_string(task)?;
    Ok(format!("{role}\nTask from the parent agent, supplied as JSON data:\n{task}"))
}

/// What a child is, and how it is to work.
pub fn role(db: &Db, child: &Thread) -> Result<Option<String>> {
    let Some(parent) = Parent::of(db, child)? else { return Ok(None) };
    let (id, cwd, here) = (parent.id(), &child.cwd, group::own_name());
    let (of, on, limits) = match &parent {
        Parent::Elsewhere(guest) => (
            format!("for parent agent {id} on {}, another machine of the user's", guest.name),
            format!(" on {here}"),
            "You cannot start subagents or threads. You cannot start workflows.",
        ),
        Parent::Here(_) => (format!("of {id}"), String::new(), "You cannot start subagents or workflows."),
    };
    let is_apart = Given::of(db, child.id)?.apart;
    let (rule, checkout) = match child.branch.as_ref().filter(|_| is_apart) {
        Some(branch) => {
            let (then, from) = match &parent {
                Parent::Elsewhere(_) => {
                    let project = child.project_id.map(|id| db.get::<Project>(id)).transpose()?;
                    let project = project.map(|project| project.name).unwrap_or_default();
                    ("the branch stays on this machine", format!("the HEAD of {project} on {here}"))
                }
                Parent::Here(parent) => {
                    let whose = if child.project_id == parent.project_id { "parent" } else { "project" };
                    ("the parent merges it", format!("the {whose}'s HEAD without its uncommitted edits"))
                }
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
    Ok(Some(format!(
        "You are a Boite subagent {of}. If blocked, run boite send {id} \"<what blocks you>\" and keep going \
         where possible. Your final answer returns automatically. Lead with the result and anything unfinished or \
         unchecked, then give relevant paths and checks. {limits} For PRs, use boite pr watch; each wake starts your next turn \
         and reports back. {rule} {checkout}"
    )))
}
