//! Teams: the agent of a conversation gives work to others, its subagents.
//!
//! A child is a conversation like any other whose row names its parent. All that is kept beside it is what it was
//! [`Given`]; what it does is read from its row and its last turn, and a list of children is a query. What one tells
//! the other is a [letter](crate::letters). There is one level: a child has no children. One can work on [another
//! machine](far), and [`far::of`] and [`Parent`] are where that is decided.
//!
//! [`ended`] is where a turn that is over becomes news for its parent.

mod asking;
mod chosen;
mod ends;
pub mod far;
mod guide;
mod long;
mod models;
pub mod native;
mod over;
mod parent;
mod pause;
pub mod programs;
mod spawn;
mod view;

pub use asking::{asked, closed, count, permission, permission_waits, send};
pub use chosen::{Chosen, choose_for, profile};
pub use ends::{ended, has_ended, not_woken, recover, settle, unfollowed, unwatched, wakes_by, work_ended};
pub use guide::{guide, is_wanted, reminder};
pub use long::summed_up;
pub use models::{known, known_deep, levels};
pub use over::{back, keep, look, sweep};
pub use pause::{cut, go_on, is_let_be, left, let_read, resume_steps, stopped, take_up, unread, wrote_since};
pub use spawn::{For, Ready, Wanted, born, prepare, ready};
pub use view::{Used, answer, folder, result_ref, settlement, used};

use crate::{
    contacts,
    error::{Result, refuse},
    letters,
    router::Routes,
    store::{Db, Document, Tx},
    timers::{self, Timer},
    turns,
    workflows::StepOf,
};
use api::{
    CouncilId, ThreadId, Time,
    accounts::Account,
    letters::{HERE, Letter},
    team::{
        Changed, Config, Configure, FolderState, Get, ListModels, OWNER_DEFAULT, PauseOrigin, Profile, ReadResult,
        ResumeTeam, Send, Spawn, StopTeam, Wait,
    },
    threads::{BackgroundWait, Thread, ThreadStatus},
    turns::TurnStatus,
};
use parent::Parent;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const PROFILES: usize = 16;

pub fn routes(routes: &mut Routes) {
    routes.read::<Get>(|view, asked| view::team(view, asked.thread_id));
    // Done in its turn, as what follows it is: a pause that a person takes back at once would come after its end.
    routes.open::<Configure>(
        |app, _, asked| app.write(|tx| configure(tx, asked.thread_id, asked.config.clone())),
        |view, asked| view::team(view, asked.thread_id),
    );
    routes.call::<Spawn, _>(spawn::spawn);
    routes.call::<ListModels, _>(models::list);
    routes.call::<Send, _>(|ctx, asked| async move {
        match ctx.app.read(|view| far::of(view, asked.thread_id, asked.to_thread_id))? {
            Some(away) => far::there::say(ctx, away, asked).await,
            None => ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| send(tx, asked)),
        }
    });
    routes.write::<StopTeam>(pause::stop);
    routes.write::<ResumeTeam>(pause::resume);
    routes.call::<ReadResult, _>(|ctx, asked| async move {
        match ctx.app.read(|view| far::of(view, asked.thread_id, asked.agent_id))? {
            Some(away) => far::there::read(ctx.app, away, asked).await,
            None => ctx.app.read(|view| view::result(view, asked)),
        }
    });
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
    /// Whether it is a pass of a mochi, whose core waits for it.
    #[serde(default)]
    pass: bool,
    /// Whether that pass only answers.
    #[serde(default)]
    sealed: bool,
    /// Whether it has a worktree of its own: one that shares the folder of its parent has the branch of that one.
    #[serde(default)]
    apart: bool,
    /// Whether it works for [somebody else](crate::contacts), who hears of it another way.
    #[serde(default)]
    job: bool,
    /// What its worktree had that was new, when it last ended.
    left: Option<Left>,
    /// When its owner brought it back, after it had been put away as done.
    #[serde(default)]
    kept: Option<Time>,
}

