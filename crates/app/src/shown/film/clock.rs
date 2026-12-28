//! Where a film is, by itself or by the sound that goes with it.

use std::time::Instant;

/// What a sound says it is behind by no more than this is the same moment, told twice.
const SHAKES: f64 = 0.1;
/// So near its end a film is over.
const LAST: f64 = 0.02;

#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    second: f64,
    /// Since when it goes by itself.
    since: Option<Instant>,
    /// How long the film is, or nothing while that is not known.
    pub lasts: f64,
}

impl Clock {
    pub fn now(&self, at: Instant) -> f64 {
        let gone = self.since.map_or(0.0, |since| at.saturating_duration_since(since).as_secs_f64());
        let now = self.second + gone;
        if self.lasts > 0.0 { now.min(self.lasts) } else { now }
    }

    /// Goes on by itself from where it is.
    pub fn go(&mut self, at: Instant) {
        if self.since.is_none() {
            self.since = Some(at);
        }
    }

    pub fn stop(&mut self, at: Instant) {
        (self.second, self.since) = (self.now(at), None);
    }

    /// Is where the sound is, and never a little before where it was.
    pub fn follow(&mut self, second: f64, at: Instant) {
        self.stop(at);
        if !(0.0..SHAKES).contains(&(self.second - second)) {
            self.second = second;
        }
    }

    /// Goes there, and stands or goes on as it did.
    pub fn to(&mut self, second: f64, at: Instant) {
        self.second = if self.lasts > 0.0 { second.clamp(0.0, self.lasts) } else { second.max(0.0) };
        self.since = self.since.map(|_| at);
    }

    pub fn is_over(&self, at: Instant) -> bool {
        self.lasts > 0.0 && self.now(at) >= self.lasts - LAST
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn near(one: f64, other: f64) -> bool {
        (one - other).abs() < 1e-6
    }

    #[test]
    fn a_film_without_a_sound_keeps_its_own_time() {
        let from = Instant::now();
        let at = |second| from + Duration::from_secs_f64(second);
        let mut clock = Clock { lasts: 3.0, ..Clock::default() };
        assert!(near(clock.now(at(9.0)), 0.0));
        clock.go(at(9.0));
        clock.go(at(9.5));
        assert!(near(clock.now(at(10.0)), 1.0));
        clock.stop(at(10.0));
        assert!(near(clock.now(at(20.0)), 1.0) && !clock.is_over(at(20.0)));
        // A place is gone to while it stands, and while it goes.
        clock.to(2.0, at(20.0));
        assert!(near(clock.now(at(30.0)), 2.0));
        clock.go(at(30.0));
        clock.to(0.5, at(30.5));
        assert!(near(clock.now(at(31.0)), 1.0));
        // It stops at its end, and no place is after it.
        assert!(near(clock.now(at(60.0)), 3.0) && clock.is_over(at(60.0)));
        clock.to(80.0, at(60.0));
        assert!(near(clock.now(at(60.0)), 3.0));
        clock.to(-1.0, at(60.0));
        assert!(near(clock.now(at(60.0)), 0.0) && !clock.is_over(at(60.0)));
    }

    #[test]
    fn a_film_is_where_its_sound_is() {
        let now = Instant::now();
        let mut clock = Clock { lasts: 9.0, ..Clock::default() };
        clock.follow(1.0, now);
        assert!(near(clock.now(now + Duration::from_secs(5)), 1.0));
        // The speakers tell it in steps: a picture that was shown does not come back.
        clock.follow(0.95, now);
        assert!(near(clock.now(now), 1.0));
        clock.follow(1.05, now);
        assert!(near(clock.now(now), 1.05));
        clock.follow(0.2, now);
        assert!(near(clock.now(now), 0.2));
    }
}
