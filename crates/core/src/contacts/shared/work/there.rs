//! Work that is done on the machine of the other side for an agent here. A job is written down before it is asked for,
//! so one whose answer is lost is asked for again under the same name, and is never done twice.

use super::{NO_ROUTE, Work, agent, checked, here, of, repository, side_of, speaker};
use crate::{
    App,
    contacts::shared::{Asking, Kept, actor, get, of_contact, queue},
    error::{Error, Result, log, refuse},
    router::Ctx,
    store::{Db, Tx},
    words::text,
};
use api::{
    DONE, Done,
    shared::{Actor, Job, JobStatus, Outcome, StartParams},
};
use serde_json::json;

pub async fn start(Ctx { app, .. }: Ctx, asked: StartParams) -> Result<Job> {
    take_job(app, asked).await
}

/// Has a job done for the agent of a conversation.
pub async fn take_job(app: &'static App, StartParams { scope, task }: StartParams) -> Result<Job> {
    let asking = app.read(|view| agent(view, true, &scope))?;
    let (task, kept) = (checked(task)?, &asking.kept);
    let repository = repository::name(app, &kept.project).await?;
    let Some(source) = speaker(&asking.who) else { refuse!("compute.source: expected the authenticated source agent") };
    let side = side_of(kept, &task.host);
    let Some(side) = side else { refuse!("compute.host: expected an associated execution host") };
    let compute = &kept.access[side].compute;
    if side == kept.own {
        return here::admit(app, &asking, task, repository).await;
    }
    if !compute.enabled || !compute.profiles.contains(&task.profile_id) {
        refuse!("{NO_ROUTE}");
    }
    let work = app.write(|tx| {
        kept.check_same(tx)?;
        let mut work = Work::new(tx, kept, side, task.clone(), source.clone(), repository.clone())?;
        if let Some(known) = tx.find::<Work>(work.job.id.clone())? {
            known.check_same(&task, &repository)?;
            return Ok(known);
        }
        work.save(tx)?;
        Ok(work)
    })?;
    if !work.is_new() {
        return Ok(work.job);
    }
    match ask(app, &work.job.id).await {
        // It is written down, and is asked for again once they are linked.
        Err(Error::Unavailable(_)) => app.read(|view| Ok(view.get::<Work>(work.job.id)?.job)),
        asked => asked,
    }
}

/// Whether a job may still be wanted: by the consent it was asked under, and from its conversation.
pub fn check_had(tx: &Tx, work: &Work) -> Result<()> {
    let kept = get(tx, &work.job.shared_project_id)?;
    kept.check_active(tx)?;
    let had = kept.had();
    if !had.compute.enabled || had.revision != work.job.grant_revision {
        refuse!("{NO_ROUTE}");
    }
    asker(tx, &kept, work).map(drop)
}

/// The agent that asked for a job.
fn asker(db: &Db, kept: &Kept, work: &Work) -> Result<Actor> {
    match work.job.source.thread_id.thread() {
        Some(thread) => actor(db, true, thread, kept),
        None => refuse!("{}", super::UNKNOWN),
    }
}

/// Asks the other side for what a job is to it: to take it, to give it up, or how it stands.
pub async fn ask(app: &'static App, id: &str) -> Result<Job> {
    let starts = |work: &Work| work.is_new() && work.cancel.is_none();
    // Asked for twice at once, it could be refused to one and then taken for the other, who is not there any more.
    let turn = match starts(&app.read(|view| view.get::<Work>(id.to_owned()))?) {
        true => Some(app.contacts.shared.asking.lock(id.to_owned()).await),
        false => None,
    };
    let (asking, work) = app.read(|view| {
        let work = view.get::<Work>(id.to_owned())?;
        if turn.is_some() && work.was_refused() {
            return Err(Error::Refused(work.job.error.unwrap_or_default()));
        }
        let kept = get(view, &work.job.shared_project_id)?;
        let asking = match work.cancel {
            Some(_) => Asking::owner(kept),
            None => Asking { who: asker(view, &kept, &work)?, kept },
        };
        Ok((asking, work))
    })?;
    let Work { task, repository, cancel, .. } = &work;
    let source = &work.job.source;
    let answer = if let Some(request) = cancel {
        let what = json!({ "jobId": id, "input": task, "repository": repository, "source": source });
        queue::ask_as(app, &asking, "compute.cancel", &what, request).await
    } else if work.is_new() {
        if let Err(error) = repository::check_base(app, &asking.kept.project, &task.base_commit).await {
            app.write(|tx| lose(tx, id, "Source could not verify project base"))?;
            return Err(error);
        }
        let mut what = serde_json::to_value(task)?;
        what["source"] = serde_json::to_value(source)?;
        what["repository"] = json!(repository);
        queue::ask_as(app, &asking, "compute.start", &what, &task.request_id).await
    } else {
        return look(app, &asking, id).await;
    };
    match answer {
        Ok(answer) => app.write(|tx| accept(tx, id, answer)),
        Err(error) => {
            // It says no, and would again.
            if let Error::Refused(why) = &error {
                app.write(|tx| lose(tx, id, why))?;
            }
            Err(error)
        }
    }
}

