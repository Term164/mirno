//! The fixture clock and the known weekly totals.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};

/// Builds a UTC instant. Only called with constants that the tests cover.
#[must_use]
pub(crate) fn utc(
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> DateTime<Utc> {
    #[expect(
        clippy::expect_used,
        reason = "arguments are compile-time constants covered by tests"
    )]
    Utc.with_ymd_and_hms(year, month, day, hour, minute, second)
        .single()
        .expect("fixture dates are valid")
}

/// The fixture clock: 2026-12-22T09:00:00Z. Nothing in this crate reads the wall clock.
#[must_use]
pub fn clock_now() -> DateTime<Utc> {
    utc(2026, 12, 22, 9, 0, 0)
}

/// When the Production dump was taken.
#[must_use]
pub fn dump_snapshot_at() -> DateTime<Utc> {
    utc(2026, 12, 18, 2, 0, 0)
}

/// Signups in Production for one complete Monday-to-Sunday week and country,
/// excluding deleted and test accounts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeeklySignup {
    /// Monday of the week as an ISO date, in UTC.
    pub week_start: &'static str,
    pub country: &'static str,
    pub count: u32,
}

impl WeeklySignup {
    /// The Monday as a date. Every entry in the table parses; the tests prove it.
    #[must_use]
    pub fn week_start_date(&self) -> Option<NaiveDate> {
        NaiveDate::parse_from_str(self.week_start, "%Y-%m-%d").ok()
    }
}

const fn row(week_start: &'static str, country: &'static str, count: u32) -> WeeklySignup {
    WeeklySignup {
        week_start,
        country,
        count,
    }
}

/// The eight complete weeks from Monday 26 October 2026. The week of 16 November is empty.
pub const PRODUCTION_WEEKLY_SIGNUPS: &[WeeklySignup] = &[
    row("2026-10-26", "Slovenia", 41),
    row("2026-10-26", "Italy", 33),
    row("2026-10-26", "Austria", 22),
    row("2026-11-02", "Slovenia", 44),
    row("2026-11-02", "Italy", 31),
    row("2026-11-02", "Austria", 25),
    row("2026-11-09", "Slovenia", 39),
    row("2026-11-09", "Italy", 35),
    row("2026-11-09", "Austria", 23),
    row("2026-11-16", "Slovenia", 0),
    row("2026-11-16", "Italy", 0),
    row("2026-11-16", "Austria", 0),
    row("2026-11-23", "Slovenia", 52),
    row("2026-11-23", "Italy", 38),
    row("2026-11-23", "Austria", 26),
    row("2026-11-30", "Slovenia", 55),
    row("2026-11-30", "Italy", 34),
    row("2026-11-30", "Austria", 22),
    row("2026-12-07", "Slovenia", 48),
    row("2026-12-07", "Italy", 36),
    row("2026-12-07", "Austria", 24),
    row("2026-12-14", "Slovenia", 67),
    row("2026-12-14", "Italy", 41),
    row("2026-12-14", "Austria", 21),
];

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Datelike;

    #[test]
    fn clock_is_the_documented_instant() {
        assert_eq!(clock_now().to_rfc3339(), "2026-12-22T09:00:00+00:00");
        assert_eq!(dump_snapshot_at().to_rfc3339(), "2026-12-18T02:00:00+00:00");
    }

    #[test]
    fn table_is_eight_mondays_with_three_countries() {
        let mut weeks: Vec<_> = PRODUCTION_WEEKLY_SIGNUPS
            .iter()
            .filter_map(WeeklySignup::week_start_date)
            .collect();
        assert_eq!(weeks.len(), PRODUCTION_WEEKLY_SIGNUPS.len());
        weeks.dedup();
        assert_eq!(weeks.len(), 8);
        assert!(weeks.iter().all(|d| d.weekday() == chrono::Weekday::Mon));
        assert_eq!(weeks[0].to_string(), "2026-10-26");
    }

    #[test]
    fn documented_totals_for_the_last_two_weeks() {
        let count = |week: &str, country: &str| {
            PRODUCTION_WEEKLY_SIGNUPS
                .iter()
                .find(|r| r.week_start == week && r.country == country)
                .map(|r| r.count)
        };
        assert_eq!(count("2026-12-07", "Slovenia"), Some(48));
        assert_eq!(count("2026-12-14", "Slovenia"), Some(67));
        assert_eq!(count("2026-12-07", "Italy"), Some(36));
        assert_eq!(count("2026-12-14", "Italy"), Some(41));
        assert_eq!(count("2026-12-07", "Austria"), Some(24));
        assert_eq!(count("2026-12-14", "Austria"), Some(21));
    }

    #[test]
    fn the_week_of_16_november_is_zero_everywhere() {
        let empty: Vec<_> = PRODUCTION_WEEKLY_SIGNUPS
            .iter()
            .filter(|r| r.week_start == "2026-11-16")
            .collect();
        assert_eq!(empty.len(), 3);
        assert!(empty.iter().all(|r| r.count == 0));
    }
}
