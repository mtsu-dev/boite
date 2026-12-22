//! The devices of a group, and how each gets into any machine of it.
//!
//! One that has a key of its own is in the list, on the word of whoever let it in, and says who it is by a signature
//! at every machine. One that has only a token of one machine asks that machine for a ticket: its word, good for a
//! minute, at one address and once, which the other machine makes a token of its own from.

use super::{
    change, ensure, for_owner, join, required, roster, roster as list,
    roster::{Admission, Device, Paired as Listed, Roster},
    show,
};
use crate::{
    App, Caller,
    devices::{self, Known, Paired, Through},
    error::{Error, Result, refuse},
    keys::{self, signed},
    router::Routes,
    store::{Db, Tx},
    token,
};
use api::{
    DONE, Done, Time, close,
    core::{Credential, Named},
    devices::{Link, PairParams, Role},
    group::{
        self, AddDevice, CancelDevice, CancelParams, DeviceLink, DeviceParams, EnrollDevice, EnrollParams, Enrolled,
        GetTicket, Group, RevokeDevice, Ticket, TicketParams,
    },
    rules::MachineId,
};
use base64::{Engine, prelude::BASE64_STANDARD as BASE64, prelude::BASE64_URL_SAFE_NO_PAD as BASE64_URL};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Duration;

/// How long a ticket is good for, and how far the clocks of two machines may be apart.
const TICKET: Duration = Duration::from_secs(60);
const APART: Duration = Duration::from_secs(60);
/// The same for the clock of a device.
const SKEW: Duration = Duration::from_secs(2 * 60);

pub fn routes(routes: &mut Routes) {
    routes.write::<AddDevice>(|tx, _| {
        ensure(tx)?;
        let Link { url, expires_at, .. } = devices::link(tx, PairParams { role: Role::Device })?;
        let invite = join::invite(tx)?.invite.replace(':', "%3A");
        Ok(DeviceLink { url: format!("{url}#{}{invite}", join::IN_LINK), expires_at })
    });
    routes.write::<CancelDevice>(cancel);
    routes.write::<RevokeDevice>(revoke);
    routes.write::<EnrollDevice>(enroll);
    routes.write::<GetTicket>(ticket);
}

fn cancel(tx: &mut Tx, CancelParams { url }: CancelParams) -> Result<Done> {
    let halves = url.split_once(&format!("#{}", join::IN_LINK));
    let halves = halves.and_then(|(link, invite)| Some((link.split_once("?grant=")?.1.split('&').next()?, invite)));
    let Some((grant, _)) = halves else {
        let expected = "url: expected the link Add a device gave, with ?grant= and #join=";
        return Err(Error::Invalid(expected.into()));
    };
    tx.app.door.lock().withdraw(grant);
    join::withdraw(tx.app, &url);
    Ok(DONE)
}

/// Lets a device in at every machine, on the word of this one. The same key again is the same device. `legacy` is what
/// the device was before it had a key. Gives its name.
pub fn admit(tx: &mut Tx, public: &str, name: &str, role: Role, legacy: Option<String>) -> Result<String> {
    let Some(id) = keys::device_name(public) else {
        return Err(Error::Invalid("publicKey: expected a raw Ed25519 key in base64url".into()));
    };
    ensure(tx)?;
    change(tx, |tx, roster, rev| {
        let known = roster.device_keys.get(&id).cloned();
        if known.as_ref().is_some_and(|known| known.removed) {
            return Err(Error::Unauthorized("This device was removed from the group. It needs a new key.".into()));
        }
        let is_in = roster.device(&id).is_some();
        let mut before = known.as_ref().map(|known| known.legacy.clone()).unwrap_or_default();
        let is_news = legacy.is_some_and(|legacy| before.insert(legacy));
        if !is_news && is_in && known.as_ref().is_some_and(|known| known.role == role) {
            return Ok(());
        }
        if before.len() > list::LEGACY {
            refuse!("This device took the place of too many older ones. Add it again under a new key.");
        }
        let live = roster.device_keys.keys().filter(|id| roster.device(id).is_some()).count();
        if !is_in && live >= list::DEVICES {
            refuse!("A group holds at most {} devices. Remove one that is not used any more.", list::DEVICES);
        }
        if known.is_none() && roster.device_keys.len() >= list::DEVICES_EVER {
            refuse!("This group has listed {} devices over its life and takes no new one.", list::DEVICES_EVER);
        }
        let own = &tx.app.keys;
        let sig = own.sign(&list::admits_device(&roster.id, &id, role));
        let device = Device {
            id: id.clone(),
            public_key: public.into(),
            name: list::named(name, 100, "device"),
            role,
            admit: Admission { by: MachineId(own.id.clone()), sig },
            at: known.as_ref().map_or(tx.now, |known| known.at),
            rev,
            push: known.and_then(|known| known.push),
            legacy: before,
            removed: false,
        };
        roster.device_keys.insert(id.clone(), device);
        Ok(())
    })?;
    Ok(id)
}

