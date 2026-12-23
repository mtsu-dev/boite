//! The mail of a mochi. Google is reached through a Gmail server of [MCP](crate::mcp) and nothing else, and only to
//! read.

use crate::{
    error::Result,
    store::{Db, Row, Tx},
};
use api::{
    MailboxId, MochiId, Time, TriggerId,
    mails::{Mail, Mailbox},
    triggers::{Draft, Source, Trigger},
};

/// How many one mochi has.
pub const MOST: usize = 3;

impl Row for Mailbox {
    const TABLE: &'static str = "mailboxes";
    const NAME: &'static str = "mailbox";
    type Id = MailboxId;

    fn id(&self) -> MailboxId {
        self.id
    }

    fn written(&self, _: String, tx: &mut Tx) {
        tx.mochis_changed();
    }
}

pub fn of(db: &Db, mochi: MochiId) -> Result<Vec<Mailbox>> {
    db.rows("WHERE mochi = ?1 ORDER BY rowid", [mochi])
}

pub fn is_of(db: &Db, id: MailboxId, mochi: MochiId) -> Result<bool> {
    Ok(db.find::<Mailbox>(id)?.is_some_and(|mailbox| mailbox.agent_id == mochi))
}

/// Another mochi reads it now, from where the one before had come to.
pub fn give(tx: &mut Tx, mailbox: Mailbox, agent_id: MochiId) -> Result<()> {
    tx.put(&Mailbox { agent_id, revision: mailbox.revision + 1, updated_at: tx.now, ..mailbox })
}

pub fn check(_tx: &Tx, _own: &Draft, _before: Option<&Trigger>, _by_mochi: bool) -> Result<()> {
    Ok(())
}

pub fn trigger_changed(_tx: &mut Tx, _trigger: &Trigger, _was: Option<&Source>) -> Result<()> {
    Ok(())
}

pub fn trigger_gone(_tx: &mut Tx, _trigger: &Trigger) -> Result<()> {
    Ok(())
}

pub fn delivered(_tx: &mut Tx, _trigger: TriggerId, _mails: &[Mail]) -> Result<()> {
    Ok(())
}

/// What a test of a Mail trigger tells.
pub fn sample(now: Time) -> Mail {
    Mail {
        id: "sample".into(),
        from: "Boite <sample@example.invalid>".into(),
        to: vec!["you@example.invalid".into()],
        cc: vec![],
        subject: "Sample mail to test this trigger".into(),
        date: now.iso(),
        text: "Boite sent this sample to test the trigger. Nothing was read from the mailbox.".into(),
        truncated: false,
        attachments: vec![],
        link: "https://mail.google.com/".into(),
    }
}
