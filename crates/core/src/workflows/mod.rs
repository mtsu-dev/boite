//! Workflows: an agent plans steps that wait for each other, and the core has a subagent do each of them.
//!
//! A run is one row, the [`Run`] that clients see, and [`change`] is the only way to write it: whatever happened to it
//! is followed by [`advance`](advance::advance), and what that asks for is done in the same transaction. So there is
//! nothing else to remember, and nothing to put right after a crash: the next core has every run [advance](recover).
//!
//! A step at work is a [child](crate::team) of the conversation, whose end comes [here](ended) rather than in a letter, or
//! [a job](lent) of the conversation on the machine of somebody else.
//! The conversation hears of a run [once it is at rest](news), and the row says what it was told.

mod advance;
mod asked;
mod control;
mod graph;
mod launch;
mod lent;
mod notices;
mod open;
mod plan;
mod reading;
mod summary;
mod templates;
pub mod there;
mod values;

pub use lent::heard as job_changed;
pub use templates::take_over as take_over_templates;

use crate::{
    contacts,
    error::{Error, Result},
    messages, mochis,
    router::Routes,
    store::{Db, Row, Tx},
    team::{self, far},
    timers::{self, Timer},
    turns,
};
use advance::{Act, End, executions};
use api::{
    RunId, ThreadId, Time,
    team::OwnFolder,
    threads::Thread,
    turns::{Operation, Turn, TurnStatus},
    workflows::{
        Changed, Check, Control, Edit, Extend, Get, LaunchedBy, List, ListTemplates, Output, RemoveTemplate, Run,
        RunStatus, SaveTemplate, Start, StepStatus,
    },
};
use asked::begun;
use serde::{Deserialize, Serialize};

pub fn routes(routes: &mut Routes) {
    routes.read::<List>(asked::list);
    routes.read::<Get>(asked::get);
    routes.call::<Check, _>(asked::check);
    routes.call::<Start, _>(asked::start);
    routes.call::<Extend, _>(asked::extend);
    routes.call::<Edit, _>(asked::edit);
    routes.call::<Control, _>(|ctx, asked| async move {
        ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| control::control(tx, &asked))?;
        begun(ctx.app, asked.thread_id, &asked.run_id).await
    });
    routes.write::<Output>(asked::output);
    routes.read::<ListTemplates>(templates::list);
    routes.write::<SaveTemplate>(templates::save);
    routes.write::<RemoveTemplate>(templates::remove);
}

impl Row for Run {
    const TABLE: &'static str = "workflows";
    const NAME: &'static str = "workflow run";
    type Id = RunId;

    fn id(&self) -> RunId {
        self.id
    }

    fn written(&self, _json: String, tx: &mut Tx) {
        tx.emit(&Changed { thread_id: self.root_thread_id, run_id: self.id });
        // The conversation of a step shows the run as well.
        executions(self).filter_map(|one| one.thread_id).for_each(|thread_id| {
            tx.emit(&Changed { thread_id, run_id: self.id });
        });
        team::changed(tx, self.root_thread_id);
        if self.status == RunStatus::Done {
            executions(self).filter_map(|one| one.thread_id).for_each(|step| tx.look_at(step));
        }
    }
}

/// Which execution a child of a conversation is.
#[derive(Clone, Serialize, Deserialize)]
pub struct StepOf {
    pub run: RunId,
    pub key: String,
}

/// The commit that the worktree of a step was made from the last time it was tried.
pub fn start_before(db: &Db, child: ThreadId) -> Result<Option<String>> {
    let Some(StepOf { run, key }) = team::step(db, child)? else { return Ok(None) };
    let Some(run) = db.find::<Run>(run)? else { return Ok(None) };
    let before = executions(&run).find(|one| one.key == key).and_then(|one| one.previous_attempts.last());
    let before = before.map(|before| db.find::<Thread>(before.thread_id)).transpose()?.flatten();
    Ok(before.and_then(|before| before.worktree_start).map(|start| start.commit))
}

/// Writes a run after something happened to it, with all that follows from that.
fn change(tx: &mut Tx, mut run: Run) -> Result<()> {
    if run.status == RunStatus::Running
        && let Some((by, at)) = team::paused(tx, run.root_thread_id)?
    {
        // Whoever may lift the pause of the team may then have the run go on.
        let why = "Subagents are paused for this thread. Resume to continue.".into();
        advance::pause(&mut run, by, at, Some(why));
    }
    let mut acts = advance::advance(&mut run, tx.now);
    for act in &mut acts {
        if let Act::Ask { thread, .. } = act
            && let Some(key) = begin_anew(tx, &mut run, *thread)?
        {
            *act = Act::Start(key);
        }
    }
    perform(tx, run, acts)
}

