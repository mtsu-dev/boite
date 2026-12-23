//! An execution gets a conversation, which takes a moment: what it runs on has to be chosen, and its folder placed.

use super::{StepOf, advance, change, lent, notices, there};
use crate::{
    App,
    error::{Result, log},
    store::{Db, Document},
    team::{self, Wanted},
    turns,
};
use api::{
    RunId,
    threads::Thread,
    turns::Operation,
    workflows::{Run, Step},
};

/// What a step names of what it is to run on.
pub fn wanted(step: &Step, worktree: bool) -> Wanted {
    let Step { profile, model, effort, context, project, .. } = step.clone();
    Wanted { profile_id: profile, model, effort, speed: None, context, mode: None, worktree, project }
}

/// Starts an execution that waited for its turn, or says in the run why it cannot. Asked twice, it starts once.
pub async fn launch(app: &'static App, run: RunId, key: String) {
    let is_elsewhere =
        app.read(|view| Ok(due(view, run, &key)?.is_some_and(|(run, (n, _))| run.plan.steps[n].machine.is_some())));
    if is_elsewhere.unwrap_or_default() {
        return there::launch(app, StepOf { run, key }, false).await;
    }
    let Err(error) = begin(app, run, &key).await else { return };
    let why = error.problem().message;
    let told = app.write(|tx| {
        let Some((mut run, place)) = due(tx, run, &key)? else { return Ok(()) };
        let now = tx.now;
        run.nodes[place.0].instances[place.1].started_at = Some(now);
        advance::ended(&mut run, place, advance::End::Failed(why), now);
        change(tx, run)
    });
    if let Err(error) = told {
        log!("step {key} of {run}: {error:?}");
    }
}

/// The run and the place in it of an execution that may begin now.
pub fn due(db: &Db, run: RunId, key: &str) -> Result<Option<(Run, (usize, usize))>> {
    let Some(run) = db.find::<Run>(run)? else { return Ok(None) };
    let place = advance::due(&run).into_iter().find(|(n, i)| {
        let one = &run.nodes[*n].instances[*i];
        one.key == key && one.thread_id.is_none()
    });
    Ok(place.map(|place| (run, place)))
}

async fn begin(app: &'static App, id: RunId, key: &str) -> Result<()> {
    let read = |db: &Db| {
        let Some((run, place)) = due(db, id, key)? else { return Ok(None) };
        let root = db.get::<Thread>(run.root_thread_id)?;
        Ok(Some((run, root, place)))
    };
    let Some((run, root, (n, i))) = app.read(|view| read(view))? else { return Ok(()) };
    let step = &run.plan.steps[n];
    if let Some(at) = &step.compute {
        return lent::begin(app, &run, (n, i), at).await;
    }
    let ready = team::prepare(app, &root, wanted(step, step.worktree)).await?;
    app.write(|tx| {
        let Some((mut run, root, (n, i))) = read(tx)? else { return Ok(()) };
        let task = run.nodes[n].instances[i].task.clone().unwrap_or_default();
        let step = StepOf { run: id, key: key.into() };
        let child = team::born(tx, &root, ready, notices::title(&run, n, i), task, team::For::Step(step))?;
        let one = &mut run.nodes[n].instances[i];
        one.worktree = team::folder(&child, &team::Given::of(tx, child.id)?);
        let (text, label) = notices::prompt(&run, n, i);
        let one = &mut run.nodes[n].instances[i];
        (one.thread_id, one.account_id) = (Some(child.id), Some(child.account_id));
        (one.provider_id, one.model) = (Some(child.provider_id.clone()), child.model.clone());
        (one.effort, one.context_mode) = (child.effort.clone(), child.context_mode.clone());
        advance::begin(one, tx.now);
        change(tx, run)?;
        turns::go_on(tx, child.id, Operation::Delegation, text, &label)
    })
}
