//! Why turns failed, each under the few causes that can be told from what was said.

use api::logs::{Level, Line, Origin, Record, TurnTrouble};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashSet},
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

fn is_failed_turn(line: &Line) -> bool {
    line.level == Level::Error && (&*line.source, &*line.event) == ("turns", "finished")
}

/// The cause that failed the most turns first. A retry is another turn here, so none of them went well afterwards.
pub fn of(records: &[Record]) -> Vec<TurnTrouble> {
    let mut causes = BTreeMap::<_, (HashSet<_>, HashSet<_>)>::new();
    let failed = records.iter().filter(|record| record.origin == Origin::Core && is_failed_turn(&record.line));
    for line in failed.map(|record| &record.line) {
        let (threads, turns) = causes.entry(cause(&line.message)).or_default();
        threads.extend(line.thread_id);
        turns.extend(line.turn_id);
    }
    let told = |(cause, (threads, turns)): (&str, (HashSet<_>, HashSet<_>))| TurnTrouble {
        cause: cause.into(),
        threads: threads.len(),
        recovered: 0,
        failed: turns.len(),
        unknown: 0,
    };
    let mut told: Vec<_> = causes.into_iter().map(told).collect();
    told.sort_by_key(|trouble| Reverse((trouble.failed, trouble.threads)));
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
