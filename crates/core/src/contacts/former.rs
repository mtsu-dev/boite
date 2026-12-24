//! The contacts of the Boite before this one. They go on as they were, on both sides: nobody meets anybody again.

use super::{
    DOCUMENT, Known, SETTINGS, barred, changed, copies, elsewhere, flags, follow,
    funnel::{self, Opened},
    handing, handover,
    held::Read,
    invite::{self, Open},
    mailboxes, operator, reach, relations, requests,
    shared::Side,
    taken,
};
use crate::{
    error::Result,
    store::{Document, Tx},
    token::hex,
};
use api::{
    ThreadId, Time,
    contacts::{Flag, Relation, Settings},
    letters::{End, Letter, LetterStatus, Origin},
    shared::{Actor, ThreadRef},
};
use ring::digest::{SHA256, digest};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

pub struct Former {
    pub contacts: Vec<Known>,
    pub settings: Settings,
    pub invitations: BTreeMap<String, Open>,
    pub requests: Vec<requests::Kept>,
    pub relations: Vec<Relation>,
    /// The relations that ended and that each contact has yet to hear of.
    pub ended: BTreeMap<String, Vec<String>>,
    pub flags: Vec<Flag>,
    pub recent: reach::Recent,
    /// What the reviewer closed of the projects here.
    pub barred: barred::Barred,
    pub funnel: Option<Opened>,
    pub messages: Vec<Said>,
    /// What the other machines of the group said of theirs.
    pub copies: Vec<copies::Kept>,
    pub held: Vec<elsewhere::Kept>,
    /// Where contacts of this machine answer conversations of the others, and what they answered.
    pub mailboxes: Vec<mailboxes::Mailbox>,
    pub answers: Vec<(End, Letter)>,
    pub operator: operator::Former,
    /// Those that were on their way from one machine of the group to another, and those that came.
    pub coming: Vec<handover::Coming>,
    pub taken: Vec<taken::Taken>,
    pub called_off: Vec<handing::CalledOff>,
    pub receipts: Vec<follow::Receipt>,
}

/// What two owners wrote to each other: a row of theirs.
#[derive(Deserialize)]
pub struct Said(
    pub(super) i64,
    pub(super) String,
    pub(super) String,
    pub(super) String,
    pub(super) String,
    pub(super) Time,
    pub(super) String,
    pub(super) bool,
    pub(super) Option<String>,
);

impl Former {
    /// The number of the last message.
    pub fn last(&self) -> i64 {
        self.messages.last().map_or(0, |said| said.0)
    }

    /// That Boite forgot what a yes had begun when it stopped, and brought plans here that nobody said yes to. Without a
    /// card, a plan is one that [starts](operator::resume): these do not.
    pub(super) fn without_plans(mut self) -> Self {
        let cards = &self.operator.cards;
        for one in &mut self.requests {
            let has_card = cards.values().any(|card| card.request() == Some(&one.shown.id));
            one.shown.plan = one.shown.plan.take().filter(|_| has_card);
        }
        self
    }
}

pub fn take_over(tx: &mut Tx, former: Former) -> Result<()> {
    let former = former.without_plans();
    tx.put_document(DOCUMENT, &former.contacts)?;
    tx.put_document(SETTINGS, &former.settings)?;
    invite::keep(tx, &former.invitations)?;
    tx.put_document(requests::DOCUMENT, &former.requests)?;
    tx.put_document(relations::DOCUMENT, &former.relations)?;
    tx.put_document(relations::ENDED, &former.ended)?;
    tx.put_document(flags::DOCUMENT, &former.flags)?;
    tx.put_document(reach::RECENT, &former.recent)?;
    tx.put_document(barred::DOCUMENT, &former.barred)?;
    tx.put_document(funnel::DOCUMENT, &former.funnel)?;
    let sql = "INSERT INTO contact_messages (seq, peer, id, direction, text, at, status, unread, chat)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)";
    for Said(seq, peer, id, direction, text, at, status, unread, chat) in former.messages {
        tx.execute(sql, (seq, peer, id, direction, text, at, status, unread, chat))?;
    }
    tx.put_document(copies::DOCUMENT, &former.copies)?;
    tx.put_document(elsewhere::DOCUMENT, &former.held)?;
    mailboxes::take_over(tx, &former.mailboxes, former.answers)?;
    operator::take_over(tx, former.operator)?;
    tx.put_document(handover::COMING, &former.coming)?;
    tx.put_document(taken::TAKEN, &former.taken)?;
    tx.put_document(handing::CALLED_OFF, &former.called_off)?;
    tx.put_document(follow::RECEIPTS, &former.receipts)?;
    copies::settle(tx)?;
    requests::late(tx)?;
    changed(tx);
    Ok(())
}

