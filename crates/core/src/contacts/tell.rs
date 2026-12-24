//! What a contact is told as soon as it is linked, and then whenever there is something new: first who this side is,
//! then what waits for it, in order.

use super::{DOCUMENT, answers, ask, find, list, mail, messages, operations::Sync, shared, sync};
use crate::{
    App,
    error::{Error, Result, log},
    store::Tx,
};
use api::contacts::Role;
use std::time::Duration;
use tokio::time::timeout;

/// When something is tried again that found no answer.
pub const AGAIN: Duration = Duration::from_secs(30);

/// There is something to tell.
pub fn news(app: &App, id: &str) {
    app.contacts.peers.lock().entry(id.into()).or_default().news.notify_one();
}

/// Tells it, for as long as this runs. It never ends by itself.
pub async fn follow(app: &'static App, id: &str) {
    let news = app.contacts.peers.lock().entry(id.into()).or_default().news.clone();
    shared::linked(app, id);
    loop {
        let again = tell(app, id).await.unwrap_or_else(|error| {
            log!("contacts: {id} could not be told: {error:?}");
            Some(AGAIN)
        });
        match again {
            Some(wait) => drop(timeout(wait, news.notified()).await),
            None => news.notified().await,
        }
    }
}

/// Everything that waits for it. Gives when to go on, if something still does.
async fn tell(app: &'static App, id: &str) -> Result<Option<Duration>> {
    let Some(known) = app.read(|view| find(view, id))? else { return Ok(None) };
    if known.sync_pending > 0 {
        match ask::ask::<Sync>(app, &known, &sync::news(app, &known).await?).await {
            Ok(_) => {}
            // It says no, and would again.
            Err(Error::Refused(why)) => log!("contacts: {} does not take what it is told: {why}", known.name),
            Err(_) => return Ok(Some(AGAIN)),
        }
        sync::told(app, &known)?;
    }
    let soon = messages::send(app, id).await?;
    // What puts two conversations in touch goes before what they write.
    if !answers::tell(app, &known).await? {
        return Ok(Some(AGAIN));
    }
    // A letter goes by an association that the other side has to know first.
    if !shared::flush(app, id, &app.keys.id).await? {
        return Ok(Some(AGAIN));
    }
    let next = mail::hand_over(app, &known).await?;
    Ok([soon, next].into_iter().flatten().min())
}

/// Every contact is to hear again who this is.
pub fn tell_all(tx: &mut Tx) -> Result<()> {
    let mut list = list(tx)?;
    list.iter_mut().for_each(|known| known.sync_pending += 1);
    tx.put_document(DOCUMENT, &list)?;
    tx.then(move |app| list.iter().for_each(|known| news(app, &known.core_id)));
    Ok(())
}

/// This machine answers at another address: those who call it hear of that while they still can.
pub fn moved(app: &'static App) {
    let told =
        app.write(|tx| if list(tx)?.iter().any(|known| known.role == Role::Host) { tell_all(tx) } else { Ok(()) });
    if let Err(error) = told {
        log!("contacts: nobody was told where this machine is now: {:#}", error.into_anyhow());
    }
}
