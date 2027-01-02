//! What a client or an agent asks of the runs of a conversation.

use super::{StepOf, advance, at_work, change, control, find, graph, launch, plan, templates, values};
use crate::{
    App, contacts,
    error::{Error, Result, refuse},
    requests::Request,
    router::Ctx,
    store::{Db, Tx, View},
    team::{self, far},
};
use api::{
    RunId, ThreadId, Time,
    threads::{Thread, ThreadParams},
    turns::Usage,
    workflows::{
        Accepted, CheckParams, Checked, EditParams, ExtendParams, GetParams, LaunchedBy, OutputParams, Plan, Run,
        RunStatus, StartParams, Step,
    },
};
use serde_json::json;
use std::{collections::HashMap, time::Duration};

/// How many runs of a conversation can be on their way.
const RUNS: i64 = 3;
/// How many a client sees.
const SHOWN: u32 = 20;
/// How long whoever asked for steps waits for the first ones to be at work, before it hears of them as they are.
const STARTING: Duration = Duration::from_secs(60);

pub fn root_of(db: &Db, thread: ThreadId) -> Result<ThreadId> {
    Ok(db.get::<Thread>(thread)?.parent_thread_id.unwrap_or(thread))
}

pub fn list(view: &View, ThreadParams { thread_id }: ThreadParams) -> Result<Vec<Run>> {
    let filter = "WHERE thread = ?1 ORDER BY data ->> 'createdAt' DESC, rowid DESC LIMIT ?2";
    let runs = view.rows::<Run>(filter, (root_of(view, thread_id)?, SHOWN))?;
    runs.into_iter().map(|run| shown(view, run)).collect()
}

pub fn get(view: &View, GetParams { thread_id, run_id }: GetParams) -> Result<Run> {
    let root = root_of(view, thread_id)?;
    match find(view, &run_id)?.filter(|run| run.root_thread_id == root) {
        Some(run) => shown(view, run),
        None => Err(Error::Invalid(format!("runId: no workflow run {run_id} on this thread"))),
    }
}

/// A run with what is not written with it: why its conversation did not hear of its end, and what it used.
fn shown(db: &Db, mut run: Run) -> Result<Run> {
    let waits = matches!(run.status, RunStatus::Done | RunStatus::Failed) && !run.delivered;
    let is_held = waits && team::paused(db, run.root_thread_id)?.is_some();
    run.delivery_error = is_held.then(|| "Subagents are paused for this thread. Resume them to hand it over.".into());
    with_usage(db, run)
}

/// What one execution of a loop used in one round. The rounds share its key, and mostly its conversation.
fn in_round(
    db: &Db,
    (root, run): &(ThreadId, RunId),
    key: &str,
    since: Option<Time>,
    until: Option<Time>,
) -> Result<Option<Usage>> {
    let turns = "JOIN documents ON documents.id = 'child/' || threads.id
                 WHERE parent = ?1 AND documents.data -> 'step' ->> 'run' = ?2 AND documents.data -> 'step' ->> 'key' = ?3
                   AND turns.data ->> 'startedAt' AND (?4 IS NULL OR turns.finished > ?4)
                   AND (?5 IS NULL OR turns.finished <= ?5)
                 GROUP BY 1";
    let used = team::used(db, "documents.data -> 'step' ->> 'key'", turns, (root, run, key, since, until))?;
    Ok(used.into_iter().find(|used| used.known > 0).map(|used| used.usage))
}

