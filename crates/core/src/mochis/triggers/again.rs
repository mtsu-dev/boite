//! A trigger of the Boite before this one, which woke its mochi there while it was here too, or which its person changed
//! there.

use super::{
    Former, files, is_same_place, take_over,
    waiting::{Held, drop_all, note},
};
use crate::{
    error::Result,
    mcp::safe::Safe,
    mochis::mail,
    store::{Document, Tx},
};
use api::triggers::{Outcome, Source, Trigger};

/// It rests from the last time that it woke its mochi, wherever that was.
pub fn again(tx: &mut Tx, Former { trigger: there, fired_at, tried_at, .. }: &Former) -> Result<()> {
    let Some(here) = tx.find::<Trigger>(there.id)? else { return Ok(()) };
    let mut held = Held::of(tx, here.id)?;
    (held.fired_at, held.tried_at) = (held.fired_at.max(*fired_at), held.tried_at.max(*tried_at));
    held.put(tx, here.id)?;
    if there.last_outcome_at <= here.last_outcome_at {
        return Ok(());
    }
    note(tx, here.id, |trigger| {
        // What waited there went with that Boite.
        trigger.last_outcome =
            there.last_outcome.map(|last| if last == Outcome::Queued { Outcome::Skipped } else { last });
        trigger.last_outcome_at = there.last_outcome_at;
        trigger.last_fired_at = trigger.last_fired_at.max(there.last_fired_at);
    })
}

/// It is what its person made of it there. What `opens` it stays as it is here unless that changed too: a service sends
/// to it with that.
pub fn changed(tx: &mut Tx, former: Former, is_other: bool, opens: bool) -> Result<()> {
    let Some(here) = tx.find::<Trigger>(former.trigger.id)? else {
        return if is_other { take_over(tx, former, true) } else { Ok(()) };
    };
    let Former { trigger: there, secret, .. } = former;
    let (id, own) = (here.id, if is_other { there.own } else { here.own.clone() });
    let (is_webhook, revision) = (own.source == Source::Webhook, here.revision.max(there.revision) + 1);
    let secret = secret.filter(|_| is_webhook && (opens || !here.has_secret));
    let mut trigger = Trigger {
        revision,
        config_revision: Some(revision),
        updated_at: tx.now,
        has_secret: is_webhook && (secret.is_some() || here.has_secret),
        webhook_path: if is_other { there.webhook_path } else { here.webhook_path.clone() },
        own,
        ..here.clone()
    };
    if is_other {
        // What waits was for what the trigger was.
        drop_all(tx, &here)?;
        if here.last_outcome == Some(Outcome::Queued) {
            (trigger.last_outcome, trigger.last_outcome_at) = (Some(Outcome::Skipped), Some(tx.now));
        }
        (trigger.watch_unavailable, trigger.watch_unavailable_reason) = (false, None);
        if !is_same_place(&here.own.source, &trigger.own.source) {
            let mut held = Held::of(tx, id)?;
            held.root = files::root(tx, &trigger)?;
            held.put(tx, id)?;
        }
    }
    tx.put(&trigger)?;
    if is_other {
        if let Source::Mail { mailbox_id, .. } = &trigger.own.source
            && trigger.own.enabled
        {
            mail::was_read(tx, *mailbox_id)?;
        }
        mail::trigger_changed(tx, &trigger, Some(&here.own.source))?;
    }
    match secret {
        Some(secret) => Safe::change(tx.app, |held| held.triggers.insert(id, secret)).map(drop),
        None if here.has_secret && !is_webhook => Safe::change(tx.app, |held| held.triggers.remove(&id)).map(drop),
        None => Ok(()),
    }
}
