//! What the agents of one machine ask of a contact that another machine of the group is linked to. That one asks the
//! contact as for itself, and gives the answer back.

use super::{
    Known,
    ask::{ask_raw, is_off_there, why_off},
    copies::Through,
    find,
    operations::{Deliver, Project, Stands},
    own_face,
    relay::{RELAYED, alias, joined, stake},
    route,
};
use crate::{
    App,
    error::{Error, Result, refuse},
    group::{self, Member, ask, ask::Operation},
    talk::mail::{Receipt, Sent},
};
use api::{
    letters::{Address, Letter},
    shared,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::value::{RawValue, to_raw_value};

const NOTHING: &str = "relay.contact: nothing of this machine is opened to that contact any more";

#[derive(Serialize, Deserialize)]
pub struct Out {
    contact: String,
    operation: String,
    payload: Box<RawValue>,
}

pub async fn ask(
    app: &'static App,
    known: &Known,
    through: &Through,
    operation: &str,
    payload: Box<RawValue>,
) -> Result<Box<RawValue>> {
    let said = match through.since {
        Some(since) => route::ask(app, known, through, since, operation, payload).await,
        None => carried(app, known, through, operation, payload).await,
    };
    said.map_err(|error| match error {
        Error::Refused(why) if is_off_there(&why) => Error::Unavailable(format!("{}: {why}", known.name)),
        error => error,
    })
}

/// One that something here is open to.
async fn carried(
    app: &'static App,
    known: &Known,
    through: &Through,
    operation: &str,
    payload: Box<RawValue>,
) -> Result<Box<RawValue>> {
    let member = app.read(|view| group::member(view, &through.machine))?;
    let asked = Out { contact: known.core_id.clone(), operation: operation.into(), payload };
    ask::ask::<ask::Out>(app, &member, &asked).await
}

/// Asks the contact for the machine `from`, whose conversations it knows by the ids they have here.
pub async fn out(app: &'static App, from: Member, asked: Out) -> Result<Box<RawValue>> {
    let Out { contact, operation, mut payload } = asked;
    if !RELAYED.contains(&&*operation) {
        let why = "relay.operation: expected directory, search, read, deliver, receipt or contact.project";
        return Err(Error::Invalid(why.into()));
    }
    if let Some(why) = why_off(app) {
        refuse!("{why}");
    }
    let member = &from.card.core_id;
    let (known, joined, face) = app.read(|view| {
        let Some(known) = find(view, &contact)? else {
            refuse!("relay.contact: not a contact of this machine any more")
        };
        Ok((known, joined(view, &contact, member)?, own_face(view)?))
    })?;
    let is_holder = known.grants.iter().any(|grant| grant.machine.as_ref() == Some(member));
    let (mut is_joined, mut sender) = (false, None);
    if operation == Deliver::NAME {
        let mut letter: Letter = parsed(&operation, &payload)?;
        if letter.from.core_id != *member {
            refuse!("letter.from: expected a thread of the asking machine");
        }
        let (thread, to) = (letter.from.thread_id.clone(), &letter.to.thread_id);
        is_joined = joined.iter().any(|one| one.thread_id == thread && one.remote == *to);
        letter.from.thread_id = alias(member, &thread)?;
        (letter.from.core_id, letter.from.machine) = (app.keys.id.clone(), face);
        (payload, sender) = (to_raw_value(&letter)?, Some(thread));
    } else if operation == Stands::NAME {
        let mut sent: Sent = parsed(&operation, &payload)?;
        let thread = sent.from_thread_id.clone();
        is_joined = joined.iter().any(|one| one.thread_id == thread);
        sent.from_thread_id = alias(member, &thread)?;
        (payload, sender) = (to_raw_value(&sent)?, Some(thread));
    }
    if !is_holder && !is_joined {
        refuse!("{NOTHING}");
    }
    if operation == Project::NAME {
        return associated(app, &known, member, payload).await;
    }
    let answer = ask_raw(app, &known, &operation, payload).await?;
    let Some(thread_id) = sender else { return Ok(answer) };
    let mut receipt: Receipt = serde_json::from_str(answer.get())?;
    receipt.from = Address { core_id: member.clone(), thread_id };
    Ok(to_raw_value(&receipt)?)
}

/// About a project of the machine `member` that belongs together with one of the contact.
async fn associated(app: &'static App, known: &Known, member: &str, payload: Box<RawValue>) -> Result<Box<RawValue>> {
    let route = parsed::<shared::Asked>(Project::NAME, &payload)?.between();
    let is_between = |route: &shared::Route| {
        let shared::Route { source, target } = route;
        source.owner_core_id == app.keys.id && source.core_id == *member && target.owner_core_id == known.core_id
    };
    let stake = || match &route {
        Some(route) if is_between(route) => app.read(|view| stake(view, app, &known.core_id, &route.source)),
        _ => Ok(None),
    };
    let Some(before) = stake()? else {
        refuse!("route.source: expected this member current granted endpoint");
    };
    let answer = ask_raw(app, known, Project::NAME, payload).await?;
    if stake()? != Some(before) {
        refuse!("route.source: member or project grant changed during request");
    }
    Ok(answer)
}

fn parsed<T: DeserializeOwned>(operation: &str, payload: &RawValue) -> Result<T> {
    serde_json::from_str(payload.get()).map_err(|error| Error::Invalid(format!("{operation}: {error}")))
}
