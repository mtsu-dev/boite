//! A mailbox that the Boite before this one read while it was here too.

use super::{
    Former, Reading, Seen,
    reading::{self, Queued},
    take_over,
};
use crate::{
    error::Result,
    mochis::triggers,
    store::{Document, Tx},
};
use api::{
    MailboxId, TriggerId,
    mails::{Access, Mailbox},
    triggers::Trigger,
};

/// What was taken in there is taken in here too, and its `readers` need not hear again of what left their queues there.
pub fn again(tx: &mut Tx, former: Former, readers: &[TriggerId]) -> Result<()> {
    let Former { mailbox: Mailbox { id, .. }, reading: there, seen } = former;
    if tx.find::<Mailbox>(id)?.is_none() {
        return Ok(());
    }
    let (mut here, mut known) = (Reading::of(tx, id)?, Seen::of(tx, id)?);
    let told = meet(&mut here, &known, &there, &seen, readers);
    here.since = here.since.max(there.since);
    here.checked_at = here.checked_at.max(there.checked_at);
    here.full_at = here.full_at.max(there.full_at);
    here.put(tx, id)?;
    for (mail, at) in seen.0 {
        let known = known.0.entry(mail).or_insert(at);
        *known = at.max(*known);
    }
    known.put(tx, id)?;
    for trigger in told {
        if let Some(trigger) = tx.find::<Trigger>(trigger)? {
            // The next check says what is left for it.
            triggers::mail_waits(tx, &trigger, vec![], 0)?;
        }
    }
    Ok(())
}

/// One that its person changed there. How far it was read there is known here by now.
pub fn changed(tx: &mut Tx, former: Former) -> Result<()> {
    let there = &former.mailbox;
    let Some(here) = tx.find::<Mailbox>(there.id)? else { return take_over(tx, former, true) };
    if here.status == Access::Connected && there.status == Access::Waiting {
        reading::forget(tx, &here)?;
    }
    let revision = here.revision.max(there.revision) + 1;
    tx.put(&Mailbox { revision, updated_at: tx.now, ..there.clone() })
}

/// A trigger that reads it read it there until now, whatever this core thought: none of its mails is skipped.
pub fn was_read(tx: &mut Tx, id: MailboxId) -> Result<()> {
    let reading = Reading::of(tx, id)?;
    if reading.idle_since.is_none() { Ok(()) } else { Reading { idle_since: None, ..reading }.put(tx, id) }
}

/// What still waits there joins what waits here, unless this core took it in before. Says who waited here for a mail
/// that they were told of there.
fn meet(here: &mut Reading, known: &Seen, there: &Reading, seen: &Seen, readers: &[TriggerId]) -> Vec<TriggerId> {
    let has = |queue: &[Queued], id: &str| queue.iter().any(|queued| queued.id == id);
    for (trigger, mails) in &there.queues {
        let queue = here.queues.entry(*trigger).or_default();
        for mail in mails {
            if !known.0.contains_key(&mail.id) && !has(queue, &mail.id) {
                queue.push(mail.clone());
            }
        }
    }
    let mut told = vec![];
    for (trigger, queue) in here.queues.iter_mut().filter(|(trigger, _)| readers.contains(trigger)) {
        let (all, waits) = (queue.len(), there.queues.get(trigger).map_or(&[][..], |queue| queue));
        queue.retain(|mail| !seen.0.contains_key(&mail.id) || has(waits, &mail.id));
        if queue.len() < all {
            told.push(*trigger);
        }
    }
    here.queues.retain(|_, queue| !queue.is_empty());
    told
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mochis::mail::Sort;
    use api::Time;
    use std::collections::BTreeMap;

    fn queue(mails: &[&str]) -> Vec<Queued> {
        mails.iter().map(|id| Queued { id: (*id).into(), sort: Sort::New }).collect()
    }

    fn seen(mails: &[&str]) -> Seen {
        Seen(mails.iter().map(|id| ((*id).into(), Time(1))).collect())
    }

    #[test]
    fn a_mail_is_told_once_whoever_told_it() {
        let trigger: TriggerId = "agt_trigger_00000000000000000001".parse().unwrap();
        // What waits here, what this core took in, what waits there, what that one took in; what waits then.
        for (here, known, there, taken, expected) in [
            // It came there, and still waits.
            (&[][..], &[][..], &["a"][..], &["a"][..], &["a"][..]),
            // It was told here, and waits there since the first time.
            (&[], &["a"], &["a"], &["a"], &[]),
            // It came here, and was told there.
            (&["a", "b"], &["a", "b"], &[], &["a"], &["b"]),
            // It waits for both.
            (&["a"], &["a"], &["a"], &["a"], &["a"]),
        ] {
            let of =
                |mails: &[&str]| Reading { queues: BTreeMap::from([(trigger, queue(mails))]), ..Reading::default() };
            let (mut reading, there) = (of(here), of(there));
            for known in [seen(known), seen(&[known, taken].concat())] {
                meet(&mut reading, &known, &there, &seen(taken), &[trigger]);
                let left = reading.queues.get(&trigger).into_iter().flatten().map(|mail| mail.id.as_str());
                assert_eq!(left.collect::<Vec<_>>(), expected, "{here:?} {taken:?}");
            }
        }
    }

    #[test]
    fn what_nobody_reads_there_waits_on() {
        let trigger: TriggerId = "agt_trigger_00000000000000000001".parse().unwrap();
        let mut here = Reading { queues: BTreeMap::from([(trigger, queue(&["a"]))]), ..Reading::default() };
        assert_eq!(meet(&mut here, &seen(&["a"]), &Reading::default(), &seen(&["a"]), &[]), []);
        assert_eq!(here.queues[&trigger].len(), 1);
    }
}
