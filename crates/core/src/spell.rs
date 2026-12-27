//! Writes names, and values as SQL of the type of their column. What the database makes of them is read back
//! by the review, so nothing here has to be believed.

use crate::engine::EngineRules;
use chrono::{DateTime, Utc};
use mirno_contracts::{Cell, ColumnType, Dialect, TableRef};
use mirno_policy::{quoted_name, text_literal};

const EMPTY: &str = "Write a value, or set it to NULL.";
const NOT_A_TEXT: &str = "A text cannot hold a null character.";

/// Without the schema of the connection, so a copy also fits a database of another name.
pub(crate) fn table_name(dialect: Dialect, default_schema: &str, table: &TableRef) -> String {
    let name = quoted_name(dialect, &table.name);
    if table.schema == default_schema {
        name
    } else {
        format!("{}.{name}", quoted_name(dialect, &table.schema))
    }
}

/// `"a" = 1 AND "b" = 2`
pub(crate) fn is_row<'a>(parts: impl Iterator<Item = (&'a String, &'a String)>) -> String {
    let parts: Vec<String> = parts
        .map(|(name, value)| format!("{name} = {value}"))
        .collect();
    parts.join(" AND ")
}

/// Digits with an optional sign, and with a fraction and an exponent where they are allowed.
fn is_number(text: &str, fraction: bool, exponent: bool) -> bool {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text);
    let (mantissa, power) = match unsigned.split_once(['e', 'E']) {
        Some((mantissa, power)) => (mantissa, Some(power)),
        None => (unsigned, None),
    };
    let power_fits = power
        .is_none_or(|power| exponent && digits(power.strip_prefix(['-', '+']).unwrap_or(power)));
    let mantissa_fits = match mantissa.split_once('.') {
        Some((whole, part)) => fraction && digits(whole) && digits(part),
        None => digits(mantissa),
    };
    power_fits && mantissa_fits
}

/// A time in UTC without its zone. MySQL reads a `TIMESTAMP` in the zone of the session, which is
/// UTC, and versions differ in whether they take an offset.
fn without_zone(text: &str) -> String {
    DateTime::parse_from_rfc3339(text).map_or_else(
        |_| text.replacen('T', " ", 1),
        |at| {
            at.with_timezone(&Utc)
                .format("%Y-%m-%d %H:%M:%S%.f")
                .to_string()
        },
    )
}

/// The key of a row as the result shows it. `None` when that does not name the row for certain.
pub(crate) fn key(dialect: Dialect, cell: &Cell) -> Option<String> {
    let engine = EngineRules::of(dialect);
    match cell {
        Cell::Int { v } => Some(v.clone()),
        // A decimal can also be a word, such as NaN. As a text it gets the type of the column.
        Cell::Decimal { v } if engine.keeps_every_digit && is_number(v, true, false) => {
            Some(v.clone())
        }
        Cell::Decimal { v } => text_literal(dialect, v),
        Cell::Bool { v } => Some(if *v { "TRUE" } else { "FALSE" }.to_owned()),
        Cell::Timestamp { v, .. } if engine.times_without_zone => {
            text_literal(dialect, &without_zone(v))
        }
        Cell::Text {
            v,
            truncated: false,
            ..
        }
        | Cell::Date { v }
        | Cell::Time { v }
        | Cell::Timestamp { v, .. }
        | Cell::Uuid { v } => text_literal(dialect, v),
        Cell::Text { .. }
        | Cell::Null
        | Cell::Float { .. }
        | Cell::Json { .. }
        | Cell::Bytes { .. }
        | Cell::Unsupported { .. } => None,
    }
}

/// What a text is written as. A column without a type of its own keeps the type of the value it
/// holds, which only SQLite has.
fn kind_of(declared: ColumnType, now: &Cell, text: &str) -> ColumnType {
    match (declared, now) {
        (ColumnType::Unknown, Cell::Int { .. }) if is_number(text, false, false) => ColumnType::Int,
        (ColumnType::Unknown, Cell::Int { .. } | Cell::Float { .. })
            if is_number(text, true, true) =>
        {
            ColumnType::Float
        }
        (ColumnType::Unknown, _) => ColumnType::Text,
        (declared, _) => declared,
    }
}

