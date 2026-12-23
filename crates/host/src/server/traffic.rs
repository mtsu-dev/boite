//! What a child reads and writes, from what the system counts for each of its threads and connections.

use crate::frame::Traffic;
use std::{
    collections::HashMap,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// How much each part read and wrote since that part began, by a number that no other has at the same time.
pub type Counts = HashMap<u64, [u64; 2]>;

/// Two readings that are closer say nothing of a pace.
const MOMENT: Duration = Duration::from_millis(400);
/// Nobody looks any more after this long.
const LAPSE: Duration = Duration::from_secs(6);

/// What was seen to pass for as long as somebody looks. A part that nobody had seen before counts from then on, and
/// what one did between the last look and its end is missed.
#[derive(Default)]
pub struct Watched(Option<(Instant, Counts, Traffic)>);

impl Watched {
    pub fn take(&mut self, counts: Option<Counts>, now: Instant) -> Option<Traffic> {
        let Some(counts) = counts else {
            self.0 = None;
            return None;
        };
        let known = self.0.take().filter(|(last, ..)| now - *last < LAPSE);
        let (last, before, mut traffic) = known.unwrap_or_else(|| {
            let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
            (now, HashMap::new(), Traffic { since, ..Traffic::default() })
        });
        let elapsed = now - last;
        if elapsed < MOMENT && !before.is_empty() {
            self.0 = Some((last, before, traffic));
            return Some(traffic);
        }
        // A number that counts less than before is another part's by now.
        let more = |way: usize| {
            let grown = counts.iter().filter_map(|(part, now)| now[way].checked_sub(before.get(part)?[way]));
            grown.sum::<u64>()
        };
        let moved = [more(0), more(1)];
        traffic.read += moved[0];
        traffic.wrote += moved[1];
        traffic.pace = (last != now).then(|| moved.map(|bytes| bytes as f64 / elapsed.as_secs_f64()));
        self.0 = Some((now, counts, traffic));
        Some(traffic)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_seen_to_pass_counts() {
        let (mut watched, start) = (Watched::default(), Instant::now());
        let mut look = |seconds: f64, counts: &[(u64, [u64; 2])]| {
            let seen = watched.take(Some(counts.iter().copied().collect()), start + Duration::from_secs_f64(seconds));
            seen.map(|seen| (seen.read, seen.wrote, seen.pace)).unwrap()
        };
        assert_eq!(look(0.0, &[(1, [500, 500])]), (0, 0, None), "what it did before is not known");
        assert_eq!(look(0.1, &[(1, [600, 500])]), (0, 0, None), "that is too early to say");
        assert_eq!(look(2.0, &[(1, [900, 500]), (2, [70, 7])]), (400, 0, Some([200.0, 0.0])));
        assert_eq!(look(3.0, &[(1, [3, 501]), (2, [80, 7])]), (410, 1, Some([10.0, 1.0])), "1 is another by now");
        assert_eq!(look(60.0, &[(2, [90, 7])]), (0, 0, None), "nobody looked meanwhile");
        assert!(watched.take(None, start).is_none());
    }
}