/// A device that was removed is told so before it spends a link: it makes a new key, and the link is good for that.
pub fn refuse_removed(db: &Db, app: &App, public: &str, nonce: Option<&str>) -> Result<()> {
    let id = keys::device_name(public).unwrap_or_default();
    match roster(db)?.is_some_and(|roster| roster.device_keys.get(&id).is_some_and(|device| device.removed)) {
        true => Err(removed(app, nonce.unwrap_or_default(), &id)),
        false => Ok(()),
    }
}

/// It forgets its key on our signature only: anybody could stand at this address and say so.
fn removed(app: &App, nonce: &str, id: &str) -> Error {
    let (own, public) = (&app.keys.id, &app.keys.public);
    let sig = app.keys.sign(&format!("boite-group-device-revoked\n{own}\n{nonce}\n{id}"));
    Error::Removed(json!({ "reason": "device-revoked", "publicKey": public, "sig": sig }))
}

/// A device of the group signs for this machine, at this moment, and never the same thing twice.
pub fn sign_in(app: &'static App, id: &str, at: Time, nonce: &str, sig: &str, client: &Named) -> Result<Known> {
    if !(16..=64).contains(&nonce.len()) {
        return Err(Error::Invalid("device.nonce must have 16 to 64 characters".into()));
    }
    // It goes into something this core signs.
    if !list::is_id(id) {
        return Err(Error::Invalid("device.id must be the SHA-256 of the key of the device".into()));
    }
    let own = &app.keys.id;
    let Some(roster) = app.read(|view| roster(view))? else {
        // It keeps its key: another group that has this machine may know it.
        let sig = app.keys.sign(&format!("boite-group-ungrouped\n{own}\n{nonce}"));
        return Err(Error::Ungrouped(json!({ "reason": "ungrouped", "publicKey": app.keys.public, "sig": sig })));
    };
    let Some(device) = roster.device_keys.get(id) else {
        let soon = "This machine has not heard of this device yet. Its group tells it within seconds.";
        return Err(Error::Unavailable(soon.into()));
    };
    if Time::now().0.abs_diff(at.0) > SKEW.as_millis() as u64 {
        refuse!("The clocks of this device and of this machine are more than two minutes apart. Set the wrong one.");
    }
    let said = format!("boite-device-hello\n{own}\n{}\n{nonce}", at.0);
    if !signed(&device.public_key, &said, sig) {
        return Err(Error::Unauthorized("This device did not sign for this machine.".into()));
    }
    if device.removed {
        return Err(removed(app, nonce, id));
    }
    if roster.device(id).is_none() {
        return Err(Error::Unauthorized("The machine that let this device in is not in the group any more.".into()));
    }
    if !app.door.lock().is_new(said, at + SKEW) {
        refuse!("This signature was already used.");
    }
    let key = devices::of_key(id);
    let paired = app.write(|tx| match devices::known(tx, &key)? {
        Some(paired) => Ok(paired),
        None => {
            let mut paired = devices::open(tx, key, &device.name, client, device.role, None)?;
            // It has a row already where it was let in.
            paired.session.group = true;
            tx.put(&paired)?;
            Ok(paired)
        }
    })?;
    devices::came(app, paired.session.id)
}

