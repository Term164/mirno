//! Weeks and how they are written.

use super::super::turn::Turn;
use chrono::{Datelike, Days, NaiveDate, NaiveDateTime, NaiveTime};

/// Monday of the week that contains the prompt time, in UTC.
pub(super) fn this_monday(turn: &Turn<'_>) -> NaiveDate {
    let today = turn.now.date_naive();
    today - Days::new(u64::from(today.weekday().num_days_from_monday()))
}

pub(super) fn midnight(day: NaiveDate) -> NaiveDateTime {
    day.and_time(NaiveTime::MIN)
}

pub(super) fn short(day: NaiveDate) -> String {
    day.format("%-d %b").to_string()
}

/// "14–20 Dec 2026", "28 Dec – 3 Jan 2027" or a range across years.
pub(super) fn range_text(first: NaiveDate, last: NaiveDate) -> String {
    if first.year() == last.year() && first.month() == last.month() {
        format!("{}\u{2013}{}", first.day(), last.format("%-d %b %Y"))
    } else if first.year() == last.year() {
        format!("{} \u{2013} {}", short(first), last.format("%-d %b %Y"))
    } else {
        format!(
            "{} \u{2013} {}",
            first.format("%-d %b %Y"),
            last.format("%-d %b %Y")
        )
    }
}
