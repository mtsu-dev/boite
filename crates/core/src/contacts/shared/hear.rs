//! What the core of a contact asks about an association: that there is one, what became of it, and what an agent or an
//! owner of the other side wants to see. Every question says of which consent it is, and who asks.

use super::{Asking, EVERYTHING, Kept, deeds, deeds::What, grant, look, owner, queue::once, reached, watch, work};
use crate::{
    App,
    contacts::{Known, relay, tier},
    error::{Error, Result, refuse},
    store::{Db, Tx},
    words::text,
};
use api::shared::{Access, Action, Actor, Asked, Place, ReadAsked, Route, Shared, State, ThreadRef};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

const NO_ENDS: &str = "route: member requests require explicit canonical endpoints";

/// The machine of the group that a contact asks about a project of, when that is not this one.
fn elsewhere(db: &Db, app: &App, from: &Known, asked: &Asked) -> Result<Option<Place>> {
    let (own, contact, through) = (&app.keys.id, &from.core_id, from.through.as_ref().map(|through| &through.machine));
    let Some(Route { source, target }) = asked.between() else {
        return if through.is_none() { Ok(None) } else { refuse!("{NO_ENDS}") };
    };
    if source.owner_core_id != *contact {
        refuse!("route.source: expected the authenticated contact owner");
    }
    if target.core_id != *own {
        if through.is_some() || target.owner_core_id != *own {
            refuse!("route.target: expected this gateway and its granted member");
        }
        return Ok(Some(target));
    }
    if target.owner_core_id != *through.unwrap_or(own) || reached(db, &target, contact)?.is_none() {
        refuse!("route.target: expected a current contact admission on this endpoint");
    }
    Ok(None)
}

pub async fn hear(app: &'static App, from: Known, asked: Asked) -> Result<Value> {
    if let Some(there) = app.read(|view| elsewhere(view, app, &from, &asked))? {
        return relay::associated(app, &from.core_id, &there, &asked).await;
    }
    let contact = from.shown.core_id;
    let of = asked.project.as_ref().map(|project| &project.id).or(asked.shared_project_id.as_ref());
    let actor = format!("peer:{contact}:{}", text("offer.id", of.map_or("", |id| id), 100, true)?);
    let settle: fn(&mut Tx, &str, &Asked) -> Result<()> = match &*asked.method {
        "offer" => offered,
        "decide" => decided,
        "revoke" => revoked,
        "access" => changed,
        _ => return answer(app, &contact, asked).await,
    };
    app.write(|tx| {
        once(tx, &actor, &asked.request_id, &asked, |tx| settle(tx, &contact, &asked).map(|()| String::new()))
    })?;
    Ok(json!({ "ok": true }))
}

/// The other owner proposes one. It lets nobody do anything here.
fn offered(tx: &mut Tx, contact: &str, asked: &Asked) -> Result<()> {
    let Some(shared) = &asked.project else {
        return Err(Error::Invalid("offer.project: expected two project endpoints and access records".into()));
    };
    shared.projects.iter().try_for_each(|project| owner::place(project, "project"))?;
    let [there, here] = &shared.projects;
    if there.owner_core_id != contact || here.core_id != tx.app.keys.id || shared.authority != *there {
        refuse!("offer.project: expected authenticated sender and the selected local endpoint");
    }
    if shared.state != State::Pending {
        return Err(Error::Invalid("offer.project: expected pending state and timestamps".into()));
    }
    let [theirs, ours] = &shared.access;
    if theirs.project != *there || theirs.revoked_at.is_some() || *ours != Access::new(here.clone()) {
        refuse!("offer.access: receiver consent must remain disabled");
    }
    if grant(tx, here, contact)?.is_none() {
        refuse!("offer.project: local project is not granted to this contact");
    }
    if tx.find::<Kept>(shared.id.clone())?.is_some() {
        refuse!("offer.id: association already exists");
    }
    let mut kept = Kept::new(tx, Shared::clone(shared), 1)?;
    kept.save(tx)?;
    watch::changed(tx, &kept, &EVERYTHING);
    Ok(())
}

/// The association it speaks of, between the two projects it says.
fn named(db: &Db, contact: &str, asked: &Asked) -> Result<Kept> {
    let kept = owner::theirs(db, contact, asked.shared_project_id.as_deref())?;
    match &asked.route {
        Some(route) if route.source != *kept.remote() || route.target != *kept.local() => {
            refuse!("route: expected the two endpoints of this association")
        }
        None if kept.projects.iter().any(|place| place.owner_core_id != place.core_id) => refuse!("{NO_ENDS}"),
        _ => Ok(kept),
    }
}

fn decided(tx: &mut Tx, contact: &str, asked: &Asked) -> Result<()> {
    let mut kept = named(tx, contact, asked)?;
    let is_awaited = kept.own == 0 && kept.state == State::Pending && kept.grant(tx)?.is_some();
    let Some(accept) = asked.accept.filter(|_| is_awaited) else {
        refuse!("decide: expected a pending outgoing association and current project grant");
    };
    kept.state = if accept { State::Active } else { State::Declined };
    kept.save(tx)?;
    watch::changed(tx, &kept, &EVERYTHING);
    Ok(())
}

