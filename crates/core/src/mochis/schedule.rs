//! When a routine comes next, on the clocks of the place it was set for.

use crate::error::{Result, refuse};
use api::{Time, routines::Schedule};
use jiff::{
    Timestamp, Zoned,
    civil::{Date, Time as Clock},
    tz::{AmbiguousOffset, TimeZone},
};

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

pub fn is_time(time: &str) -> bool {
    time.len() == 5 && clock_of(time).is_some()
}

/// Refuses what no calendar has, and puts the days in order.
pub fn checked(schedule: Schedule) -> Result<Schedule> {
    let clock = |time: &str, timezone: &str| -> Result<()> {
        if !is_time(time) {
            refuse!("schedule.time: expected HH:mm");
        }
        if TimeZone::get(timezone).is_err() {
            refuse!("schedule.timezone: expected an IANA timezone");
        }
        Ok(())
    };
    match &schedule {
        Schedule::Once { at } if Timestamp::from_millisecond(at.0).is_err() => refuse!("schedule.at: expected a date"),
        Schedule::Interval { every_minutes } if !(1..=525_600).contains(every_minutes) => {
            refuse!("everyMinutes: expected 1 to 525600")
        }
        Schedule::Once { .. } | Schedule::Interval { .. } => {}
        Schedule::Daily { time, timezone, days } => {
            clock(time, timezone)?;
            let Some(days) = days else { return Ok(schedule) };
            let mut kept = days.clone();
            kept.sort_unstable();
            kept.dedup();
            if kept.is_empty() || kept.len() != days.len() || kept.iter().any(|day| *day > 6) {
                refuse!("schedule.days: expected 1 to 7 different weekday numbers, 0 (Sunday) to 6");
            }
            let days = (kept.len() < 7).then_some(kept);
            return Ok(Schedule::Daily { time: time.clone(), timezone: timezone.clone(), days });
        }
        Schedule::Monthly { day, time, timezone } => {
            clock(time, timezone)?;
            if !(1..=31).contains(day) {
                refuse!("schedule.day: expected 1 to 31");
            }
        }
        Schedule::Yearly { month, day, time, timezone } => {
            clock(time, timezone)?;
            // 2000 had every day a year can have.
            let Ok(first) = Date::new(2000, *month as i8, 1) else { refuse!("schedule.month: expected 1 to 12") };
            if !(1..=first.days_in_month() as u8).contains(day) {
                refuse!("schedule.day: expected 1 to {}", first.days_in_month());
            }
        }
    }
    Ok(schedule)
}

/// The first moment after `after`. A day that a month does not have is skipped, and so is a time that the clocks jump
/// over; one that they show twice counts once.
pub fn next(schedule: &Schedule, after: Time) -> Option<Time> {
    let (time, timezone, days, is_day): (_, _, usize, Box<dyn Fn(Date) -> bool>) = match schedule {
        Schedule::Once { at } => return Some(*at).filter(|at| *at > after),
        Schedule::Interval { every_minutes } => return Some(Time(after.0 + i64::from(*every_minutes) * 60_000)),
        Schedule::Daily { time, timezone, days } => {
            let is_day = move |date: Date| {
                let day = date.weekday().to_sunday_zero_offset() as u8;
                days.as_ref().is_none_or(|days| days.contains(&day))
            };
            (time, timezone, 16, Box::new(is_day))
        }
        Schedule::Monthly { day, time, timezone } => (time, timezone, 100, Box::new(|date| date.day() == *day as i8)),
        // The 29th of February may be eight years away.
        Schedule::Yearly { month, day, time, timezone } => {
            let is_day = move |date: Date| date.month() == *month as i8 && date.day() == *day as i8;
            (time, timezone, 366 * 9, Box::new(is_day))
        }
    };
    let (clock, zone) = (clock_of(time)?, TimeZone::get(timezone).ok()?);
    let after = Timestamp::from_millisecond(after.0).ok()?;
    let first = after.to_zoned(zone.clone()).date();
    let moment = |date: Date| {
        let shown = zone.to_ambiguous_timestamp(date.to_datetime(clock));
        let is_skipped = matches!(shown.offset(), AmbiguousOffset::Gap { .. });
        shown.earlier().ok().filter(|at| !is_skipped && *at > after)
    };
    let next = first.series(jiff::ToSpan::day(1)).take(days).filter(|date| is_day(*date)).find_map(moment)?;
    Some(Time(next.as_millisecond()))
}

