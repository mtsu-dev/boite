//! When a plan is back, read from what an agent wrote for a person: some say it nowhere else.

use agents::Failure;
use api::Time;
use jiff::{Timestamp, ToSpan, Zoned, civil, tz::TimeZone};

/// What comes before a time, in the words of those agents.
const CUES: [&str; 5] = ["reset", "try again", "retry", "available", "until"];
const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
/// No plan is shut for longer.
const LONGEST: i64 = 31 * 86_400;

/// When the agent's own structured limit says the plan resets, even if that moment just passed.
fn counted(why: Failure, now: Time) -> Option<Time> {
    match why {
        Failure::Limit { resets_at } | Failure::Cap { resets_at } => resets_at.map(Time),
        Failure::LimitFor { millis } => Some(Time(now.0 + millis)),
        _ => None,
    }
}

/// When a failure repeats a reset near `before`: returns any structured reset (even if past) or parses an explicit
/// timestamp / bare clock time anchored `window` milliseconds before `before`, so a clock time that just passed does
/// not roll forward 24 hours.
pub fn repeated(why: Failure, message: &str, before: Time, window: u64, now: Time) -> Option<Time> {
    if let Some(at) = counted(why, now) {
        return Some(at);
    }
    if !matches!(why, Failure::Limit { .. }) {
        return None;
    }
    let anchor = Timestamp::from_millisecond(before.0.saturating_sub(window as i64)).ok()?;
    moment(message).or_else(|| by_the_clock(message, anchor)).map(|at| Time(at.as_millisecond()))
}

/// When what a failure waits for is back: as its agent counted it, or else as its message says it.
pub fn after(why: Failure, message: &str, now: Time) -> Option<Time> {
    let is_said = matches!(why, Failure::Limit { .. });
    counted(why, now).filter(|at| *at > now).or_else(|| if is_said { read(message, now) } else { None })
}

/// As a moment, as a while from now, or as the time of a clock: `resets Nov 23, 5:30pm (Europe/Paris)`.
pub fn read(said: &str, now: Time) -> Option<Time> {
    let now = Timestamp::from_millisecond(now.0).ok()?;
    let at = moment(said).or_else(|| in_a_while(said, now)).or_else(|| by_the_clock(said, now))?;
    Some(Time(at.as_millisecond()))
}

/// `usage limit reached|1763838000`, or a whole date with its offset.
fn moment(said: &str) -> Option<Timestamp> {
    let digits = |text: &str| text.chars().take_while(char::is_ascii_digit).collect::<String>();
    let count = said.split('|').skip(1).map(digits).find(|digits| (10..=13).contains(&digits.len()));
    if let Some(count) = count.and_then(|count| count.parse::<i64>().ok()) {
        return Timestamp::from_millisecond(if count < 1_000_000_000_000 { count * 1000 } else { count }).ok();
    }
    let words = said.split(|letter: char| letter.is_whitespace() || "()[]\"',;".contains(letter));
    words.map(|word| word.trim_end_matches('.')).filter(|word| word.contains('T')).find_map(|word| word.parse().ok())
}

/// `Try again in 2 hours 15 minutes.`
fn in_a_while(said: &str, now: Timestamp) -> Option<Timestamp> {
    let said = said.to_lowercase();
    let after = said.match_indices("in ").filter(|(at, _)| said[..*at].ends_with(' ')).map(|(at, _)| &said[at + 3..]);
    let seconds = after.filter_map(|rest| {
        let rest = rest.split(['.', ';', '\n']).next()?.replace(',', " ").replace(" and ", " ");
        // `45m` is a number and its unit as `45 m` is.
        let split = rest.char_indices().filter(|(at, letter)| {
            letter.is_ascii_alphabetic() && rest[..*at].ends_with(|before: char| before.is_ascii_digit())
        });
        let mut spaced = rest.clone();
        split.collect::<Vec<_>>().into_iter().rev().for_each(|(at, _)| spaced.insert(at, ' '));
        let mut words = spaced.split_whitespace();
        let mut seconds = 0;
        while let Some((count, unit)) = words.next().and_then(|word| word.parse::<i64>().ok()).zip(words.next()) {
            seconds += count.checked_mul(match unit {
                "d" | "day" | "days" => 86_400,
                "h" | "hr" | "hrs" | "hour" | "hours" => 3600,
                "m" | "min" | "mins" | "minute" | "minutes" => 60,
                "s" | "sec" | "secs" | "second" | "seconds" => 1,
                _ => break,
            })?;
        }
        Some(seconds).filter(|seconds| (1..=LONGEST).contains(seconds))
    });
    seconds.into_iter().next().and_then(|seconds| now.checked_add(seconds.seconds()).ok())
}

