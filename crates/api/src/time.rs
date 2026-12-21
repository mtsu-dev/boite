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
}

impl Add<Duration> for Time {
    type Output = Self;

    fn add(self, by: Duration) -> Self {
        Self(self.0 + by.as_millis() as i64)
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
