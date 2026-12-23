//! How much another machine may ask for in a minute. One that asks more has nothing done, and is told when to come back.

use std::time::{Duration, Instant};

const MINUTE: Duration = Duration::from_secs(60);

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
}
