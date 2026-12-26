//! The group as its clients see it.

use super::{
    SEEN,
    roster::{self, Member, Roster},
};
use crate::{
    App,
    devices::Paired,
    error::Result,
    store::{Db, Tx, View},
};
use api::{
    Time,
    devices::{Role, Session},
    group::{Device, Group, Machine},
    rules::MachineId,
};
use std::collections::BTreeMap;

pub fn for_owner(db: &Tx, roster: &Roster) -> Result<Group> {
    show(db, db.app, roster, None, true)
}

pub fn shown(view: &View, roster: &Roster, device: Option<String>) -> Result<Group> {
    let sees_all = !view.caller.is_guest();
    show(view, view.app, roster, device, sees_all)
}

/// The group as a client sees it. `sees_all` is for the owner: a device is shown no other device.
pub fn show(db: &Db, app: &App, roster: &Roster, device: Option<String>, sees_all: bool) -> Result<Group> {
    let mut seen: BTreeMap<String, Time> = db.document(SEEN)?;
    let cores = roster.members().map(|Member { card, epoch, .. }| Machine {
        core_id: card.core_id.clone(),
        name: card.name.clone(),
        os: card.os.clone(),
        addresses: roster.addresses(&card.core_id),
        epoch: *epoch,
        last_seen_at: seen.remove(&card.core_id),
    });
    let home =
        |home: &Option<MachineId>| home.as_ref().filter(|id| roster.member(&id.0).is_some()).map(|id| id.0.clone());
    let mut devices = devices(db, app, roster)?;
    devices.retain(|other| sees_all || Some(&other.id) == device.as_ref());
    Ok(Group {
        id: roster.id.clone(),
        name: roster.name.clone(),
        own: app.keys.id.clone(),
        cores: cores.collect(),
        devices,
        device,
        settings_home: home(&roster.settings_home),
        bots_home: home(&roster.bots_home),
    })
}

/// Every device that is in, with what this machine knows of each.
fn devices(db: &Db, app: &App, roster: &Roster) -> Result<Vec<Device>> {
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
        (&device.id, &device.name, device.role, roster::home(&device.id).unwrap_or_default(), added, known)
    }));
    let device = |(id, name, role, by, added_at, known): (&String, &String, Role, &str, _, Vec<&Session>)| {
        let is_known = !known.is_empty();
        Device {
            id: id.clone(),
            name: name.clone(),
            role,
            by: Some(by.into()),
            added_at,
            last_seen_at: known.iter().map(|session| session.last_seen_at).max(),
            online: is_known.then(|| known.iter().any(|session| hub.is_here(session.id))),
            legacy: id.contains(':').then_some(true),
            sessions: known.iter().map(|session| session.id).collect(),
        }
    };
    Ok(shown.into_iter().map(device).collect())
}