fn clock_of(time: &str) -> Option<Clock> {
    let (hour, minute) = time.split_once(':')?;
    Clock::new(hour.parse().ok()?, minute.parse().ok()?, 0, 0).ok()
}

/// In a few words, for the mochi.
pub fn text(schedule: &Schedule) -> String {
    match schedule {
        Schedule::Once { at } => format!("once at {}", at.iso()),
        Schedule::Interval { every_minutes } => format!("every {every_minutes} min"),
        Schedule::Daily { time, timezone, days } => {
            let days = days.iter().flatten().map(|day| DAYS[usize::from(*day) % 7]).collect::<Vec<_>>().join(", ");
            let on = if days.is_empty() { days } else { format!(" on {days}") };
            format!("daily at {time} {timezone}{on}")
        }
        Schedule::Monthly { day, time, timezone } => format!("monthly on day {day} at {time} {timezone}"),
        Schedule::Yearly { month, day, time, timezone } => format!("yearly on {month}-{day} at {time} {timezone}"),
    }
}

fn here(at: Time) -> Zoned {
    Timestamp::from_millisecond(at.0).unwrap_or_default().to_zoned(TimeZone::system())
}

/// The day on the clocks of this machine, as `2026-12-24`.
pub fn day_of(at: Time) -> String {
    here(at).date().to_string()
}

/// The day and the time on the clocks of this machine.
pub fn minute(at: Time) -> String {
    here(at).strftime("%Y-%m-%d %H:%M").to_string()
}

/// A day that something was written under, as a moment that reads as that day everywhere.
pub fn named(day: &str) -> Option<Time> {
    let date = day.parse::<Date>().ok().filter(|_| day.len() == 10)?;
    Some(Time(date.to_zoned(TimeZone::UTC).ok()?.timestamp().as_millisecond()))
}

/// When a day began here, if this is one.
pub fn start_of(day: &str) -> Option<Time> {
    let date = day.parse::<Date>().ok().filter(|_| day.len() == 10)?;
    Some(Time(date.to_zoned(TimeZone::system()).ok()?.timestamp().as_millisecond()))
}

pub fn today() -> String {
    day_of(Time::now())
}

/// The name of the time zone of this machine, UTC when nobody said which it is.
pub fn zone() -> String {
    let zone = TimeZone::system();
    zone.iana_name().filter(|_| !zone.is_unknown()).unwrap_or("UTC").into()
}

/// When the day of a moment began here.
pub fn midnight(at: Time) -> Time {
    here(at).start_of_day().map_or(at, |start| Time(start.timestamp().as_millisecond()))
}

