//! Workflows: an agent plans steps that wait for each other, and the core has a subagent do each of them.
//!
//! A run is one row, the [`Run`] that clients see, and [`change`] is the only way to write it: whatever happened to it
//! is followed by [`advance`](advance::advance), and what that asks for is done in the same transaction. So there is
//! nothing else to remember, and nothing to put right after a crash: the next core has every run [advance](recover).
//!
//! A step at work is a [child](crate::team) of the conversation, whose end comes [here](ended) rather than in a letter.
//! The conversation hears of a run [once it is at rest](news), and the row says what it was told.

mod advance;
mod control;
mod launch;
mod notices;
mod plan;
mod templates;
mod values;

pub use notices::GUIDE;

use crate::{
    App,
    error::{Error, Result, refuse},
    messages,
    router::{Ctx, Routes},
    store::{Db, Row, Tx, View},
    team, turns,
};
use advance::{Act, End, executions};
use api::{
    RunId, ThreadId, Time,
    team::OwnFolder,
    threads::{BackgroundWait, Thread},
    turns::{Operation, Turn, TurnStatus, Usage},
    workflows::{
        Accepted, Changed, Check, CheckParams, Checked, Control, Edit, EditParams, Extend, ExtendParams, Get,
        GetParams, LaunchedBy, List, ListParams, ListTemplates, Output, OutputParams, Plan, RemoveTemplate, Run,
        RunStatus, SaveTemplate, Start, StartParams, Step, StepStatus,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, pin::pin, time::Duration};
use tokio::time::{Instant, timeout_at};

/// How many runs of a conversation can be on their way.
const RUNS: i64 = 3;
/// How many a client sees.
const SHOWN: u32 = 20;
/// How long whoever asked for steps waits for the first ones to be at work, before it hears of them as they are.
const STARTING: Duration = Duration::from_secs(60);

pub fn routes(routes: &mut Routes) {
    routes.read::<List>(list);
    routes.read::<Get>(get);
    routes.call::<Check, _>(check);
    routes.call::<Start, _>(start);
    routes.call::<Extend, _>(extend);
    routes.call::<Edit, _>(edit);
    routes.call::<Control, _>(|ctx, asked| async move {
        ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| control::control(tx, &asked))?;
        begun(ctx.app, asked.thread_id, &asked.run_id).await
    });
    routes.write::<Output>(output);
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
    }
}

/// Which execution a child of a conversation is.
#[derive(Clone, Serialize, Deserialize)]
pub struct StepOf {
    pub run: RunId,
    pub key: String,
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
    let acts = advance::advance(&mut run, tx.now);
    perform(tx, run, acts)
}