/// What a conversation read of contacts, as that Boite wrote it down.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Heard {
    /// Nothing goes on with what the `holders` wrote. Before there were any, it was all the `peers`.
    legacy: bool,
    peers: Vec<String>,
    holders: Option<Vec<String>>,
    trusted_at: Option<Time>,
    /// The letters that were let in and that nobody read yet, each by a hash of its words.
    trusted: Option<Vec<String>>,
    tools_held: Option<bool>,
    /// Whose letters it read by an association, and works for since.
    #[serde(default)]
    bindings: Vec<Binding>,
    /// A contact asked for what it does, so it has no tools of the owner whatever it read.
    #[serde(skip)]
    pub is_for_one: bool,
    /// The contacts whose card of a board its goal was. That board is gone, and nothing goes on with the goal before the
    /// owner says so.
    #[serde(skip)]
    pub boards: Vec<String>,
}

#[derive(Deserialize)]
struct Binding {
    job: Bond,
    actor: Option<Actor>,
    #[serde(default)]
    additional: Vec<Self>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Bond {
    /// That of a job says whose work it is by itself.
    id: Option<String>,
    shared_project_id: String,
    source: ThreadRef,
}

impl Heard {
    /// Of a conversation where nothing was written down: `from` whom it read.
    pub fn unseen(from: Vec<String>) -> Self {
        Self { legacy: !from.is_empty(), peers: from, ..Self::default() }
    }

    /// Its tools are held back as they were, and the `letters` that the owner let in stay so.
    pub fn take_over(self, tx: &mut Tx, thread: ThreadId, letters: &mut [Letter]) -> Result<()> {
        let trusted = self.trusted.unwrap_or_default();
        for letter in letters.iter_mut().filter(|letter| letter.contact.is_some()) {
            letter.is_let_in = trusted.contains(&hash(letter));
            changed(tx);
        }
        let read_since = |at: Time| {
            let is_read = |it: &&Letter| matches!(it.status, LetterStatus::Delivered | LetterStatus::Uncertain);
            letters.iter().filter(is_read).any(|it| it.contact.is_some() && it.created_at > at)
        };
        let read_some = || self.trusted_at.map_or(!self.peers.is_empty(), read_since);
        let any = self.tools_held.unwrap_or_else(read_some) || !self.boards.is_empty();
        let mut from = if self.legacy { self.holders.unwrap_or(self.peers) } else { vec![] };
        from.extend(self.boards);
        let (mut shared, mut bindings) = (vec![], self.bindings);
        while let Some(Binding { job, actor, additional }) = bindings.pop() {
            bindings.extend(additional);
            if job.id.is_none() {
                shared.push(Side::of_former(job.shared_project_id, job.source, actor));
            }
        }
        let is_for_one = self.is_for_one;
        if !any && !is_for_one && from.is_empty() && shared.is_empty() {
            return Ok(());
        }
        Read { any, from, shared, is_for_one }.put(tx, thread)
    }
}

fn hash(letter: &Letter) -> String {
    let Letter { id, from, contact, origin, text, reply_to, created_at, expires_at, .. } = letter;
    let contact = contact.as_ref().map(|contact| &contact.core_id);
    let origin = Some(origin).filter(|origin| **origin != Origin::Agent);
    let said = json!([id, from.core_id, from.thread_id, contact, origin, text, reply_to, created_at, expires_at]);
    hex(digest(&SHA256, said.to_string().as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_that_was_let_in_is_known_by_its_words() {
        let from = json!({ "coreId": "abc", "threadId": "thr_00000000000000000002", "title": "", "machine": "",
            "resources": "", "status": "idle", "mode": "brief" });
        let to = json!({ "coreId": "local", "threadId": "thr_00000000000000000001" });
        let letter = json!({ "id": "m1", "from": from, "to": to, "toTitle": "", "toMachine": "",
            "text": "It is \"wet\"\n\u{1} é", "replyTo": null, "createdAt": 5, "expiresAt": 9, "status": "received",
            "error": null, "contact": { "coreId": "abc", "name": "Bob" } });
        let letter: Letter = serde_json::from_value(letter).unwrap();
        // As that Boite makes them.
        assert_eq!(hash(&letter), "8a4837db34e061fb3aff2dc59a82077da01178dd705bb4b4ff90c2fe2266d86b");
        let by_hand = Letter { origin: Origin::ContactHuman, reply_to: Some("m0".into()), ..letter };
        assert_eq!(hash(&by_hand), "448301b1a9baae84f1ba55ce347e6fcf12477b4446eb0d5c6007b6ccaa1f9654");
    }
}
