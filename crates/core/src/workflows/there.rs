//! Steps that run on another machine of the group, each as a [child there](crate::team::far) of the conversation of the
//! run. It has no conversation here: what its machine last said of it is all that the run goes by, and the row of the
//! execution says what was made of that.

mod say;

use super::{
    StepOf,
    advance::{self, End, INTERRUPTED, RESULT, find, is_open},
    change, launch, notices, perform,
    reading::TASK,
    values::{clip, shaped},
};
use crate::{
    App,
    error::{Result, log},
    store::{Db, Tx},
    team::{
        self,
        far::{Away, steps},
    },
    token,
    words::start,
};
use api::{
    TurnId,
    team::SpawnParams,
    workflows::{Elsewhere, Instance, Run, RunStatus, StepStatus, Taken},
};
use say::{Say, measure, say, used};
use serde_json::json;

/// A reported result this short is all of the answer.
const WHOLE: usize = 3000;
/// The longest reason why a step failed, in characters.
const REASON: usize = 500;

/// Has another machine start an execution, or ask `again` for one that it may have. Whatever comes of that is written
/// in the run.
pub async fn launch(app: &'static App, step: StepOf, again: bool) {
    let told = async {
        let begun = app.write(|tx| if again { asked_again(tx, &step) } else { begin(tx, &step) })?;
        let Some((asked, machine)) = begun else { return Ok(()) };
        let request = asked.request_id.clone();
        let size = asked.task.chars().count();
        let started = if size > TASK {
            Err(crate::Error::Refused(format!(
                "the brief for {machine} is {size} characters with the step's instructions; the limit is {TASK}. Pass \
                 a field rather than a whole output"
            )))
        } else {
            steps::start(app, step.clone(), asked, &machine).await
        };
        app.write(|tx| match started {
            Ok(away) => look(tx, &step, &away.request),
            Err(error) => failed(tx, &step, &request, &error.problem().message),
        })
    };
    if let Err(error) = told.await {
        log!("step {} of {}: {error:?}", step.key, step.run);
    }
}

/// The execution is at work from here on, for all that anybody knows.
fn begin(tx: &mut Tx, step: &StepOf) -> Result<Option<(SpawnParams, String)>> {
    let Some((mut run, (n, i))) = launch::due(tx, step.run, &step.key)? else { return Ok(None) };
    let root = run.root_thread_id;
    if team::paused(tx, root)?.is_some() {
        return change(tx, run).map(|()| None);
    }
    let Some(name) = run.plan.steps[n].machine.clone() else { return Ok(None) };
    let one = &mut run.nodes[n].instances[i];
    let is_cut = one.error.as_deref() == Some(INTERRUPTED);
    let (attempts, started_at) = (one.attempts, one.started_at);
    advance::begin(one, tx.now);
    one.started_at = started_at.or(one.started_at);
    match one.machine.take() {
        // This core left while it was at work: its machine still has it.
        Some(there) if is_cut => (one.machine, one.attempts) = (Some(there), attempts),
        before => {
            one.attempts = attempts + 1;
            let request_id = format!("wf-{}", token::hash(json!([run.id, one.key, one.attempts]).to_string()));
            one.machine = Some(Elsewhere {
                name,
                core_id: None,
                request_id,
                child_id: None,
                turn_id: None,
                corrections: 0,
                correction: None,
                accepted: None,
                usage_ledger: None,
            });
            before.map_or(Ok(()), |before| steps::stop(tx, root, &before.request_id))?;
        }
    }
    let asked = asked(&run, n, i);
    change(tx, run)?;
    Ok(asked)
}

fn asked_again(db: &Db, step: &StepOf) -> Result<Option<(SpawnParams, String)>> {
    let run = db.find::<Run>(step.run)?.filter(is_open);
    let place = run.as_ref().and_then(|run| find(run, &step.key));
    let at_work = |(n, i): (usize, usize)| {
        let run = run.as_ref()?;
        (run.nodes[n].instances[i].status == StepStatus::Running).then(|| asked(run, n, i)).flatten()
    };
    Ok(place.and_then(at_work))
}

/// What is asked for an execution. It is the same however often it is asked.
fn asked(run: &Run, n: usize, i: usize) -> Option<(SpawnParams, String)> {
    let (step, one) = (run.plan.steps[n].clone(), &run.nodes[n].instances[i]);
    let machine = step.machine?;
    let asked = SpawnParams {
        thread_id: run.root_thread_id,
        task: notices::task(run, n, one),
        title: Some(notices::title(run, n, i)),
        request_id: one.machine.as_ref()?.request_id.clone(),
        context: step.context,
        worktree: step.worktree,
        machine: Some(machine.clone()),
        project: step.project,
        profile_id: step.profile,
        model: step.model,
        effort: step.effort,
        speed: None,
    };
    Some((asked, machine))
}

