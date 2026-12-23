//! What a mochi had beside its profile, and what was on its desk.

use super::{Old, marks::is_new};
use crate::{
    error::{Result, log},
    mochis::former::{self, Follow, Habits},
};
use api::{MochiId, ThreadId, Time, mochis::Profile};
use std::{collections::HashMap, time::Duration};

/// What the runs of its routines came to. The brief said when it last told what was new for the conversation `?2`.
const PAST: &str = "
    SELECT json_array(routines.id, json_object('failures', coalesce(value ->> 'failures', 0),
      'cause', coalesce(value ->> 'cause', ''), 'finding', coalesce(value ->> 'finding', ''),
      'asked', json(iif(value ->> 'asked', 'true', 'false')),
      'until', coalesce(iif(data ->> 'builtin' = 'morning',
        (SELECT CAST(value AS INTEGER) FROM settings WHERE key = 'agents:brief-through:' || ?2)), 0)))
    FROM agent_entities AS routines LEFT JOIN settings ON key = 'agents:apart:' || routines.id
    WHERE kind = 'routine' AND data ->> 'agentId' = ?1 AND (value IS NOT NULL OR data ->> 'builtin' = 'morning')";

/// Its nights. How its files were before one is in a folder of that Boite.
const NIGHTS: &str = "
    SELECT json_object('until', coalesce(value ->> 'end', 0), 'tried', coalesce(value ->> 'tried', 0),
      'kept', json((SELECT json_group_array(json_object('note', json(note.value), 'edits', json('[]')))
        FROM json_each(settings.value, '$.notes') AS note)))
    FROM settings WHERE key = 'agents:tidy:' || ?1";

/// What the one named `?2` in the conversation `?3` was made of.
const MERGED: &str = "
    SELECT json_object('at', value ->> 'at', 'name', ?2, 'thread', ?3, 'into', value ->> 'into',
      'from', json((SELECT json_group_array(json_object('id', old.value ->> 'agentId', 'name', old.value ->> 'name',
          'standing', old.value ->> 'status',
          'thread', coalesce(old.value ->> 'threadId', 'thr_00000000000000000000')))
        FROM json_each(settings.value, '$.from') AS old)),
      'desk', json(value -> 'follows'),
      'entrusted', json((SELECT json_group_array(json_array(one.value ->> 'threadId', one.value ->> 'agentId'))
        FROM json_each(settings.value, '$.entrusted') AS one)),
      'remotes', json((SELECT json_group_array(json_array(one.value ->> 'id', one.value ->> 'agentId', one.value ->> 'name'))
        FROM json_each(settings.value, '$.remote') AS one)),
      'triggers', json((SELECT json_group_array(json_array(one.value ->> 'id', one.value ->> 'agentId',
          json(one.value -> 'enabled'))) FROM json_each(settings.value, '$.triggers') AS one)),
      'mailboxes', json((SELECT json_group_array(json_array(one.value ->> 'id', one.value ->> 'agentId'))
        FROM json_each(settings.value, '$.mailboxes') AS one)),
      'undone', json(iif(value ->> 'undoneAt' IS NULL, 'false', 'true')))
    FROM settings WHERE key = 'agents:merge:' || ?1";

/// The cards that its person put off since `?2`, whether it has a Go that no proposal followed, and what it was refused.
const ANSWERS: &str = "
    SELECT json_object(
      'later', json((SELECT json_group_array(json_array(card.value ->> 'id', card.value ->> 'answeredAt',
          json_object('lines', json(card.value -> 'lines'), 'notDone', card.value ->> 'notDone')))
        FROM json_each(settings.value, '$.decisions') AS card
        WHERE card.value ->> 'answer' = 'later' AND card.value ->> 'answeredAt' > ?2)),
      'go', json(iif(EXISTS (SELECT 1 FROM json_each(settings.value, '$.decisions') AS card
        WHERE card.value ->> 'answer' = 'go' AND card.value ->> 'proposed' IS NULL), 'true', 'false')),
      'refused', json(coalesce(value -> 'refusedAlone', '[]')))
    FROM settings WHERE key = 'agents:decisions:' || ?1";

