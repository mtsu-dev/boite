//! Tickets: a client that is in here goes on to another machine of the group with a word signed here, which counts once
//! and for a moment.

use super::{
    change, required, roster,
    roster::{self as list, Paired as Listed},
};
use crate::{
    App, Caller,
    devices::{self, Known, Paired, Through},
    error::{Error, Result, refuse},
    keys,
    store::Tx,
    token,
};
use api::{
    Time,
    core::{Credential, Named},
    devices::Role,
    group::{Ticket, TicketParams},
};
use base64::{
    Engine,
    prelude::{BASE64_STANDARD as BASE64, BASE64_URL_SAFE_NO_PAD as BASE64_URL},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, time::Duration};

/// How long a ticket is good for, and how far the clocks of two machines may be apart.
const TICKET: Duration = Duration::from_secs(60);
const APART: Duration = Duration::from_secs(60);
/// The tickets that were used here, for as long as each would be believed. A core that starts again knows them.
const SPENT: &str = "group.tickets";

/// What one machine says to another of a client.
#[derive(Serialize, Deserialize)]
struct Word {
    v: u8,
    /// The group.
    g: String,
    /// Who says it, and to whom.
    iss: String,
    aud: String,
    /// The one address it is good at.
    u: String,
    /// `core:` and a machine, for its own app, or `device:` and a device.
    sub: String,
    role: Role,
    nonce: String,
    exp: Time,
}

/// The addresses that a key may be sent to: over HTTPS where there is any, for nobody else has that name. Without it,
/// those written in numbers, which no server of names can lead astray.
pub fn for_keys(addresses: Vec<String>) -> Vec<String> {
    let (safe, plain): (Vec<_>, Vec<_>) = addresses.into_iter().partition(|address| address.starts_with("https://"));
    let is_number = |address: &String| {
        let host = address.trim_start_matches("http://");
        host.starts_with('[') || host.split(':').next().is_some_and(|host| host.parse::<std::net::Ipv4Addr>().is_ok())
    };
    if safe.is_empty() { plain.into_iter().filter(is_number).collect() } else { safe }
}

pub fn ticket(tx: &mut Tx, TicketParams { core_id, url }: TicketParams) -> Result<Ticket> {
    let (roster, own) = (required(tx)?, tx.app.keys.id.clone());
    let Some(target) = roster.member(&core_id).filter(|_| core_id != own) else {
        refuse!({ "field": "coreId" }, "{core_id} is not another machine of this group.");
    };
    let addresses = roster.addresses(&core_id);
    let mut usable = for_keys(addresses.clone()).into_iter();
    let Some(url) = usable.find(|address| url.as_ref().is_none_or(|url| url == address)) else {
        refuse!({ "field": "url" }, "{} gives no such address that a key may be sent to.", target.card.name);
    };
    let (sub, role) = match tx.caller {
        Caller::Paired(session, role) => {
            let paired = tx.get::<Paired>(session)?;
            if paired.has_key() {
                refuse!("A device that has a key says hello to the other machine itself.");
            }
            // One that came through the group keeps the name it came under.
            let known = paired.through.map(|through| through.member);
            let here = || format!("{own}:{session}");
            let sub = known.map_or_else(|| list_paired(tx, here(), &paired.session.client.name, role), Ok)?;
            (sub, role)
        }
        Caller::Core | Caller::Owner | Caller::Agent(_) | Caller::Plugin(_) => (format!("core:{own}"), Role::Owner),
    };
    let exp = tx.now + TICKET;
    let word = Word {
        v: 1,
        g: roster.id,
        iss: own,
        aud: core_id.clone(),
        u: url.clone(),
        sub,
        role,
        nonce: token::new(),
        exp,
    };
    let word = BASE64_URL.encode(serde_json::to_vec(&word)?);
    let sig = BASE64.decode(tx.app.keys.sign(&format!("boite-group-ticket\n{word}")))?;
    let ticket = format!("{word}.{}", BASE64_URL.encode(sig));
    Ok(Ticket { ticket, core_id, addresses, url, expires_at: exp })
}