/// `resets 5pm (Europe/Paris)`, with a day before the time or not. Without a zone it is the one of this machine.
fn by_the_clock(said: &str, now: Timestamp) -> Option<Timestamp> {
    let lower = said.to_ascii_lowercase();
    let at = CUES.iter().filter_map(|cue| Some(lower.find(cue)? + cue.len())).min()?;
    let line = said[at..].lines().next()?;
    let (rest, named) = line.split_once('(').unwrap_or((line, ""));
    let mut zone = named.split_once(')').and_then(|(name, _)| TimeZone::get(name.trim()).ok());
    let mut day = Day::default();
    let mut words = rest.split([' ', ',']).filter(|word| !word.is_empty()).peekable();
    let clock = loop {
        let word = words.next()?.trim_end_matches('.').to_ascii_lowercase();
        let half = words.peek().map(|next| next.trim_end_matches('.').to_ascii_lowercase());
        let half = half.filter(|next| next == "am" || next == "pm").unwrap_or_default();
        if let Some(clock) = clock(&format!("{word}{half}")) {
            break clock;
        }
        if !matches!(&*word, "at" | "s") && !day.takes(&word) {
            return None;
        }
    };
    if words.any(|word| matches!(word.trim_end_matches('.'), "UTC" | "GMT" | "Z")) {
        zone = zone.or(Some(TimeZone::UTC));
    }
    day.next(clock, &now.to_zoned(zone.unwrap_or_else(TimeZone::system)))
}

/// `5pm`, `5:30pm` or `17:00:00`. A number alone is a day.
fn clock(word: &str) -> Option<civil::Time> {
    let half = ["am", "pm"].iter().position(|half| word.ends_with(half));
    let mut fields = word.trim_end_matches(['a', 'p', 'm']).split(':').map(|field| field.parse::<i8>().ok());
    let (hour, minute, second) = (fields.next()??, fields.next(), fields.next());
    let hour = match half {
        Some(half) if (1..=12).contains(&hour) => hour % 12 + 12 * half as i8,
        None if minute.is_some() => hour,
        _ => return None,
    };
    civil::Time::new(hour, minute.unwrap_or(Some(0))?, second.unwrap_or(Some(0))?, 0).ok()
}

/// As much of a date as was said.
#[derive(Default)]
struct Day {
    year: Option<i16>,
    month: Option<i8>,
    day: Option<i8>,
}

impl Day {
    /// `Nov`, `23rd`, `2026` or `2026-11-23`.
    fn takes(&mut self, word: &str) -> bool {
        if let Ok(date) = word.parse::<civil::Date>() {
            *self = Self { year: Some(date.year()), month: Some(date.month()), day: Some(date.day()) };
            return true;
        }
        if let Some(month) = MONTHS.iter().position(|month| word.starts_with(month)) {
            self.month = Some(month as i8 + 1);
            return true;
        }
        match word.trim_end_matches(|letter: char| letter.is_ascii_alphabetic()).parse::<i16>() {
            Ok(year @ 1000..) => self.year = Some(year),
            Ok(day @ 1..=31) => self.day = Some(day as i8),
            _ => return false,
        }
        true
    }

    /// The first time that the clock says so on that day, or on any.
    fn next(self, clock: civil::Time, now: &Zoned) -> Option<Timestamp> {
        let on = |date: civil::Date| Some(date.to_datetime(clock).to_zoned(now.time_zone().clone()).ok()?.timestamp());
        let Some((month, day)) = self.month.zip(self.day) else {
            let today = on(now.date())?;
            return if today > now.timestamp() { Some(today) } else { on(now.date().tomorrow().ok()?) };
        };
        let at = on(civil::Date::new(self.year.unwrap_or(now.year()), month, day).ok()?)?;
        // In December, a day of January is one of the next year.
        let is_over = self.year.is_none() && at < now.timestamp() - 24.hours();
        if is_over { on(civil::Date::new(now.year() + 1, month, day).ok()?) } else { Some(at) }
    }
}