/// The text a person typed for a cell that holds `now`, as SQL.
///
/// # Errors
/// Says what to write instead, in a sentence without the text.
pub(crate) fn value(
    dialect: Dialect,
    declared: ColumnType,
    now: &Cell,
    typed: &str,
) -> Result<String, &'static str> {
    match now {
        Cell::Text {
            truncated: true, ..
        } => return Err("The value is not shown in full, so it cannot be edited here."),
        Cell::Bytes { .. } => return Err("Binary values cannot be edited here."),
        Cell::Unsupported { .. } => {
            return Err("Mirno cannot show this value, so it cannot be edited here.");
        }
        _ => {}
    }
    let engine = EngineRules::of(dialect);
    let kind = kind_of(declared, now, typed.trim());
    let text = |value: &str| text_literal(dialect, value).ok_or(NOT_A_TEXT);
    if kind == ColumnType::Text {
        return text(typed);
    }
    // Blanks around anything but a text mean nothing.
    let typed = typed.trim();
    if typed.is_empty() {
        return Err(EMPTY);
    }
    match kind {
        ColumnType::Bool => match typed.to_ascii_lowercase().as_str() {
            "true" | "t" | "1" => Ok("TRUE".to_owned()),
            "false" | "f" | "0" => Ok("FALSE".to_owned()),
            _ => Err("Write true or false."),
        },
        ColumnType::Int if !is_number(typed, false, false) => Err("Write a whole number."),
        // Beyond this the database would keep a rounded number.
        ColumnType::Int if !engine.keeps_every_digit && typed.parse::<i64>().is_err() => {
            Err("This number is too large for the database.")
        }
        ColumnType::Int => Ok(typed.to_owned()),
        ColumnType::Decimal if !is_number(typed, true, false) => {
            Err("Write a number, such as 12.50, without an exponent.")
        }
        ColumnType::Decimal if !engine.keeps_every_digit => text(typed),
        ColumnType::Decimal => Ok(typed.to_owned()),
        ColumnType::Float if engine.floats_as_text => text(typed),
        ColumnType::Float if is_number(typed, true, true) => Ok(typed.to_owned()),
        ColumnType::Float => Err("Write a number, such as 12.5."),
        ColumnType::Timestamp if engine.times_without_zone => text(&without_zone(typed)),
        ColumnType::Json
        | ColumnType::Date
        | ColumnType::Time
        | ColumnType::Timestamp
        | ColumnType::Uuid
        | ColumnType::Text
        | ColumnType::Unknown => text(typed),
        ColumnType::Bytes => Err("Binary values cannot be edited here."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirno_contracts::Dialect::{Mysql, Postgres, Sqlite};

    fn typed(dialect: Dialect, kind: ColumnType, text: &str) -> Result<String, &'static str> {
        value(dialect, kind, &Cell::Null, text)
    }

    #[test]
    fn numbers_keep_every_digit_and_nothing_else_passes_for_one() {
        let long = "-0.123456789012345678901234567890";
        assert_eq!(typed(Mysql, ColumnType::Decimal, long).as_deref(), Ok(long));
        assert_eq!(
            typed(Sqlite, ColumnType::Decimal, "1.50").as_deref(),
            Ok("'1.50'")
        );
        for dialect in [Sqlite, Postgres, Mysql] {
            assert_eq!(typed(dialect, ColumnType::Int, " 42 ").as_deref(), Ok("42"));
            for text in [
                "", " ", "1 OR 1=1", "0x10", "1_000", "1,5", "1.5", "--1", "-", "1e3",
            ] {
                assert!(typed(dialect, ColumnType::Int, text).is_err(), "{text}");
            }
            for text in ["1e3", ".5", "5.", "1.2.3", "id"] {
                assert!(typed(dialect, ColumnType::Decimal, text).is_err(), "{text}");
            }
        }
        assert!(typed(Sqlite, ColumnType::Int, "9223372036854775808").is_err());
        assert!(typed(Mysql, ColumnType::Int, "9223372036854775808").is_ok());
        assert!(typed(Mysql, ColumnType::Float, "NaN").is_err());
        assert_eq!(
            typed(Mysql, ColumnType::Float, "-1.5E-7").as_deref(),
            Ok("-1.5E-7")
        );
    }

    #[test]
    fn a_text_keeps_its_blanks_and_an_empty_one_is_a_value() {
        assert_eq!(
            typed(Sqlite, ColumnType::Text, " a ").as_deref(),
            Ok("' a '")
        );
        assert_eq!(typed(Postgres, ColumnType::Text, "").as_deref(), Ok("''"));
        assert_eq!(typed(Postgres, ColumnType::Date, ""), Err(EMPTY));
        assert_eq!(typed(Mysql, ColumnType::Text, "a\0"), Err(NOT_A_TEXT));
    }

    #[test]
    fn a_time_for_mysql_is_written_in_utc_without_a_zone() {
        for (text, written) in [
            ("2026-12-23T09:00:00Z", "'2026-12-23 09:00:00'"),
            ("2026-12-23T10:30:00.250+01:00", "'2026-12-23 09:30:00.250'"),
            ("2026-12-23T09:00:00", "'2026-12-23 09:00:00'"),
            ("2026-12-23", "'2026-12-23'"),
        ] {
            assert_eq!(
                typed(Mysql, ColumnType::Timestamp, text).as_deref(),
                Ok(written)
            );
        }
        let zoned = "2026-12-23T09:00:00Z";
        assert_eq!(
            typed(Postgres, ColumnType::Timestamp, zoned),
            Ok(format!("'{zoned}'"))
        );
    }

    #[test]
    fn a_column_without_a_type_keeps_the_type_of_its_value() {
        let over = |now: &Cell, text| value(Sqlite, ColumnType::Unknown, now, text);
        assert_eq!(over(&Cell::int(1), "5").as_deref(), Ok("5"));
        assert_eq!(over(&Cell::int(1), "5.5").as_deref(), Ok("5.5"));
        assert_eq!(over(&Cell::int(1), "five").as_deref(), Ok("'five'"));
        assert_eq!(over(&Cell::text("1"), "5").as_deref(), Ok("'5'"));
    }

    #[test]
    fn a_decimal_key_that_is_a_word_is_never_a_name() {
        let decimal = |v: &str| Cell::Decimal { v: v.into() };
        assert_eq!(key(Postgres, &decimal("-1.50")).as_deref(), Some("-1.50"));
        assert_eq!(key(Postgres, &decimal("NaN")).as_deref(), Some("'NaN'"));
        assert_eq!(key(Sqlite, &decimal("1.50")).as_deref(), Some("'1.50'"));
    }

    #[test]
    fn what_is_not_shown_in_full_is_neither_edited_nor_a_key() {
        let cut = Cell::Text {
            v: "a".into(),
            truncated: true,
            bytes: 9000,
        };
        for cell in [
            cut,
            Cell::Bytes { size: 3 },
            Cell::Unsupported {
                type_name: "geometry".into(),
            },
        ] {
            assert!(value(Mysql, ColumnType::Text, &cell, "b").is_err());
            assert_eq!(key(Mysql, &cell), None);
        }
        assert_eq!(key(Sqlite, &Cell::Null), None);
        assert_eq!(key(Sqlite, &Cell::Float { v: "1.5".into() }), None);
    }
}
