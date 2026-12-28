//! How long a window lasts, from one time that it opens to the next. Some agents say it; most name it and no more.

use super::alerts::period;
use api::{
    Time,
    accounts::{Period, Window},
};
use jiff::{Timestamp, ToSpan, tz::TimeZone};

const HOUR: i64 = 3_600_000;

/// Writes it on those whose agent did not, when the name of the window says it.
pub fn fill(windows: &mut [Window]) {
    for window in windows {
        window.duration_ms = window.duration_ms.or_else(|| named(window));
    }
}

fn named(window: &Window) -> Option<i64> {
    // A credit is bought or given: it is not used by the hour.
    if window.id == "credits" {
        return None;
    }
    let text = format!("{} {}", window.id, window.label).to_lowercase();
    match period(window) {
        Some(Period::Weekly) => Some(7 * 24 * HOUR),
        Some(Period::FiveHour) => Some(5 * HOUR),
        None if text.contains("month") => month(window.resets_at?),
        None if text.contains("daily") => Some(24 * HOUR),
        None => None,
    }
}

/// The month that ends then.
fn month(end: Time) -> Option<i64> {
    let ends = Timestamp::from_millisecond(end.0).ok()?;
    let begins = ends.to_zoned(TimeZone::UTC).checked_sub(1.month()).ok()?;
    Some(end.0 - begins.timestamp().as_millisecond())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_an_agent_says_comes_before_what_a_window_is_called() {
        let of = |id: &str, label: &str, duration_ms| {
            // The first of March 2027.
            let resets_at = Some(Time(1_803_859_200_000));
            let (id, label) = (id.into(), label.into());
            let window =
                Window { id, label, used_percent: 1.0, resets_at, duration_ms, primary: None, outside_percent: None };
            let mut all = [window];
            fill(&mut all);
            all[0].duration_ms.map(|length| length / HOUR)
        };
        assert_eq!(of("primary", "Weekly", Some(3 * HOUR)), Some(3));
        assert_eq!(of("five_hour", "5 hours", None), Some(5));
        assert_eq!(of("window-18000s", "x", None), Some(5));
        assert_eq!(of("seven_day_opus", "Opus · Weekly", None), Some(168));
        assert_eq!(of("daily", "Daily", None), Some(24));
        assert_eq!(of("monthly", "Monthly", None), Some(28 * 24), "February");
        assert_eq!(of("credits", "Credits", None), None);
        assert_eq!(of("window", "Current", None), None);
    }
}
