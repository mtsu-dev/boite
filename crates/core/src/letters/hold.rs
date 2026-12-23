//! Which letters an agent reads together: results wait for one another a while, and no turn is told too many at once.

use super::AT_ONCE;
use crate::{
    error::Result,
    store::Tx,
    team,
    timers::{self, Timer},
};
use api::{
    Time,
    letters::{Letter, NEVER, Origin},
    threads::Thread,
};
use std::time::Duration;

/// How long the result of a child waits for those of the others, before it wakes a parent at rest by itself.
const TOGETHER: Duration = Duration::from_secs(5 * 60);
/// What is said of it meanwhile.
const WHY: &str = "Held until the other subagents finish, 5 min at most";

/// Whether all that waits for an agent at rest are results that others will follow soon, so that it reads them in one
/// turn. It is told of them at the latest once the first has waited long enough.
pub fn wait(tx: &mut Tx, reader: &Thread, waiting: &[Letter]) -> Result<bool> {
    let Some(first) = waiting.first() else { return Ok(false) };
    let until: Time = first.created_at + TOGETHER;
    let results = waiting.iter().all(|letter| letter.origin == Origin::Result);
    if !results || tx.now >= until || is_left_over(tx, reader, first)? || !team::others_work(tx, reader.id, waiting)? {
        return Ok(false);
    }
    timers::set(tx, &Timer::Letters(reader.id), until)?;
    let mut is_told = false;
    for letter in waiting.iter().filter(|letter| letter.error.as_deref() != Some(WHY)) {
        tx.execute("UPDATE letters SET data = json_set(data, '$.error', ?2) WHERE id = ?1", (&letter.id, WHY))?;
        is_told = true;
    }
    if is_told {
        team::changed(tx, reader.id);
    }
    Ok(true)
}

/// Whether a letter after this one went first, because a turn had no room for more: it has waited enough.
fn is_left_over(tx: &Tx, reader: &Thread, letter: &Letter) -> Result<bool> {
    let later = "SELECT 1 FROM letters WHERE reader = ?1 AND status IN ('delivered', 'uncertain')
                    AND data ->> 'expiresAt' = ?3 AND data ->> 'quiet' IS NULL
                    AND seq > (SELECT seq FROM letters WHERE id = ?2) LIMIT 1";
    Ok(tx.one::<i64>(later, (reader.id, &letter.id, NEVER))?.is_some())
}

/// Those of the family that go in one turn: what somebody wrote and the last result before the older ones.
pub fn batch(letters: Vec<Letter>) -> Vec<Letter> {
    if letters.len() <= AT_ONCE {
        return letters;
    }
    let last = letters.len() - 1;
    let mut order: Vec<usize> = (0..letters.len()).collect();
    order.sort_by_key(|&at| match letters[at].origin {
        Origin::Result if at == last => 1,
        Origin::Result => 2,
        _ => 0,
    });
    order.truncate(AT_ONCE);
    let is_taken = |at: usize| order.contains(&at);
    letters.into_iter().enumerate().filter(|(at, _)| is_taken(*at)).map(|(_, letter)| letter).collect()
}