#[cfg(test)]
mod tests {
    use super::{Failure, Time, Timestamp, after, read};

    #[test]
    fn a_time_in_the_words_of_an_administrator_is_no_reset() {
        let (now, said) = (Time(1_000_000), "Request access. Approvals take effect in 15 minutes.");
        let limit = Failure::Limit { resets_at: Some(9) };
        assert_eq!(after(limit, said, now), Some(Time(1_900_000)), "the one it counted has passed");
        assert_eq!(after(Failure::Cap { resets_at: None }, said, now), None);
        assert_eq!(after(Failure::Cap { resets_at: Some(2_000_000) }, said, now), Some(Time(2_000_000)));
        assert_eq!(after(Failure::LimitFor { millis: 5 }, said, now), Some(Time(1_000_005)));
    }

    #[test]
    fn a_reset_is_read_however_it_is_written() {
        let now = Time("2026-11-23T10:00:00Z".parse::<Timestamp>().unwrap().as_millisecond());
        for (said, expected) in [
            ("Claude AI usage limit reached|1795528800", "2026-11-24T14:00:00Z"),
            ("Your limit resets 2026-11-23T17:00:00Z.", "2026-11-23T17:00:00Z"),
            ("Try again in 2 hours 15 minutes.", "2026-11-23T12:15:00Z"),
            ("resets in 1 day, 45m; or upgrade", "2026-11-24T10:45:00Z"),
            ("You've hit your limit · resets 5pm (Europe/Paris)", "2026-11-23T16:00:00Z"),
            ("resets 9am (UTC)", "2026-11-24T09:00:00Z"),
            ("resets at Nov 25, 5:30pm (Europe/Paris)", "2026-11-25T16:30:00Z"),
            ("Try again at Dec 1st, 2026 3:45 PM UTC.", "2026-12-01T15:45:00Z"),
            ("available 2 January at 17:00 GMT", "2027-01-02T17:00:00Z"),
            ("used up until 2026-11-23 18:00:30 UTC", "2026-11-23T18:00:30Z"),
        ] {
            let at = read(said, now).map(|at| Timestamp::from_millisecond(at.0).unwrap().to_string());
            assert_eq!(at.as_deref(), Some(expected), "{said}");
        }
        for said in ["You have hit your limit", "resets soon", "try again in a while", "in 90 days", "resets 5"] {
            assert_eq!(read(said, now), None, "{said}");
        }
    }

    #[test]
    fn a_repeated_clock_time_stays_on_the_window_that_just_passed() {
        let parse = |iso: &str| Time(iso.parse::<Timestamp>().unwrap().as_millisecond());
        let before = parse("2026-11-23T16:00:00Z"); // 5pm Europe/Paris
        let now = parse("2026-11-23T16:01:00Z");
        let limit = Failure::Limit { resets_at: None };

        // Same bare clock text after 5pm stays on today's 5pm instead of rolling to tomorrow.
        let same = super::repeated(limit, "You've hit your limit · resets 5pm (Europe/Paris)", before, 120_000, now);
        assert_eq!(same, Some(before));

        // Even when the prior reset was slightly skewed after the top of the hour.
        let skewed = parse("2026-11-23T16:00:30Z");
        let same = super::repeated(limit, "resets 5pm (Europe/Paris)", skewed, 120_000, now);
        assert_eq!(same, Some(before));

        // A later hour or explicit future date is NOT the same window.
        let later = super::repeated(limit, "resets 10pm (Europe/Paris)", before, 120_000, now);
        assert_eq!(later, Some(parse("2026-11-23T21:00:00Z")));
        let next_day = super::repeated(limit, "resets Nov 24, 5pm (Europe/Paris)", before, 120_000, now);
        assert_eq!(next_day, Some(parse("2026-11-24T16:00:00Z")));

        // Relative durations return None from repeated() so after() handles them relative to now.
        assert_eq!(super::repeated(limit, "Try again in 2 hours.", before, 120_000, now), None);

        // Structured past resets are preserved verbatim.
        let structured = Failure::Limit { resets_at: Some(before.0) };
        assert_eq!(super::repeated(structured, "resets 5pm (Europe/Paris)", before, 120_000, now), Some(before));
    }
}