/// A device that has a token here hands over the key it made since.
fn enroll(tx: &mut Tx, EnrollParams { public_key, name, at, sig }: EnrollParams) -> Result<Enrolled> {
    let Caller::Paired(session, role) = tx.caller else { refuse!("This is for a paired device.") };
    let paired = tx.get::<Paired>(session)?;
    let own = tx.app.keys.id.clone();
    let said = format!("boite-device-hello\n{own}\n{}\nenroll", at.0);
    if tx.now.0.abs_diff(at.0) > SKEW.as_millis() as u64 || !signed(&public_key, &said, &sig) {
        return Err(Error::Invalid("sig: expected the device's signature for this machine, dated now".into()));
    }
    let legacy = match (paired.device(), &paired.through) {
        (Some(_), _) => refuse!("This device already has its key."),
        (_, Some(through)) => through.member.strip_prefix("device:").map(str::to_string),
        (_, None) => Some(format!("{own}:{session}")),
    };
    let name = name.unwrap_or(paired.session.client.name);
    let id = admit(tx, &public_key, &name, role, legacy)?;
    let group = show(tx, tx.app, &required(tx)?, Some(id.clone()), role == Role::Owner)?;
    Ok(Enrolled { id, group })
}

fn revoke(tx: &mut Tx, DeviceParams { id }: DeviceParams) -> Result<Group> {
    let roster = change(tx, |_, roster, rev| {
        if roster.device_keys.get(&id).is_some_and(|device| !device.removed) {
            end_key(roster, &id, rev);
        } else if roster.paired(&id).is_some() {
            end_paired(roster, &id, "", Role::Device, rev);
        } else {
            refuse!("{id} is not a device of this group.");
        }
        Ok(())
    })?;
    for_owner(tx, &roster)
}

/// The owner sent a device away here: it goes everywhere.
pub fn end(tx: &mut Tx, paired: &Paired) -> Result<()> {
    if roster(tx)?.is_none() {
        return Ok(());
    }
    let here = format!("{}:{}", tx.app.keys.id, paired.session.id);
    let session = &paired.session;
    let told = paired.through.as_ref().and_then(|through| through.member.strip_prefix("device:"));
    change(tx, |_, roster, rev| {
        match paired.device() {
            Some(id) => end_key(roster, id, rev),
            // Its ticket can be here before the list that has the device: the removal is written all the same.
            None if told.is_some() || roster.devices.contains_key(&here) => {
                end_paired(roster, told.unwrap_or(&here), &session.client.name, session.role, rev);
            }
            // The program of another machine, or a device that never left this one.
            None => {}
        }
        Ok(())
    })
    .map(drop)
}

/// A key goes with everything it took the place of.
fn end_key(roster: &mut Roster, id: &str, rev: u64) {
    let Some(device) = roster.device_keys.get_mut(id).filter(|device| !device.removed) else { return };
    (device.removed, device.rev) = (true, rev);
    let (name, role, legacy) = (device.name.clone(), device.role, device.legacy.clone());
    legacy.iter().for_each(|id| end_paired(roster, id, &name, role, rev));
}

fn end_paired(roster: &mut Roster, id: &str, name: &str, role: Role, rev: u64) {
    let name = list::named(name, 100, "device");
    let new = Listed { id: id.into(), name, role, rev, removed: false };
    let device = roster.devices.entry(id.into()).or_insert(new);
    if !device.removed {
        (device.removed, device.rev) = (true, rev);
    }
}

/// Sends away every device and program that the group does not let in any more.
pub fn settle(tx: &mut Tx, roster: Option<&Roster>) -> Result<()> {
    let own = &tx.app.keys.id;
    let given = roster.map(|roster| for_keys(roster.addresses(own))).unwrap_or_default();
    for paired in tx.rows::<Paired>("", [])? {
        let removed = |id: &str| roster.is_some_and(|roster| roster.devices.get(id).is_some_and(|it| it.removed));
        let is_in = |id: &str| roster.is_some_and(|roster| roster.member(id).is_some());
        let stays = match (paired.device(), &paired.through) {
            (Some(id), _) => roster.is_some_and(|roster| roster.device(id).is_some()),
            // A token that was given for an address goes there: this machine may not be the one that has it now.
            (_, Some(Through { at, .. })) if !given.contains(at) => false,
            (_, Some(Through { member, .. })) => match member.split_once(':') {
                Some(("device", id)) => !removed(id) && list::home(id).is_some_and(is_in),
                Some((_, id)) => is_in(id),
                None => false,
            },
            (_, None) => !removed(&format!("{own}:{}", paired.session.id)),
        };
        if !stays {
            let was_removed = paired.device().is_some_and(|id| {
                roster.is_some_and(|roster| roster.device_keys.get(id).is_some_and(|device| device.removed))
            });
            devices::send_away(tx, &paired, if was_removed { close::DEVICE_REVOKED } else { close::UNAUTHORIZED })?;
        }
    }
    Ok(())
}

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

