//! The pull request that fixes an incident, and whose merge into the default branch closes it.
//!
//! An agent says here which one it is. Nothing on GitHub does: a stranger can write there, and others read it. The pull
//! request is read on a [timer](Timer::Fix) for as long as an incident waits for it, and a core that was off when it was
//! merged reads it as it starts.

use super::{Change, Name, actor, place, save};
use crate::{
    App,
    error::{Result, log, refuse},
    pulls::{self, Merge, address::Address},
    router::Ctx,
    settings::settings,
    store::{Db, Tx},
    timers::{self, Timer},
};
use api::{
    ProjectId, Time,
    incidents::{Action, FixParams, Fixer, Fixing, Incident, IncidentStatus},
    pulls::PullState,
    threads::Thread,
};
use std::time::Duration;

/// Between two readings. One that nobody merges is read less and less: after a day, every quarter of an hour.
const PACE: Duration = Duration::from_secs(5 * 60);
const SLOWEST: Duration = Duration::from_secs(24 * 60 * 60);
const SLOWS: u32 = 96;
/// At most this long after GitHub did not answer, as when the network comes up after the core.
const AGAIN: Duration = Duration::from_secs(60 * 60);

pub async fn fix(ctx: Ctx, FixParams { scope, incident_id, url }: FixParams) -> Result<Fixing> {
    let (caller, address) = (ctx.caller, Address::given(&url)?);
    let waiting = |db: &Db| {
        let (project, is_far) = place(db, caller, scope)?;
        match db.find::<Incident>(Name(project, incident_id))? {
            Some(incident) if incident.status != IncidentStatus::Resolved => Ok((incident, is_far)),
            Some(_) => refuse!("incidents: !{incident_id} is resolved already"),
            None => refuse!("no incident !{incident_id} in this project"),
        }
    };
    let (own, is_far) = ctx.app.read(|view| {
        let own = scope.thread_id.map(|thread| view.get::<Thread>(thread)).transpose()?;
        Ok((own.and_then(|thread| thread.project_id), waiting(view)?.1))
    })?;
    if is_far {
        is_of(ctx.app, own, &address).await?;
    }
    let found = pulls::merge(&address).await?;
    let Merge { url, base, default, .. } = &found;
    ctx.app.write_for(caller, Some(ctx.client), |tx| {
        let (mut incident, is_far) = waiting(tx)?;
        match found.state {
            PullState::Closed => refuse!("incidents: {url} is closed, and fixes nothing"),
            PullState::Merged if base != default => refuse!("incidents: {url} was merged into {base}, not {default}"),
            PullState::Merged if last_opened(&incident).is_some_and(|at| at >= found.at) => {
                refuse!("incidents: !{incident_id} was opened again after {url} was merged")
            }
            // The project reads why it was closed, and not that somebody elsewhere took one number for another.
            PullState::Merged if is_far && incident.created_at >= found.at => {
                refuse!("incidents: !{incident_id} was reported after {url} was merged")
            }
            PullState::Open | PullState::Merged => {}
        }
        let by = actor(tx, is_far)?;
        let is_known = incident.fix.as_ref().is_some_and(|known| known.url == *url);
        incident.fix = Some(Fixer { url: url.clone(), by: by.clone(), at: tx.now });
        let closed = found.state == PullState::Merged;
        if closed {
            settle(tx, incident, &found)?;
        } else if !is_known {
            let note = format!("Fixed by {url}: its merge into {default} closes this.");
            Change::new(tx.now, by, &mut incident).add(Action::Note, None, None, Some(note));
            incident.updated_at = tx.now;
            save(tx, &incident, Action::Note, false)?;
        }
        if !closed {
            // Also for one that is known: a Boite that does not know this timer forgets it.
            let next = tx.now + PACE;
            timers::hasten(tx, &Timer::Fix(url.clone()), next)?;
        }
        Ok(Fixing { incident_id, url: url.clone(), base: default.clone(), closed })
    })
}

/// An agent closes what is in another project only by what is merged into its own: not by the pull request of anybody.
async fn is_of(app: &'static App, own: Option<ProjectId>, address: &Address) -> Result<()> {
    let own = match own {
        // One whose folder is no repository at all is on GitHub no more than one without a remote.
        Some(own) => pulls::repository(app, own).await.ok().flatten(),
        None => None,
    };
    let Some(own) = own else {
        refuse!("incidents: the project of this thread has no repository on GitHub, so it fixes nothing elsewhere")
    };
    if own.host != address.repository.host || !own.path.eq_ignore_ascii_case(&address.repository.path) {
        refuse!("incidents: this thread closes an incident of another project only by a pull request of {}", own.path);
    }
    Ok(())
}

/// When it was opened again, the last time.
fn last_opened(incident: &Incident) -> Option<Time> {
    incident.history.iter().rfind(|entry| entry.action == Action::Reopened).map(|entry| entry.at)
}

fn waiting_for(db: &Db, url: &str) -> Result<Vec<Incident>> {
    db.rows("WHERE status <> 'resolved' AND data -> '$.fix' ->> 'url' = ?1", [url])
}

/// Somebody read that it is merged: what waits for it has it read now.
pub fn merged(tx: &mut Tx, url: &str) -> Result<()> {
    if waiting_for(tx, url)?.is_empty() {
        return Ok(());
    }
    let now = tx.now;
    timers::hasten(tx, &Timer::Fix(url.into()), now)
}

pub fn due(tx: &mut Tx, url: String) -> Result<()> {
    let waiting = waiting_for(tx, &url)?;
    let Some(since) = waiting.iter().filter_map(|incident| incident.fix.as_ref()).map(|fix| fix.at).max() else {
        return Ok(());
    };
    // Set before it is read: a core that stops meanwhile reads it all the same.
    let next = tx.now + ((tx.now - since) / SLOWS).clamp(PACE, SLOWEST);
    timers::set(tx, &Timer::Fix(url.clone()), next)?;
    if settings(tx)?.incidents {
        tx.then(move |app| {
            host::task::spawn(async move {
                if let Err(error) = read(app, &url).await {
                    log!(Info, "whether {url} is merged: {}", error.problem().message);
                    let soon = app.write(|tx| {
                        let next = tx.now + AGAIN;
                        timers::hasten(tx, &Timer::Fix(url.clone()), next)
                    });
                    if let Err(error) = soon {
                        log!("reading {url} again: {error:?}");
                    }
                }
            });
        });
    }
    Ok(())
}

async fn read(app: &'static App, url: &str) -> Result<()> {
    let found = pulls::merge(&Address::of(url).expect("only an address is ever waited for")).await?;
    if found.state != PullState::Merged {
        return Ok(());
    }
    app.write(|tx| {
        if !settings(tx)?.incidents {
            return Ok(());
        }
        waiting_for(tx, url)?.into_iter().try_for_each(|incident| settle(tx, incident, &found))
    })
}

/// Closes an incident whose fix was merged, for whoever said that it fixes it. A merge into another branch may never
/// reach the default one: then it waits no more, and stays open.
fn settle(tx: &mut Tx, mut incident: Incident, Merge { url, base, default, .. }: &Merge) -> Result<()> {
    let Some(fix) = incident.fix.take() else { return Ok(()) };
    let mut change = Change::new(tx.now, fix.by, &mut incident);
    let what = if base == default {
        change.resolve(format!("Fixed by {url}, merged into {base}."));
        Action::Resolved
    } else {
        let note = format!("{url} was merged into {base}, not {default}: this stays open.");
        change.add(Action::Note, None, None, Some(note));
        Action::Note
    };
    incident.updated_at = tx.now;
    save(tx, &incident, what, false)
}
