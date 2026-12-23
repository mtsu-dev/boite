//! The notifications of a device that has its page, and with it its subscription, at another machine of the group.
//! That one hands them over, and sees to what the device wants to hear of.

use super::{Member, ask, change, roster};
use crate::{
    App,
    devices::Paired,
    error::{Error, Result, log, refuse},
    push,
    store::{Db, Tx},
    token,
};
use api::{
    Time, none,
    push::{Kind, Notification},
    rules::MachineId,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, time::Duration};

/// How long the same news is known for the same.
const KNOWN: Duration = Duration::from_secs(2 * 60);

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Forwarded {
    id: String,
    device: String,
    push: News,
    /// Whoever hears of these kinds has already heard enough.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    covered_by: Vec<Kind>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct News {
    #[serde(flatten)]
    note: Notification,
    /// Not every version knows all kinds: the one in `note` is one that each does.
    #[serde(default, skip_serializing_if = "none")]
    specific_kind: Option<Kind>,
}

#[derive(Serialize, Deserialize)]
pub struct Delivered {
    delivered: bool,
}

/// A device whose notifications go through another machine.
pub struct Away {
    pub paired: Paired,
    home: Member,
    /// Its name in the group.
    device: String,
}

/// Each device that is subscribed elsewhere, once.
pub fn away(db: &Db, app: &App) -> Result<Vec<Away>> {
    let Some(roster) = roster(db)? else { return Ok(vec![]) };
    let mut known = BTreeSet::new();
    let rows = db.rows::<Paired>("WHERE data ->> 'push' IS NULL", [])?;
    let away = rows.into_iter().filter_map(|paired| {
        let (at, device) = match paired.device() {
            Some(id) => (&*roster.device(id)?.push.as_ref()?.0, id),
            None => {
                let id = paired.through.as_ref()?.member.strip_prefix("device:")?;
                (roster::home(id)?, id)
            }
        };
        let home = roster.member(at).filter(|_| at != app.keys.id)?.clone();
        let device = device.to_string();
        known.insert(device.clone()).then_some(Away { paired, home, device })
    });
    Ok(away.collect())
}

/// The name of the machine that a device without a key was paired with, if it is another one. It has its page there:
/// news from here would not say which machine they are of.
pub fn notified_by(db: &Db, app: &App, paired: &Paired) -> Result<Option<String>> {
    let Some(roster) = roster(db)? else { return Ok(None) };
    let through = paired.through.as_ref().filter(|_| paired.device().is_none());
    let home = through.and_then(|through| roster::home(through.member.strip_prefix("device:")?));
    let home = home.filter(|at| *at != app.keys.id).and_then(|at| roster.member(at));
    Ok(home.map(|home| home.card.name.clone()))
}

/// Sends news through the machine that has the subscription.
pub async fn forward(app: &'static App, Away { home, device, .. }: Away, note: Notification, covered_by: Vec<Kind>) {
    let kind = note.kind.map(Kind::wide);
    let specific_kind = note.kind.filter(|narrow| Some(*narrow) != kind);
    let push = News { note: Notification { kind, ..note }, specific_kind };
    let sent = Forwarded { id: token::new(), device, push, covered_by };
    if let Err(error) = ask::ask::<ask::Push>(app, &home, &sent).await {
        log!("notifications: {} did not hand one to its device: {}", home.card.name, error.problem().message);
    }
}

/// Another machine has news for a device that is subscribed here.
pub async fn hear(app: &'static App, from: Member, sent: Forwarded) -> Result<Delivered> {
    let Forwarded { id, device, push: News { note, specific_kind }, covered_by } = sent;
    if id.len() > 64 || device.len() > 300 {
        return Err(Error::Invalid("group.push: expected a short id and the name of a device".into()));
    }
    let Some(paired) = app.read(|view| here(view, app, &device))? else {
        refuse!("group.push device {device} is not a device of this machine");
    };
    let from = &from.card.core_id;
    if !app.door.lock().is_new(format!("news {from} {id}"), Time::now() + KNOWN) {
        return Ok(Delivered { delivered: true });
    }
    let note = Notification { kind: specific_kind.or(note.kind), ..note };
    Ok(Delivered { delivered: push::relayed(app, from, paired, note, &covered_by)? })
}

/// The row of a device that the group says is subscribed at this machine.
fn here(db: &Db, app: &App, device: &str) -> Result<Option<Paired>> {
    let Some(roster) = roster(db)? else { return Ok(None) };
    let own = &app.keys.id;
    let is_ours = match roster.device(device) {
        Some(keyed) => keyed.push.as_ref().is_some_and(|at| at.0 == *own),
        None => roster.paired(device).is_some() && roster::home(device) == Some(own),
    };
    let is_it = |paired: &Paired| match paired.device() {
        Some(id) => id == device,
        None => {
            device.strip_prefix(&**own).and_then(|it| it.strip_prefix(':')) == Some(&*paired.session.id.to_string())
        }
    };
    Ok(db.rows::<Paired>("", [])?.into_iter().find(|paired| is_ours && is_it(paired)))
}

/// A device is subscribed at this machine from now on: the others are told to go through it.
pub fn subscribed(tx: &mut Tx, paired: &Paired) -> Result<()> {
    let Some(id) = paired.device() else { return Ok(()) };
    change(tx, |tx, roster, rev| {
        let own = Some(MachineId(tx.app.keys.id.clone()));
        if let Some(device) = roster.device_keys.get_mut(id).filter(|device| device.push != own) {
            (device.push, device.rev) = (own, rev);
        }
        Ok(())
    })
    .map(drop)
}