/// When the next day begins here.
pub fn tomorrow(at: Time) -> Time {
    let next = here(at).tomorrow().and_then(|next| next.start_of_day());
    next.map_or(at, |start| Time(start.timestamp().as_millisecond()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Time {
        Time(text.parse::<Timestamp>().unwrap().as_millisecond())
    }

    fn paris(kind: &str, more: &str, time: &str) -> Schedule {
        let text = format!(r#"{{"kind":"{kind}",{more}"time":"{time}","timezone":"Europe/Paris"}}"#);
        checked(serde_json::from_str(&text).unwrap()).unwrap()
    }

    #[test]
    fn a_routine_comes_at_the_time_its_clocks_show() {
        let cases = [
            (paris("daily", "", "09:00"), "2026-01-05T07:59:00Z", "2026-01-05T08:00:00Z"),
            (paris("daily", "", "09:00"), "2026-01-05T08:00:00Z", "2026-01-06T08:00:00Z"),
            // Summer comes, and nine o'clock an hour sooner.
            (paris("daily", "", "09:00"), "2026-03-28T08:00:00Z", "2026-03-29T07:00:00Z"),
            // The clocks jump over half past two that night, and show it twice in October.
            (paris("daily", "", "02:30"), "2026-03-28T01:30:00Z", "2026-03-30T00:30:00Z"),
            (paris("daily", "", "02:30"), "2026-10-24T00:30:00Z", "2026-10-25T00:30:00Z"),
            (paris("daily", "", "02:30"), "2026-10-25T00:30:00Z", "2026-10-26T01:30:00Z"),
            // A Friday, then Mondays and Wednesdays.
            (paris("daily", r#""days":[3,1],"#, "09:00"), "2026-01-02T12:00:00Z", "2026-01-05T08:00:00Z"),
            (paris("monthly", r#""day":31,"#, "09:00"), "2026-01-31T12:00:00Z", "2026-03-31T07:00:00Z"),
            (paris("yearly", r#""month":2,"day":29,"#, "09:00"), "2026-01-01T00:00:00Z", "2028-02-29T08:00:00Z"),
            // 2100 has no such day.
            (paris("yearly", r#""month":2,"day":29,"#, "09:00"), "2096-02-29T09:00:00Z", "2104-02-29T08:00:00Z"),
            (paris("monthly", r#""day":28,"#, "02:30"), "2027-03-28T00:00:00Z", "2027-04-28T00:30:00Z"),
            // It is two o'clock again, after the first half past two.
            (paris("monthly", r#""day":25,"#, "02:30"), "2026-10-25T01:00:00Z", "2026-11-25T01:30:00Z"),
            (paris("yearly", r#""month":10,"day":25,"#, "02:30"), "2026-10-25T01:00:00Z", "2027-10-25T00:30:00Z"),
            (Schedule::Interval { every_minutes: 30 }, "2026-01-05T08:00:00Z", "2026-01-05T08:30:00Z"),
            (Schedule::Once { at: at("2026-01-05T08:00:00Z") }, "2026-01-05T07:00:00Z", "2026-01-05T08:00:00Z"),
        ];
        for (schedule, after, expected) in cases {
            assert_eq!(
                next(&schedule, at(after)).map(Time::iso),
                Some(at(expected).iso()),
                "{schedule:?} after {after}"
            );
        }
        assert_eq!(next(&Schedule::Once { at: Time(5) }, Time(5)), None);
    }

    #[test]
    fn what_no_calendar_has_is_refused() {
        for (wrong, field) in [
            (r#"{"kind":"daily","time":"9:00","timezone":"Europe/Paris"}"#, "schedule.time"),
            (r#"{"kind":"daily","time":"24:00","timezone":"Europe/Paris"}"#, "schedule.time"),
            (r#"{"kind":"daily","time":"09:00","timezone":"Mars/Olympus"}"#, "schedule.timezone"),
            (r#"{"kind":"daily","time":"09:00","timezone":"UTC","days":[1,1]}"#, "schedule.days"),
            (r#"{"kind":"daily","time":"09:00","timezone":"UTC","days":[7]}"#, "schedule.days"),
            (r#"{"kind":"monthly","day":32,"time":"09:00","timezone":"UTC"}"#, "schedule.day"),
            (r#"{"kind":"yearly","month":13,"day":1,"time":"09:00","timezone":"UTC"}"#, "schedule.month"),
            (r#"{"kind":"yearly","month":2,"day":30,"time":"09:00","timezone":"UTC"}"#, "schedule.day"),
            (r#"{"kind":"yearly","month":4,"day":0,"time":"09:00","timezone":"UTC"}"#, "schedule.day"),
            (r#"{"kind":"interval","everyMinutes":0}"#, "everyMinutes"),
        ] {
            let said = checked(serde_json::from_str(wrong).unwrap()).unwrap_err().problem().message;
            assert!(said.starts_with(&format!("{field}: expected ")), "{wrong}: {said}");
        }
    }
}