/// The core starts, and may not know what became of what it had asked for, or read.
pub fn recover(tx: &mut Tx, run: &Run) {
    if run.status != RunStatus::Running {
        return;
    }
    for one in advance::executions(run).filter(|one| one.machine.is_some() && one.status == StepStatus::Running) {
        let step = StepOf { run: run.id, key: one.key.clone() };
        tx.then(move |app| drop(host::task::spawn(launch(app, step, true))));
    }
}

/// Goes by what is known of a child, all that was on its way for it being lost.
fn look(tx: &mut Tx, step: &StepOf, request: &str) -> Result<()> {
    let Some(run) = tx.find::<Run>(step.run)? else { return Ok(()) };
    let root = run.root_thread_id;
    let Some((n, i)) = place(&run, step, request) else {
        // Stopped, or begun anew, while it was asked for.
        return steps::stop(tx, root, request);
    };
    let one = &run.nodes[n].instances[i];
    if !is_open(&run) || one.status != StepStatus::Running {
        return steps::stop(tx, root, request);
    }
    if one.machine.as_ref().is_some_and(|there| there.correction.is_some()) {
        correct(tx, step, request);
        return Ok(());
    }
    let Some(mut away) = steps::find(tx, root, request)? else { return Ok(()) };
    if let Some(work) = &mut away.work {
        work.reading = None;
    }
    heard(tx, &away)
}

/// The execution that a request was for, if no other one took its place.
fn place(run: &Run, step: &StepOf, request: &str) -> Option<(usize, usize)> {
    find(run, &step.key)
        .filter(|(n, i)| run.nodes[*n].instances[*i].machine.as_ref().is_some_and(|there| there.request_id == request))
}

/// A machine said how a child stands. Its turn may be judged by that, once.
pub fn heard(tx: &mut Tx, away: &Away) -> Result<()> {
    let (Some(work), Some(state), Some(child)) = (&away.work, &away.state, away.child) else { return Ok(()) };
    let Some(mut run) = tx.find::<Run>(work.step.run)? else { return Ok(()) };
    let Some((n, i)) = place(&run, &work.step, &away.request) else { return Ok(()) };
    let thread = state.thread.read()?;
    let is_at_work = is_open(&run) && run.nodes[n].instances[i].status == StepStatus::Running;
    let is_stopped = run.status == RunStatus::Stopped;
    let one = &mut run.nodes[n].instances[i];
    let before = serde_json::to_string(one)?;
    if state.worktree.is_some() {
        one.worktree = state.worktree.clone();
    }
    if let Some((turn, usage)) = used(one, away, state, is_at_work, is_stopped) {
        measure(one, turn, usage);
    }
    let say = if is_at_work {
        (one.provider_id, one.account_id) = (Some(thread.provider_id.clone()), Some(thread.account_id));
        (one.model, one.effort) = (thread.model.clone(), thread.effort.clone());
        one.context_mode = thread.context_mode.clone();
        if let Some(there) = &mut one.machine {
            (there.name, there.core_id) = (away.name.clone(), Some(away.machine.clone()));
            there.child_id = Some(child);
        }
        let cut = work.interruption.as_ref();
        say(one, run.plan.steps[n].output.as_ref(), state, &thread, cut)
    } else {
        Say::Nothing
    };
    let one = &mut run.nodes[n].instances[i];
    match say {
        Say::Nothing => {
            if serde_json::to_string(one)? != before {
                perform(tx, run, vec![])?;
            }
            Ok(())
        }
        Say::End(end) => {
            judged(one, state.last_turn.as_ref().map(|turn| turn.id));
            advance::ended(&mut run, (n, i), end, tx.now);
            change(tx, run)
        }
        Say::Take => {
            let Some(Taken { turn_id, result, output }) = one.machine.as_mut().and_then(|it| it.accepted.take()) else {
                return Ok(());
            };
            judged(one, Some(turn_id));
            (one.result, one.output) = (result, Some(output));
            (one.status, one.finished_at) = (StepStatus::Done, Some(tx.now));
            change(tx, run)
        }
        Say::Read { turn, early } => {
            perform(tx, run, vec![])?;
            match &state.result {
                Some(result) if result.chars().count() < WHOLE => read(tx, away, turn, early, result.clone()),
                None if !early => read(tx, away, turn, early, String::new()),
                _ if work.reading == Some((turn, early)) => Ok(()),
                _ => {
                    let mut away = away.clone();
                    if let Some(work) = &mut away.work {
                        work.reading = Some((turn, early));
                    }
                    tx.put(&away)?;
                    tx.then(move |app| drop(host::task::spawn(fetch(app, away, turn, early))));
                    Ok(())
                }
            }
        }
    }
}

fn judged(one: &mut Instance, turn: Option<TurnId>) {
    if let Some(there) = &mut one.machine {
        there.turn_id = turn.or(there.turn_id);
    }
}

