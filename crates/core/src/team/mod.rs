//! Teams: the agent of a conversation gives work to others, its subagents.
//!
//! A child is a conversation like any other whose row names its parent. All that is kept beside it is what it was
//! [`Given`]; what it does is read from its row and its last turn, and a list of children is a query. What one tells
//! the other is a [letter](crate::letters). There is one level: a child has no children.
//!
//! [`ended`] is where a turn that is over becomes news for its parent.

mod asking;
mod ends;
mod guide;
mod models;
mod pause;
mod spawn;
mod view;

pub use asking::{asked, closed, count, permission, permission_waits, send};
pub use ends::{ask_final, ended, recover, settle, work_ended};
pub use guide::guide;
pub use models::{choose_for, known};
pub use pause::{let_read, stopped, unpause, wrote_since};
pub use spawn::{For, OFF, Ready, Wanted, born, prepare};
pub use view::{Used, folder, used};

use crate::{
    error::{Result, refuse},
    letters,
    router::Routes,
    store::{Db, Tx},
    workflows::StepOf,
};
use api::{
    CouncilId, ThreadId, Time,
    accounts::Account,
    letters::Letter,
    team::{
        Changed, Config, Configure, DefaultRoute, DefaultRouteChanged, Get, ListModels, OWNER_DEFAULT, PauseOrigin,
        Profile, ReadResult, ResumeTeam, Route, Send, SetDefault, Spawn, StopTeam, Wait,
    },
    threads::{BackgroundWait, Thread, ThreadStatus},
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Where the route of children that nobody chose one for is kept.
pub const DEFAULT_ROUTE: &str = "subagents";
const PROFILES: usize = 16;

pub fn routes(routes: &mut Routes) {
    routes.read::<Get>(|view, asked| view::team(view, asked.thread_id));
    routes.call::<Configure, _>(|ctx, asked| async move {
        ctx.app.write(|tx| configure(tx, asked.thread_id, asked.config))?;
        ctx.app.read(|view| view::team(view, asked.thread_id))
    });
    routes.write::<SetDefault>(set_default);
    routes.call::<Spawn, _>(spawn::spawn);
    routes.call::<ListModels, _>(models::list);
    routes.write::<Send>(send);
    routes.write::<StopTeam>(pause::stop);
    routes.write::<ResumeTeam>(pause::resume);
    routes.read::<ReadResult>(view::result);
    routes.call::<Wait, _>(view::wait);
}

/// What a child was asked: the document `child/<conversation>`.
#[derive(Default, Serialize, Deserialize)]
pub struct Given {
    task: String,
    profile_id: String,
    /// The step of a workflow that it is for.
    #[serde(default)]
    step: Option<StepOf>,
    /// The council on which it sits.
    #[serde(default)]
    council: Option<CouncilId>,
    /// What its worktree had that was new, when it last ended.
    left: Option<Left>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Left {
    pub commits: u32,
    pub dirty: bool,
    /// Why nobody could tell, or why it is still there.
    pub error: Option<String>,
}

fn given(db: &Db, child: ThreadId) -> Result<Given> {
    db.document(&format!("child/{child}"))
}

/// The step of a workflow that a conversation is for.
pub fn step(db: &Db, child: ThreadId) -> Result<Option<StepOf>> {
    Ok(given(db, child)?.step)
}

/// The council on which a conversation sits.
pub fn council(db: &Db, child: ThreadId) -> Result<Option<CouncilId>> {
    Ok(given(db, child)?.council)
}

fn config(db: &Db, root: ThreadId) -> Result<Config> {
    db.document(&format!("team/{root}"))
}

/// Whether a conversation may have children at all.
pub fn is_on(db: &Db, root: ThreadId) -> Result<bool> {
    Ok(config(db, root)?.enabled)
}

/// Who paused a team, and when.
pub fn paused(db: &Db, root: ThreadId) -> Result<Option<(PauseOrigin, Time)>> {
    let Config { enabled, paused, paused_by, paused_at, .. } = config(db, root)?;
    let since = (paused_by.unwrap_or(PauseOrigin::Owner), paused_at.unwrap_or(Time(0)));
    Ok((enabled && paused).then_some(since))
}

/// The names of the profiles that a child can have.
pub fn profiles(db: &Db, root: ThreadId) -> Result<Vec<String>> {
    Ok(config(db, root)?.profiles.into_iter().map(|profile| profile.id).collect())
}

fn put_config(tx: &mut Tx, root: ThreadId, config: &Config) -> Result<()> {
    tx.put_document(&format!("team/{root}"), config)?;
    changed(tx, root);
    Ok(())
}

/// Takes over what a conversation of the core before this one has as a parent, and as a child.
pub fn take_over(tx: &mut Tx, id: ThreadId, config: Option<Config>, given: Option<Given>) -> Result<()> {
    config.map_or(Ok(()), |config| tx.put_document(&format!("team/{id}"), &config))?;
    given.map_or(Ok(()), |given| tx.put_document(&format!("child/{id}"), &given))
}

/// Tells whoever looks at a team, or waits for it, to look again.
pub fn changed(tx: &mut Tx, root: ThreadId) {
    tx.emit(&Changed { thread_id: root });
    tx.then(|app| app.stirred.notify_waiters());
}

/// Those that work for `root`. Who sits on its councils is not among them.
fn children(db: &Db, root: ThreadId) -> Result<Vec<Thread>> {
    let filter = "WHERE parent = ?1 AND NOT archived AND data ->> 'councilId' IS NULL AND NOT EXISTS
                    (SELECT 1 FROM documents WHERE id = 'child/' || threads.id
                       AND documents.data ->> 'council' IS NOT NULL)
                  ORDER BY data ->> 'createdAt', rowid";
    db.rows(filter, [root])
}

/// A child of `root`, or the refusal an agent can act on.
fn child(db: &Db, root: ThreadId, id: ThreadId) -> Result<Thread> {
    match db.find::<Thread>(id)? {
        Some(child) if child.parent_thread_id == Some(root) => Ok(child),
        found => {
            let what = if found.is_some() { "is not a direct child of this thread" } else { "matches no conversation" };
            refuse!("agentId: {id} {what}; boite delegate list shows the ids of this thread's subagents")
        }
    }
}

/// Whether a child has something left to do, be it to wait for what it left running.
fn is_at_work(child: &Thread) -> bool {
    matches!(child.status, ThreadStatus::Queued | ThreadStatus::Running | ThreadStatus::Waiting)
        || child.retry.is_some()
        || matches!(child.background_wait, Some(BackgroundWait::Waiting { .. }))
}

/// Whether children other than those that wrote these letters will write soon.
pub fn others_work(db: &Db, root: ThreadId, letters: &[Letter]) -> Result<bool> {
    let wrote: HashSet<_> = letters.iter().map(|letter| letter.from.thread_id).collect();
    Ok(children(db, root)?.iter().any(|child| is_at_work(child) && !wrote.contains(&child.id)))
}

/// Whether an agent is not to be woken by its team.
pub fn is_held(db: &Db, reader: &Thread) -> Result<bool> {
    let config = config(db, reader.parent_thread_id.unwrap_or(reader.id))?;
    Ok(config.paused || !config.enabled)
}

/// Writes a letter and has it read, as soon as its reader can.
fn post(tx: &mut Tx, letter: &Letter) -> Result<()> {
    letters::write(tx, letter)?;
    crate::turns::read_letters(tx, letter.to.thread_id)
}

pub fn configure(tx: &mut Tx, root: ThreadId, mut asked: Config) -> Result<()> {
    let thread = tx.get::<Thread>(root)?;
    if thread.archived || thread.parent_thread_id.is_some() {
        refuse!("delegation.configure requires an unarchived parent thread");
    }
    if asked.profiles.len() > PROFILES {
        refuse!("config: expected enabled, paused and up to {PROFILES} profiles");
    }
    for profile in &asked.profiles {
        let Profile { id, provider_id, account_id, model, effort, .. } = profile;
        let known = |letter: char| letter.is_ascii_alphanumeric() || letter == '_' || letter == '-';
        if id.is_empty() || id.len() > 64 || !id.chars().all(known) {
            refuse!("profile.id: expected letters, numbers, underscores or hyphens");
        }
        if id == OWNER_DEFAULT {
            refuse!("profile.id: {OWNER_DEFAULT} names the owner's default subagent model; expected another id");
        }
        let (provider_id, account_id, model, effort) =
            (provider_id.clone(), *account_id, model.clone(), effort.clone());
        check(tx, &Route { provider_id, account_id, model, effort })?;
    }
    if asked.profiles.iter().map(|profile| &profile.id).collect::<HashSet<_>>().len() != asked.profiles.len() {
        refuse!("profile.id: expected unique ids");
    }
    let before = config(tx, root)?;
    (asked.paused_by, asked.paused_at) = match (asked.paused, before.paused) {
        (false, _) => (None, None),
        (true, true) => (before.paused_by, before.paused_at),
        (true, false) => (Some(PauseOrigin::Owner), Some(tx.now)),
    };
    let halts = !asked.enabled || asked.paused && !before.paused;
    put_config(tx, root, &asked)?;
    if halts { pause::stop_children(tx, root).map(drop) } else { let_read(tx, root) }
}

/// Refuses a route that this machine cannot run.
fn check(tx: &Tx, route: &Route) -> Result<()> {
    let provider = tx.app.providers.get(&route.provider_id)?;
    let account = tx.get::<Account>(route.account_id)?;
    if account.provider_id != provider.id {
        refuse!("The account {} is not one of {}.", account.label, provider.name);
    }
    if route.model.trim().is_empty() {
        refuse!("A subagent model needs a name.");
    }
    models::check(tx, &provider, route)
}

fn set_default(tx: &mut Tx, DefaultRoute { route }: DefaultRoute) -> Result<DefaultRoute> {
    if let Some(route) = &route {
        check(tx, route)?;
    }
    tx.put_document(DEFAULT_ROUTE, &route)?;
    tx.emit(&DefaultRouteChanged { route: route.clone() });
    Ok(DefaultRoute { route })
}

/// What children run on when nobody says: the owner's choice, for as long as this machine has it.
fn default_route(db: &Db) -> Result<Option<Route>> {
    let Some(route) = db.document::<Option<Route>>(DEFAULT_ROUTE)? else { return Ok(None) };
    let there = db.find::<Account>(route.account_id)?.is_some_and(|account| account.provider_id == route.provider_id);
    Ok(there.then_some(route))
}
