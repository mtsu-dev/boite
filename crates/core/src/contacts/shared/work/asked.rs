//! What the other side asks of the work that is done here.

use super::{
    UNKNOWN, Work, checked,
    here::{admit, models, say, stop},
    repository, side_of, speaker,
};
use crate::{
    App,
    contacts::shared::Asking,
    error::{Error, Result, refuse},
    store::Db,
    words::text,
};
use api::shared::{Job, JobStatus, Task, ThreadRef};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Start {
    #[serde(flatten, deserialize_with = "api::apart")]
    task: Task,
    source: ThreadRef,
    repository: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Named {
    job_id: String,
    /// What it is to do, for one that did not come here yet.
    #[serde(default)]
    input: Option<Task>,
    #[serde(default)]
    repository: Option<String>,
    #[serde(default)]
    source: Option<ThreadRef>,
    #[serde(default)]
    text: Option<String>,
}

fn read<T: DeserializeOwned>(method: &str, params: Value) -> Result<T> {
    api::from_value(&params).map_err(|error| Error::Invalid(format!("{method}: {error}")))
}

/// What the other side asks of the work that is done here.
pub async fn hear(app: &'static App, asking: &Asking, method: &str, params: Value, request: &str) -> Result<Value> {
    if method == "compute.models" {
        if read::<Value>(method, params)?.get("host") != Some(&api::to_value(&asking.kept.local())?) {
            refuse!("compute.host: expected this associated project host");
        }
        return Ok(api::to_value(&models(app, &asking.kept).await?)?);
    }
    if method == "compute.start" {
        let Start { task, source, repository } = read(method, params)?;
        if task.request_id != request {
            return Err(Error::Invalid("compute.requestId: expected envelope requestId".into()));
        }
        if speaker(&asking.who) != Some(source) {
            refuse!("compute.source: expected the authenticated source agent");
        }
        return Ok(api::to_value(&admit(app, asking, checked(task)?, repository).await?)?);
    }
    let named: Named = read(method, params)?;
    let theirs = |db: &Db| match db.find::<Work>(named.job_id.clone())? {
        Some(work) if work.is_here && is_asked_by(&work, asking) => Ok(work),
        _ => refuse!("{UNKNOWN}"),
    };
    Ok(match method {
        "compute.get" => api::to_value(&app.read(|view| theirs(view))?.job)?,
        "compute.send" => {
            let said = text("text", named.text.as_deref().unwrap_or_default(), 4000, true)?;
            app.write(|tx| {
                let work = theirs(tx)?;
                api::to_value(&say(tx, &work.job.id, &said, request)?).map_err(Into::into)
            })?
        }
        "compute.cancel" => api::to_value(&give_up(app, asking, named).await?)?,
        _ => refuse!("contact.project.method: {method} is not supported"),
    })
}

/// The other owner may stop any job of its side, and an agent there its own.
fn is_asked_by(work: &Work, asking: &Asking) -> bool {
    let is_of = work.job.shared_project_id == asking.kept.shared.id;
    is_of
        && work.job.source.project == *asking.kept.remote()
        && speaker(&asking.who).is_none_or(|speaker| speaker == work.job.source)
}

/// The other side wants no more of a job. One that did not come here yet will not start when it does.
async fn give_up(app: &'static App, asking: &Asking, named: Named) -> Result<Job> {
    let own = repository::name(app, &asking.kept.project).await?;
    app.write(|tx| {
        if let Some(mut work) = tx.find::<Work>(named.job_id.clone())? {
            if !work.is_here || !is_asked_by(&work, asking) {
                refuse!("compute.cancel: expected the sender endpoint job");
            }
            stop(tx, &mut work, JobStatus::Cancelled)?;
            return Ok(work.job);
        }
        let Some(task) = named.input else {
            refuse!("compute.cancel: an unknown job requires its exact source request");
        };
        let kept = &asking.kept;
        let source = speaker(&asking.who).or(named.source).filter(|source| source.project == *kept.remote());
        let Some(source) = source else { refuse!("compute.cancel.source: expected the sender endpoint") };
        let is_own = side_of(kept, &task.host) == Some(kept.own) && named.repository.as_ref() == Some(&own);
        let mut work = Work::new(tx, kept, kept.own, checked(task)?, source, own)?;
        if !is_own || work.job.id != named.job_id {
            refuse!("compute.cancel: expected the exact project, host and request identity");
        }
        work.job.status = JobStatus::Cancelled;
        work.save(tx)?;
        Ok(work.job)
    })
}