/// How a job stands there.
pub async fn look(app: &'static App, asking: &Asking, id: &str) -> Result<Job> {
    let answer = queue::ask(app, asking, "compute.get", &json!({ "jobId": id })).await?;
    app.write(|tx| accept(tx, id, answer))
}

/// The other side does not do this one.
fn lose(tx: &mut Tx, id: &str, why: &str) -> Result<()> {
    let mut work = tx.get::<Work>(id.to_owned())?;
    if work.cancel.take().is_some() {
        if !work.job.status.is_over() {
            work.job.status = JobStatus::Cancelled;
            work.job.error = None;
        }
    } else if work.is_new() {
        work.job.status = JobStatus::Failed;
        work.job.error = Some(crate::words::start(why, 500));
    } else {
        return Ok(());
    }
    work.save(tx)
}

/// Takes over what the other side says of a job, if that is newer than what is known of it.
fn accept(tx: &mut Tx, id: &str, said: Job) -> Result<Job> {
    let mut work = tx.get::<Work>(id.to_owned())?;
    let is_cancelled = work.cancel.is_some();
    if work.job.status == JobStatus::Revoked || is_cancelled && !said.status.is_over() {
        if said.status.is_over() && work.cancel.take().is_some() {
            tx.put(&work)?;
        }
        return Ok(work.job);
    }
    let next = sound(said, &work)?;
    let is_known = Job { updated_at: work.job.updated_at, ..next.clone() } == work.job;
    if next.revision < work.job.revision || is_known && !is_cancelled {
        return Ok(work.job);
    }
    work.cancel = None;
    work.job = next;
    work.save(tx)?;
    Ok(work.job)
}

/// What the other side says of a job, and only that: not whose it is, nor what it was to do.
fn sound(said: Job, work: &Work) -> Result<Job> {
    let known = &work.job;
    let named = |job: &Job| {
        let Job { id, shared_project_id, request_id, source, host, profile_id, grant_revision, claim_id, .. } = job;
        (id, shared_project_id, request_id, source, host, profile_id, *grant_revision, claim_id) == {
            let Job { id, shared_project_id, request_id, source, host, profile_id, grant_revision, claim_id, .. } =
                known;
            (id, shared_project_id, request_id, source, host, profile_id, *grant_revision, claim_id)
        }
    };
    if !named(&said) {
        refuse!("compute.job: expected the exact requested source, host, project and grant");
    }
    let short = |field: &str, words: &Option<String>, most: usize| {
        words.as_ref().map(|words| text(field, words, most, true)).transpose()
    };
    if said.worker.as_ref().is_some_and(|worker| worker.project != known.host) {
        refuse!("compute.worker: expected the requested execution host");
    }
    let worker = said.worker.as_ref().map(|worker| worker.thread_id.to_string());
    let result = said.result.map(|result| {
        let branch = worker.as_deref().and_then(|id| id.get(4..14)).map(|id| format!("boite/sub-{id}"));
        let is_it = said.status == JobStatus::Done
            && result.repository == work.repository
            && branch.as_ref() == Some(&result.branch);
        if !is_it {
            refuse!("compute.result: expected the captured worker branch and associated repository");
        }
        if result.base_commit != work.task.base_commit {
            refuse!("compute.result.baseCommit: expected the requested base");
        }
        repository::check_commit(&result.commit, "result.commit")?;
        Ok(Outcome { text: result.text.chars().take(4000).collect(), ..result })
    });
    let result = result.transpose()?;
    if said.status == JobStatus::Done && result.is_none() {
        refuse!("compute.result: a done job must include host-verified git provenance");
    }
    Ok(Job {
        provider_id: text("job.providerId", &said.provider_id, 128, true)?,
        model: short("job.model", &said.model, 256)?,
        effort: short("job.effort", &said.effort, 64)?,
        error: said.error.map(|error| crate::words::start(&error, 500)),
        result,
        ..said
    })
}

