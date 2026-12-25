//! Which letters an agent reads together: results wait for one another a while, and no turn is told too many at once.

use super::AT_ONCE;
use crate::{
    error::Result,
    order,
    store::Tx,
    team,
    timers::{self, Timer},
    turns::MARGIN,
};
use api::{
    Time,
    letters::{Letter, NEVER, Origin},
    threads::{PromptCache, Thread},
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
    let until = latest(first.created_at, reader.prompt_cache.as_ref());
    let results = waiting.iter().all(|letter| letter.origin == Origin::Result);
    if !results || tx.now >= until || is_left_over(tx, reader, first)? || !team::others_write(tx, reader.id, waiting)? {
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

/// Until when results wait, the first of which came at `first`: not past the moment when the provider forgets the
/// conversation of their reader, if it still knew it then.
fn latest(first: Time, cache: Option<&PromptCache>) -> Time {
    let lapse = cache.map(|cache| cache.at + Duration::from_secs(cache.ttl_seconds.into()));
    let before = lapse.filter(|lapse| *lapse > first).map(|lapse| lapse - MARGIN);
    before.map_or(first + TOGETHER, |before| before.min(first + TOGETHER))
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
    order::by_key(&mut order, |&at| match letters[at].origin {
        Origin::Result if at == last => 1,
        Origin::Result => 2,
        _ => 0,
    });
    order.truncate(AT_ONCE);
    let is_taken = |at: usize| order.contains(&at);
    letters.into_iter().enumerate().filter(|(at, _)| is_taken(*at)).map(|(_, letter)| letter).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{AccountId, threads::CacheSource};

    #[test]
    fn results_do_not_wait_for_the_provider_to_forget_their_reader() {
        let (first, account_id) = (Time(1_000_000), AccountId::new());
        let known = |at: i64, ttl_seconds| PromptCache {
            at: Time(at),
            ttl_seconds,
            max_seconds: None,
            source: CacheSource::Reported,
            read_tokens: 0,
            model: None,
            account_id,
        };
        let whole = first + TOGETHER;
        assert_eq!(latest(first, None), whole);
        assert_eq!(latest(first, Some(&known(1_000_000, 3600))), whole);
        assert_eq!(latest(first, Some(&known(800_000, 300))), Time(1_040_000));
        // What is forgotten already is no reason to hurry.
        assert_eq!(latest(first, Some(&known(600_000, 300))), whole);
    }
}
