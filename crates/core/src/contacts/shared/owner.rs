//! What an owner decides on its associations: it proposes one, takes one or not, ends one, and says what the other side
//! may do here. Without the project being open to the contact, there is none.

use super::{EVERYTHING, Kept, UNKNOWN, get, grant, list_all, queue, reached, review, seen, watch, work};
use crate::{
    App,
    contacts::{barred, check, copies, find},
    error::{Error, Result, refuse},
    router::Ctx,
    store::{Db, Tx},
    token,
    words::text,
};
use api::shared::{
    Access, ConfigureParams, DecideParams, OfferParams, Place, RevokeParams, Shared, State, View as Seen,
};
use serde_json::json;

/// What the contact has to be able to do.
pub const ABLE: &str = "sharedProjects";

/// The place of a project, if it is written as one.
pub fn place(place: &Place, field: &str) -> Result<()> {
    let is_core = |id: &str| id.len() == 64 && id.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    if !is_core(&place.owner_core_id) || !is_core(&place.core_id) {
        return Err(Error::Invalid(format!("{field}: expected ownerCoreId and coreId public fingerprints")));
    }
    text(&format!("{field}.projectId"), &place.project_id, 128, true).map(drop)
}

pub async fn offer(Ctx { app, .. }: Ctx, asked: OfferParams) -> Result<Seen> {
    let own = app.keys.id.clone();
    if asked.machine.as_ref().is_some_and(|machine| *machine != own) {
        refuse!("machine: offer from the project owning Store/core");
    }
    let opener = app.read(|view| match find(view, &asked.core_id)? {
        Some(_) => Ok(None),
        None => copies::opener(view, &asked.core_id, &asked.project_id),
    })?;
    let owner_core_id = opener.unwrap_or_else(|| own.clone());
    let local = Place { owner_core_id, core_id: own, project_id: asked.project_id.clone() };
    place(&local, "project")?;
    place(&asked.remote, "remote")?;
    let id = app.write(|tx| {
        check(tx)?;
        let actor = format!("owner:offer:{}", asked.project_id);
        queue::once(tx, &actor, &asked.request_id, &json!(["offer", asked]), |tx| {
            barred::lift(tx, &asked.core_id, &asked.project_id)?;
            let known = reached(tx, &local, &asked.core_id)?.filter(|_| asked.remote.owner_core_id == asked.core_id);
            let Some(known) = known.filter(|_| grant(tx, &local, &asked.core_id).is_ok_and(|it| it.is_some())) else {
                refuse!("projectId: expected a project explicitly granted to this contact");
            };
            if known.capabilities.as_ref().and_then(|able| able.get(ABLE)) != Some(&1) {
                refuse!("coreId: contact must negotiate sharedProjects version 1 before association");
            }
            let shared = Shared {
                id: token::id::<40>("shp_"),
                projects: [local.clone(), asked.remote.clone()],
                authority: local.clone(),
                state: State::Pending,
                access: [Access::new(local.clone()), Access::new(asked.remote.clone())],
                created_at: tx.now,
                updated_at: tx.now,
            };
            let mut kept = Kept::new(tx, shared, 0)?;
            kept.save(tx)?;
            let mut offer = queue::asked(&kept, "offer");
            offer.project = Some(kept.shared.clone());
            offer.shared_project_id = None;
            offer.request_id.clone_from(&asked.request_id);
            queue::add(tx, &kept, &offer)?;
            watch::changed(tx, &kept, &EVERYTHING);
            Ok(kept.shared.id)
        })
    })?;
    told(app, &id).await
}

pub async fn decide(Ctx { app, .. }: Ctx, asked: DecideParams) -> Result<Seen> {
    let DecideParams { shared_project_id: id, accept, request_id } = &asked;
    app.write(|tx| {
        check(tx)?;
        queue::once(tx, &format!("owner:{id}"), request_id, &json!(["decide", asked]), |tx| {
            let mut kept = get(tx, id)?;
            let is_open = kept.grant(tx)?.is_some();
            if kept.own != 1 || kept.state != State::Pending || !is_open {
                refuse!("sharedProjectId: expected an incoming pending association with a current project grant");
            }
            kept.state = if *accept { State::Active } else { State::Declined };
            kept.save(tx)?;
            let mut decision = queue::asked(&kept, "decide");
            decision.accept = Some(*accept);
            decision.request_id.clone_from(request_id);
            queue::add(tx, &kept, &decision)?;
            watch::changed(tx, &kept, &EVERYTHING);
            Ok(String::new())
        })
    })?;
    told(app, id).await
}

