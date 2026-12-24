//! What the agents of a conversation knew and had going: their sessions with its other accounts, what one has yet to be
//! told, the work they left running, and what was ended for its memory.

use super::Old;
use crate::{background, error::Result, guide, memory, store::Tx, turns};
use api::{AccountId, MessageId, ThreadId, threads::BackgroundRecord, trace::MemoryEvent};

/// The sessions that it left with its other accounts. One that knows a part of a turn is told all of that again.
const SESSIONS: &str = "
    SELECT json_array(saved.key, json_object('provider', saved.value ->> 'providerId',
      'session', saved.value ->> 'sessionId', 'resume_at', saved.value ->> 'resumeAt',
      'generation', saved.value ->> '$.generations[0]',
      'after', iif(saved.value ->> '$.after.afterPart' IS NULL, saved.value ->> '$.after.turnId',
        (SELECT id FROM turns WHERE thread_id = ?1
          AND rowid < (SELECT rowid FROM turns WHERE id = saved.value ->> '$.after.turnId')
          ORDER BY rowid DESC LIMIT 1)),
      'cwd', saved.value ->> 'cwd', 'model', saved.value ->> 'model', 'context', json(saved.value -> 'context')))
    FROM settings, json_each(settings.value, '$.saved') AS saved WHERE settings.key = 'account-sessions:' || ?1";

/// The session that it came back to, and the copy that was made shorter while it went on: a summary is all that one
/// knows of what came before.
const TOLD: &str = "
    SELECT json_object('generation', value ->> '$.resumed.generation', 'turnId', value ->> '$.resumed.after.turnId',
      'afterPart', value -> '$.resumed.after.afterPart', 'isSummed', json('false'))
    FROM settings WHERE key = 'account-sessions:' || ?1 AND value ->> '$.resumed.after' IS NOT NULL
    UNION ALL SELECT json_object('generation', value ->> 'generation', 'turnId', value ->> 'after',
      'afterPart', value -> 'afterPart', 'isSummed', json('true'))
    FROM settings WHERE key = 'compaction-tail:' || ?1";

/// The work that is over, and in a trial what runs in that Boite.
const WORK: &str = "
    SELECT iif(payload ->> 'state' = 'running', json_set(payload, '$.state', 'ended',
      '$.reason', 'no-longer-reported', '$.finishedAt', payload ->> 'observedAt'), payload)
    FROM (SELECT payload, rowid AS place FROM background_observations
      WHERE thread_id = ?1 AND (?2 OR payload ->> 'state' <> 'running')
      ORDER BY payload ->> 'observedAt' DESC, place DESC LIMIT 100)
    ORDER BY payload ->> 'observedAt', place";

const RUNNING: &str = "
    SELECT payload FROM background_observations WHERE thread_id = ?1 AND payload ->> 'state' = 'running' ORDER BY rowid";

/// What an agent has yet to be told of work that ended with another one, and the message that shows it. What was taken
/// out of the conversation was only to be told again with the same prompt.
const LOSSES: &str = "
    SELECT json_array(loss.value ->> 'id', loss.value ->> 'line') FROM settings, json_each(settings.value) AS loss
    WHERE settings.key = 'background-loss:' || ?1 AND loss.value ->> 'retryFingerprint' IS NULL";

/// The lines that a person reads of programs which used too much memory. A limit that is a share of what the machine has
/// ended in a fraction of a byte.
const ENDED: &str = "
    SELECT json_replace(payload, '$.limitBytes', CAST(payload ->> 'limitBytes' AS INTEGER))
    FROM (SELECT id, payload FROM events WHERE thread_id = ?1 AND type = 'thread.memory'
      ORDER BY id DESC LIMIT 100) ORDER BY id";

/// Those of them that the agent has yet to hear.
const UNTOLD: &str = "
    SELECT json_quote(one.value ->> 'text') FROM settings, json_each(settings.value) AS one
    WHERE settings.key = 'memory-notices:' || ?1";

/// What its session has of all that Boite says, by the names that our [guide] gives them. That Boite wrote the first ones
/// down once their turn was done, and the brain of the person as it told it.
const GUIDE: &str = "
    SELECT json_object('generation', session_generation, 'parts', json(parts), 'brain', brain) FROM (
      SELECT session_generation, (
          SELECT json_group_array(CASE one.key WHEN 'coordination' THEN 'Talk' WHEN 'delegation' THEN 'Team'
            WHEN 'panelApps' THEN 'Apps' END)
          FROM settings, json_each(settings.value) AS one WHERE settings.key = 'coordination-sent:' || threads.id
            AND settings.value ->> (one.fullkey || '.sessionGeneration') = session_generation) AS parts, (
          SELECT value ->> 'hash' FROM settings JOIN turns ON turns.id = value ->> 'turnId'
          WHERE key = 'brain-sent:' || threads.id AND value ->> 'sessionGeneration' = session_generation
            AND turns.status = 'done') AS brain
      FROM threads WHERE id = ?1 AND session_id IS NOT NULL)
    WHERE parts <> '[]' OR brain IS NOT NULL";

pub struct Agents {
    sessions: Vec<(AccountId, turns::Saved)>,
    told: Vec<turns::Until>,
    work: Vec<BackgroundRecord>,
    losses: Vec<(MessageId, String)>,
    ended: Vec<MemoryEvent>,
    untold: Vec<String>,
    guide: Option<guide::Former>,
}

impl Old {
    pub(super) fn what_agents_left(&self, id: ThreadId) -> Result<Agents> {
        Ok(Agents {
            sessions: self.beside(format!("a session of {id} with another account"), SESSIONS, [id])?,
            told: self.beside(format!("what the agent of {id} was told"), TOLD, [id])?,
            work: self.beside(format!("the background work of {id}"), WORK, (id, !self.goes_on()))?,
            losses: self.beside(format!("the lost background work of {id}"), LOSSES, [id])?,
            ended: self.beside(format!("a program of {id} that was ended"), ENDED, [id])?,
            untold: self.beside(format!("a program of {id} that was ended"), UNTOLD, [id])?,
            guide: self.beside(format!("what the agent of {id} was told of Boite"), GUIDE, [id])?.pop(),
        })
    }

    /// What ran when that Boite ended, and ended with it.
    pub(super) fn running(&self, id: ThreadId) -> Result<Vec<BackgroundRecord>> {
        self.beside(format!("the background work of {id}"), RUNNING, [id])
    }
}

impl Agents {
    pub fn take_over(self, tx: &mut Tx, id: ThreadId) -> Result<()> {
        turns::sessions_left(tx, id, self.sessions, self.told)?;
        memory::take_over(tx, id, self.ended, self.untold)?;
        guide::take_over(tx, id, self.guide)?;
        background::take_over(tx, id, self.work, self.losses)
    }
}