fn ticket(tx: &mut Tx, TicketParams { core_id, url }: TicketParams) -> Result<Ticket> {
    let (roster, own) = (required(tx)?, tx.app.keys.id.clone());
    let Some(target) = roster.member(&core_id).filter(|_| core_id != own) else {
        refuse!("{core_id} is not another machine of this group.");
    };
    let addresses = roster.addresses(&core_id);
    let mut usable = for_keys(addresses.clone()).into_iter();
    let Some(url) = usable.find(|address| url.as_ref().is_none_or(|url| url == address)) else {
        refuse!("{} gives no such address that a key may be sent to.", target.card.name);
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
        Caller::Core | Caller::Owner | Caller::Agent(_) => (format!("core:{own}"), Role::Owner),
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
        match roster.devices.get(&id) {
            Some(known) if known.removed => {
                return Err(Error::Unauthorized("This device was removed from the group.".into()));
            }
            Some(_) => return Ok(()),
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
    if !app.door.lock().is_new(format!("ticket {} {}", word.iss, word.nonce), word.exp + APART) {
        return Err(wrong("was already used"));
    }
    let token = token::new();
    let through = Through { member: word.sub, at: word.u };
    let paired =
        app.write(|tx| devices::open(tx, token::hash(&token), &client.name, client, word.role, Some(through)))?;
    let credential = Credential { id: paired.session.id, token };
    Ok(Known { token: Some(credential), ..devices::came(app, paired.session.id)? })
}

/// Every device that is in, with what this machine knows of each.
pub fn shown(db: &Db, app: &App, roster: &Roster) -> Result<Vec<group::Device>> {
    let own = &app.keys.id;
    let rows = db.rows::<Paired>("", [])?;
    let known = |ids: &[&String]| {
        let is = |row: &&Paired| {
            let through = row.through.as_ref().and_then(|through| through.member.strip_prefix("device:"));
            let here = format!("{own}:{}", row.session.id);
            ids.iter().any(|id| row.device() == Some(id) || through == Some(id) || **id == here)
        };
        rows.iter().filter(is).map(|row| &row.session).collect::<Vec<_>>()
    };
    let hub = app.hub.lock();
    let keyed = roster.device_keys.values().filter(|device| roster.device(&device.id).is_some());
    let taken: Vec<&String> = keyed.clone().flat_map(|device| &device.legacy).collect();
    let mut shown: Vec<_> = keyed
        .map(|device| {
            let ids: Vec<_> = device.legacy.iter().chain([&device.id]).collect();
            (&device.id, &device.name, device.role, &device.admit.by.0[..], Some(device.at), known(&ids))
        })
        .collect();
    let paired = roster.devices.values().filter(|it| roster.paired(&it.id).is_some() && !taken.contains(&&it.id));
    shown.extend(paired.map(|device| {
        let known = known(&[&device.id]);
        let added = known.iter().map(|session| session.created_at).min();
        (&device.id, &device.name, device.role, list::home(&device.id).unwrap_or_default(), added, known)
    }));
    let device =
        |(id, name, role, by, added_at, known): (&String, &String, Role, &str, _, Vec<&api::devices::Session>)| {
            let is_known = !known.is_empty();
            group::Device {
                id: id.clone(),
                name: name.clone(),
                role,
                by: Some(by.into()),
                added_at,
                last_seen_at: known.iter().map(|session| session.last_seen_at).max(),
                online: is_known.then(|| known.iter().any(|session| hub.is_here(session.id))),
                legacy: id.contains(':').then_some(true),
            }
        };
    Ok(shown.into_iter().map(device).collect())
}