pub async fn revoke(Ctx { app, .. }: Ctx, asked: RevokeParams) -> Result<Seen> {
    let RevokeParams { shared_project_id: id, request_id } = &asked;
    app.write(|tx| {
        queue::once(tx, &format!("owner:{id}"), request_id, &json!(["revoke", asked]), |tx| {
            close(tx, &mut get(tx, id)?)?;
            Ok(String::new())
        })
    })?;
    told(app, id).await
}

pub async fn configure(Ctx { app, .. }: Ctx, asked: ConfigureParams) -> Result<Seen> {
    let ConfigureParams { shared_project_id: id, compute, compute_thread_id, reviewer } = asked;
    if compute_thread_id.is_some() && compute.is_none() {
        return Err(Error::Invalid("computeThreadId: expected compute policy in the same host configuration".into()));
    }
    app.write(|tx| {
        let mut kept = get(tx, &id)?;
        kept.check_active(tx)?;
        if let Some(reviewer) = reviewer {
            review::configure(tx, &mut kept, reviewer)?;
        }
        let is_new = match compute {
            Some(compute) => work::configure(tx, &mut kept, compute, compute_thread_id)?,
            None => false,
        };
        if is_new {
            let own = kept.own;
            kept.access[own].revision += 1;
            queue::add_access(tx, &kept)?;
        }
        watch::changed(tx, &kept, &EVERYTHING);
        kept.save(tx)
    })?;
    told(app, &id).await
}

/// Gives the contact what it is to hear, and what the owner sees then.
async fn told(app: &'static App, id: &str) -> Result<Seen> {
    let kept = app.read(|view| get(view, id))?;
    super::flush(app, &kept.contact, &kept.local().owner_core_id).await?;
    app.read(|view| seen(view, app, get(view, id)?))
}

/// The owner here takes its consent back. An association that ended stays so.
pub fn close(tx: &mut Tx, kept: &mut Kept) -> Result<()> {
    if kept.state == State::Revoked {
        return Ok(());
    }
    let (own, now) = (kept.own, tx.now);
    kept.state = State::Revoked;
    kept.access[own].revoked_at = Some(now);
    kept.access[own].revision += 1;
    kept.save(tx)?;
    queue::add(tx, kept, &queue::said(kept, "revoke", json!({})))?;
    watch::changed(tx, kept, &EVERYTHING);
    Ok(())
}

/// A contact, a project, or what is open to whom changed. An association ends with what it stands on, and what was
/// asked before under another consent is asked again.
pub fn settle(tx: &mut Tx) -> Result<()> {
    for mut kept in list_all(tx)? {
        let opened = kept.grant(tx)?;
        if opened.is_none() {
            close(tx, &mut kept)?;
        }
        if opened == kept.opened {
            continue;
        }
        kept.opened = opened;
        let own = kept.own;
        let is_active = kept.state == State::Active;
        kept.access[own].revision += u64::from(is_active);
        kept.save(tx)?;
        if is_active {
            queue::add_access(tx, &kept)?;
            watch::changed(tx, &kept, &EVERYTHING);
        }
    }
    queue::sweep(tx)
}

/// A contact is gone, and may ask everything again when it comes back.
pub fn forget(tx: &mut Tx, contact: &str) -> Result<()> {
    // From one colon to what comes right after it: all that begins with the contact, found by the key.
    let theirs = "DELETE FROM shared_receipts WHERE actor >= 'peer:' || ?1 || ':' AND actor < 'peer:' || ?1 || ';'";
    tx.execute(theirs, [contact]).map(drop)
}

/// One that a contact speaks of, if it is one with that contact.
pub fn theirs(db: &Db, contact: &str, id: Option<&str>) -> Result<Kept> {
    let Some(id) = id else { refuse!("{UNKNOWN}") };
    let kept = get(db, id)?;
    if kept.contact == contact { Ok(kept) } else { refuse!("sharedProjectId: not associated with this contact") }
}
