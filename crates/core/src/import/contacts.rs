//! The contacts, and what is between each of them and the person of this machine.

use super::{
    Mode, Old,
    machine::under,
    marks::{came, is_new, mark},
};
use crate::{contacts, error::Result, settings, store::Tx};
use api::ThreadId;
use serde::de::DeserializeOwned;
use serde_json::json;
use std::fs;

const EACH: &str = "SELECT one.value FROM settings, json_each(settings.value) AS one
    WHERE settings.key = ?1 AND one.type = 'object'";

const MESSAGES: &str = "
    SELECT json_array(seq, peer, id, direction, text, at, status, json(iif(unread, 'true', 'false')), chat)
    FROM contact_messages ORDER BY seq";

/// What contacts answered to conversations of other machines.
const ANSWERS: &str = "
    SELECT json_array(mailbox, data -> '$.wire') FROM contact_route_letters WHERE direction = 'in'";

/// The projects that the reviewer closed to a contact, each a list of the two, whatever another machine of the group still
/// says of them.
const BARRED: &str = "
    SELECT substr(key, 24) FROM settings WHERE key GLOB 'contact-policy-revoked:*' AND value = 'true'";

/// The cards that wait for the owner, by the name of their question.
const CARDS: &str = "SELECT json_array(one.key, json(one.value)) FROM settings, json_each(settings.value) AS one
    WHERE settings.key = 'contacts:cards'";

/// The messages that ask for the Operator and that it has yet to hear of.
const WAITING: &str = "SELECT json_quote(seq) FROM contact_chat_wakes ORDER BY seq";

/// What the Operator did of what the chat asked for.
const WORK: &str = "SELECT json_array(seq, outcome, project, brief, threadId) FROM contact_chat_work";

/// Whom a conversation read, where that Boite wrote nothing down of it.
const READ: &str = "
    SELECT DISTINCT json_quote(data ->> '$.contact.coreId') FROM coordination_letters
    WHERE thread_id = ?1 AND direction = 'in' AND status IN ('delivered', 'uncertain')
      AND data ->> '$.contact.coreId' IS NOT NULL";

/// Whether a conversation works for a contact: the core said so, or their Operator started it, if it was not replaced since.
const FOR_CONTACT: &str = "
    SELECT 'true' FROM settings WHERE key = 'spawn-origin:' || ?1 AND (value ->> 'fromContact'
      OR value -> 'origin' ->> 'threadId' IN (SELECT own.data ->> 'threadId' FROM agent_entities AS own
        JOIN agent_entities AS profile ON profile.kind = 'profile' AND profile.id = own.data ->> 'agentId'
        WHERE own.kind = 'session' AND profile.data ->> 'builtin' = 'contacts')
      OR EXISTS (SELECT 1 FROM settings AS started, json_each(started.value) AS one
        WHERE started.key = 'spawns:' || (settings.value -> 'origin' ->> 'threadId')
          AND one.value ->> 'threadId' = ?1 AND one.value ->> 'requestId' LIKE 'contacts-%'))";

/// Whose card of a board the goal of a conversation was, or that of the one it works for.
const BOARDS: &str = "
    SELECT json_quote(coalesce(scope ->> '$.actor.project.ownerCoreId', 'unknown')) FROM (
      SELECT (SELECT value FROM settings WHERE key = 'shared-file-board:' || ?1) AS scope
        FROM settings WHERE key = 'activity:shared:' || ?1
      UNION ALL SELECT value -> '$.scope' FROM settings WHERE key = 'shared-file-descendant:' || ?1)";

/// What the document is about that keeps the number of the last message there.
const LAST: &str = "contact-messages";

impl Old {
    pub(super) fn contacts(&self) -> Result<()> {
        if self.app.read(|view| came(view, "contacts"))?.is_none() {
            let former = self.people()?;
            self.app.write(|tx| {
                is_new(tx, "contacts")?;
                tx.put_document(&mark(LAST), &former.last())?;
                contacts::take_over(tx, former)?;
                self.are_on(tx)
            })?;
        } else if self.since.ran {
            let former = self.people()?;
            self.follows("what changed of the contacts", |tx| {
                let last = tx.document(&mark(LAST))?;
                tx.put_document(&mark(LAST), &former.last().max(last))?;
                if contacts::follow_up(tx, former, &self.since, last)? { self.are_on(tx) } else { Ok(()) }
            })?;
        }
        // In its own folder the key is where it was.
        let (there, here) = (self.folder.join(contacts::KEY), self.app.dir.join(contacts::KEY));
        if self.mode == Mode::Machine && there.exists() && !here.exists() {
            fs::copy(there, here)?;
        }
        Ok(())
    }

    /// Contacts from before anybody had to turn them on. Those that a group told of which it left since are gone by now.
    fn are_on(&self, tx: &mut Tx) -> Result<()> {
        let had = self.goes_on() && !contacts::copies::everybody(tx)?.is_empty();
        if had { under(tx, settings::DOCUMENT, json!({ "contacts": true })) } else { Ok(()) }
    }

    /// Everybody, with all that is between them and the person.
    fn people(&self) -> Result<contacts::Former> {
        Ok(contacts::Former {
            contacts: self.each("contacts")?,
            settings: self.setting("contacts:settings")?,
            invitations: self.setting("contacts:invites")?,
            requests: self.each("contacts:requests")?,
            relations: self.each("contacts:relations")?,
            ended: self.setting("contacts:relations-ended")?,
            flags: self.each("contacts:flags")?,
            recent: self.setting("contacts:recent")?,
            barred: self.beside("what was closed to a contact", BARRED, [])?.into_iter().collect(),
            funnel: self.setting("contacts:funnel")?,
            messages: self.beside("a message of a contact", MESSAGES, [])?,
            copies: self.each("contacts:relayed")?,
            held: self.each("contacts:held")?,
            mailboxes: self.each("contacts:mailboxes")?,
            answers: self.beside("an answer of a contact", ANSWERS, [])?,
            operator: contacts::FormerOperator {
                cards: self.beside("a card about a contact", CARDS, [])?.into_iter().collect(),
                waiting: self.beside("a message for the Operator", WAITING, [])?,
                work: self.beside("work of the Operator", WORK, [])?,
                away: self.setting("contacts:bot-away")?,
                coming: self.setting("contacts:bot-coming")?,
                withdrawn: self.each("contacts:withdrawn-asks")?,
            },
            coming: self.each("contacts:incoming")?,
            taken: self.each("contacts:handed")?,
            called_off: self.each("contacts:hand-cancels")?,
            receipts: self.each("contacts:move-receipts")?,
        })
    }

    /// Each of a list. One that cannot be read takes no other with it.
    fn each<T: DeserializeOwned>(&self, name: &str) -> Result<Vec<T>> {
        self.beside(format!("one of {name}"), EACH, [name])
    }

    /// What a conversation heard of contacts: their letters, or what it is to do.
    pub(super) fn heard(&self, id: ThreadId) -> Result<contacts::Heard> {
        let name = format!("shared-file-letters:{id}");
        let mut heard = match self.setting::<Option<contacts::Heard>>(&name)? {
            Some(heard) => heard,
            None => contacts::Heard::unseen(self.beside(name, READ, [id])?),
        };
        heard.is_for_one = !self.beside::<bool>(format!("whom {id} works for"), FOR_CONTACT, [id])?.is_empty();
        heard.boards = self.beside(format!("the board of {id}"), BOARDS, [id])?;
        Ok(heard)
    }
}