/// The row first: what stops or starts in this transaction reads it again.
fn perform(tx: &mut Tx, mut run: Run, acts: Vec<Act>) -> Result<()> {
    run.updated_at = tx.now;
    tx.put(&run)?;
    for act in acts {
        match act {
            Act::Start(key) => {
                let id = run.id;
                tx.then(move |app| drop(tokio::spawn(launch::launch(app, id, key))));
            }
            Act::Ask { thread, text, label } => turns::go_on(tx, thread, Operation::Delegation, text, &label)?,
            Act::Stop(thread) => turns::stop_all(tx, thread)?,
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

/// Runs whose end the conversation has not heard of.
const UNTOLD: &str = "WHERE thread = ?1 AND state IN ('done', 'failed') AND NOT data ->> 'delivered'";

pub fn has_news(db: &Db, root: ThreadId) -> Result<bool> {
    Ok(db.one::<i64>(&format!("SELECT 1 FROM workflows {UNTOLD} LIMIT 1"), [root])?.is_some())
}

/// What a conversation at rest has to hear of one of its runs, and what a person sees in place of that. It counts as
/// heard from here on.
pub fn news(tx: &mut Tx, root: ThreadId) -> Result<Option<(String, String)>> {
    let runs = "WHERE thread = ?1 AND state IN ('running', 'done', 'failed') AND NOT data ->> 'delivered'";
    for mut run in tx.rows::<Run>(runs, [root])? {
        let Some(news) = notices::news(&run) else { continue };
        let Thread { archived, retry, .. } = tx.get(root)?;
        if archived || retry.is_some() || team::paused(tx, root)?.is_some() {
            return Ok(None);
        }
        let said = notices::tell(&mut run, news);
        tx.put(&run)?;
        return Ok(Some(said));
    }
    Ok(None)
}

/// A core starts. Its runs go on, unless somebody closed the last one or it was long ago.
pub fn recover(tx: &mut Tx, closed: bool, old: Time) -> Result<()> {
    for mut run in tx.rows::<Run>("WHERE state = 'running'", [])? {
        let recent = "SELECT 1 FROM runs JOIN threads ON threads.id = runs.id
                       WHERE parent = ?1 AND runs.data ->> 'seen' > ?2 LIMIT 1";
        let is_recent = run.updated_at > old || tx.one::<i64>(recent, (run.root_thread_id, old))?.is_some();
        if closed || !is_recent {
            advance::interrupt(&mut run, tx.now);
        }
        change(tx, run)?;
    }
    Ok(())
}

/// Takes over a run of the core before this one. It is over, for nobody here works on its steps.
pub fn take_over(tx: &mut Tx, mut run: Run, why: &str) -> Result<()> {
    if matches!(run.status, RunStatus::Running | RunStatus::Paused) {
        advance::stop(&mut run, why, tx.now);
    }
    run.delivered = true;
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
    if matches!(child.background_wait, Some(BackgroundWait::Waiting { .. })) {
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

fn root_of(db: &Db, thread: ThreadId) -> Result<ThreadId> {
    Ok(db.get::<Thread>(thread)?.parent_thread_id.unwrap_or(thread))
}

fn list(view: &View, ListParams { thread_id }: ListParams) -> Result<Vec<Run>> {
    let filter = "WHERE thread = ?1 ORDER BY data ->> 'createdAt' DESC, rowid DESC LIMIT ?2";
    let runs = view.rows::<Run>(filter, (root_of(view, thread_id)?, SHOWN))?;
    runs.into_iter().map(|run| with_usage(view, run)).collect()
}

fn get(view: &View, GetParams { thread_id, run_id }: GetParams) -> Result<Run> {
    let root = root_of(view, thread_id)?;
    match find(view, &run_id)?.filter(|run| run.root_thread_id == root) {
        Some(run) => with_usage(view, run),
        None => Err(Error::Invalid(format!("runId: no workflow run {run_id} on this thread"))),
    }
}

/// What the turns of its steps used, those of the conversations that a retry replaced included.
fn with_usage(db: &Db, mut run: Run) -> Result<Run> {
    let by = "documents.data -> 'step' ->> 'key'";
    let turns = "JOIN documents ON documents.id = 'child/' || threads.id
                 WHERE parent = ?1 AND documents.data -> 'step' ->> 'run' = ?2
                   AND turns.data ->> 'startedAt' AND turns.data ->> 'finishedAt'
                   AND coalesce(turns.data -> 'execution' ->> 'operation', '') != 'compact'
                 GROUP BY 1";
    let used = team::used(db, by, turns, (run.root_thread_id, run.id))?;
    let used = used.into_iter().map(|used| (used.by.clone(), used)).collect::<HashMap<_, _>>();
    let known = |used: &&team::Used| used.known > 0;
    let total = |all: Vec<&team::Used>| all.into_iter().map(|used| used.usage).reduce(|sum, more| sum + more);
    run.usage = total(used.values().filter(known).collect()).unwrap_or_default();
    for node in &mut run.nodes {
        for one in &mut node.instances {
            one.usage = used.get(&one.key).filter(known).map(|used| used.usage);
        }
        if node.round.is_some() {
            let own = |used: &&team::Used| used.by.split('#').next() == Some(&node.id);
            node.usage = total(used.values().filter(own).filter(known).collect());
            node.usage_partial = Some(used.values().filter(own).any(|used| used.known < used.turns));
        }
    }
    Ok(run)
}

/// The conversation that runs a plan, once it may, and the names its steps can use.
fn may_plan(db: &Db, thread: ThreadId) -> Result<(Thread, Vec<String>)> {
    if team::paused(db, thread)?.is_some() {
        refuse!("subagents are paused for this thread; the owner resumes them in Subagents > Settings");
    }
    Ok((db.get(thread)?, team::profiles(db, thread)?))
}

fn may_start(db: &Db, thread: ThreadId) -> Result<(Thread, Vec<String>)> {
    let root = db.get::<Thread>(thread)?;
    if root.parent_thread_id.is_some() {
        refuse!("a workflow step or delegated agent cannot start a workflow; ask its parent");
    }
    if root.archived {
        refuse!("cannot start a workflow on an archived thread");
    }
    let open = "SELECT count(*) FROM workflows WHERE thread = ?1 AND state IN ('running', 'paused')";
    let open = db.one::<i64>(open, [thread])?.unwrap_or_default();
    if open >= RUNS {
        refuse!("this thread already has {open} unfinished workflows; stop or finish one first");
    }
    may_plan(db, thread)
}

async fn check(ctx: Ctx, asked: CheckParams) -> Result<Checked> {
    let (root, profiles) = ctx.app.read(|view| may_plan(view, root_of(view, asked.thread_id)?))?;
    let (plan, after, _) = plan::check(&asked.plan, &profiles).map_err(Error::Invalid)?;
    can_run(ctx.app, &root, &plan.steps, "steps").await?;
    let graph = plan.steps.iter().zip(&after).map(|(step, after)| plan::link(step, after)).collect::<Vec<_>>();
    Ok(Checked { levels: plan::levels(&graph) })
}

/// Refuses a step that names something this machine cannot run it on, before anything starts.
async fn can_run(app: &'static App, root: &Thread, steps: &[Step], field: &str) -> Result<()> {
    for (i, step) in steps.iter().enumerate() {
        let is_plain = step.model.is_none() && step.effort.is_none() && step.context.is_none();
        if !is_plain && let Err(error) = team::prepare(app, root, launch::wanted(step, false)).await {
            let at = if field == "step" { field.into() } else { format!("{field}[{i}]") };
            return Err(Error::Invalid(format!("{at} ({}): {}", step.id, error.problem().message)));
        }
    }
    Ok(())
}

/// What a request of this name was for, when it comes again.
pub struct Request {
    name: String,
    /// What it made or changed, and what it said.
    made: String,
}

impl Request {
    pub fn new(of: impl std::fmt::Display, id: &str, said: &Value) -> Result<Self> {
        if id.is_empty() || id.len() > 128 {
            return Err(Error::Invalid("requestId: expected 1 to 128 characters".into()));
        }
        Ok(Self { name: format!("{of}:{id}"), made: format!("{:x}", Sha256::digest(said.to_string())) })
    }

    /// What the same request already made or changed.
    pub fn before(&self, db: &Db) -> Result<Option<String>> {
        let Some(made) = turns::made::<String>(db, Some(&self.name))? else { return Ok(None) };
        match made.split_once(' ') {
            Some((id, said)) if said == self.made => Ok(Some(id.into())),
            _ => refuse!("requestId already used for different content"),
        }
    }

    pub fn remember(&self, tx: &mut Tx, id: impl std::fmt::Display) -> Result<()> {
        turns::remember(tx, Some(&self.name), format!("{id} {}", self.made))
    }
}

async fn start(ctx: Ctx, asked: StartParams) -> Result<Run> {
    let StartParams { thread_id, plan, request_id } = asked;
    let request = Request::new(thread_id, &request_id, &plan)?;
    if let Some(run) = ctx.app.read(|view| request.before(view))? {
        return begun(ctx.app, thread_id, &run).await;
    }
    let (root, profiles) = ctx.app.read(|view| may_start(view, thread_id))?;
    let (plan, after, limits) = plan::check(&plan, &profiles).map_err(Error::Invalid)?;
    can_run(ctx.app, &root, &plan.steps, "steps").await?;
    let by = if matches!(ctx.caller, crate::Caller::Agent(_)) { LaunchedBy::Agent } else { LaunchedBy::User };
    let id = ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        // The same request may have come twice at once.
        if let Some(run) = request.before(tx)? {
            return Ok(run);
        }
        may_start(tx, thread_id)?;
        let run = new_run(thread_id, plan, after, limits, by, tx.now);
        let id = run.id;
        request.remember(tx, id)?;
        change(tx, run)?;
        Ok(id.to_string())
    })?;
    begun(ctx.app, thread_id, &id).await
}

fn new_run(
    root_thread_id: ThreadId,
    plan: Plan,
    after: Vec<Vec<String>>,
    limits: api::workflows::Limits,
    launched_by: LaunchedBy,
    now: Time,
) -> Run {
    Run {
        id: RunId::new(),
        root_thread_id,
        name: plan.name.clone(),
        status: RunStatus::Running,
        nodes: plan.steps.iter().zip(after).map(|(step, after)| control::node(step, after)).collect(),
        plan,
        limits,
        error: None,
        paused_by: None,
        paused_at: None,
        launched_by,
        template_id: None,
        delivered: false,
        failures_noticed: vec![],
        checkpoints_noticed: vec![],
        usage: Usage::default(),
        created_at: now,
        updated_at: now,
        finished_at: None,
    }
}

/// A run as whoever changed it hears of it: once the steps that can begin have.
async fn begun(app: &'static App, thread_id: ThreadId, run: &str) -> Result<Run> {
    let end = Instant::now() + STARTING;
    loop {
        // Before looking, or what happens in between would be missed.
        let mut stirred = pin!(app.stirred.notified());
        stirred.as_mut().enable();
        let run = app.read(|view| get(view, GetParams { thread_id, run_id: run.into() }))?;
        if !advance::is_starting(&run) || timeout_at(end, stirred).await.is_err() {
            return Ok(run);
        }
    }
}

async fn extend(ctx: Ctx, asked: ExtendParams) -> Result<Run> {
    let ExtendParams { thread_id, run_id, steps, request_id } = asked;
    let (app, request) = (ctx.app, Request::new(&run_id, &request_id, &steps)?);
    let read = |db: &Db| {
        let run = control::own(db, ctx.caller, &run_id, thread_id)?;
        if request.before(db)?.is_some() {
            return Ok(None);
        }
        if !advance::is_open(&run) {
            refuse!("the run is {}; only a running or paused run takes new steps", run.status.word());
        }
        let (root, profiles) = may_plan(db, thread_id)?;
        let steps = plan::check_steps(Some(&steps), &profiles, &plan::links(&run), "steps").map_err(Error::Invalid)?;
        Ok(Some((run, root, steps)))
    };
    if let Some((_, root, steps)) = app.read(|view| read(view))? {
        let steps = steps.into_iter().map(|(step, _)| step).collect::<Vec<_>>();
        can_run(app, &root, &steps, "steps").await?;
        app.write_for(ctx.caller, Some(ctx.client), |tx| {
            let Some((mut run, _, steps)) = read(tx)? else { return Ok(()) };
            for (step, after) in steps {
                run.nodes.push(control::node(&step, after));
                run.plan.steps.push(step);
            }
            request.remember(tx, run.id)?;
            change(tx, run)
        })?;
    }
    begun(app, thread_id, &run_id).await
}

async fn edit(ctx: Ctx, asked: EditParams) -> Result<Run> {
    let EditParams { thread_id, run_id, step, request_id } = asked;
    let (app, request) = (ctx.app, Request::new(&run_id, &request_id, &step)?);
    let read = |db: &Db| {
        let run = control::own(db, ctx.caller, &run_id, thread_id)?;
        if request.before(db)?.is_some() {
            return Ok(None);
        }
        let (root, profiles) = may_plan(db, thread_id)?;
        let edited = control::edited(&run, &step, &profiles)?;
        Ok(Some((run, root, edited)))
    };
    if let Some((_, root, (_, step, _))) = app.read(|view| read(view))? {
        can_run(app, &root, &[step], "step").await?;
        app.write_for(ctx.caller, Some(ctx.client), |tx| {
            let Some((mut run, _, (n, step, after))) = read(tx)? else { return Ok(()) };
            run.nodes[n] = control::node(&step, after);
            run.plan.steps[n] = step;
            request.remember(tx, run.id)?;
            change(tx, run)
        })?;
    }
    begun(app, thread_id, &run_id).await
}

/// What a step gives back, said by its agent before its turn ends.
fn output(tx: &mut Tx, OutputParams { thread_id, value }: OutputParams) -> Result<Accepted> {
    let Some(StepOf { run, key }) = team::step(tx, thread_id)? else {
        refuse!("boite workflow output works only inside a workflow step");
    };
    let mut run = tx.get::<Run>(run)?;
    let Some((n, i)) = at_work(&run, &key, thread_id) else { refuse!("step {key} is not running") };
    let shape = run.plan.steps[n].output.as_ref();
    if let Some(wrong) = values::unfit(&value, shape) {
        let expected = shape.map(|shape| format!("; expected shape {}", serde_json::json!(shape))).unwrap_or_default();
        return Err(Error::Invalid(wrong + &expected));
    }
    run.nodes[n].instances[i].output = Some(value);
    run.updated_at = tx.now;
    tx.put(&run)?;
    Ok(Accepted { run_id: run.id, step: key })
}
