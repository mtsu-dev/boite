//! Steps that are done on the machine of somebody else, each as a [job](contacts::take_job) that the conversation asks
//! for. What becomes of a job is told to its step in the same transaction, so there is nothing to look for: a job goes
//! on while this core is away, and its step with it.

use super::{advance, change, launch::due, notices};
use crate::{
    App, contacts,
    error::{Result, refuse},
    store::{Db, Tx},
    token,
};
use advance::{End, INTERRUPTED};
use api::{
    ThreadId, Time,
    shared::{Job, JobStatus, Scope, StartParams, Task},
    workflows::{Borrowed, Lent, Run, StepStatus},
};

/// Asks for the job of an execution. It has the same name as long as the one before it is the same, so an execution
/// that is started twice is one job.
pub async fn begin(app: &'static App, run: &Run, (n, i): (usize, usize), at: &Borrowed) -> Result<()> {
    let one = &run.nodes[n].instances[i];
    let before = one.compute.as_ref().map(|lent| lent.job_id.as_str());
    let name = [&run.id.to_string(), &one.key, before.unwrap_or_default()].join("\0");
    let request = format!("wf-{}", token::hash(name));
    if let Some(job) = before
        && !contacts::end_job(app, job, format!("retry-{request}")).await?
    {
        refuse!("compute.retry: the previous captured job has not confirmed cancellation");
    }
    let Borrowed { shared_project_id, host, profile_id, base_commit } = at.clone();
    let scope = Scope { thread_id: run.root_thread_id, shared_project_id };
    let task = Task {
        request_id: request.clone(),
        host,
        profile_id,
        task: one.task.clone().unwrap_or_default(),
        title: Some(notices::title(run, n, i)),
        base_commit,
    };
    let job = contacts::take_job(app, StartParams { scope, task }).await?;
    app.write(|tx| {
        let job = contacts::job(tx, &job.id)?.unwrap_or(job);
        let Some((mut run, (n, i))) = due(tx, run.id, &one.key)? else {
            // It was stopped meanwhile.
            return contacts::drop_job(tx, &job.id, format!("stopped-{request}"));
        };
        advance::begin(&mut run.nodes[n].instances[i], tx.now);
        told(&mut run, (n, i), &job, tx.now);
        change(tx, run)
    })
}

/// Something became of a job that a conversation asked for. If a step waits for it, it hears of that.
pub fn heard(tx: &mut Tx, root: ThreadId, job: &Job) -> Result<()> {
    for mut run in tx.rows::<Run>("WHERE thread = ?1 AND state IN ('running', 'paused')", [root])? {
        let mut places =
            run.nodes.iter().enumerate().flat_map(|(n, node)| (0..node.instances.len()).map(move |i| (n, i)));
        let is_it = |(n, i): &(usize, usize)| {
            let one = &run.nodes[*n].instances[*i];
            one.status == StepStatus::Running && one.compute.as_ref().is_some_and(|lent| lent.job_id == job.id)
        };
        if let Some(place) = places.find(is_it) {
            told(&mut run, place, job, tx.now);
            change(tx, run)?;
        }
    }
    Ok(())
}

/// The jobs of a run of the core before this one are what they are by now: what became of them was told before the run
/// was here. A step whose job nobody ever took asks for it anew.
pub fn take_over(db: &Db, run: &mut Run, now: Time) -> Result<()> {
    for n in 0..run.nodes.len() {
        for i in 0..run.nodes[n].instances.len() {
            let one = &mut run.nodes[n].instances[i];
            // That core started its steps over, and found their job again by its name.
            let was_cut = one.status == StepStatus::Waiting && one.error.as_deref() == Some(INTERRUPTED);
            let Some(lent) = one.compute.take_if(|_| was_cut || one.status == StepStatus::Running) else { continue };
            one.error = None;
            match contacts::job(db, &lent.job_id)? {
                Some(job) => {
                    (one.status, run.nodes[n].status) = (StepStatus::Running, StepStatus::Running);
                    told(run, (n, i), &job, now);
                }
                None => one.status = StepStatus::Waiting,
            }
        }
    }
    Ok(())
}

fn told(run: &mut Run, place: (usize, usize), job: &Job, now: Time) {
    let one = &mut run.nodes[place.0].instances[place.1];
    one.provider_id = Some(job.provider_id.clone());
    (one.model, one.effort) = (job.model.clone(), job.effort.clone());
    one.compute = Some(Lent {
        request_id: job.request_id.clone(),
        job_id: job.id.clone(),
        host: job.host.clone(),
        worker: job.worker.clone(),
        result: job.result.clone(),
    });
    let end = match job.status {
        JobStatus::Done => End::Answer(job.result.as_ref().map(|result| result.text.clone()).unwrap_or_default()),
        JobStatus::Failed | JobStatus::Uncertain | JobStatus::Cancelled | JobStatus::Revoked => {
            let status = format!("{:?}", job.status).to_lowercase();
            End::Failed(job.error.clone().unwrap_or_else(|| format!("Shared job {status}")))
        }
        JobStatus::Queued | JobStatus::Running | JobStatus::Waiting => return,
    };
    advance::ended(run, place, end, now);
}
