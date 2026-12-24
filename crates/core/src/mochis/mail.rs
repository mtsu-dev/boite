//! The mail of a mochi. Google is reached through the Gmail server of [MCP](crate::mcp::gmail) and nothing else, and
//! only to read.
//!
//! A mailbox is a row, linked to that server: whose mail it is depends on who signed in there. Two [cards](cards) come
//! before the first mail: a plan, whose Go covers what it shows, and the one whose button opens the page of Google. The
//! mailbox then [follows](connector) the server, and a [check] every few seconds takes in what came and hands
//! it to the [triggers](super::triggers) that read it, after a model [sorted](sort) it if its person wants that.

mod again;
mod cards;
mod check;
mod client;
mod connector;
mod gmail;
mod reading;
mod sort;

pub use again::{again, changed, was_read};
pub use cards::{accessed, may_save, said_go};
pub use check::due;
pub use connector::{follow, forget, forget_all};
pub use reading::{Queued, Reading, Seen, Sort, delivered, soon, trigger_changed, trigger_gone};
pub use sort::sorted;

use super::{
    Mochi, of_thread,
    triggers::{of_field, speaker},
};
use crate::{
    App,
    error::Result,
    router::Routes,
    store::{Db, Document, Row, Tx},
};
use api::{
    MailboxId, MochiId, ThreadId, Time,
    mails::{Access, AskAccess, Connect, Disconnect, GiveClient, Mail, Mailbox, Models, ModelsKnown, ProposePlan},
};
use check::Letters;
use parking_lot::Mutex;
use serde_json::json;
use std::collections::HashSet;

/// What is here only while the core runs.
#[derive(Default)]
pub struct Live {
    /// The mails that were read. Whoever holds them checks a mailbox: one at a time.
    letters: tokio::sync::Mutex<Letters>,
    /// The mailboxes whose person is at the page of Google. The next sign-in connects these, and no other.
    awaited: Mutex<HashSet<MailboxId>>,
}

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

pub fn routes(routes: &mut Routes) {
    routes.write::<ProposePlan>(cards::plan);
    routes.write::<AskAccess>(cards::ask_access);
    routes.call::<GiveClient, _>(connector::give_client);
    routes.call::<Connect, _>(connector::connect);
    routes.write::<Disconnect>(connector::disconnect);
    routes.write::<Models>(|tx, asked| {
        let mochi = match (speaker(tx, asked.thread_id, SETS_UP)?, asked.agent_id) {
            (Some(mochi), _) => mochi,
            (None, Some(id)) => tx.get::<Mochi>(id)?,
            (None, None) => return Err(of_field("agentId", "expected the mochi whose mail it sorts")),
        };
        Ok(ModelsKnown { models: sort::models(tx, &mochi)? })
    });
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

pub fn start(app: &'static App) -> Result<()> {
    follow(app);
    app.write(look_again)
}

/// Every mailbox is checked now: the core starts, or the rules of the machine changed.
pub fn look_again(tx: &mut Tx) -> Result<()> {
    tx.rows::<Mailbox>("ORDER BY rowid", [])?.iter().try_for_each(|mailbox| soon(tx, mailbox))
}

/// One that comes from the Boite before this one, and how far it was read there.
pub struct Former {
    pub mailbox: Mailbox,
    pub reading: Reading,
    pub seen: Seen,
}

/// Unless it `goes_on` here, that Boite may still read it. So it waits for its person, for whom no page opens where
/// somebody is signed in already. Its mochi may ask too: the time of the first sign-in says who agreed.
pub fn take_over(tx: &mut Tx, former: Former, goes_on: bool) -> Result<()> {
    let Former { mailbox, reading, seen } = former;
    if !goes_on {
        return tx.put(&Mailbox { status: Access::Waiting, withheld: None, set_aside: vec![], ..mailbox });
    }
    tx.put(&mailbox)?;
    reading.put(tx, mailbox.id)?;
    seen.put(tx, mailbox.id)?;
    soon(tx, &mailbox)
}

/// Changes one, if that makes it another.
fn edit(tx: &mut Tx, id: MailboxId, change: impl FnOnce(&mut Mailbox)) -> Result<Mailbox> {
    let before = tx.get::<Mailbox>(id)?;
    let mut mailbox = before.clone();
    change(&mut mailbox);
    if mailbox != before {
        mailbox.revision += 1;
        mailbox.updated_at = tx.now;
        tx.put(&mailbox)?;
    }
    Ok(mailbox)
}

/// What only a mochi or its person does.
const SETS_UP: &str = "sets up its own Mail trigger";

/// The mochi whose own conversation asks.
fn asks_for_itself(db: &Db, thread: ThreadId, method: &str) -> Result<Mochi> {
    let why = || {
        let text = format!("{method}: only a mochi {SETS_UP}, from its own conversation");
        crate::Error::Because(text, json!({ "field": "threadId", "threadId": thread }))
    };
    of_thread(db, thread)?.ok_or_else(why)
}

fn refuse_other(mailbox: &Mailbox, mochi: &Mochi) -> Result<()> {
    if mailbox.agent_id == mochi.profile.id {
        return Ok(());
    }
    let why = format!("{} is not one of {}'s mailboxes; boite mochi mail lists them", mailbox.id, mochi.name());
    Err(of_field("mailboxId", &why))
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
