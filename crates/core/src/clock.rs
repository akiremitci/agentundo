// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: clock.rs
// Author: Ahmet Kiremitci
// Description: UTC millisecond timestamps with dependency-free RFC 3339 formatting

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::{CoreError, CoreResult};

const MILLIS_PER_SECOND: i64 = 1_000;
const SECONDS_PER_DAY: i64 = 86_400;

/// A UTC timestamp with millisecond precision.
///
/// Timestamps are stored as milliseconds since the Unix epoch so that they map
/// directly onto SQLite `INTEGER` columns without any timezone ambiguity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Timestamp(i64);

impl Timestamp {
    /// The Unix epoch.
    pub const EPOCH: Self = Self(0);

    /// Returns the current UTC time.
    ///
    /// A system clock before the Unix epoch is clamped to the epoch instead of
    /// failing, because recording an operation is more important than its exact
    /// sub-second accuracy.
    pub fn now() -> Self {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis().min(i64::MAX as u128) as i64)
            .unwrap_or(0);
        Self(millis)
    }

    /// Creates a timestamp from milliseconds since the Unix epoch.
    pub fn from_millis(millis: i64) -> CoreResult<Self> {
        if millis < 0 {
            return Err(CoreError::invalid_input(format!(
                "timestamp must not be negative, got {millis}"
            )));
        }
        Ok(Self(millis))
    }

    /// Returns milliseconds since the Unix epoch.
    pub const fn as_millis(self) -> i64 {
        self.0
    }

    /// Renders the timestamp as an RFC 3339 / ISO 8601 UTC string.
    ///
    /// Example: `2023-11-14T22:13:20.000Z`.
    pub fn to_rfc3339(self) -> String {
        let total_seconds = self.0.div_euclid(MILLIS_PER_SECOND);
        let millis = self.0.rem_euclid(MILLIS_PER_SECOND);
        let days = total_seconds.div_euclid(SECONDS_PER_DAY);
        let second_of_day = total_seconds.rem_euclid(SECONDS_PER_DAY);

        let (year, month, day) = civil_from_days(days);
        let hour = second_of_day / 3_600;
        let minute = (second_of_day % 3_600) / 60;
        let second = second_of_day % 60;

        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
    }
}

/// Converts days since 1970-01-01 into a proleptic Gregorian civil date.
///
/// This is Howard Hinnant's `civil_from_days` algorithm; it avoids a date
/// library dependency for the single formatting use case we have.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let shifted = days + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_position = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_position + 2) / 5 + 1) as u32;
    let month = if month_position < 10 {
        month_position + 3
    } else {
        month_position - 9
    } as u32;

    (if month <= 2 { year + 1 } else { year }, month, day)
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_rfc3339())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_known_instants() {
        assert_eq!(Timestamp::EPOCH.to_rfc3339(), "1970-01-01T00:00:00.000Z");
        assert_eq!(
            Timestamp::from_millis(1_700_000_000_000)
                .unwrap()
                .to_rfc3339(),
            "2023-11-14T22:13:20.000Z"
        );
        // 2000 was a leap year.
        assert_eq!(
            Timestamp::from_millis(951_868_800_000)
                .unwrap()
                .to_rfc3339(),
            "2000-03-01T00:00:00.000Z"
        );
    }

    #[test]
    fn keeps_millisecond_precision() {
        assert_eq!(
            Timestamp::from_millis(1_700_000_000_123)
                .unwrap()
                .to_rfc3339(),
            "2023-11-14T22:13:20.123Z"
        );
    }

    #[test]
    fn rejects_negative_values() {
        assert!(Timestamp::from_millis(-1).is_err());
    }

    #[test]
    fn now_is_after_the_epoch() {
        assert!(Timestamp::now().as_millis() > 1_600_000_000_000);
    }

    #[test]
    fn ordering_follows_time() {
        let earlier = Timestamp::from_millis(10).unwrap();
        let later = Timestamp::from_millis(11).unwrap();
        assert!(earlier < later);
    }
}
