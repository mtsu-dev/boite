//! Milliseconds since 1970, the only clock that crosses the wire or reaches the journal.

use serde::{Deserialize, Serialize};
use std::{
    ops::{Add, Sub},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Time(pub i64);

impl Time {
    pub fn now() -> Self {
        Self(SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64)
    }

    /// How long until `self`; nothing once it has passed.
    pub fn from_now(self) -> Duration {
        self - Self::now()
    }

    /// `2026-12-22T10:00:00Z`.
    pub fn iso(self) -> String {
        let (days, seconds) = (self.0.div_euclid(86_400_000), self.0.rem_euclid(86_400_000) / 1000);
        // Years begin in March here, which puts the odd day last.
        let days = days + 719_468;
        let (era, day) = (days.div_euclid(146_097), days.rem_euclid(146_097));
        let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
        let day = day - (365 * year + year / 4 - year / 100);
        let march = (5 * day + 2) / 153;
        let (month, day) = (if march < 10 { march + 3 } else { march - 9 }, day - (153 * march + 2) / 5 + 1);
        let year = era * 400 + year + i64::from(month < 3);
        let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
        format!("{year}-{month:02}-{day:02}T{hours:02}:{minutes:02}:{seconds:02}Z")
    }

    /// `2026-12-22 10:00:00.120Z`, for a line of a log.
    pub fn precise(self) -> String {
        self.iso().replace('T', " ").replace('Z', &format!(".{:03}Z", self.0.rem_euclid(1000)))
    }
}

impl Add<Duration> for Time {
    type Output = Self;

    fn add(self, by: Duration) -> Self {
        Self(self.0 + by.as_millis() as i64)
    }
}

impl Sub<Duration> for Time {
    type Output = Self;

    fn sub(self, by: Duration) -> Self {
        Self(self.0 - by.as_millis() as i64)
    }
}

impl Sub for Time {
    type Output = Duration;

    fn sub(self, earlier: Self) -> Duration {
        Duration::from_millis((self.0 - earlier.0).max(0) as u64)
    }
}

#[cfg(feature = "sql")]
impl rusqlite::ToSql for Time {
    fn to_sql(&self, to: rusqlite::types::Assign) -> rusqlite::Result<()> {
        self.0.to_sql(to)
    }
}

#[cfg(feature = "sql")]
impl rusqlite::types::FromSql for Time {
    fn column_result(value: rusqlite::types::ValueRef) -> rusqlite::types::FromSqlResult<Self> {
        value.as_i64().map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::Time;

    #[test]
    fn a_moment_is_written_as_everywhere() {
        assert_eq!(Time(0).iso(), "1970-01-01T00:00:00Z");
        assert_eq!(Time(951_782_400_000).iso(), "2000-02-29T00:00:00Z");
        assert_eq!(Time(1_798_761_599_999).iso(), "2026-12-31T23:59:59Z");
        assert_eq!(Time(1_798_761_599_999).precise(), "2026-12-31 23:59:59.999Z");
    }
}