/// Who asks, as the other side says: somebody of the project there.
fn source(db: &Db, kept: &Kept, asked: &Asked) -> Result<Actor> {
    let Some(source) = asked.source.clone().filter(|source| source.project() == kept.remote()) else {
        refuse!("source.project: expected the associated sender endpoint");
    };
    if let Actor::Agent { project, thread_id, address, agent } = &source {
        if ThreadRef::new(project.clone(), thread_id.clone()).address != *address {
            refuse!("target.address: expected the selected endpoint public thread address");
        }
        tier::check_heard(db, None, Some(&text("source.agent", agent, 200, true)?))?;
    }
    Ok(source)
}

fn check_owner(db: &Db, kept: &Kept, asked: &Asked) -> Result<()> {
    match source(db, kept, asked)? {
        Actor::Human { .. } => Ok(()),
        Actor::Agent { .. } => refuse!("{}: only the endpoint owner changes its consent", asked.method),
    }
}

fn revoked(tx: &mut Tx, contact: &str, asked: &Asked) -> Result<()> {
    let mut kept = named(tx, contact, asked)?;
    check_owner(tx, &kept, asked)?;
    if kept.state == State::Revoked {
        return Ok(());
    }
    let there = 1 - kept.own;
    kept.state = State::Revoked;
    kept.access[there].revoked_at = Some(tx.now);
    kept.save(tx)?;
    watch::changed(tx, &kept, &EVERYTHING);
    Ok(())
}

/// The other owner lets more, or less, be done there.
fn changed(tx: &mut Tx, contact: &str, asked: &Asked) -> Result<()> {
    let mut kept = named(tx, contact, asked)?;
    check_owner(tx, &kept, asked)?;
    kept.check_active(tx)?;
    let next = asked.params.as_ref().and_then(|params| api::from_value::<Access>(&params["access"]).ok());
    let is_sound = |next: &Access| {
        let compute = &next.compute;
        next.project == *kept.remote()
            && next.revision > 0
            && compute.profiles.len() <= 100
            && compute.profiles.iter().all(|id| !id.is_empty() && id.len() <= 128)
            && compute.max_concurrent != Some(0)
    };
    let Some(next) = next.filter(is_sound) else {
        return Err(Error::Invalid(
            "access: expected the sender endpoint, positive revision, board and revokedAt".into(),
        ));
    };
    let there = 1 - kept.own;
    let before = &kept.access[there];
    if next.revision == before.revision && next != *before {
        refuse!("access.revision: different content at an existing revision");
    }
    if next.revision > before.revision {
        if next.revoked_at.is_some() {
            kept.state = State::Revoked;
        }
        kept.access[there] = next;
        kept.save(tx)?;
        watch::changed(tx, &kept, &EVERYTHING);
    }
    Ok(())
}

/// Somebody of the other side wants to see something.
async fn answer(app: &'static App, contact: &str, asked: Asked) -> Result<Value> {
    let asking = app.read(|view| {
        let kept = named(view, contact, &asked)?;
        let who = source(view, &kept, &asked)?;
        kept.check_active(view)?;
        if asked.grant_revision != Some(kept.given().revision) {
            refuse!("grantRevision: expected the current destination grant revision");
        }
        Ok(Asking { kept, who })
    })?;
    let answer = run(app, &asking, &asked.method, asked.params.unwrap_or_default(), &asked.request_id).await;
    let answer = answer.and_then(|answer| {
        app.read(|view| {
            asking.kept.check_same(view)?;
            source_is_heard(view, &asking.who)
        })?;
        Ok(answer)
    });
    note(app, &asking, &asked.method, answer.is_ok())?;
    answer
}

/// Keeps that somebody of the other side asked for something. That it looks for what is new is not worth a word, unless
/// it may not.
fn note(app: &'static App, asking: &Asking, method: &str, is_given: bool) -> Result<()> {
    if is_given && matches!(method, "changed" | "subscribe" | "view") {
        return Ok(());
    }
    let action = match method {
        "threads" => Action::Directory,
        method if method.starts_with("compute.") => Action::Compute,
        _ => Action::Read,
    };
    let what = if is_given { What::Given } else { What::NotGiven };
    app.write(|tx| deeds::record(tx, &asking.kept, &asking.who, action, what, None))
}

fn source_is_heard(db: &Db, who: &Actor) -> Result<()> {
    match who {
        Actor::Human { .. } => Ok(()),
        Actor::Agent { agent, .. } => tier::check_heard(db, None, Some(agent)),
    }
}

fn params<T: DeserializeOwned>(method: &str, params: Value) -> Result<T> {
    api::from_value(&params).map_err(|error| Error::Invalid(format!("{method}: {error}")))
}

async fn run(app: &'static App, asking: &Asking, method: &str, given: Value, request: &str) -> Result<Value> {
    Ok(match method {
        "view" => api::to_value(&asking.kept.shared)?,
        "threads" => api::to_value(&app.read(|view| look::listed(view, asking))?)?,
        "search" => {
            let look::Words { query } = params(method, given)?;
            api::to_value(&app.read(|view| look::searched(view, asking, &query))?)?
        }
        "read" => {
            let wanted: ReadAsked = params(method, given)?;
            api::to_value(&app.read(|view| look::shown(view, asking, &wanted))?)?
        }
        "subscribe" => api::to_value(&watch::wanted(app, asking, &params(method, given)?)?)?,
        "changed" => api::to_value(&watch::heard(app, asking, params(method, given)?)?)?,
        _ => work::hear(app, asking, method, given, request).await?,
    })
}