/// Its session: who wanted the last one, how often that was compacted, and what is asked for the next.
const SESSION: &str = "
    WITH began (at, by) AS (SELECT max(value ->> 'at'), value ->> 'by' FROM settings WHERE key = 'history-start:' || ?1),
      compacted (count, at) AS (SELECT coalesce(sum(count), 0), max(created_at)
        FROM message_compactions JOIN messages ON messages.id = message_id, began
        WHERE message_compactions.thread_id = ?1 AND count > 0 AND created_at >= coalesce(began.at, 0))
    SELECT json_object(
      'handoff', json((SELECT value FROM settings WHERE key = 'agents:handoff:' || ?1)),
      'sessions', json_object('asked', json((SELECT value FROM settings WHERE key = 'agents:new-session:' || ?1)),
        'began', json(iif(by IN ('mochi', 'user'), json_array(by, began.at), 'null')),
        'compactions', compacted.count, 'compacted', compacted.at))
    FROM began, compacted";

const SPOTTED: &str = "SELECT json(value -> 'at') FROM settings WHERE key = 'agents:spotted:' || ?1";

/// The desks. An older Boite only said since when a conversation was on one. What is lent leaves with what the mochi was
/// given it for. How often in a row it had nothing to say of one is forgotten since `?1`.
const DESKS: &str = "
    SELECT json_array(substr(desks.key, 17), json_object('thread', one.key,
      'origin', coalesce(one.value ->> 'origin', 'followed'), 'since', coalesce(one.value ->> 'at', one.value),
      'lasting', json(iif(one.value ->> 'owner' AND one.value ->> 'lent' IS NULL
        AND one.value ->> 'origin' <> 'entrusted', 'true', 'false')),
      'objective', (SELECT given.value ->> 'objective' FROM settings, json_each(settings.value) AS given
        WHERE settings.key = 'agents:entrusted' AND given.value ->> 'threadId' = one.key
          AND given.value ->> 'agentId' = substr(desks.key, 17)),
      'quiet', coalesce((SELECT step.value ->> 'step' FROM settings, json_each(settings.value, '$.steps') AS step
        WHERE settings.key = 'agents:pace:' || substr(desks.key, 17) AND step.key = one.key
          AND step.value ->> 'at' > ?1), 0),
      'pulls', json((SELECT json_group_array(json(pull)) FROM (
        SELECT value AS pull FROM json_each(one.value, '$.below')
        UNION ALL SELECT one.value -> 'pr' WHERE one.value ->> 'pr' IS NOT NULL)))))
    FROM settings AS desks, json_each(desks.value) AS one WHERE desks.key LIKE 'resident-follow:%'";

/// How long the same card is held back.
const HOLD: Duration = Duration::from_secs(24 * 60 * 60);
/// How long it is remembered of a conversation that its mochi had nothing to say of it.
pub const PACE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

impl Old {
    pub(super) fn habits(&self, profile: &Profile, thread: ThreadId) -> Result<Habits> {
        let (id, name) = (profile.id, &profile.own.name);
        let of = |what: &str| format!("{what} of {id}");
        Ok(Habits {
            past: self.beside(of("what a routine came to"), PAST, (id, thread))?,
            nights: self.beside(of("the nights"), NIGHTS, [id])?.pop(),
            merged: self.beside(of("the merge"), MERGED, (id, name, thread))?.pop(),
            answers: self.beside(of("the cards"), ANSWERS, (id, Time::now() - HOLD))?.pop(),
            session: self.beside(of("the session"), SESSION, [thread])?.pop(),
            spotted: self.beside(of("the last find"), SPOTTED, [id])?.pop(),
            unread: self.kept("agents:unread", thread)?,
        })
    }

    /// What every mochi follows, once all the conversations are on the list.
    pub(super) fn desks(&self) -> Result<()> {
        let places = self.beside::<(MochiId, Follow)>("a place on the desk of a mochi", DESKS, [Time::now() - PACE])?;
        let gone = self.app.write(|tx| {
            let (mut desks, mut gone) = (HashMap::new(), 0);
            for (mochi, follow) in places {
                let is_due = match desks.get(&mochi) {
                    Some(is_due) => *is_due,
                    None => *desks.entry(mochi).or_insert(is_new(tx, format!("desk:{mochi}"))?),
                };
                gone += usize::from(is_due && !former::follow(tx, mochi, follow)?);
            }
            Ok(gone)
        })?;
        if gone > 0 {
            log!("import: {gone} conversations left the desks of the mochis: they were put away or erased");
        }
        Ok(())
    }
}