/// A device with a token of this machine is in the list from the first time it goes elsewhere.
fn list_paired(tx: &mut Tx, id: String, name: &str, role: Role) -> Result<String> {
    change(tx, |_, roster, rev| {
        let live = roster.devices.keys().filter(|id| roster.paired(id).is_some()).count();
        match roster.devices.get(&id) {
            Some(known) if known.removed => {
                return Err(Error::Unauthorized("This device was removed from the group.".into()));
            }
            Some(_) => return Ok(()),
            None if live >= list::DEVICES => {
                refuse!("A group holds at most {} devices. Remove one that is not used any more.", list::DEVICES);
            }
            None if roster.devices.len() >= list::DEVICES_EVER => {
                refuse!("This group has listed {} devices over its life and takes no new one.", list::DEVICES_EVER);
            }
            None => {}
        }
        let name = list::named(name, 100, "device");
        roster.devices.insert(id.clone(), Listed { id: id.clone(), name, role, rev, removed: false });
        Ok(())
    })?;
    Ok(format!("device:{id}"))
}

/// Another machine gave this client a ticket for this one.
pub fn enter(app: &'static App, ticket: &str, client: &Named) -> Result<Known> {
    let wrong = |why: &str| Error::Unauthorized(format!("The ticket of the group {why}."));
    let roster = app.read(|view| roster(view))?.ok_or_else(|| wrong("is for another group"))?;
    let read = |ticket: &str| {
        let (word, sig) = ticket.split_once('.')?;
        let read = serde_json::from_slice::<Word>(&BASE64_URL.decode(word).ok()?).ok()?;
        Some((read, format!("boite-group-ticket\n{word}"), BASE64.encode(BASE64_URL.decode(sig).ok()?)))
    };
    let Some((word, said, sig)) = read(ticket).filter(|(word, ..)| word.v == 1) else { return Err(wrong("is torn")) };
    let own = &app.keys.id;
    if word.g != roster.id || word.aud != *own || word.iss == *own {
        return Err(wrong("is for another machine or another group"));
    }
    if !roster.member(&word.iss).is_some_and(|by| keys::vouched(&by.card.public_key, &said, &sig)) {
        return Err(wrong("is not signed by a machine that is in it"));
    }
    let now = Time::now();
    if word.exp + APART <= now || word.exp > now + TICKET + APART {
        return Err(wrong("expired, or the clocks of the two machines are more than a minute apart"));
    }
    if !for_keys(roster.addresses(own)).contains(&word.u) {
        return Err(wrong("is for an address this machine does not give"));
    }
    let is_welcome = match word.sub.split_once(':') {
        Some(("core", id)) => word.role == Role::Owner && roster.member(id).is_some(),
        Some(("device", id)) => {
            let home = list::home(id).is_some_and(|home| roster.member(home).is_some());
            home && !roster.devices.get(id).is_some_and(|device| device.removed)
        }
        _ => false,
    };
    if !is_welcome {
        return Err(wrong("is for somebody who is not in it any more"));
    }
    let (token, name) = (token::new(), format!("{} {}", word.iss, word.nonce));
    let through = Through { member: word.sub, at: word.u };
    let paired = app.write(|tx| {
        let mut spent: BTreeMap<String, Time> = tx.document(SPENT)?;
        spent.retain(|_, until| *until > now);
        if spent.insert(name, word.exp + APART).is_some() {
            return Err(wrong("was already used"));
        }
        tx.put_document(SPENT, &spent)?;
        devices::open(tx, token::hash(&token), &client.name, client, word.role, Some(through))
    })?;
    let credential = Credential { id: paired.session.id, token };
    Ok(Known { token: Some(credential), ..devices::came(app, paired.session.id)? })
}
