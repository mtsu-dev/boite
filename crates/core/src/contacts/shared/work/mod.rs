//! Work that the agent of one owner has done on the machine of the other, by an agent that is
//! [closed in](crate::protected) there. A job is a row on both sides: the machine that does it [decides](here) what
//! becomes of it, and the one that asked [keeps](there) the last it heard.

mod asked;
mod former;
mod here;
mod repository;
mod there;

pub use asked::hear;
pub use former::Former;
pub use here::{base, checkout, ended, job_of, refuse_turn};
pub use there::{flush, heard, look_again, take_job};

use super::{Asking, Kept, actor, get, queue, side_of, watch};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    router::{Ctx, Routes},
    store::{Db, Row, Tx},
    words::text,
    workflows,
};
use api::{
    AccountId, DONE, Done, ThreadId,
    shared::{
        Actor, CancelJob, CancelParams, Compute, GetJob, Host, HostOf, HostParams, Job, JobParams, JobStatus, Jobs,
        Kind, Models, ModelsParams, Scope, SendJob, SendParams, StartJob, Task, ThreadRef, WorkRoute,
    },
    threads::{PermissionMode, Thread},
    workflows::Borrowed,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

const UNKNOWN: &str = "compute.jobId: expected an authorized job of this source project";
const NO_ROUTE: &str = "compute: the remote host has not offered this profile";
const PENDING: &str = "Cancellation pending";
/// Those that are not over, in SQL.
const LIVE: &str = "status NOT IN ('done', 'failed', 'cancelled', 'revoked')";

/// A job, with what only this side knows of it.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Work {
    #[serde(flatten, deserialize_with = "api::apart")]
    job: Job,
    /// Whether it is done here.
    is_here: bool,
    task: Task,
    repository: String,
    /// The conversation whose child does it, and the account it is on.
    root: Option<Root>,
    /// The name of the request to give it up that the other side did not answer yet.
    cancel: Option<String>,
    /// The last that the other side heard of it.
    told: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Root {
    thread: ThreadId,
    account: AccountId,
}

impl Row for Work {
    const TABLE: &'static str = "shared_jobs";
    const NAME: &'static str = "job";
    type Id = String;

    fn id(&self) -> String {
        self.job.id.clone()
    }
}

impl Work {
    /// One that nobody took yet. `side` is the one of the two whose machine does it.
    fn new(tx: &Tx, kept: &Kept, side: usize, task: Task, source: ThreadRef, repository: String) -> Result<Self> {
        let job = Job {
            id: identity(&kept.shared.id, &source, &task.request_id)?,
            revision: 0,
            shared_project_id: kept.shared.id.clone(),
            request_id: task.request_id.clone(),
            source,
            host: task.host.clone(),
            worker: None,
            grant_revision: kept.access[side].revision,
            profile_id: task.profile_id.clone(),
            provider_id: "pending".into(),
            model: None,
            effort: None,
            permission_mode: PermissionMode::Default,
            status: JobStatus::Queued,
            claim_id: None,
            result: None,
            error: None,
            created_at: tx.now,
            updated_at: tx.now,
        };
        let is_here = side == kept.own;
        Ok(Self { job, is_here, task, repository, root: None, cancel: None, told: None })
    }

    fn worker(&self) -> Option<ThreadId> {
        self.job.worker.as_ref()?.thread_id.thread()
    }

    /// Something became of it. Whoever looks hears that, and so does the other side.
    fn save(&mut self, tx: &mut Tx) -> Result<()> {
        let kept = get(tx, &self.job.shared_project_id)?;
        self.job.updated_at = tx.now;
        self.job.revision += u64::from(self.is_here);
        tx.put(self)?;
        watch::changed(tx, &kept, &[Kind::Compute]);
        if self.job.source.project == *kept.local()
            && let Some(root) = self.job.source.thread_id.thread()
        {
            workflows::job_changed(tx, root, &self.job)?;
        }
        if self.waits() { kept.call(tx) } else { Ok(()) }
    }

    /// Whether the other side is to be told or asked something of it.
    fn waits(&self) -> bool {
        let is_told = self.told == Some(self.job.revision) || self.job.source.project == self.job.host;
        if self.is_here { !is_told } else { self.cancel.is_some() || self.is_new() }
    }

    /// Whether nobody took it yet, as far as the side that asked knows.
    fn is_new(&self) -> bool {
        self.job.status == JobStatus::Queued && self.job.provider_id == "pending"
    }

    /// Whether the other side did not take it.
    fn was_refused(&self) -> bool {
        self.job.status == JobStatus::Failed && self.job.provider_id == "pending"
    }

    /// Whether a task that has the name of this one is this one.
    fn check_same(&self, task: &Task, repository: &str) -> Result<()> {
        if self.task == *task && self.repository == repository {
            return Ok(());
        }
        refuse!("requestId: already used for different compute content")
    }
}

/// The same task has the same name on both sides, however often it is asked for.
fn identity(shared: &str, source: &ThreadRef, request: &str) -> Result<String> {
    let mut what = json!([shared, source, request]);
    what.sort_all_objects();
    let digest = Sha256::digest(serde_json::to_vec(&what)?);
    Ok(format!("scj_{}", digest.iter().map(|byte| format!("{byte:02x}")).collect::<String>()))
}

/// A task as it may be written.
fn checked(task: Task) -> Result<Task> {
    super::owner::place(&task.host, "host")?;
    repository::check_commit(&task.base_commit, "baseCommit")?;
    Ok(Task {
        request_id: text("requestId", &task.request_id, 100, true)?,
        profile_id: text("profileId", &task.profile_id, 128, true)?,
        task: text("task", &task.task, 12_000, true)?,
        title: task.title.map(|title| text("title", &title, 120, true)).transpose()?,
        ..task
    })
}

/// The agent that asks, if one does.
fn speaker(who: &Actor) -> Option<ThreadRef> {
    match who.clone() {
        Actor::Human { .. } => None,
        Actor::Agent { project, thread_id, address, .. } => Some(ThreadRef { project, thread_id, address }),
    }
}

pub fn routes(routes: &mut Routes) {
    routes.read::<HostOf>(|view, HostParams { shared_project_id: id }| Ok(Host { thread_id: get(view, &id)?.host }));
    routes.call::<Models, _>(models);
    routes.call::<StartJob, _>(there::start);
    routes.read::<Jobs>(|view, scope| {
        let asking = Asking::open(view, view.caller.is_agent(), &scope)?;
        let all = of(view, &asking.kept.shared.id)?.into_iter();
        Ok(all.filter(|work| is_theirs(work, &asking)).map(|work| work.job).collect())
    });
    routes.call::<GetJob, _>(one);
    routes.call::<SendJob, _>(send);
    routes.call::<CancelJob, _>(cancel);
}

/// Those of an association, the oldest first.
fn of(db: &Db, shared: &str) -> Result<Vec<Work>> {
    db.rows("WHERE shared = ?1 ORDER BY rowid", [shared])
}

/// Whether the other side is to be told or asked something of one.
pub fn waits(db: &Db, kept: &Kept) -> Result<bool> {
    Ok(of(db, &kept.shared.id)?.iter().any(Work::waits))
}

/// An owner sees all of them here, an agent those it asked for.
fn is_theirs(work: &Work, asking: &Asking) -> bool {
    speaker(&asking.who).is_none_or(|speaker| work.job.source == speaker)
}

fn find(db: &Db, asking: &Asking, id: &str) -> Result<Work> {
    let found = db.find::<Work>(text("jobId", id, 100, true)?)?;
    match found.filter(|work| work.job.shared_project_id == asking.kept.shared.id && is_theirs(work, asking)) {
        Some(work) => Ok(work),
        None => refuse!("{UNKNOWN}"),
    }
}

/// The agent of a conversation asks, also when its owner has it do so.
fn agent(db: &Db, is_agent: bool, scope: &Scope) -> Result<Asking> {
    let Asking { kept, .. } = Asking::open(db, is_agent, scope)?;
    let who = actor(db, true, scope.thread_id, &kept)?;
    Ok(Asking { kept, who })
}

async fn models(Ctx { app, caller, .. }: Ctx, ModelsParams { scope, host }: ModelsParams) -> Result<Vec<WorkRoute>> {
    let asking = app.read(|view| agent(view, caller.is_agent(), &scope))?;
    if host == *asking.kept.local() {
        return here::models(app, &asking.kept).await;
    }
    if host != *asking.kept.remote() {
        refuse!("compute.host: expected one of the two associated endpoints");
    }
    let routes: Vec<WorkRoute> = queue::ask(app, &asking, "compute.models", &json!({ "host": host })).await?;
    if routes.len() > 100 {
        return Err(Error::Invalid("compute.models: expected offered routes".into()));
    }
    Ok(routes)
}

async fn one(Ctx { app, caller, .. }: Ctx, JobParams { scope, job_id }: JobParams) -> Result<Job> {
    let work = app.read(|view| find(view, &Asking::open(view, caller.is_agent(), &scope)?, &job_id))?;
    if work.is_here || work.job.status.is_over() {
        return Ok(work.job);
    }
    let asking = app.read(|view| agent(view, caller.is_agent(), &scope))?;
    there::look(app, &asking, &job_id).await
}

async fn send(Ctx { app, caller, .. }: Ctx, asked: SendParams) -> Result<Done> {
    let SendParams { scope, job_id, text: said, request_id } = asked;
    let (said, request) = (text("text", &said, 4000, true)?, text("requestId", &request_id, 100, true)?);
    let (asking, work) = app.read(|view| {
        let asking = agent(view, caller.is_agent(), &scope)?;
        let work = find(view, &asking, &job_id)?;
        Ok((asking, work))
    })?;
    if work.is_here {
        return app.write(|tx| here::say(tx, &job_id, &said, &request));
    }
    if work.job.status.is_over() && work.job.status != JobStatus::Done {
        refuse!("compute.job: authority is closed");
    }
    let what = json!({ "jobId": job_id, "text": said });
    queue::ask_as::<Done>(app, &asking, "compute.send", &what, &request).await?;
    there::look(app, &asking, &job_id).await?;
    Ok(DONE)
}

async fn cancel(Ctx { app, caller, .. }: Ctx, asked: CancelParams) -> Result<Job> {
    let CancelParams { scope, job_id, request_id } = asked;
    let request = text("requestId", &request_id, 100, true)?;
    let work = app.write(|tx| {
        let work = find(tx, &Asking::open(tx, caller.is_agent(), &scope)?, &job_id)?;
        give_up(tx, work, request)
    })?;
    if work.cancel.is_some() {
        // What does not reach it now does once it is linked again.
        let _ = there::ask(app, &job_id).await;
    }
    app.read(|view| Ok(view.get::<Work>(job_id)?.job))
}

/// Nobody here wants a job any more. One that is done elsewhere is over once the other side says so.
fn give_up(tx: &mut Tx, mut work: Work, request: String) -> Result<Work> {
    if work.is_here {
        here::stop(tx, &mut work, JobStatus::Cancelled)?;
    } else if !work.job.status.is_over() {
        work.cancel.get_or_insert(request);
        work.job.status = JobStatus::Uncertain;
        work.job.error = Some(PENDING.into());
        work.job.result = None;
        work.save(tx)?;
    }
    Ok(work)
}

/// What is known of a job.
pub fn job(db: &Db, id: &str) -> Result<Option<Job>> {
    Ok(db.find::<Work>(id.to_owned())?.map(|work| work.job))
}

/// Gives up a job. The other side hears of that when it is linked.
pub fn drop_job(tx: &mut Tx, id: &str, request: String) -> Result<()> {
    let Some(work) = tx.find::<Work>(id.to_owned())? else { return Ok(()) };
    give_up(tx, work, request).map(drop)
}

/// Gives up a job, and says whether it is over by now.
pub async fn end_job(app: &'static App, id: &str, request: String) -> Result<bool> {
    app.write(|tx| drop_job(tx, id, request))?;
    let is_over = |job: Option<Job>| job.is_none_or(|job| job.status.is_over());
    if !is_over(app.read(|view| job(view, id))?) {
        let _ = there::ask(app, id).await;
    }
    Ok(is_over(app.read(|view| job(view, id))?))
}

/// Refuses a step of a plan that asks for what no owner lends to its conversation.
pub fn check_offer(db: &Db, thread: ThreadId, step: &str, at: &Borrowed) -> Result<()> {
    let scope = Scope { thread_id: thread, shared_project_id: at.shared_project_id.clone() };
    let kept = agent(db, true, &scope)?.kept;
    let Some(side) = side_of(&kept, &at.host) else {
        refuse!("compute.host: step {step} must use an associated host");
    };
    let compute = &kept.access[side].compute;
    if !compute.enabled || !compute.profiles.contains(&at.profile_id) {
        refuse!("compute.profileId: step {step} must use an explicitly offered host profile");
    }
    Ok(())
}

/// What the owner here lets the other side take. Whether that is something new.
pub fn configure(tx: &mut Tx, kept: &mut Kept, compute: Compute, root: Option<ThreadId>) -> Result<bool> {
    let is_new = here::check(tx, kept, &compute, root)? || compute != kept.given().compute;
    let own = kept.own;
    kept.access[own].compute = compute;
    Ok(is_new)
}

/// Something that jobs stand on changed: a job ends with it. Without an association it is something of this machine,
/// and what is done already stays so.
pub fn settle(tx: &mut Tx, shared: Option<&str>) -> Result<()> {
    let works: Vec<Work> = match shared {
        Some(shared) => of(tx, shared)?,
        None => tx.rows(&format!("WHERE {LIVE} ORDER BY rowid"), [])?,
    };
    for mut work in works {
        if matches!(work.job.status, JobStatus::Revoked | JobStatus::Cancelled) {
            continue;
        }
        if work.is_here {
            if here::check_lent(tx, &work).is_err() {
                here::stop(tx, &mut work, JobStatus::Revoked)?;
            }
        } else if there::check_had(tx, &work).is_err() {
            work.cancel.get_or_insert_with(|| format!("revoke-{}", work.job.id));
            work.job.status = JobStatus::Revoked;
            work.job.result = None;
            work.save(tx)?;
        }
    }
    Ok(())
}

/// The core starts. What was at work is not tried twice: whoever asked for it decides.
pub fn start(tx: &mut Tx) -> Result<()> {
    for mut work in tx.rows::<Work>(&format!("WHERE {LIVE} AND data ->> 'is_here' ORDER BY rowid"), [])? {
        work.job.status = JobStatus::Uncertain;
        work.job.error = Some("Host restarted; execution was not retried".into());
        work.save(tx)?;
    }
    Ok(())
}

/// A conversation, or what its team may do, changed. Looked at after that change, if a job stands on it.
pub fn thread_changed(tx: &mut Tx, id: ThreadId, thread: Option<&Thread>) -> Result<()> {
    let filter = format!("WHERE (root = ?1 OR worker = ?1) AND {LIVE}");
    let works = tx.rows::<Work>(&filter, [id.to_string()])?;
    if works.iter().any(|work| thread.is_none_or(|thread| here::is_lost(work, thread))) {
        tx.then(|app| {
            host::task::spawn(async move {
                if let Err(error) = app.write(|tx| settle(tx, None)) {
                    log!("contacts: jobs of a changed conversation: {error:?}");
                }
            });
        });
    }
    Ok(())
}