/// Asks for all of an answer. What is known of it has to do if it does not come.
async fn fetch(app: &'static App, away: Away, turn: TurnId, early: bool) {
    let answer = steps::answer(app, &away, turn).await.unwrap_or_else(|error| {
        log!("answer of {turn} on {}: {}", away.name, error.problem().message);
        away.state.as_ref().and_then(|state| state.result.clone()).unwrap_or_default()
    });
    if let Err(error) = app.write(|tx| read(tx, &away, turn, early, answer)) {
        log!("answer of {turn} on {}: {error:?}", away.name);
    }
}

/// A turn answered this. `early` is one that left work running: that is only stopped for a result.
fn read(tx: &mut Tx, asked: &Away, turn: TurnId, early: bool, answer: String) -> Result<()> {
    let (root, request) = (asked.parent, &asked.request);
    let Some(away) = steps::find(tx, root, request)? else { return Ok(()) };
    let (Some(work), Some(state)) = (&away.work, &away.state) else { return Ok(()) };
    let Some(mut run) = tx.find::<Run>(work.step.run)? else { return Ok(()) };
    let Some((n, i)) = place(&run, &work.step, request) else { return Ok(()) };
    let one = &run.nodes[n].instances[i];
    // It may have begun another one meanwhile, whose answer is the one that counts.
    let is_last = state.last_turn.as_ref().is_some_and(|last| last.id == turn) && !state.restarting;
    let is_judged = one.machine.as_ref().is_none_or(|it| it.turn_id == Some(turn) || it.accepted.is_some());
    if !is_last || is_judged || !is_open(&run) || one.status != StepStatus::Running {
        return Ok(());
    }
    if early {
        let shape = run.plan.steps[n].output.as_ref();
        let Some(Ok(output)) = shape.map(|shape| shaped(&answer, shape)) else { return Ok(()) };
        if let Some(there) = &mut run.nodes[n].instances[i].machine {
            there.accepted = Some(Taken { turn_id: turn, result: Some(clip(&answer, RESULT)), output });
        }
        perform(tx, run, vec![])?;
        steps::stop(tx, root, request)?;
        return heard(tx, &away);
    }
    judged(&mut run.nodes[n].instances[i], Some(turn));
    advance::ended(&mut run, (n, i), End::Answer(answer), tx.now);
    let is_wrong = run.nodes[n].instances[i].machine.as_ref().is_some_and(|there| there.correction.is_some());
    change(tx, run)?;
    if is_wrong {
        correct(tx, &work.step, request);
    }
    Ok(())
}

/// Sends what a step has to be told of the shape of its answer. Its machine takes it once.
fn correct(tx: &mut Tx, step: &StepOf, request: &str) {
    let (step, request) = (step.clone(), request.to_string());
    tx.then(move |app| {
        host::task::spawn(async move {
            if let Err(error) = send(app, &step, &request).await {
                log!("step {} of {}: {error:?}", step.key, step.run);
            }
        });
    });
}

async fn send(app: &'static App, step: &StepOf, request: &str) -> Result<()> {
    let known = app.read(|view| {
        let Some(run) = view.find::<Run>(step.run)? else { return Ok(None) };
        let place = place(&run, step, request);
        let asked = place.and_then(|(n, i)| run.nodes[n].instances[i].machine.as_ref()?.correction.clone());
        Ok(steps::find(view, run.root_thread_id, request)?.zip(asked))
    })?;
    let Some((away, asked)) = known else { return Ok(()) };
    let sent = steps::correct(app, &away, asked).await;
    app.write(|tx| {
        if let Err(error) = sent {
            return failed(tx, step, request, &format!("output retry: {}", error.problem().message));
        }
        let Some(mut run) = tx.find::<Run>(step.run)? else { return Ok(()) };
        let Some((n, i)) = place(&run, step, request) else { return Ok(()) };
        if let Some(there) = &mut run.nodes[n].instances[i].machine {
            there.correction = None;
        }
        perform(tx, run, vec![])?;
        // Its turn may be over already.
        steps::find(tx, away.parent, request)?.map_or(Ok(()), |away| heard(tx, &away))
    })
}

/// A child is gone, or its machine is.
pub fn lost(tx: &mut Tx, away: &Away, why: &str) -> Result<()> {
    away.work.as_ref().map_or(Ok(()), |work| failed(tx, &work.step, &away.request, why))
}

/// An execution ends without a result, if it is still the one at work.
fn failed(tx: &mut Tx, step: &StepOf, request: &str, why: &str) -> Result<()> {
    let Some(mut run) = tx.find::<Run>(step.run)? else { return Ok(()) };
    let Some((n, i)) = place(&run, step, request) else { return Ok(()) };
    let one = &run.nodes[n].instances[i];
    if one.status != StepStatus::Running {
        return Ok(());
    }
    if one.machine.as_ref().is_some_and(|there| there.child_id.is_none()) {
        // It may have started all the same.
        steps::stop(tx, run.root_thread_id, request)?;
    }
    advance::ended(&mut run, (n, i), End::Failed(start(why, REASON)), tx.now);
    change(tx, run)
}
