//! How much another machine may ask for in a minute. One that asks more has nothing done, and is told when to come back.

use api::Time;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

const MINUTE: Duration = Duration::from_secs(60);
/// How often a machine of the group may ask in a minute. It works for the same owner, with dozens of agents at once, and
/// each that lists or searches every conversation in reach costs about ten.
pub const MEMBER: u32 = 600;
/// How often anyone else may, who asks for themselves: a contact, a machine linked by hand, one that was removed.
pub const OTHER: u32 = 120;
/// How many times that many of its questions are remembered by name.
const NAMED: u32 = 3;

/// What was asked for in the minute that runs.
#[derive(Default)]
pub struct Quota(Option<(Instant, u32)>);

impl Quota {
    /// Counts one more. Gives how long to wait where that is more than `most`.
    pub fn spend(&mut self, most: u32) -> Option<Duration> {
        let (since, count) = self.0.get_or_insert_with(|| (Instant::now(), 0));
        if since.elapsed() > MINUTE {
            (*since, *count) = (Instant::now(), 0);
        }
        *count = count.saturating_add(1);
        (*count > most).then(|| MINUTE.saturating_sub(since.elapsed()) + Duration::from_millis(1))
    }

    fn count(&self) -> u32 {
        self.0.map_or(0, |(_, count)| count)
    }
}

/// What one machine asked for lately.
#[derive(Default)]
pub struct Asker {
    minute: Quota,
    /// The names of its questions, and until when each could be said again.
    known: HashMap<String, Time>,
    /// Nothing that is as old as this is heard from it any more.
    floor: Option<Time>,
}

/// What becomes of a question.
#[derive(Debug, PartialEq)]
pub enum Turn {
    Now,
    /// It was said before.
    Again,
    /// It comes after `most` others. The next minute starts in this long.
    Later(Duration),
}

impl Asker {
    /// Counts a question that it asked `at` some time, and that is believed for `long` after.
    ///
    /// It is remembered whatever becomes of it: whoever recorded one that was turned away and says it again spends
    /// nothing of the next minute. Past [`NAMED`] times `most` that is by its date alone, so that no machine makes this
    /// one remember without end.
    pub fn hear(&mut self, name: &str, at: Time, long: Duration, most: u32) -> Turn {
        let now = Time::now();
        self.known.retain(|_, until| *until >= now);
        if self.floor.is_some_and(|floor| at <= floor) || self.known.contains_key(name) {
            return Turn::Again;
        }
        let wait = self.minute.spend(most);
        if self.minute.count() <= NAMED * most {
            self.known.insert(name.into(), at + long);
        } else {
            self.floor = self.floor.max(Some(at));
        }
        wait.map_or(Turn::Now, Turn::Later)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_asks_too_much_waits_for_the_next_minute() {
        let mut quota = Quota::default();
        assert!((0..3).all(|_| quota.spend(3).is_none()));
        let since = |seconds| Instant::now().checked_sub(Duration::from_secs(seconds)).unwrap();
        let wait = Quota(Some((since(20), 3))).spend(3).unwrap();
        assert!(wait > Duration::from_secs(30) && wait <= Duration::from_millis(40_001), "{wait:?}");
        assert!(Quota(Some((since(61), 9))).spend(3).is_none());
    }

    #[test]
    fn what_is_said_again_spends_nothing() {
        let (mut asker, now) = (Asker::default(), Time::now());
        let mut hear = |name: &str, at| asker.hear(name, at, MINUTE, 2);
        assert_eq!([hear("a", now), hear("a", now), hear("b", now)], [Turn::Now, Turn::Again, Turn::Now]);
        assert!(matches!(hear("c", now), Turn::Later(_)));
        assert_eq!(hear("c", now), Turn::Again);
        // Nor does it in the minute after, while it would still be believed.
        asker.minute = Quota::default();
        let mut hear = |name: &str, at| asker.hear(name, at, MINUTE, 2);
        assert_eq!([hear("c", now), hear("d", now), hear("e", now)], [Turn::Again, Turn::Now, Turn::Now]);
    }

    #[test]
    fn a_machine_that_asks_without_end_is_remembered_by_date() {
        let (mut asker, now) = (Asker::default(), Time::now());
        let at = |later| Time(now.0 + later);
        for one in 0..10 {
            asker.hear(&one.to_string(), at(one), MINUTE, 2);
        }
        assert_eq!((asker.known.len(), asker.floor), (6, Some(at(9))));
        asker.minute = Quota::default();
        assert_eq!(asker.hear("9", at(9), MINUTE, 2), Turn::Again);
        assert_eq!(asker.hear("10", at(10), MINUTE, 2), Turn::Now);
        // What could no longer be said again is forgotten.
        asker.known.values_mut().for_each(|until| *until = at(-1));
        asker.hear("11", at(11), MINUTE, 2);
        assert_eq!(asker.known.len(), 1);
    }
}
