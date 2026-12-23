//! How far a mailbox was read, and what of it waits for whom.
//!
//! A mail is taken in once, whatever becomes of it, and waits in the queue of each trigger that reads the mailbox. It
//! leaves the queue with the turn that tells it. Google may answer after its mailbox was given up: each time a reading
//! begins anew or stops it is another [epoch](Reading), and a [check](super::check) that began in one writes nothing in the next.

use super::{Mailbox, connector::mailbox_of, edit};
use crate::{
    error::Result,
    mochis::{Mochi, triggers},
    store::{Db, Document, Tx},
    timers::{self, Timer},
    turns,
};
use api::{
    MailboxId, Time, TriggerId,
    mails::{Access, Mail},
    mochis::Standing,
    triggers::{Source, Trigger},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

/// A mail may come to be found a little after it came.
pub const MARGIN: Duration = Duration::from_secs(3_600);

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Reading {
    /// No mail from before is told.
    pub since: Option<Time>,
    /// When the last check began that read all it found.
    pub checked_at: Option<Time>,
    pub full_at: Option<Time>,
    /// Since when no trigger reads the mailbox.
    pub idle_since: Option<Time>,
    pub epoch: u64,
    /// The checks that failed one after the other.
    pub tries: u32,
    pub queues: BTreeMap<TriggerId, Vec<Queued>>,
}

impl Document for Reading {
    const NAME: &'static str = "mail";
    type Id = MailboxId;
}

/// The mails that were taken in, and when. They are apart: few checks change them.
#[derive(Default, Serialize, Deserialize)]
pub struct Seen(pub BTreeMap<String, Time>);

impl Document for Seen {
    const NAME: &'static str = "mail-seen";
    type Id = MailboxId;
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Queued {
    pub id: String,
    pub sort: Sort,
}

/// Where a mail is that a model reads first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sort {
    New,
    Running,
    Wakes,
}

/// Reads from now on, and nothing from before.
pub fn restart(tx: &mut Tx, id: MailboxId) -> Result<()> {
    let (reading, now) = (Reading::of(tx, id)?, Some(tx.now));
    let epoch = reading.epoch + 1;
    Reading { since: now, checked_at: now, full_at: None, idle_since: None, epoch, tries: 0, ..reading }.put(tx, id)
}

/// Goes on where it stopped. Somebody may have signed in with another account, whose older mails nobody asked for.
pub fn resume(tx: &mut Tx, id: MailboxId) -> Result<()> {
    let mut reading = Reading::of(tx, id)?;
    if let (Some(since), Some(checked)) = (reading.since, reading.checked_at) {
        reading.since = Some(since.max(checked - MARGIN));
    }
    (reading.epoch, reading.tries) = (reading.epoch + 1, 0);
    reading.put(tx, id)
}

/// Reads nothing until it is connected again.
pub fn stop(tx: &mut Tx, id: MailboxId) -> Result<()> {
    timers::unset(tx, &Timer::Mail(id))?;
    let reading = Reading::of(tx, id)?;
    Reading { epoch: reading.epoch + 1, tries: 0, ..reading }.put(tx, id)
}

/// The same, and nothing is left of what was read.
pub fn forget(tx: &mut Tx, mailbox: &Mailbox) -> Result<()> {
    stop(tx, mailbox.id)?;
    let Reading { epoch, .. } = Reading::of(tx, mailbox.id)?;
    Reading { epoch, ..Reading::default() }.put(tx, mailbox.id)?;
    Seen::forget(tx, mailbox.id)?;
    for trigger in triggers::of(tx, mailbox.agent_id)? {
        if mailbox_of(&trigger.own.source) == Some(mailbox.id) {
            triggers::mail_waits(tx, &trigger, vec![], 0)?;
        }
    }
    Ok(())
}

pub fn erase(tx: &mut Tx, id: MailboxId) -> Result<()> {
    Reading::forget(tx, id)
}

/// The triggers that are on and read a mailbox.
pub fn readers(db: &Db, mailbox: &Mailbox) -> Result<Vec<Trigger>> {
    let mut all = triggers::of(db, mailbox.agent_id)?;
    all.retain(|trigger| trigger.own.enabled && mailbox_of(&trigger.own.source) == Some(mailbox.id));
    Ok(all)
}

pub fn is_read(db: &Db, mailbox: &Mailbox) -> Result<bool> {
    let is_active = db.get::<Mochi>(mailbox.agent_id)?.profile.own.status == Standing::Active;
    Ok(is_active && mailbox.status == Access::Connected && !readers(db, mailbox)?.is_empty())
}

/// Has a mailbox checked now, if somebody reads it.
pub fn soon(tx: &mut Tx, mailbox: &Mailbox) -> Result<()> {
    if is_read(tx, mailbox)? { timers::set(tx, &Timer::Mail(mailbox.id), tx.now) } else { Ok(()) }
}

pub fn trigger_changed(tx: &mut Tx, trigger: &Trigger, was: Option<&Source>) -> Result<()> {
    let (reads, sorts) = match &trigger.own.source {
        Source::Mail { mailbox_id, triage, .. } if trigger.own.enabled => (Some(*mailbox_id), triage.is_some()),
        _ => (None, false),
    };
    let places: BTreeSet<_> = was.and_then(mailbox_of).into_iter().chain(reads).collect();
    for id in places {
        let Some(mailbox) = tx.find::<Mailbox>(id)? else { continue };
        let (mut reading, is_read_by_it) = (Reading::of(tx, id)?, reads == Some(id));
        if !is_read_by_it {
            reading.queues.remove(&trigger.id);
            edit(tx, id, |mailbox| mailbox.set_aside.retain(|mail| mail.trigger_id != trigger.id))?;
        } else if !sorts {
            // A sort that still runs is over for nobody.
            reading.queues.entry(trigger.id).or_default().iter_mut().for_each(|mail| mail.sort = Sort::New);
        }
        if readers(tx, &mailbox)?.is_empty() {
            reading.idle_since.get_or_insert(tx.now);
        }
        let was_idle = is_read_by_it && reading.idle_since.is_some();
        reading.put(tx, id)?;
        if was_idle {
            // What came while no trigger read it is told to none.
            restart(tx, id)?;
        }
        soon(tx, &mailbox)?;
    }
    Ok(())
}

pub fn trigger_gone(tx: &mut Tx, trigger: &Trigger) -> Result<()> {
    let mut gone = trigger.clone();
    gone.own.enabled = false;
    trigger_changed(tx, &gone, Some(&trigger.own.source))
}

pub fn receipt(trigger: TriggerId, mail: &str) -> String {
    format!("mail:{trigger}:{mail}")
}

/// The turn that tells these begins.
pub fn delivered(tx: &mut Tx, trigger: TriggerId, mails: &[Mail]) -> Result<()> {
    let Some(id) = mailbox_of(&tx.get::<Trigger>(trigger)?.own.source) else { return Ok(()) };
    for mail in mails {
        take_out(tx, id, trigger, &mail.id)?;
    }
    Ok(())
}

/// A mail that a trigger is done with. It leaves a receipt, so that it never comes again.
pub fn take_out(tx: &mut Tx, mailbox: MailboxId, trigger: TriggerId, mail: &str) -> Result<()> {
    let mut reading = Reading::of(tx, mailbox)?;
    if let Some(queue) = reading.queues.get_mut(&trigger) {
        queue.retain(|queued| queued.id != mail);
    }
    reading.queues.retain(|_, queue| !queue.is_empty());
    reading.put(tx, mailbox)?;
    let receipt = receipt(trigger, mail);
    match turns::made::<String>(tx, Some(&receipt))? {
        Some(_) => Ok(()),
        None => turns::remember(tx, Some(&receipt), ""),
    }
}

/// Where the sort of a mail is, if it waits.
pub fn sort_of(db: &Db, mailbox: MailboxId, trigger: TriggerId, mail: &str) -> Result<Option<Sort>> {
    let reading = Reading::of(db, mailbox)?;
    let queued = reading.queues.get(&trigger).and_then(|queue| queue.iter().find(|queued| queued.id == mail));
    Ok(queued.map(|queued| queued.sort))
}

pub fn mark(tx: &mut Tx, mailbox: MailboxId, trigger: TriggerId, mail: &str, sort: Sort) -> Result<()> {
    let mut reading = Reading::of(tx, mailbox)?;
    for queued in reading.queues.get_mut(&trigger).into_iter().flatten().filter(|queued| queued.id == mail) {
        queued.sort = sort;
    }
    reading.put(tx, mailbox)
}