/// What the turns of its steps used, those of the conversations that a retry replaced included.
fn with_usage(db: &Db, mut run: Run) -> Result<Run> {
    let by = "documents.data -> 'step' ->> 'key'";
    let of = (run.root_thread_id, run.id);
    let turns = "JOIN documents ON documents.id = 'child/' || threads.id
                 WHERE parent = ?1 AND documents.data -> 'step' ->> 'run' = ?2
                   AND turns.data ->> 'startedAt' AND turns.data ->> 'finishedAt'
                   AND (turns.data ->> 'usage' IS NOT NULL
                        OR coalesce(turns.data -> 'execution' ->> 'operation', '') != 'compact')
                 GROUP BY 1";
    let used = team::used(db, by, turns, of)?;
    let used = used.into_iter().map(|used| (used.by.clone(), used)).collect::<HashMap<_, _>>();
    let known = |used: &&team::Used| used.known > 0;
    let total = |all: Vec<&team::Used>| all.into_iter().map(|used| used.usage).reduce(|sum, more| sum + more);
    run.usage = total(used.values().filter(known).collect()).unwrap_or_default();
    let elsewhere = advance::executions(&run).filter(|one| one.machine.is_some()).filter_map(|one| one.usage);
    run.usage = elsewhere.fold(run.usage, |sum, more| sum + more);
    for node in &mut run.nodes {
        for one in &mut node.instances {
            let own = one.usage.filter(|_| one.machine.is_some());
            one.usage = own.or_else(|| used.get(&one.key).filter(known).map(|used| used.usage));
        }
        for before in node.previous.iter_mut().flatten().filter(|one| one.machine.is_none()) {
            // Only the last round is kept: what the ones before it used is told from it by when it began.
            let since = before.started_at.filter(|_| node.round > Some(2));
            before.usage = in_round(db, &of, &before.key, since, before.finished_at)?;
        }
        // What ran in no round but this one is told the same way: the last round may have left it out.
        for now in node.instances.iter_mut().filter(|one| node.round > Some(1) && one.machine.is_none()) {
            now.usage = in_round(db, &of, &now.key, node.started_at, None)?;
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
        refuse!(
            { "says": "team-paused", "threadId": thread },
            "subagents are paused for this thread; the owner resumes them in Subagents > Settings"
        );
    }
    Ok((db.get(thread)?, team::profiles(db, thread)?))
}

fn may_start(db: &Db, thread: ThreadId) -> Result<(Thread, Vec<String>)> {
    let root = db.get::<Thread>(thread)?;
    if team::is_child(db, &root)? {
        refuse!("a workflow step or delegated agent cannot start a workflow; ask its parent");
    }
    if root.archived {
        refuse!({ "says": "archived-run", "threadId": thread }, "cannot start a workflow on an archived thread");
    }
    let open = "SELECT count(*) FROM workflows WHERE thread = ?1 AND state IN ('running', 'paused')";
    let open = db.one::<i64>(open, [thread])?.unwrap_or_default();
    if open >= RUNS {
        refuse!(
            { "says": "runs-full", "open": open, "threadId": thread },
            "this thread already has {open} unfinished workflows; stop or finish one first"
        );
    }
    may_plan(db, thread)
}

pub async fn check(ctx: Ctx, asked: CheckParams) -> Result<Checked> {
    let (root, profiles) = ctx.app.read(|view| may_plan(view, root_of(view, asked.thread_id)?))?;
    let (plan, after, _) = plan::check(&asked.plan, &profiles).map_err(Error::Invalid)?;
    can_run(ctx.app, &root, &plan.steps, "steps").await?;
    let graph = plan.steps.iter().zip(&after).map(|(step, after)| graph::link(step, after)).collect::<Vec<_>>();
    Ok(Checked { levels: graph::levels(&graph) })
}

/// Refuses a step that names something this machine cannot run it on, before anything starts.
async fn can_run(app: &'static App, root: &Thread, steps: &[Step], field: &str) -> Result<()> {
    for (i, step) in steps.iter().enumerate() {
        let at = if field == "step" { field.into() } else { format!("{field}[{i}]") };
        if let Some(machine) = &step.machine {
            app.read(|view| far::named(view, machine, &at))?;
            // What it works for has no project of its own.
            if root.agent_session_id.is_some() && step.project.is_none() {
                return Err(Error::Invalid(format!("{at}.project: a mochi must name the project on {machine}")));
            }
            continue;
        }
        if let Some(compute) = &step.compute {
            app.read(|view| contacts::check_offer(view, root.id, &step.id, compute))?;
            continue;
        }
        let is_plain = matches!(step, Step { model: None, effort: None, context: None, project: None, .. });
        if !is_plain && let Err(error) = team::prepare(app, root, launch::wanted(step, false)).await {
            return Err(Error::Invalid(format!("{at} ({}): {}", step.id, error.problem().message)));
        }
    }
    Ok(())
}

pub async fn start(ctx: Ctx, asked: StartParams) -> Result<Run> {
    let StartParams { thread_id, plan, request_id, template_id } = asked;
    let request = Request::new(thread_id, &request_id, &json!([plan, template_id]))?;
    if let Some(run) = ctx.app.read(|view| request.before(view))? {
        return begun(ctx.app, thread_id, &run).await;
    }
    let (root, profiles) = ctx.app.read(|view| may_start(view, thread_id))?;
    let (plan, after, limits) = plan::check(&plan, &profiles).map_err(Error::Invalid)?;
    if let Some(template) = &template_id
        && !ctx.app.read(|view| templates::is_kept(view, template))?
    {
        return Err(Error::Invalid(format!("templateId: no template {template}")));
    }
    can_run(ctx.app, &root, &plan.steps, "steps").await?;
    let by = if ctx.caller.is_agent() { LaunchedBy::Agent } else { LaunchedBy::User };
    let id = ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        // The same request may have come twice at once.
        if let Some(run) = request.before(tx)? {
            return Ok(run);
        }
        may_start(tx, thread_id)?;
        let run = Run { template_id, ..new_run(thread_id, plan, after, limits, by, tx.now) };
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
        delivery_error: None,
        failures_noticed: vec![],
        checkpoints_noticed: vec![],
        usage: Usage::default(),
        created_at: now,
        updated_at: now,
        finished_at: None,
    }
}

/// A run as whoever changed it hears of it: once the steps that can begin have.
pub async fn begun(app: &'static App, thread_id: ThreadId, run: &str) -> Result<Run> {
    let seen = app.stirred.watch(STARTING, || {
        let run = app.read(|view| get(view, GetParams { thread_id, run_id: run.into() }))?;
        let is_begun = !advance::is_starting(&run);
        Ok((run, is_begun))
    });
    Ok(seen.await?.0)
}

pub async fn extend(ctx: Ctx, asked: ExtendParams) -> Result<Run> {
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
        let steps = plan::check_steps(Some(&steps), &profiles, &graph::links(&run), "steps").map_err(Error::Invalid)?;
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

pub async fn edit(ctx: Ctx, asked: EditParams) -> Result<Run> {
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
pub fn output(tx: &mut Tx, OutputParams { thread_id, value }: OutputParams) -> Result<Accepted> {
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
