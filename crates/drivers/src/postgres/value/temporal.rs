//! Dates, times, timestamps and intervals.

use super::*;

pub(super) const MICROS_PER_DAY: i64 = 86_400_000_000;
/// Julian day of 2000-01-01, the day PostgreSQL counts from.
pub(super) const POSTGRES_EPOCH_JDATE: i64 = 2_451_545;

/// Julian day number of 1970-01-01.
pub(super) const UNIX_EPOCH_JDATE: i64 = 2_440_588;

/// Proleptic Gregorian date of a Julian day number, with astronomical year numbering (year 0 is 1
/// BC). Works far outside the range of common date libraries.
pub(super) fn j2date(jd: i64) -> Option<(i64, i64, i64)> {
    let days = jd.checked_sub(UNIX_EPOCH_JDATE)?.checked_add(719_468)?;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era.checked_mul(400)? + i64::from(month <= 2);
    Some((year, month, day))
}

pub(super) fn fraction(out: &mut String, micros: i64) {
    if micros != 0 {
        let text = format!("{micros:06}");
        out.push('.');
        out.push_str(text.trim_end_matches('0'));
    }
}

pub(super) fn clock(micros: i64) -> String {
    let seconds = micros / 1_000_000;
    let mut out = format!(
        "{:02}:{:02}:{:02}",
        seconds / 3_600,
        seconds / 60 % 60,
        seconds % 60
    );
    fraction(&mut out, micros % 1_000_000);
    out
}

pub(super) fn date(raw: &[u8]) -> Option<String> {
    let days = i32::from_be_bytes(raw.try_into().ok()?);
    Some(match days {
        i32::MAX => "infinity".to_owned(),
        i32::MIN => "-infinity".to_owned(),
        days => {
            let (year, month, day) = j2date(i64::from(days) + POSTGRES_EPOCH_JDATE)?;
            if year > 0 {
                format!("{year:04}-{month:02}-{day:02}")
            } else {
                format!("{:04}-{month:02}-{day:02} BC", 1 - year)
            }
        }
    })
}

pub(super) fn time(raw: &[u8]) -> Option<String> {
    let micros = i64::from_be_bytes(raw.try_into().ok()?);
    (0..=MICROS_PER_DAY)
        .contains(&micros)
        .then(|| clock(micros))
}

pub(super) fn timetz(raw: &[u8]) -> Option<String> {
    if raw.len() != 12 {
        return None;
    }
    let micros = be_i64(raw, 0)?;
    // The stored zone counts seconds west of Greenwich.
    let east = -i64::from(be_i32(raw, 8)?);
    if !(0..=MICROS_PER_DAY).contains(&micros) || east.abs() > 86_400 {
        return None;
    }
    let mut out = clock(micros);
    out.push(if east < 0 { '-' } else { '+' });
    let east = east.abs();
    let _ = write!(out, "{:02}:{:02}", east / 3_600, east / 60 % 60);
    if east % 60 != 0 {
        let _ = write!(out, ":{:02}", east % 60);
    }
    Some(out)
}

/// RFC 3339 for years 1 to 9999. Dates outside that, and the infinities, use PostgreSQL's own
/// text, which PostgreSQL also accepts back.
pub(super) fn timestamp(raw: &[u8], zoned: bool) -> Option<String> {
    let micros = i64::from_be_bytes(raw.try_into().ok()?);
    if micros == i64::MAX {
        return Some("infinity".to_owned());
    }
    if micros == i64::MIN {
        return Some("-infinity".to_owned());
    }
    let days = micros.div_euclid(MICROS_PER_DAY);
    let time = clock(micros.rem_euclid(MICROS_PER_DAY));
    let (year, month, day) = j2date(days + POSTGRES_EPOCH_JDATE)?;
    Some(if (1..=9_999).contains(&year) {
        format!(
            "{year:04}-{month:02}-{day:02}T{time}{}",
            if zoned { "Z" } else { "" }
        )
    } else {
        let (shown, era) = if year > 0 {
            (year, "")
        } else {
            (1 - year, " BC")
        };
        format!(
            "{shown:04}-{month:02}-{day:02} {time}{}{era}",
            if zoned { "+00" } else { "" }
        )
    })
}

/// ISO 8601, which PostgreSQL reads back, and which cannot be mistaken for another style.
pub(super) fn interval(raw: &[u8]) -> Option<String> {
    if raw.len() != 16 {
        return None;
    }
    let micros = be_i64(raw, 0)?;
    let days = be_i32(raw, 8)?;
    let months = be_i32(raw, 12)?;
    if micros == i64::MAX && days == i32::MAX && months == i32::MAX {
        return Some("infinity".to_owned());
    }
    if micros == i64::MIN && days == i32::MIN && months == i32::MIN {
        return Some("-infinity".to_owned());
    }
    let mut out = String::from("P");
    let part = |value: i64, unit: char, out: &mut String| {
        if value != 0 {
            let _ = write!(out, "{value}{unit}");
        }
    };
    part(i64::from(months / 12), 'Y', &mut out);
    part(i64::from(months % 12), 'M', &mut out);
    part(i64::from(days), 'D', &mut out);
    if micros != 0 {
        out.push('T');
        let sign = if micros < 0 { "-" } else { "" };
        let magnitude = micros.unsigned_abs();
        let hours = magnitude / 3_600_000_000;
        let minutes = magnitude / 60_000_000 % 60;
        let seconds = magnitude % 60_000_000;
        if hours != 0 {
            let _ = write!(out, "{sign}{hours}H");
        }
        if minutes != 0 {
            let _ = write!(out, "{sign}{minutes}M");
        }
        if seconds != 0 {
            let mut text = format!("{sign}{}", seconds / 1_000_000);
            fraction(&mut text, i64::try_from(seconds % 1_000_000).ok()?);
            let _ = write!(out, "{text}S");
        }
    } else if out == "P" {
        out.push_str("T0S");
    }
    Some(out)
}
