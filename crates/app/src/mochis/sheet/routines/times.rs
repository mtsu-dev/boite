//! When a routine comes, before the core says it: what the quick choices are, and what the first time is.

use api::{Time, routines::Schedule};
use chrono::{DateTime, Datelike, Days, Local, NaiveDate, NaiveTime, TimeDelta};

/// How a routine writes a time.
pub const CLOCK: &str = "%H:%M";
const PROMPT: usize = 60;

/// The name of a routine that has none: the first words of what it does.
pub fn first_words(prompt: &str) -> String {
    let line = prompt.trim().lines().next().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= PROMPT {
        return line;
    }
    let cut: String = line.chars().take(PROMPT).collect();
    let whole = cut.rfind(' ').filter(|space| *space > cut.len() / 2).map_or(&*cut, |space| &cut[..space]);
    format!("{}...", whole.trim_end_matches([',', '.', ';', ':', '!', '?']))
}

/// When it runs first, on the clocks of this machine.
pub fn next(schedule: &Schedule, now: DateTime<Local>) -> Option<Time> {
    let time = match schedule {
        Schedule::Once { .. } => return None,
        Schedule::Interval { every_minutes } => {
            return Some(Time(now.timestamp_millis() + i64::from(*every_minutes) * 60_000));
        }
        Schedule::Daily { time, .. } | Schedule::Monthly { time, .. } | Schedule::Yearly { time, .. } => time,
    };
    let clock = NaiveTime::parse_from_str(time, CLOCK).ok()?;
    let is_day = |date: &NaiveDate| match schedule {
        Schedule::Daily { days, .. } => {
            days.as_ref().is_none_or(|days| days.contains(&(date.weekday().num_days_from_sunday() as u8)))
        }
        Schedule::Monthly { day, .. } => date.day() == u32::from(*day),
        Schedule::Yearly { month, day, .. } => (date.month(), date.day()) == (u32::from(*month), u32::from(*day)),
        Schedule::Once { .. } | Schedule::Interval { .. } => false,
    };
    // The 29th of February may be eight years away.
    let mut days = now.date_naive().iter_days().take(366 * 9).filter(is_day);
    let at = days.find_map(|day| day.and_time(clock).and_local_timezone(Local).earliest().filter(|at| *at > now))?;
    Some(Time(at.timestamp_millis()))
}

/// The time that one of the quick choices says.
pub fn quick(nth: usize, now: DateTime<Local>) -> Option<DateTime<Local>> {
    let next = |days, hour| {
        let day = now.date_naive().checked_add_days(Days::new(days))?;
        day.and_hms_opt(hour, 0, 0)?.and_local_timezone(Local).earliest()
    };
    match nth {
        0 => Some(now + TimeDelta::hours(1)),
        1 => next(0, 18).filter(|at| *at > now).or_else(|| next(1, 18)),
        _ => next(1, 9),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn on(day: u32, hour: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2027, 1, day, hour, 0, 0).unwrap()
    }

    #[test]
    fn a_routine_says_when_it_comes_first() {
        let (time, timezone) = ("09:00".to_string(), String::new());
        let first = |schedule: Schedule, now| next(&schedule, now).map(|at| at.0);
        let daily = |days| Schedule::Daily { time: time.clone(), timezone: timezone.clone(), days };
        // The 1st of January 2027 is a Friday.
        assert_eq!(first(daily(None), on(1, 8)), Some(on(1, 9).timestamp_millis()));
        assert_eq!(first(daily(None), on(1, 9)), Some(on(2, 9).timestamp_millis()));
        assert_eq!(first(daily(Some(vec![0])), on(1, 8)), Some(on(3, 9).timestamp_millis()));
        assert_eq!(first(Schedule::Interval { every_minutes: 60 }, on(1, 8)), Some(on(1, 9).timestamp_millis()));
        let leap = Schedule::Yearly { month: 2, day: 29, time: time.clone(), timezone };
        assert_eq!(next(&leap, on(1, 8)).map(|at| crate::times::local(at).year()), Some(2028));
        assert_eq!([0, 1, 2].map(|nth| quick(nth, on(1, 19)).unwrap()), [on(1, 20), on(2, 18), on(2, 9)]);
    }

    #[test]
    fn a_routine_is_called_by_its_first_words() {
        assert_eq!(first_words("  Sum up\tthe news.\nThen rest."), "Sum up the news.");
        let long = first_words(&"four, ".repeat(20));
        assert!(long.ends_with("four...") && long.chars().count() <= PROMPT + 3, "{long}");
    }
}