/// What a conversation lets its agent do as a parent.
impl Document for Config {
    const NAME: &str = "team";
    type Id = ThreadId;
}

impl Document for Given {
    const NAME: &str = "child";
    type Id = ThreadId;
}

impl Given {
    /// Whether its parent asked for it as a subagent, and hears of it by letter.
    fn is_member(&self) -> bool {
        self.step.is_none() && !self.job
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Left {
    pub commits: u32,
    pub dirty: bool,
    /// Why nobody could tell, or why it is still there.
    pub error: Option<String>,
}

/// The step of a workflow that a conversation is for.
pub fn step(db: &Db, child: ThreadId) -> Result<Option<StepOf>> {
    Ok(Given::of(db, child)?.step)
}

/// The council on which a conversation sits.
pub fn council(db: &Db, child: ThreadId) -> Result<Option<CouncilId>> {
    Ok(Given::of(db, child)?.council)
}

/// Whether nobody reads a conversation to answer it: that of a member of a council, or a pass of a mochi.
pub fn is_unattended(db: &Db, child: ThreadId) -> Result<bool> {
    let given = Given::of(db, child)?;
    Ok(given.pass || given.council.is_some())
}

/// Whether a conversation is that of a pass, or was.
pub fn is_pass(db: &Db, child: ThreadId) -> Result<bool> {
    Ok(Given::of(db, child)?.pass)
}

/// Whether its token opens nothing, though a person brought it back since: that of a pass that only answers.
pub fn is_sealed(db: &Db, child: ThreadId) -> Result<bool> {
    Ok(Given::of(db, child)?.sealed)
}

/// Whether whoever a conversation works for reads one answer of it: a run, a council or a mochi.
pub fn answers_once(db: &Db, child: ThreadId) -> Result<bool> {
    Ok(is_unattended(db, child)? || step(db, child)?.is_some())
}

/// Whether a conversation may have children at all.
pub fn is_on(db: &Db, root: ThreadId) -> Result<bool> {
    Ok(Config::of(db, root)?.enabled)
}

/// Who paused a team, and when.
pub fn paused(db: &Db, root: ThreadId) -> Result<Option<(PauseOrigin, Time)>> {
    let Config { enabled, paused, paused_by, paused_at, .. } = Config::of(db, root)?;
    let since = (paused_by.unwrap_or(PauseOrigin::Owner), paused_at.unwrap_or(Time(0)));
    Ok((enabled && paused).then_some(since))
}

/// The names of the profiles that a child can have.
pub fn profiles(db: &Db, root: ThreadId) -> Result<Vec<String>> {
    Ok(Config::of(db, root)?.profiles.into_iter().map(|profile| profile.id).collect())
}

fn put_config(tx: &mut Tx, root: ThreadId, config: &Config) -> Result<()> {
    config.put(tx, root)?;
    changed(tx, root);
    contacts::team_changed(tx, root)
}

/// Takes over what a conversation of the core before this one has as a parent, and as a child. Its team waits still if a
/// child that came in first had it [wait](cut).
pub fn take_over(tx: &mut Tx, id: ThreadId, config: Option<Config>, given: Option<Given>) -> Result<()> {
    let waits = paused(tx, id)?.is_some_and(|(by, _)| by == PauseOrigin::Restart);
    config.map_or(Ok(()), |config| config.put(tx, id))?;
    if waits {
        pause::pause(tx, id, PauseOrigin::Restart)?;
    }
    given.map_or(Ok(()), |given| given.put(tx, id))
}

/// Tells whoever looks at a team, or waits for it, to look again.
pub fn changed(tx: &mut Tx, root: ThreadId) {
    tx.emit(&Changed { thread_id: root });
    tx.then(|app| app.stirred.ring());
}

/// Those that work for `root`, on this machine and on others. Who sits on its councils is not among them, nor is a pass
/// of a mochi.
fn children(db: &Db, root: ThreadId) -> Result<Vec<Thread>> {
    Ok([near(db, root)?, far::children(db, root)?].concat())
}

/// Those of them that work here, with those that were put away.
fn near(db: &Db, root: ThreadId) -> Result<Vec<Thread>> {
    let filter = "WHERE parent = ?1 AND data ->> 'councilId' IS NULL AND NOT EXISTS
                    (SELECT 1 FROM documents WHERE id = 'child/' || threads.id
                       AND json_valid(documents.data)
                       AND (documents.data ->> 'council' IS NOT NULL OR documents.data ->> 'pass'))
                  ORDER BY data ->> 'createdAt', rowid";
    db.rows(filter, [root])
}

/// A child of `root`, or the refusal an agent can act on.
fn child(db: &Db, root: ThreadId, id: ThreadId) -> Result<Thread> {
    match db.find::<Thread>(id)? {
        Some(child) if child.parent_thread_id == Some(root) => Ok(child),
        found => {
            if let Some(child) = far::of(db, root, id)?.and_then(|away| away.thread()) {
                return child;
            }
            let what = if found.is_some() {
                "is not a direct delegated child of this thread"
            } else {
                "matches no conversation"
            };
            refuse!("agentId: {id} {what}; boite delegate list shows the ids of this thread's subagents")
        }
    }
}

/// Whether a conversation works for another one, here or elsewhere.
pub fn is_child(db: &Db, thread: &Thread) -> Result<bool> {
    Ok(thread.parent_thread_id.is_some() || far::guest(db, thread.id)?.is_some())
}

/// Whether a child has something left to do, be it to wait for what it left running.
fn is_at_work(child: &Thread) -> bool {
    is_running(child) || child.retry.is_some() || awaits_its_work(child)
}

fn is_running(child: &Thread) -> bool {
    matches!(child.status, ThreadStatus::Queued | ThreadStatus::Running | ThreadStatus::Waiting)
}

/// Whether something that a child left behind may still start a turn of it, whatever its last one said.
fn may_wake(child: &Thread) -> bool {
    child.background_work.is_some() || child.wake.is_some() || !child.pull_request_watches.is_empty()
}

/// Whether its last answer is a checkpoint: what it left running wakes it once that is over.
pub fn awaits_its_work(child: &Thread) -> bool {
    matches!(child.background_wait, Some(BackgroundWait::Waiting { .. }))
}

/// Whether children other than those that wrote these letters will write soon. One whose plan is used up will not.
pub fn others_write(db: &Db, root: ThreadId, letters: &[Letter]) -> Result<bool> {
    let wrote: HashSet<_> = letters.iter().filter_map(|letter| letter.from.thread_id.thread()).collect();
    for child in children(db, root)?.iter().filter(|child| !wrote.contains(&child.id)) {
        // A step of a workflow tells its run.
        if (is_running(child) || is_settling(db, root, child)?) && Given::of(db, child.id)?.is_member() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether a child is done but for its worktree: its result comes once somebody looked at that.
fn is_settling(db: &Db, root: ThreadId, child: &Thread) -> Result<bool> {
    if is_at_work(child) {
        return Ok(false);
    }
    if let Some(away) = far::of(db, root, child.id)? {
        let own = away.state.and_then(|state| state.worktree);
        return Ok(own.is_some_and(|own| own.state == FolderState::Active));
    }
    match turns::last_work(db, child.id)?.filter(|turn| turn.status == TurnStatus::Done) {
        Some(turn) => timers::is_set(db, &Timer::Result(turn.id)),
        None => Ok(false),
    }
}

/// Whether children have something left to do.
pub fn has_work(db: &Db, root: ThreadId) -> Result<bool> {
    for child in children(db, root)?.iter().filter(|child| is_at_work(child)) {
        if !Given::of(db, child.id)?.job {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether somebody here still works for a conversation, which has more to say then. Nobody waits for a pass of a mochi.
pub fn is_awaiting(db: &Db, root: ThreadId) -> Result<bool> {
    let children = "WHERE parent = ?1 AND NOT archived AND NOT EXISTS
                      (SELECT 1 FROM documents WHERE id = 'child/' || threads.id AND json_valid(documents.data)
                         AND documents.data ->> 'pass')";
    Ok(db.rows::<Thread>(children, [root])?.iter().any(is_at_work))
}

/// Whether an agent is not to be told what its team wrote. After a restart it hears it once somebody has it work.
pub fn is_held(db: &Db, reader: &Thread) -> Result<bool> {
    let Config { enabled, paused, paused_by, .. } = Config::of(db, reader.parent_thread_id.unwrap_or(reader.id))?;
    let hears = paused_by == Some(PauseOrigin::Restart) && reader.status == ThreadStatus::Running;
    Ok(paused && !hears || !enabled)
}

/// Writes a letter and has it read, as soon as its reader can.
fn post(tx: &mut Tx, letter: &Letter) -> Result<()> {
    letters::write(tx, letter)?;
    let is_here = letter.to.core_id == HERE;
    let end = if is_here { &letter.to.thread_id } else { &letter.from.thread_id };
    match end.thread() {
        Some(reader) if letter.quiet == Some(true) => {
            changed(tx, reader);
            // What the others said may have waited for this one.
            if letters::waits(tx, reader)? { turns::read_letters(tx, reader) } else { Ok(()) }
        }
        Some(reader) if is_here => turns::read_letters(tx, reader),
        Some(writer) => far::stir(tx, writer),
        None => Ok(()),
    }
}

pub fn configure(tx: &mut Tx, root: ThreadId, mut asked: Config) -> Result<()> {
    let thread = tx.get::<Thread>(root)?;
    if thread.archived || is_child(tx, &thread)? {
        refuse!("delegation.configure requires an unarchived parent thread");
    }
    if asked.profiles.len() > PROFILES {
        refuse!("config: expected enabled, paused and up to {PROFILES} profiles");
    }
    let before = Config::of(tx, root)?;
    for profile in &asked.profiles {
        let id = &profile.id;
        let known = |letter: char| letter.is_ascii_alphanumeric() || letter == '_' || letter == '-';
        if id.is_empty() || id.len() > 64 || !id.chars().all(known) {
            refuse!("profile.id: expected letters, numbers, underscores or hyphens");
        }
        if id == OWNER_DEFAULT {
            refuse!("profile.id: {OWNER_DEFAULT} is reserved for historical subagents; expected another id");
        }
        // One that is there already stays, whatever became of its model, by another name or without a level too.
        let is_kept = |kept: &Profile| {
            let Profile { name, effort, .. } = profile.clone();
            let effort = effort.and(kept.effort.clone());
            *profile == Profile { name, effort, ..kept.clone() }
        };
        if !before.profiles.iter().any(is_kept) {
            check(tx, profile)?;
        }
    }
    if asked.profiles.iter().map(|profile| &profile.id).collect::<HashSet<_>>().len() != asked.profiles.len() {
        refuse!("profile.id: expected unique ids");
    }
    (asked.paused_by, asked.paused_at) = match (asked.paused, before.paused) {
        (false, _) => (None, None),
        (true, true) => (before.paused_by, before.paused_at),
        (true, false) => (Some(PauseOrigin::Owner), Some(tx.now)),
    };
    let halts = !asked.enabled || asked.paused && !before.paused;
    put_config(tx, root, &asked)?;
    if halts { pause::stop_children(tx, root).map(drop) } else { let_read(tx, root) }
}

/// Refuses a profile that this machine cannot run.
fn check(tx: &Tx, profile: &Profile) -> Result<()> {
    let provider = tx.app.providers.get(&profile.provider_id)?;
    let account = tx.get::<Account>(profile.account_id)?;
    if account.provider_id != provider.id {
        refuse!(
            { "says": "account-provider", "account": account.label, "name": provider.name },
            "The account {} is not one of {}.",
            account.label, provider.name
        );
    }
    if profile.model.trim().is_empty() {
        refuse!("A subagent model needs a name.");
    }
    models::check(tx, &provider, profile)
}