/// An execution whose conversation was put away meanwhile gets another one. Says which one that is.
fn begin_anew(db: &Db, run: &mut Run, thread: ThreadId) -> Result<Option<String>> {
    if !db.get::<Thread>(thread)?.archived {
        return Ok(None);
    }
    let mut all = run.nodes.iter_mut().flat_map(|node| &mut node.instances);
    let Some(one) = all.find(|one| one.thread_id == Some(thread)) else { return Ok(None) };
    one.previous_attempts.extend(open::attempt(one));
    (one.status, one.attempts, one.thread_id, one.started_at) = (StepStatus::Waiting, 0, None, None);
    Ok(Some(one.key.clone()))
}

/// The row first: what stops or starts in this transaction reads it again.
fn perform(tx: &mut Tx, mut run: Run, acts: Vec<Act>) -> Result<()> {
    run.updated_at = tx.now;
    tx.put(&run)?;
    for act in acts {
        match act {
            Act::Start(key) => {
                let id = run.id;
                tx.then(move |app| drop(host::task::spawn(launch::launch(app, id, key))));
            }
            Act::StopThere(request) => far::steps::stop(tx, run.root_thread_id, &request)?,
            Act::Ask { thread, text, label } => turns::go_on(tx, thread, Operation::Delegation, text, &label)?,
            Act::Stop(thread) => turns::stop_all(tx, thread)?,
            Act::GiveUp(job) => contacts::drop_job(tx, &job.job_id, format!("stop-{}", job.request_id))?,
            Act::Tell => turns::read_letters(tx, run.root_thread_id)?,
        }
    }
    Ok(())
}

fn stop_run(tx: &mut Tx, mut run: Run, reason: &str) -> Result<()> {
    let acts = advance::stop(&mut run, reason, tx.now);
    perform(tx, run, acts)
}

/// Ends all that a conversation has on its way. Says whether there was anything.
pub fn stop(tx: &mut Tx, root: ThreadId, reason: &str) -> Result<bool> {
    let open = tx.rows::<Run>("WHERE thread = ?1 AND state IN ('running', 'paused')", [root])?;
    let any = !open.is_empty();
    open.into_iter().try_for_each(|run| stop_run(tx, run, reason))?;
    Ok(any)
}