/// The other side says that these jobs are not what they were. How they stand is asked, and not waited for.
pub fn heard(app: &'static App, asking: &Asking, ids: Vec<String>) -> Result<Done> {
    let is_sound = matches!(asking.who, Actor::Human { .. }) && ids.len() <= 100;
    let is_known = app.read(|view| {
        for id in &ids {
            let work = view.find::<Work>(id.clone())?;
            if !work.is_some_and(|work| !work.is_here && work.job.shared_project_id == asking.kept.shared.id) {
                return Ok(false);
            }
        }
        Ok(true)
    });
    if !is_sound || !is_known? {
        refuse!("compute.changed: expected an existing job on the sender host");
    }
    tokio::spawn(ask_all(app, ids));
    Ok(DONE)
}

async fn ask_all(app: &'static App, ids: Vec<String>) {
    for id in ids {
        if let Err(error) = ask(app, &id).await {
            log!("contacts: how work elsewhere stands is not known: {error:?}");
        }
    }
}

/// They are linked again: how all that is not over stands may have changed.
pub fn look_again(app: &'static App, contact: &str) {
    let filter = format!(
        "WHERE shared IN (SELECT id FROM shared_projects WHERE contact = ?1) AND NOT data ->> 'is_here' AND {} \
         ORDER BY rowid",
        super::LIVE
    );
    match app.read(|view| view.rows::<Work>(&filter, [contact])) {
        Ok(works) if works.is_empty() => {}
        Ok(works) => drop(tokio::spawn(ask_all(app, works.into_iter().map(|work| work.job.id).collect()))),
        Err(error) => log!("contacts: {error:?}"),
    }
}

/// Tells and asks a contact what waits for it at the machine `owner`. Whether it heard all of it.
pub async fn flush(app: &'static App, contact: &str, owner: &str) -> Result<bool> {
    let works = app.read(|view| {
        let all = of_contact(view, contact)?.into_iter().filter(|kept| kept.local().owner_core_id == owner);
        all.map(|kept| of(view, &kept.shared.id)).collect::<Result<Vec<_>>>()
    })?;
    for work in works.into_iter().flatten().filter(Work::waits) {
        let id = work.job.id.clone();
        let asked = if work.is_here { tell(app, &work).await } else { ask(app, &id).await.map(drop) };
        match asked {
            Ok(()) => {}
            Err(Error::Unavailable(_)) => return Ok(false),
            Err(error @ Error::Internal(_)) => return Err(error),
            Err(error) => log!("contacts: work with a contact: {}", error.problem().message),
        }
    }
    Ok(true)
}

/// Tells the side that asked for a job that it changed. It asks then how.
async fn tell(app: &'static App, work: &Work) -> Result<()> {
    let id = &work.job.id;
    let asking = Asking::owner(app.read(|view| get(view, &work.job.shared_project_id))?);
    let what = json!({ "subscriptionId": null, "kinds": ["compute"], "jobIds": [id] });
    let told = queue::ask::<Done>(app, &asking, "changed", &what).await;
    if let Err(error @ (Error::Unavailable(_) | Error::Internal(_))) = told {
        return Err(error);
    }
    // One that does not know it, or that ended the association, has no more use for it.
    app.write(|tx| {
        let mut now = tx.get::<Work>(id.clone())?;
        now.told = Some(work.job.revision);
        tx.put(&now)
    })
}
