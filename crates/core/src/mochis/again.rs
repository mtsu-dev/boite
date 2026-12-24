//! A mochi that went on in the Boite before this one while it was here too. What was read, run and told there is over
//! here as well. Each part is compared by itself: taken in twice, it changes nothing more.

use super::{
    Former, Mochi,
    facts::{self, tell},
    mail, remote, routines, triggers,
};
use crate::{
    error::Result,
    import::{Kind, Since},
    store::Tx,
    timers::{self, Timer},
};
use api::MochiId;
use std::collections::HashMap;

/// Whether its conversation comes `is_whole` from there: nothing was said in it here since.
pub fn again(tx: &mut Tx, former: Former, since: &Since, is_whole: bool) -> Result<()> {
    let Former { profile, routines, remotes, triggers, mailboxes, facts, mut habits, .. } = former;
    let Some(mochi) = tx.find::<Mochi>(profile.id)? else { return Ok(()) };
    let id = profile.id;
    let mut past = habits.past.drain(..).collect::<HashMap<_, _>>();
    habits.again(tx, &mochi, is_whole)?;
    for routine in routines {
        let past = past.remove(&routine.id);
        routines::again(tx, &routine, past)?;
    }
    let readers: Vec<_> = triggers.iter().filter(|one| one.trigger.own.enabled).map(|one| one.trigger.id).collect();
    mailboxes.into_iter().try_for_each(|former| mail::again(tx, former, &readers))?;
    triggers.iter().try_for_each(|former| triggers::again(tx, former))?;
    remotes.iter().try_for_each(|former| remote::again(tx, former))?;
    for fact in facts {
        if since.has(Kind::Fact, format!("{id}/{}", fact.key)) {
            tell(tx, id, fact)?;
        }
    }
    forget_told(tx, id, since)?;
    // No agent can start yet: whoever waits is looked at again as soon as one can.
    timers::set(tx, &Timer::Facts(id), tx.now)
}

/// What it was yet to be told here, and heard there.
fn forget_told(tx: &mut Tx, id: MochiId, since: &Since) -> Result<()> {
    for fact in facts::of(tx, "mochi = ?1 AND turn IS NULL", id)? {
        let name = format!("{id}/{}", fact.key);
        if since.lost(Kind::Fact, &name) && since.was(Kind::Fact, &name, &fact.text) {
            facts::untell(tx, id, &fact.key)?;
        }
    }
    Ok(())
}
