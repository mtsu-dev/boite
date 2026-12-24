//! What the other machines of the group hear of the contacts of this one: each contact that something of theirs is open
//! to as a [copy](super::copies), and [all](super::elsewhere) of them by name. It is said at every change, on the next
//! [visit](crate::group::visit).

use super::{copies::Copied, elsewhere, elsewhere::Held, list, relay};
use crate::{
    App,
    error::{Error, Result, log},
    group::{self, Member, ask, readers::admission},
    store::{Db, Tx},
    token::hex,
};
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What each machine heard last, by a hash of it.
const TOLD: &str = "contacts:told";

#[derive(Serialize, Deserialize)]
pub struct Told {
    pub contacts: Vec<Copied>,
    /// The first machines that had contacts said nothing of it.
    #[serde(default, skip_serializing_if = "api::none")]
    pub held: Option<Vec<Held>>,
}

/// What a machine did not hear yet, if there is something.
fn news(db: &Db, app: &App, machine: &str) -> Result<Option<(Told, String)>> {
    let known = list(db)?;
    let copies = known.iter().map(|known| relay::copy(db, app, known, machine)).collect::<Result<Vec<_>>>()?;
    let contacts = copies.into_iter().filter(|copied| !copied.grants.is_empty() || !copied.relations.is_empty());
    let told = Told { contacts: contacts.collect(), held: Some(elsewhere::told(app, db)?) };
    let said = serde_json::to_string(&(admission(db, app, machine)?, &told))?;
    let (now, mut heard) = (hex(digest(&SHA256, said.as_bytes())), db.document::<BTreeMap<String, String>>(TOLD)?);
    let is_news = match heard.remove(machine) {
        Some(before) => before != now,
        // One that never heard a thing knows that there is nothing.
        None => !known.is_empty(),
    };
    Ok(is_news.then_some((told, now)))
}

/// Whether there is something for a machine to hear. One that just said that it leaves hears nothing more.
pub fn waits(tx: &Tx, machine: &str) -> Result<bool> {
    Ok(group::member(tx, machine).is_ok() && news(tx, tx.app, machine)?.is_some())
}

/// Something may have changed: the machines that have to hear of it are visited.
pub fn settle(app: &'static App) {
    let settled = app.read(|view| {
        let mut called = vec![];
        for machine in group::others(view, app)? {
            let id = machine.card.core_id;
            if let Some((_, now)) = news(view, app, &id)?
                && app.contacts.called.lock().get(&id) != Some(&now)
            {
                called.push((id, now));
            }
        }
        Ok(called)
    });
    let settled = settled.and_then(|called| {
        if called.is_empty() {
            return Ok(());
        }
        app.write(|tx| called.iter().try_for_each(|(id, _)| group::call(tx, id)))?;
        app.contacts.called.lock().extend(called);
        Ok(())
    });
    settled.unwrap_or_else(|error| log!("contacts: the other machines were not told: {error:?}"));
}

/// Tells a machine what is new for it.
pub async fn tell(app: &'static App, machine: &Member) -> Result<()> {
    let id = &machine.card.core_id;
    let Some((told, now)) = app.read(|view| news(view, app, id))? else { return Ok(()) };
    match ask::ask::<ask::Mirror>(app, machine, &told).await {
        // It does not take that, and would not later.
        Ok(_) | Err(Error::Refused(_)) => {}
        Err(error) => return Err(error),
    }
    app.write(|tx| {
        let mut heard: BTreeMap<String, String> = tx.document(TOLD)?;
        heard.insert(id.clone(), now);
        tx.put_document(TOLD, &heard)
    })
}