/// Has the runs go on that were paused, as far as the caller may. The others stay as they are.
pub fn resume(tx: &mut Tx, root: ThreadId) -> Result<Vec<RunId>> {
    let mut resumed = vec![];
    for run in tx.rows::<Run>("WHERE thread = ?1 AND state = 'paused'", [root])? {
        let id = run.id;
        if control::own(tx, tx.caller, &id.to_string(), root).is_err() {
            continue;
        }
        match control::resume(tx, run) {
            Ok(()) => resumed.push(id),
            Err(Error::Refused(_)) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(resumed)
}

/// Whether a conversation has a run that is not over.
pub fn has_open(db: &Db, root: ThreadId) -> Result<bool> {
    let open = "SELECT 1 FROM workflows WHERE thread = ?1 AND state IN ('running', 'paused') LIMIT 1";
    Ok(db.one::<i64>(open, [root])?.is_some())
}

/// Whether a run of a conversation works now. A paused one waits for nobody but a person, and ends with the conversation.
pub fn is_at_work(db: &Db, root: ThreadId) -> Result<bool> {
    let running = "SELECT 1 FROM workflows WHERE thread = ?1 AND state = 'running' LIMIT 1";
    Ok(db.one::<i64>(running, [root])?.is_some())
}

/// Whether a conversation is one of a run that somebody paused.
pub fn is_paused(db: &Db, child: ThreadId) -> Result<bool> {
    let Some(step) = team::step(db, child)? else { return Ok(false) };
    Ok(db.find::<Run>(step.run)?.is_some_and(|run| run.status == RunStatus::Paused))
}

/// Whether the agent of a conversation started the run of a step, and not a person.
pub fn is_of_agent(db: &Db, step: &StepOf) -> Result<bool> {
    Ok(db.find::<Run>(step.run)?.is_some_and(|run| run.launched_by == LaunchedBy::Agent))
}

/// The first run that has something to say to a conversation that may hear it.
fn teller(db: &Db, root: ThreadId) -> Result<Option<(Run, notices::News)>> {
    let runs = "WHERE thread = ?1 AND state IN ('running', 'done', 'failed') AND NOT data ->> 'delivered'";
    let mut runs = db.rows::<Run>(runs, [root])?.into_iter();
    let Some(told) = runs.find_map(|run| notices::news(&run).map(|news| (run, news))) else { return Ok(None) };
    let is_held = db.get::<Thread>(root)?.archived || team::paused(db, root)?.is_some();
    Ok((!is_held).then_some(told))
}

pub fn tells(db: &Db, root: ThreadId) -> Result<bool> {
    Ok(teller(db, root)?.is_some())
}

/// What a conversation at rest has to hear of one of its runs, and what a person sees in place of that. It counts as
/// heard from here on.
pub fn news(tx: &mut Tx, root: ThreadId) -> Result<Option<(String, String)>> {
    let Some((mut run, news)) = teller(tx, root)? else { return Ok(None) };
    if tx.get::<Thread>(root)?.retry.is_some() || mochis::holds(tx, root, mochis::Source::Team)? {
        return Ok(None);
    }
    let said = notices::tell(&mut run, news);
    tx.put(&run)?;
    Ok(Some(said))
}

/// A core starts. Its runs go on, unless somebody closed the last one or it was long ago.
pub fn recover(tx: &mut Tx, closed: bool, old: Time) -> Result<()> {
    for run in tx.rows::<Run>("INDEXED BY workflows_running WHERE state = 'running'", [])? {
        let recent = "SELECT 1 FROM runs JOIN threads ON threads.id = runs.id
                       WHERE parent = ?1 AND runs.data ->> 'seen' > ?2 LIMIT 1";
        let is_recent = run.updated_at > old || tx.one::<i64>(recent, (run.root_thread_id, old))?.is_some();
        go_on(tx, run, !closed && is_recent)?;
    }
    Ok(())
}

fn go_on(tx: &mut Tx, mut run: Run, is_recent: bool) -> Result<()> {
    if !is_recent {
        advance::interrupt(&mut run, tx.now);
    }
    there::recover(tx, &run);
    change(tx, run)
}

/// The runs that a conversation started in the core before this one go on, once it is here with all who work on them.
pub fn came_in(tx: &mut Tx, root: ThreadId, is_recent: bool) -> Result<()> {
    for run in tx.rows::<Run>("WHERE thread = ?1 AND state = 'running'", [root])? {
        let steps = run.nodes.iter().flat_map(|node| &node.instances);
        let at_work = steps.filter(|one| one.status == StepStatus::Running).filter_map(|one| one.thread_id);
        let at_work = at_work.collect::<Vec<_>>();
        go_on(tx, run, is_recent)?;
        at_work.into_iter().try_for_each(|step| counts(tx, step))?;
    }
    Ok(())
}

/// The turn of a step that was over before its run could hear of it is looked at now.
fn counts(tx: &mut Tx, step: ThreadId) -> Result<()> {
    let is_over = tx.find::<Thread>(step)?.is_some_and(|thread| thread.retry.is_none()) && turns::is_free(tx, step)?;
    let last = if is_over { turns::last_work(tx, step)? } else { None };
    last.map_or(Ok(()), |turn| timers::set(tx, &Timer::Result(turn.id), tx.now))
}

/// Takes over a run of the core before this one. If there is a reason `why`, it is over: nobody here works on its steps.
/// Whoever has not heard of one that ended before `old` never will.
pub fn take_over(tx: &mut Tx, mut run: Run, why: Option<&str>, old: Time) -> Result<()> {
    let is_open = matches!(run.status, RunStatus::Running | RunStatus::Paused);
    if let Some(why) = why.filter(|_| is_open) {
        advance::stop(&mut run, why, tx.now);
    } else if is_open {
        lent::take_over(tx, &mut run, tx.now)?;
    }
    run.delivered |= why.is_some() || !is_open && run.updated_at < old;
    tx.put(&run)
}

/// Whether a turn is the answer of a step, whatever that left running.
pub fn has_answered(db: &Db, step: &StepOf, turn: &Turn) -> Result<bool> {
    let Some(run) = db.find::<Run>(step.run)? else { return Ok(false) };
    let Some((n, i)) = at_work(&run, &step.key, turn.thread_id) else { return Ok(false) };
    if turn.status != TurnStatus::Done || run.nodes[n].instances[i].output.is_some() {
        return Ok(turn.status == TurnStatus::Done);
    }
    let answer = messages::answer(db, turn.id)?.unwrap_or_default();
    Ok(run.plan.steps[n].output.as_ref().is_some_and(|shape| values::shaped(&answer, shape).is_ok()))
}

/// What the agent of a step is told of it, until that is over.
pub fn role(db: &Db, step: &StepOf, thread: ThreadId) -> Result<Option<String>> {
    let Some(run) = db.find::<Run>(step.run)? else { return Ok(None) };
    let place = current(&run, &step.key, thread).map(|(n, i)| (n, &run.nodes[n].instances[i]));
    let open = place.filter(|(_, one)| matches!(one.status, StepStatus::Waiting | StepStatus::Running));
    Ok(open.map(|(n, one)| notices::role(&run, n, one)))
}

/// The execution that this conversation works on.
fn at_work(run: &Run, key: &str, thread: ThreadId) -> Option<(usize, usize)> {
    current(run, key, thread).filter(|(n, i)| run.nodes[*n].instances[*i].status == StepStatus::Running)
}

/// The one that it is for, if no other conversation has taken its place.
fn current(run: &Run, key: &str, thread: ThreadId) -> Option<(usize, usize)> {
    advance::find(run, key).filter(|(n, i)| run.nodes[*n].instances[*i].thread_id == Some(thread))
}

/// A turn of a child is over. Says whether that was for its run: what a step does once it is over is for whoever wrote
/// to it, as with any other child.
pub fn ended(tx: &mut Tx, step: &StepOf, turn: &Turn, child: &Thread, own: Option<OwnFolder>) -> Result<bool> {
    let Some(mut run) = tx.find::<Run>(step.run)? else { return Ok(false) };
    let Some(place) = at_work(&run, &step.key, child.id) else {
        return Ok(!is_later(&run, step, turn));
    };
    if team::awaits_its_work(child) {
        return Ok(true);
    }
    let end = match turn.status {
        TurnStatus::Stopped => End::Stopped,
        TurnStatus::Error => End::Failed(turn.error.clone().unwrap_or_else(|| "The turn failed".into())),
        TurnStatus::Done | TurnStatus::Queued | TurnStatus::Running => {
            End::Answer(messages::answer(tx, turn.id)?.unwrap_or_default())
        }
    };
    advance::ended(&mut run, place, end, tx.now);
    run.nodes[place.0].instances[place.1].worktree = own;
    change(tx, run)?;
    Ok(true)
}

/// Whether a turn was asked for after the part of its conversation in the run was over.
fn is_later(run: &Run, step: &StepOf, turn: &Turn) -> bool {
    let all = run.nodes.iter().flat_map(|node| node.instances.iter().chain(node.previous.iter().flatten()));
    let mut over = all.filter(|one| one.key == step.key).flat_map(|one| {
        let before = one.previous_attempts.iter().map(|before| (Some(before.thread_id), before.finished_at));
        before.chain([(one.thread_id, one.finished_at)])
    });
    let over = over.find(|(thread, _)| *thread == Some(turn.thread_id)).and_then(|(_, at)| at);
    over.is_some_and(|at| turn.queued_at >= at)
}

/// Whether the last turn of the conversation of a step came after the step was over: it answers the parent.
pub fn was_sent_back(db: &Db, step: &StepOf, last: Option<&Turn>) -> Result<bool> {
    let (Some(run), Some(last)) = (db.find::<Run>(step.run)?, last) else { return Ok(false) };
    Ok(is_later(&run, step, last))
}

pub fn is_done(db: &Db, step: &StepOf) -> Result<bool> {
    Ok(db.find::<Run>(step.run)?.is_some_and(|run| run.status == RunStatus::Done))
}

/// Whether somebody ended the run of a step, and with it what that was to do.
pub fn is_stopped(db: &Db, step: &StepOf) -> Result<bool> {
    Ok(db.find::<Run>(step.run)?.is_none_or(|run| run.status == RunStatus::Stopped))
}

/// What a step had left running ended without waking it: that is all it will say. Says whether it is one at work.
pub fn lost(tx: &mut Tx, step: &StepOf, child: ThreadId, why: Option<String>) -> Result<bool> {
    let Some(mut run) = tx.find::<Run>(step.run)? else { return Ok(false) };
    let Some(place) = at_work(&run, &step.key, child) else { return Ok(false) };
    advance::ended(&mut run, place, why.map_or(End::Stopped, End::Failed), tx.now);
    change(tx, run)?;
    Ok(true)
}

/// A turn begins in the conversation of a step. If the step broke, somebody sent it back to work.
pub fn taken_up(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let Some(step) = team::step(tx, turn.thread_id)? else { return Ok(()) };
    let Some(mut run) = tx.find::<Run>(step.run)? else { return Ok(()) };
    match current(&run, &step.key, turn.thread_id) {
        Some(place) if advance::take_back(&mut run, place, tx.now) => change(tx, run),
        _ => Ok(()),
    }
}

/// The run that these letters name.
fn find(db: &Db, id: &str) -> Result<Option<Run>> {
    id.parse::<RunId>().map_or(Ok(None), |id| db.find(id))
}
