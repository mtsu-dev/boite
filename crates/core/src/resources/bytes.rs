//! What agents read from the disks and write to them, counted for as long as somebody asks again.
//!
//! The system counts for each thread of a program since it began. What it had when somebody first looked is not
//! counted, and what a thread did between the last look and its end is missed.

use api::{Time, resources::Bytes};
use host::{ChildId, machine::Moved};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// A count that nobody asked for again is forgotten.
const FORGOTTEN: Duration = Duration::from_secs(6);
/// Two clients that ask at once are told the same: nothing happens in less.
const LEAST: Duration = Duration::from_millis(500);

const NO_SAMPLE: &str = "No current per-agent storage sample";
const NOTE: &str =
    "Observed task storage reads and page-dirtying writes; short-lived tasks and final exits may be missed";

/// What is counted, by agent.
#[derive(Default)]
pub struct Counted(Mutex<HashMap<ChildId, Count>>);

struct Count {
    since: Time,
    sampled: (Instant, Time),
    /// What each thread had at the last look.
    threads: HashMap<(u32, u64), Moved>,
    read: u64,
    written: u64,
    /// In bytes per second, since the look before.
    pace: Option<(f64, f64)>,
}

impl Counted {
    /// What was counted, without a new look.
    pub fn last(&self, child: ChildId) -> Bytes {
        let counts = self.0.lock();
        let count = counts.get(&child).filter(|count| count.sampled.0.elapsed() < FORGOTTEN);
        count.map_or_else(|| Bytes::unknown(NO_SAMPLE), Count::shown)
    }

    /// One more look at the threads of an agent, which `moved` reads only when it is time for one.
    pub fn look(&self, child: ChildId, at: Instant, moved: impl FnOnce() -> Vec<Moved>) {
        let mut counts = self.0.lock();
        counts.retain(|_, count| at.saturating_duration_since(count.sampled.0) < FORGOTTEN);
        if counts.get(&child).is_some_and(|count| at.saturating_duration_since(count.sampled.0) < LEAST) {
            return;
        }
        let moved = moved();
        if moved.is_empty() {
            return;
        }
        let threads: HashMap<_, _> = moved.into_iter().map(|moved| (moved.id, moved)).collect();
        let sampled = (at, Time::now());
        match counts.get_mut(&child) {
            Some(count) => count.add(threads, sampled),
            None => {
                let first = Count { since: sampled.1, sampled, threads, read: 0, written: 0, pace: None };
                counts.insert(child, first);
            }
        }
    }
}

impl Count {
    fn add(&mut self, threads: HashMap<(u32, u64), Moved>, sampled: (Instant, Time)) {
        let more = |of: fn(&Moved) -> u64| {
            let before = |moved: &Moved| self.threads.get(&moved.id).map_or(0, of);
            threads.values().map(|moved| of(moved).saturating_sub(before(moved))).sum::<u64>()
        };
        let (read, written) = (more(|moved| moved.read), more(|moved| moved.written));
        let seconds = (sampled.0 - self.sampled.0).as_secs_f64();
        self.pace = Some((read as f64 / seconds, written as f64 / seconds));
        self.read += read;
        self.written += written;
        (self.threads, self.sampled) = (threads, sampled);
    }

    fn shown(&self) -> Bytes {
        Bytes {
            read_bytes: Some(self.read),
            write_bytes: Some(self.written),
            read_bytes_per_second: self.pace.map(|(read, _)| read),
            write_bytes_per_second: self.pace.map(|(_, written)| written),
            sampled_at: Some(self.sampled.1),
            since: Some(self.since),
            coverage: "partial".into(),
            source: "linux-proc-io".into(),
            note: NOTE.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_there_before_the_first_look_is_not_counted() {
        let (counted, start) = (Counted::default(), Instant::now());
        let moved = |id, read, written| Moved { id: (id, 7), read, written };
        let after = |seconds| start + Duration::from_secs(seconds);
        assert_eq!(counted.last(1).coverage, "unavailable");
        counted.look(1, start, || vec![moved(10, 1000, 500)]);
        let first = counted.last(1);
        assert_eq!((first.read_bytes, first.write_bytes, first.read_bytes_per_second), (Some(0), Some(0), None));
        counted.look(1, start, || panic!("it was only just looked at"));
        // One goes on, and another began since.
        counted.look(1, after(2), || vec![moved(10, 1400, 500), moved(11, 100, 60)]);
        let now = counted.last(1);
        assert_eq!((now.read_bytes, now.write_bytes), (Some(500), Some(60)));
        assert_eq!((now.read_bytes_per_second, now.write_bytes_per_second), (Some(250.0), Some(30.0)));
        // What one that ended had stays counted.
        counted.look(1, after(4), || vec![moved(11, 100, 60)]);
        assert_eq!(counted.last(1).read_bytes, Some(500));
        counted.look(1, after(20), || vec![moved(11, 900, 60)]);
        assert_eq!(counted.last(1).read_bytes, Some(0), "nobody asked for a while");
    }
}
