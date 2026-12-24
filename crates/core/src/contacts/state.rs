//! What a client shows of the contacts, and what it takes to know.

use super::{
    Known, SETTINGS, elsewhere, flags, funnel, held, invite, is_carried, is_on, lan, list, messages, moved, operator,
    relations, requests, shares,
};
use crate::{App, devices::tailscale, error::Result, group, store::Db};
use api::{
    Time,
    contacts::{Contact, Link, Own, Role, State},
    rules::MachineId,
};
use std::time::Duration;
use tokio::time::Instant;

/// How long what Tailscale says of this machine is good for.
pub const NAMED: Duration = Duration::from_secs(60);

/// What is shown of a contact.
pub fn shown(app: &App, db: &Db, known: &Known) -> Result<Contact> {
    if known.through.is_some() {
        return Ok(known.shown.clone());
    }
    let is_open = app.contacts.peers.lock().get(&known.core_id).is_some_and(|peer| peer.link.is_some());
    let link = match known.role {
        _ if is_open => Link::Connected,
        Role::Guest if is_on(db) && is_carried(known) => Link::Connecting,
        Role::Guest | Role::Host => Link::Offline,
    };
    Ok(Contact { link, latest: messages::latest(db, &known.core_id)?, ..known.shown.clone() })
}

/// The port that this core listens on.
pub fn port(app: &App) -> u16 {
    app.url.rsplit(':').next().and_then(|port| port.parse().ok()).unwrap_or_default()
}

pub async fn state(app: &'static App) -> Result<State> {
    let tailscale = shares::state(app).await;
    app.read(|view| {
        let mut contacts = list(view)?.iter().map(|known| shown(app, view, known)).collect::<Result<Vec<_>>>()?;
        contacts.extend(elsewhere::for_owner(view, app)?);
        Ok(State {
            own: Own { core_id: MachineId(app.keys.id.clone()), machine: group::own_name() },
            contacts,
            requests: requests::shown(view)?,
            settings: view.document(SETTINGS)?,
            tailscale,
            invitations: invite::open(view, Time::now())?.len(),
            internet: true,
            funnel: funnel::shown(app),
            lan: lan::state(app),
            bot: operator::living(view)?.map(Into::into),
            relations: relations::all(view)?,
            flags: flags::shown(view)?,
            mail: held::letters(view)?,
        })
    })
}

/// This machine in its tailnet, as it was a minute ago at most.
pub async fn own(app: &'static App) -> tailscale::Own {
    own_since(app, NAMED).await
}

/// The same, as it was this long ago at most.
pub async fn own_since(app: &'static App, age: Duration) -> tailscale::Own {
    let mut known = app.contacts.own.lock().await;
    if let Some((_, own)) = known.as_ref().filter(|(at, _)| at.elapsed() < age) {
        return own.clone();
    }
    let own = tailscale::own(app).await;
    let before = known.replace((Instant::now(), own.clone()));
    drop(known);
    // Whoever calls this machine by the name before hears of that while they still can.
    if own.name.is_some() && before.is_some_and(|(_, before)| before.name != own.name) {
        moved(app);
    }
    own
}
