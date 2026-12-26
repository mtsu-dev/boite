//! Why turns failed, each under the few causes that can be told from what was said.

use crate::order;
use api::{
    ThreadId, TurnId,
    logs::{Origin, Record, TurnTrouble},
};
use serde_json::Value;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
};

const UNKNOWN: &str = "other";
/// The first that fits is the cause. A number has to stand by itself.
const CAUSES: [(&str, &[&str]); 6] = [
    ("sqlite-locked", &["database is locked", "sqlite_busy"]),
    ("no-subscription", &["no available subscription"]),
    ("rate-limit", &["429", "rate limit", "quota exceeded"]),
    ("invalid-stream", &["delta.content", "invalid stream", "invalid chunk", "ai_typevalidationerror"]),
    ("upstream", &["502", "503", "504", "econnreset", "econnrefused"]),
    ("timeout", &["timed out", "timeout", "time out", "etimedout"]),
];

fn cause(message: &str) -> &'static str {
    let message = message.to_lowercase();
    let numbers: HashSet<_> = message.split(|letter: char| !letter.is_alphanumeric() && letter != '_').collect();
    let is_said = |sign: &&str| match sign.parse::<u16>() {
        Ok(_) => numbers.contains(sign),
        Err(_) => message.contains(sign),
    };
    CAUSES.iter().find(|(_, signs)| signs.iter().any(&is_said)).map_or(UNKNOWN, |(cause, _)| cause)
}

/// What the lines of a turn come to.
struct Fate {
    thread: ThreadId,
    /// Of the last attempt that failed, and of the end of the turn.
    attempt: Option<&'static str>,
    end: Option<&'static str>,
    is_failed: bool,
    is_well: bool,
}

/// The cause that failed the most turns first, from lines the newest of which comes first. Each turn counts once.
pub fn of(records: &[Record]) -> Vec<TurnTrouble> {
    let mut turns = HashMap::<TurnId, Fate>::new();
    for line in records.iter().filter(|record| record.origin == Origin::Core).map(|record| &record.line) {
        let (Some(thread), Some(turn)) = (line.thread_id, line.turn_id) else { continue };
        let status = line.data.as_ref().and_then(|data| data.get("status")).and_then(Value::as_str);
        let is_end = line.event == "turn.failed";
        if !is_end && line.event != "turn.attempt.finished" {
            continue;
        }
        let new = Fate { thread, attempt: None, end: None, is_failed: false, is_well: false };
        let fate = turns.entry(turn).or_insert(new);
        match status {
            _ if is_end => (fate.end, fate.is_failed) = (Some(cause(&line.message)), true),
            Some("error") => _ = fate.attempt.get_or_insert_with(|| cause(&line.message)),
            // An attempt that went well after one that failed: the turn recovered.
            Some("done") => fate.is_well |= fate.attempt.is_none(),
            _ => {}
        }
    }
    let mut causes = BTreeMap::<_, (HashSet<_>, TurnTrouble)>::new();
    for fate in turns.into_values() {
        let Some(cause) = fate.attempt.or(fate.end) else { continue };
        let new = || (HashSet::new(), TurnTrouble { cause: cause.into(), ..TurnTrouble::default() });
        let (threads, trouble) = causes.entry(cause).or_insert_with(new);
        threads.insert(fate.thread);
        trouble.threads = threads.len();
        *match fate {
            Fate { is_failed: true, .. } => &mut trouble.failed,
            Fate { is_well: true, .. } => &mut trouble.recovered,
            _ => &mut trouble.unknown,
        } += 1;
    }
    let mut told: Vec<_> = causes.into_values().map(|(_, trouble)| trouble).collect();
    order::by_key(&mut told, |trouble| Reverse((trouble.failed, trouble.threads)));
    told
}

#[cfg(test)]
mod tests {
    use super::cause;

    #[test]
    fn a_failure_is_told_by_what_was_said() {
        for (said, expected) in [
            ("the turn failed: SQLITE_BUSY: database is locked", "sqlite-locked"),
            ("the turn failed: 503 no available subscription for claude", "no-subscription"),
            ("HTTP 429: slow down", "rate-limit"),
            ("item 4290 is gone", "other"),
            ("choices[0].delta.content is not a string", "invalid-stream"),
            ("read ECONNRESET", "upstream"),
            ("the request timed out", "timeout"),
        ] {
            assert_eq!(cause(said), expected, "{said}");
        }
    }
}
