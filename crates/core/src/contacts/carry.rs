//! What the agents of another machine of the group ask of a contact that this one is linked to, when nothing there is
//! open to it. A letter goes out as from a [mailbox](super::mailboxes), where the contact answers.

use super::{
    Known,
    ask::{ask, ask_raw, why_off},
    find, list,
    mail::{self, checked},
    mailboxes,
    operations::{Deliver, Directory, Read, Search, Stands},
    own_face,
    route::{Asked, Later, needed},
    shown, tier,
};
use crate::{
    App,
    error::{Error, Result, refuse},
    group::{Member, ask::Operation, readers::admission},
    store::Db,
    talk::{self, mail::Sent},
};
use api::{
    Time, contacts,
    letters::{Address, Correspondent, Letter, Origin},
};
use serde::Serialize;
use serde_json::value::{RawValue, to_raw_value};

const CHANGED: &str = "route: the gateway contact admission changed; discover its contacts again";

/// Whoever asks, on the machine it says.
fn asks(from: &Member, asked: &Asked) -> Result<Correspondent> {
    checked(&from.card.core_id, &from.card.name, needed(asked.from.clone(), "from")?)
}

/// The contact, as long as it is the one that the other machine heard of.
fn contact(db: &Db, id: &str, since: Option<Time>) -> Result<Known> {
    match find(db, id)?.filter(|known| Some(known.added_at) == since) {
        Some(known) => Ok(known),
        None => refuse!("{CHANGED}"),
    }
}

/// One that this machine is linked to.
#[derive(Serialize)]
struct Offered {
    #[serde(flatten)]
    listed: contacts::Listed,
    admission: Time,
}

pub fn offered(app: &'static App, from: &Member, asked: Asked) -> Result<Box<RawValue>> {
    asks(from, &asked)?;
    if why_off(app).is_some() {
        return Ok(to_raw_value::<[Offered; 0]>(&[])?);
    }
    let offered = app.read(|view| {
        let offer = |known: &Known| {
            let listed = contacts::Listed {
                name: known.name.clone(),
                core_id: known.core_id.clone(),
                projects: known.offers.iter().map(|offer| offer.name.clone()).collect(),
                link: shown(app, view, known)?.link,
                relations: None,
            };
            Ok(Offered { listed, admission: known.added_at })
        };
        list(view)?.iter().map(offer).collect::<Result<Vec<_>>>()
    })?;
    Ok(to_raw_value(&offered)?)
}

pub async fn lookup(app: &'static App, from: &Member, asked: Asked) -> Result<Box<RawValue>> {
    asks(from, &asked)?;
    let (id, operation) = (needed(asked.core_id, "coreId")?, asked.operation.unwrap_or_default());
    if ![Directory::NAME, Search::NAME, Read::NAME].contains(&&*operation) {
        refuse!("route.operation: expected directory, search or read");
    }
    if let Some(why) = why_off(app) {
        refuse!("{why}");
    }
    let ground =
        || app.read(|view| Ok((contact(view, &id, asked.admission)?, admission(view, app, &from.card.core_id)?)));
    let (known, before) = ground()?;
    let said = ask_raw(app, &known, &operation, needed(asked.payload, "payload")?).await?;
    if ground()?.1 != before {
        refuse!("route: group admission or contact changed during lookup");
    }
    Ok(said)
}

pub async fn deliver(app: &'static App, from: &Member, asked: Asked) -> Result<Box<RawValue>> {
    let (source, letter) = (asks(from, &asked)?, needed(asked.letter, "letter")?);
    if (&letter.from.core_id, &letter.from.thread_id) != (&source.core_id, &source.thread_id) {
        refuse!("letter.from: expected the authenticated initiating conversation");
    }
    if let Some(why) = why_off(app) {
        refuse!("{why}");
    }
    let writer = Address { core_id: source.core_id.clone(), thread_id: source.thread_id.clone() };
    let (known, sent) = app.write(|tx| {
        let known = contact(tx, &letter.to.core_id, asked.admission)?;
        let is_human = letter.origin == Origin::ContactHuman;
        if !is_human {
            tier::check_heard(tx, Some(&known), source.agent.as_deref())?;
        }
        mail::check_times(tx.now, &letter, talk::FRESH)?;
        let mailbox = mailboxes::open(tx, source.clone(), &known, letter.created_at)?;
        let agent = source.agent.filter(|_| !is_human);
        let (core_id, thread_id, machine) = (app.keys.id.clone(), mailbox.id, own_face(tx)?);
        let from = Correspondent { core_id, thread_id, machine, agent, ..source };
        let to_machine = known.machine.clone();
        Ok((known, Letter { from, contact: None, to_machine, ..letter }))
    })?;
    let said = if asked.receipt == Some(true) {
        let sent = Sent { id: sent.id.clone(), from_thread_id: sent.from.thread_id.clone() };
        ask::<Stands>(app, &known, &sent).await
    } else {
        ask::<Deliver>(app, &known, &sent).await
    };
    let mut receipt = match said {
        Ok(receipt) if receipt.id == sent.id => receipt,
        Ok(_) => refuse!("route: invalid delivery receipt"),
        Err(Error::Unavailable(_)) => return Ok(to_raw_value(&Later { retry: true })?),
        Err(error) => return Err(error),
    };
    (receipt.from, receipt.to) = (writer, sent.to);
    Ok(to_raw_value(&receipt)?)
}
