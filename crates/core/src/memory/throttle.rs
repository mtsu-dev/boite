//! When a conversation whose group of processes stalls at the limit it was given is worth a word.
//!
//! How often it came to the limit is not enough: a large build fills the memory with files that the system drops when
//! it needs the room, and nothing waits. So a look counts only when the processes waited too.

use host::machine::Held;
use std::time::{Duration, Instant};

/// The looks that found it stalled before anything is said.
const STREAK: u8 = 5;
/// The least time between two words about one conversation.
const REPEAT: Duration = Duration::from_secs(5 * 60);
/// This long without a stall ends the streak.
const QUIET: Duration = Duration::from_secs(30);
/// After a longer wait nothing says when the stall was. Nobody there to see it, the looks are five seconds apart.
const GAP: Duration = Duration::from_secs(8);
/// One part in this many of the time between two looks has to be spent waiting.
const ONE_IN: u32 = 5;

pub struct Throttle {
    last: Held,
    at: Instant,
    streak: u8,
    stalled: Instant,
    told: Option<Instant>,
}

impl Throttle {
    /// The first reading says nothing yet: it is what the next one is held against.
    pub fn new(last: Held, at: Instant) -> Self {
        Self { last, at, streak: 0, stalled: at, told: None }
    }

    /// Takes in one more reading, and says whether it is time for a word.
    pub fn hears(&mut self, now: Held, at: Instant) -> bool {
        let is_another = now.group != self.last.group || now.times < self.last.times || now.waited < self.last.waited;
        if is_another {
            *self = Self::new(now, at);
            return false;
        }
        let passed = at - self.at;
        if passed.is_zero() {
            return false;
        }
        let waited = now.waited - self.last.waited;
        let is_stalled = passed <= GAP && now.times > self.last.times && waited * ONE_IN >= passed;
        (self.last, self.at) = (now, at);
        if at - self.stalled >= QUIET {
            self.streak = 0;
        }
        if !is_stalled {
            return false;
        }
        (self.streak, self.stalled) = (self.streak.saturating_add(1), at);
        let is_due = self.streak >= STREAK && self.told.is_none_or(|told| at - told >= REPEAT);
        if is_due {
            self.told = Some(at);
        }
        is_due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One reading a second, with what each adds: how often at the limit, and for how many milliseconds.
    fn told(steps: &[(u64, u64, u64)]) -> Vec<usize> {
        let start = Instant::now();
        let held =
            |times, waited| Held { group: "a".into(), most: 1, used: 1, times, waited: Duration::from_millis(waited) };
        let (mut at, mut times, mut waited) = (start, 0, 0);
        let mut throttle = Throttle::new(held(0, 0), start);
        let mut told = vec![];
        for (index, (seconds, more, longer)) in steps.iter().enumerate() {
            (at, times, waited) = (at + Duration::from_secs(*seconds), times + more, waited + longer);
            if throttle.hears(held(times, waited), at) {
                told.push(index);
            }
        }
        told
    }

    #[test]
    fn a_stall_that_lasts_is_told_once_in_five_minutes() {
        assert_eq!(told(&[(1, 3, 200); 299]), [4]);
        assert_eq!(told(&[(1, 3, 200); 310]), [4, 304]);
        assert_eq!(told(&[(1, 3, 199); 50]), [0; 0], "it hardly waits");
        assert_eq!(told(&[(1, 0, 900); 50]), [0; 0], "something else holds it up");
        assert_eq!(told(&[(9, 3, 9000); 50]), [0; 0], "nobody knows when it was");
        let mut broken = vec![(1, 3, 500); 4];
        broken.extend([(1, 0, 0); 30]);
        broken.extend([(1, 3, 500); 4]);
        assert_eq!(told(&broken), [0; 0], "a quiet while begins it anew");
    }

    #[test]
    fn another_group_is_another_limit() {
        let start = Instant::now();
        let held = |group: &str, times| Held {
            group: group.into(),
            most: 1,
            used: 1,
            times,
            waited: Duration::from_secs(times),
        };
        let mut throttle = Throttle::new(held("a", 0), start);
        for second in 1..=4 {
            assert!(!throttle.hears(held("a", second), start + Duration::from_secs(second)));
        }
        for second in 5..=9 {
            assert!(!throttle.hears(held("b", second), start + Duration::from_secs(second)));
        }
        assert!(throttle.hears(held("b", 10), start + Duration::from_secs(10)));
    }
}
