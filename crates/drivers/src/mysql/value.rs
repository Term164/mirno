//! Turns MySQL values into contract cells and contract values into bindings.
//!
//! The column metadata decides how a value reads, never its content, with one exception:
//! `TINYINT(1)` and `BIT(1)` are booleans only for the values 0 and 1, so a flag column that
//! holds a 2 shows the 2.

use crate::DriverError;
use mirno_contracts::{Cell, ColumnType, ErrorCode};
use mysql_async::{
    Column, Value,
    consts::{ColumnFlags, ColumnType as Mysql},
};

/// The character set number that marks binary data.
const BINARY_CHARSET: u16 = 63;

fn is_binary(column: &Column) -> bool {
    column.character_set() == BINARY_CHARSET
}

fn unsigned(column: &Column) -> bool {
    column.flags().contains(ColumnFlags::UNSIGNED_FLAG)
}

/// `TINYINT(1)` is how MySQL spells a boolean. The display width survives only there, and only for
/// a column, so `COUNT(*) = 1` (a `BIGINT`) stays an integer.
fn is_flag(column: &Column) -> bool {
    column.column_type() == Mysql::MYSQL_TYPE_TINY
        && column.column_length() == 1
        && !unsigned(column)
}

#[must_use]
pub(crate) fn column_type(column: &Column) -> ColumnType {
    use Mysql::{
        MYSQL_TYPE_BIT, MYSQL_TYPE_BLOB, MYSQL_TYPE_DATE, MYSQL_TYPE_DATETIME,
        MYSQL_TYPE_DATETIME2, MYSQL_TYPE_DECIMAL, MYSQL_TYPE_DOUBLE, MYSQL_TYPE_ENUM,
        MYSQL_TYPE_FLOAT, MYSQL_TYPE_INT24, MYSQL_TYPE_JSON, MYSQL_TYPE_LONG, MYSQL_TYPE_LONG_BLOB,
        MYSQL_TYPE_LONGLONG, MYSQL_TYPE_MEDIUM_BLOB, MYSQL_TYPE_NEWDATE, MYSQL_TYPE_NEWDECIMAL,
        MYSQL_TYPE_NULL, MYSQL_TYPE_SET, MYSQL_TYPE_SHORT, MYSQL_TYPE_STRING, MYSQL_TYPE_TIME,
        MYSQL_TYPE_TIME2, MYSQL_TYPE_TIMESTAMP, MYSQL_TYPE_TIMESTAMP2, MYSQL_TYPE_TINY,
        MYSQL_TYPE_TINY_BLOB, MYSQL_TYPE_VAR_STRING, MYSQL_TYPE_VARCHAR, MYSQL_TYPE_YEAR,
    };
    match column.column_type() {
        MYSQL_TYPE_TINY if is_flag(column) => ColumnType::Bool,
        MYSQL_TYPE_BIT if column.column_length() == 1 => ColumnType::Bool,
        MYSQL_TYPE_TINY | MYSQL_TYPE_SHORT | MYSQL_TYPE_INT24 | MYSQL_TYPE_LONG
        | MYSQL_TYPE_LONGLONG | MYSQL_TYPE_YEAR | MYSQL_TYPE_BIT => ColumnType::Int,
        MYSQL_TYPE_DECIMAL | MYSQL_TYPE_NEWDECIMAL => ColumnType::Decimal,
        MYSQL_TYPE_FLOAT | MYSQL_TYPE_DOUBLE => ColumnType::Float,
        MYSQL_TYPE_JSON => ColumnType::Json,
        MYSQL_TYPE_DATE | MYSQL_TYPE_NEWDATE => ColumnType::Date,
        MYSQL_TYPE_TIME | MYSQL_TYPE_TIME2 => ColumnType::Time,
        MYSQL_TYPE_DATETIME
        | MYSQL_TYPE_DATETIME2
        | MYSQL_TYPE_TIMESTAMP
        | MYSQL_TYPE_TIMESTAMP2 => ColumnType::Timestamp,
        MYSQL_TYPE_ENUM | MYSQL_TYPE_SET => ColumnType::Text,
        MYSQL_TYPE_VARCHAR
        | MYSQL_TYPE_VAR_STRING
        | MYSQL_TYPE_STRING
        | MYSQL_TYPE_TINY_BLOB
        | MYSQL_TYPE_MEDIUM_BLOB
        | MYSQL_TYPE_LONG_BLOB
        | MYSQL_TYPE_BLOB => {
            if is_binary(column) {
                ColumnType::Bytes
            } else {
                ColumnType::Text
            }
        }
        MYSQL_TYPE_NULL => ColumnType::Unknown,
        _ => ColumnType::Unknown,
    }
}

/// A type name in the form MySQL writes it, built from what the protocol reports.
#[must_use]
pub(crate) fn type_name(column: &Column) -> String {
    use Mysql::{
        MYSQL_TYPE_BIT, MYSQL_TYPE_BLOB, MYSQL_TYPE_DATE, MYSQL_TYPE_DATETIME,
        MYSQL_TYPE_DATETIME2, MYSQL_TYPE_DECIMAL, MYSQL_TYPE_DOUBLE, MYSQL_TYPE_ENUM,
        MYSQL_TYPE_FLOAT, MYSQL_TYPE_GEOMETRY, MYSQL_TYPE_INT24, MYSQL_TYPE_JSON, MYSQL_TYPE_LONG,
        MYSQL_TYPE_LONG_BLOB, MYSQL_TYPE_LONGLONG, MYSQL_TYPE_MEDIUM_BLOB, MYSQL_TYPE_NEWDATE,
        MYSQL_TYPE_NEWDECIMAL, MYSQL_TYPE_NULL, MYSQL_TYPE_SET, MYSQL_TYPE_SHORT,
        MYSQL_TYPE_STRING, MYSQL_TYPE_TIME, MYSQL_TYPE_TIME2, MYSQL_TYPE_TIMESTAMP,
        MYSQL_TYPE_TIMESTAMP2, MYSQL_TYPE_TINY, MYSQL_TYPE_TINY_BLOB, MYSQL_TYPE_VAR_STRING,
        MYSQL_TYPE_VARCHAR, MYSQL_TYPE_YEAR,
    };
    let sign = if unsigned(column) { " unsigned" } else { "" };
    let binary = is_binary(column);
    let fraction = |base: &str| match column.decimals() {
        1..=6 => format!("{base}({})", column.decimals()),
        _ => base.to_owned(),
    };
    match column.column_type() {
        MYSQL_TYPE_TINY if is_flag(column) => "tinyint(1)".to_owned(),
        MYSQL_TYPE_TINY => format!("tinyint{sign}"),
        MYSQL_TYPE_SHORT => format!("smallint{sign}"),
        MYSQL_TYPE_INT24 => format!("mediumint{sign}"),
        MYSQL_TYPE_LONG => format!("int{sign}"),
        MYSQL_TYPE_LONGLONG => format!("bigint{sign}"),
        MYSQL_TYPE_FLOAT => "float".to_owned(),
        MYSQL_TYPE_DOUBLE => "double".to_owned(),
        MYSQL_TYPE_DECIMAL | MYSQL_TYPE_NEWDECIMAL => {
            let scale = u32::from(column.decimals());
            let overhead = u32::from(!unsigned(column)) + u32::from(scale > 0);
            let precision = column.column_length().saturating_sub(overhead);
            if scale <= 30 && precision > 0 && precision <= 65 {
                format!("decimal({precision},{scale})")
            } else {
                "decimal".to_owned()
            }
        }
        MYSQL_TYPE_BIT => format!("bit({})", column.column_length()),
        MYSQL_TYPE_YEAR => "year".to_owned(),
        MYSQL_TYPE_DATE | MYSQL_TYPE_NEWDATE => "date".to_owned(),
        MYSQL_TYPE_TIME | MYSQL_TYPE_TIME2 => fraction("time"),
        MYSQL_TYPE_DATETIME | MYSQL_TYPE_DATETIME2 => fraction("datetime"),
        MYSQL_TYPE_TIMESTAMP | MYSQL_TYPE_TIMESTAMP2 => fraction("timestamp"),
        MYSQL_TYPE_JSON => "json".to_owned(),
        MYSQL_TYPE_ENUM => "enum".to_owned(),
        MYSQL_TYPE_SET => "set".to_owned(),
        MYSQL_TYPE_GEOMETRY => "geometry".to_owned(),
        MYSQL_TYPE_VARCHAR | MYSQL_TYPE_VAR_STRING => {
            if binary { "varbinary" } else { "varchar" }.to_owned()
        }
        MYSQL_TYPE_STRING => if binary { "binary" } else { "char" }.to_owned(),
        MYSQL_TYPE_TINY_BLOB => if binary { "tinyblob" } else { "tinytext" }.to_owned(),
        MYSQL_TYPE_MEDIUM_BLOB => if binary { "mediumblob" } else { "mediumtext" }.to_owned(),
        MYSQL_TYPE_LONG_BLOB => if binary { "longblob" } else { "longtext" }.to_owned(),
        MYSQL_TYPE_BLOB => match (column.column_length(), binary) {
            (..=255, true) => "tinyblob",
            (..=255, false) => "tinytext",
            (..=65_535, true) => "blob",
            (..=65_535, false) => "text",
            (..=16_777_215, true) => "mediumblob",
            (..=16_777_215, false) => "mediumtext",
            (_, true) => "longblob",
            (_, false) => "longtext",
        }
        .to_owned(),
        MYSQL_TYPE_NULL => "null".to_owned(),
        _ => "unknown".to_owned(),
    }
}

/// Shortest text that parses back to the same value.
fn float_text(value: f64) -> String {
    if value.is_nan() {
        "NaN".to_owned()
    } else if value.is_infinite() {
        if value > 0.0 { "Infinity" } else { "-Infinity" }.to_owned()
    } else {
        format!("{value:?}")
    }
}

fn float32_text(value: f32) -> String {
    if value.is_finite() {
        format!("{value:?}")
    } else {
        float_text(f64::from(value))
    }
}

/// Keeps at most `max` bytes without splitting a character. Invalid UTF-8 becomes U+FFFD.
fn preview(bytes: &[u8], max: usize) -> (String, bool) {
    let truncated = bytes.len() > max;
    let slice = &bytes[..bytes.len().min(max)];
    match std::str::from_utf8(slice) {
        Ok(text) => (text.to_owned(), truncated),
        Err(error) if truncated && error.error_len().is_none() => {
            let valid = &slice[..error.valid_up_to()];
            (String::from_utf8_lossy(valid).into_owned(), true)
        }
        Err(_) => (String::from_utf8_lossy(slice).into_owned(), truncated),
    }
}

/// Fraction digits for a time value: as many as the column declares, or as many as the value
/// needs when the server does not say (an expression).
fn fraction(micros: u32, decimals: u8) -> String {
    match decimals {
        1..=6 => {
            let text = format!("{micros:06}");
            format!(".{}", &text[..usize::from(decimals)])
        }
        _ if micros == 0 => String::new(),
        _ => format!(".{}", format!("{micros:06}").trim_end_matches('0')),
    }
}

fn int_cell(column: &Column, value: &Value) -> Cell {
    let flag = is_flag(column);
    match value {
        Value::Int(v) if flag && (*v == 0 || *v == 1) => Cell::Bool { v: *v == 1 },
        Value::UInt(v) if flag && *v <= 1 => Cell::Bool { v: *v == 1 },
        Value::Int(v) => Cell::int(*v),
        Value::UInt(v) => Cell::Int { v: v.to_string() },
        _ => Cell::Unsupported {
            type_name: type_name(column),
        },
    }
}

fn bit_cell(column: &Column, bytes: &[u8]) -> Cell {
    if bytes.len() > 8 {
        return Cell::Unsupported {
            type_name: type_name(column),
        };
    }
    let value = bytes
        .iter()
        .fold(0_u64, |acc, byte| (acc << 8) | u64::from(*byte));
    if column.column_length() == 1 {
        Cell::Bool { v: value == 1 }
    } else {
        Cell::Int {
            v: value.to_string(),
        }
    }
}

fn date_text(year: u16, month: u8, day: u8) -> String {
    format!("{year:04}-{month:02}-{day:02}")
}

/// Converts one value. `preview_bytes` caps text length.
#[must_use]
pub(crate) fn to_cell(column: &Column, value: &Value, preview_bytes: usize) -> Cell {
    use Mysql::{
        MYSQL_TYPE_BIT, MYSQL_TYPE_DATE, MYSQL_TYPE_DECIMAL, MYSQL_TYPE_JSON, MYSQL_TYPE_NEWDATE,
        MYSQL_TYPE_NEWDECIMAL, MYSQL_TYPE_TIMESTAMP, MYSQL_TYPE_TIMESTAMP2,
    };
    let unsupported = || Cell::Unsupported {
        type_name: type_name(column),
    };
    let kind = column.column_type();
    match value {
        Value::NULL => Cell::Null,
        Value::Int(_) | Value::UInt(_) => int_cell(column, value),
        Value::Float(v) => Cell::Float {
            v: float32_text(*v),
        },
        Value::Double(v) => Cell::Float { v: float_text(*v) },
        Value::Date(year, month, day, hour, minute, second, micros) => {
            if matches!(kind, MYSQL_TYPE_DATE | MYSQL_TYPE_NEWDATE) {
                return Cell::Date {
                    v: date_text(*year, *month, *day),
                };
            }
            let zero = *year == 0 && *month == 0 && *day == 0;
            let mut text = format!(
                "{}T{hour:02}:{minute:02}:{second:02}{}",
                date_text(*year, *month, *day),
                fraction(*micros, column.decimals())
            );
            // A TIMESTAMP is an instant, read in the session zone, which is UTC. A zero value is
            // no instant at all.
            let zoned = matches!(kind, MYSQL_TYPE_TIMESTAMP | MYSQL_TYPE_TIMESTAMP2) && !zero;
            if zoned {
                text.push('Z');
            }
            Cell::Timestamp { v: text, zoned }
        }
        Value::Time(negative, days, hours, minutes, seconds, micros) => {
            let total_hours = u64::from(*days) * 24 + u64::from(*hours);
            Cell::Time {
                v: format!(
                    "{}{total_hours:02}:{minutes:02}:{seconds:02}{}",
                    if *negative { "-" } else { "" },
                    fraction(*micros, column.decimals())
                ),
            }
        }
        Value::Bytes(bytes) => match kind {
            MYSQL_TYPE_BIT => bit_cell(column, bytes),
            MYSQL_TYPE_DECIMAL | MYSQL_TYPE_NEWDECIMAL => match std::str::from_utf8(bytes) {
                Ok(text) => Cell::Decimal { v: text.to_owned() },
                Err(_) => unsupported(),
            },
            MYSQL_TYPE_JSON => text_cell(bytes, preview_bytes, true),
            Mysql::MYSQL_TYPE_GEOMETRY | Mysql::MYSQL_TYPE_VECTOR => unsupported(),
            _ => match column_type(column) {
                ColumnType::Bytes => Cell::Bytes {
                    size: bytes.len() as u64,
                },
                ColumnType::Text => text_cell(bytes, preview_bytes, false),
                _ => unsupported(),
            },
        },
    }
}

fn text_cell(bytes: &[u8], preview_bytes: usize, json: bool) -> Cell {
    if json
        && bytes.len() <= preview_bytes
        && let Ok(text) = std::str::from_utf8(bytes)
    {
        return Cell::Json { v: text.to_owned() };
    }
    let (v, truncated) = preview(bytes, preview_bytes);
    Cell::Text {
        v,
        truncated,
        bytes: bytes.len() as u64,
    }
}

/// Converts a bound cell. Binary values carry no bytes in the contract and cannot be bound.
pub(crate) fn to_param(cell: &Cell) -> Result<Value, DriverError> {
    let invalid = |message: &str| DriverError::new(ErrorCode::InvalidRequest, message);
    Ok(match cell {
        Cell::Null => Value::NULL,
        Cell::Bool { v } => Value::Int(i64::from(*v)),
        Cell::Int { v } => {
            parse_int(v).ok_or_else(|| invalid("A whole-number value is out of range."))?
        }
        Cell::Decimal { v } => {
            // A whole number is sent as one, so the server compares it exactly.
            parse_int(v).unwrap_or_else(|| Value::Bytes(v.clone().into_bytes()))
        }
        Cell::Float { v } => {
            let parsed: f64 = v
                .parse()
                .map_err(|_| invalid("A decimal-number value is not a number."))?;
            if !parsed.is_finite() {
                return Err(invalid("A decimal-number value is not a number."));
            }
            Value::Double(parsed)
        }
        // The instant is sent as the time in UTC, which is the session's zone. An offset in the
        // text needs 8.0.19, and the server would read the text up to it before that.
        Cell::Timestamp { v, zoned: true } => {
            let instant = chrono::DateTime::parse_from_rfc3339(v)
                .map_err(|_| invalid("A timestamp value is not a date and time with a zone."))?;
            Value::Bytes(
                instant
                    .with_timezone(&chrono::Utc)
                    .format("%Y-%m-%d %H:%M:%S%.6f")
                    .to_string()
                    .into_bytes(),
            )
        }
        Cell::Text { v, .. }
        | Cell::Json { v }
        | Cell::Date { v }
        | Cell::Time { v }
        | Cell::Timestamp { v, .. }
        | Cell::Uuid { v } => Value::Bytes(v.clone().into_bytes()),
        Cell::Bytes { .. } | Cell::Unsupported { .. } => {
            return Err(invalid(
                "That kind of value cannot be bound to a placeholder.",
            ));
        }
    })
}

fn parse_int(text: &str) -> Option<Value> {
    if let Ok(v) = text.parse::<i64>() {
        Some(Value::Int(v))
    } else {
        text.parse::<u64>().ok().map(Value::UInt)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;

    fn column(kind: Mysql, flags: ColumnFlags, charset: u16, length: u32, decimals: u8) -> Column {
        mysql_async::Column::new(kind)
            .with_flags(flags)
            .with_character_set(charset)
            .with_column_length(length)
            .with_decimals(decimals)
    }

    fn plain(kind: Mysql) -> Column {
        column(kind, ColumnFlags::empty(), 255, 0, 0)
    }

    #[test]
    fn integers_keep_every_bit_and_flags_are_booleans_only_for_zero_and_one() {
        let big = column(
            Mysql::MYSQL_TYPE_LONGLONG,
            ColumnFlags::UNSIGNED_FLAG,
            63,
            20,
            0,
        );
        assert_eq!(
            to_cell(&big, &Value::UInt(u64::MAX), 100),
            Cell::Int {
                v: "18446744073709551615".to_owned()
            }
        );
        assert_eq!(type_name(&big), "bigint unsigned");
        let flag = column(Mysql::MYSQL_TYPE_TINY, ColumnFlags::empty(), 63, 1, 0);
        assert_eq!(column_type(&flag), ColumnType::Bool);
        assert_eq!(to_cell(&flag, &Value::Int(1), 100), Cell::Bool { v: true });
        assert_eq!(to_cell(&flag, &Value::Int(0), 100), Cell::Bool { v: false });
        assert_eq!(to_cell(&flag, &Value::Int(2), 100), Cell::int(2));
        assert_eq!(to_cell(&flag, &Value::Int(-1), 100), Cell::int(-1));
        // `COUNT(*) = 1` is a BIGINT whose width is also 1, so it stays an integer.
        let compare = column(Mysql::MYSQL_TYPE_LONGLONG, ColumnFlags::empty(), 63, 1, 0);
        assert_eq!(column_type(&compare), ColumnType::Int);
        assert_eq!(to_cell(&compare, &Value::Int(1), 100), Cell::int(1));
        let wide = column(Mysql::MYSQL_TYPE_TINY, ColumnFlags::empty(), 63, 4, 0);
        assert_eq!(to_cell(&wide, &Value::Int(1), 100), Cell::int(1));
    }

    #[test]
    fn bits_decimals_and_floats_do_not_lose_meaning() {
        let bit1 = column(Mysql::MYSQL_TYPE_BIT, ColumnFlags::empty(), 63, 1, 0);
        assert_eq!(
            to_cell(&bit1, &Value::Bytes(vec![1]), 100),
            Cell::Bool { v: true }
        );
        let bit64 = column(Mysql::MYSQL_TYPE_BIT, ColumnFlags::empty(), 63, 64, 0);
        assert_eq!(
            to_cell(&bit64, &Value::Bytes(vec![0xff; 8]), 100),
            Cell::Int {
                v: u64::MAX.to_string()
            }
        );
        let decimal = column(
            Mysql::MYSQL_TYPE_NEWDECIMAL,
            ColumnFlags::empty(),
            63,
            40,
            18,
        );
        assert_eq!(type_name(&decimal), "decimal(38,18)");
        assert_eq!(
            to_cell(
                &decimal,
                &Value::Bytes(b"-0.000000000000000001".to_vec()),
                100
            ),
            Cell::Decimal {
                v: "-0.000000000000000001".to_owned()
            }
        );
        let float = plain(Mysql::MYSQL_TYPE_FLOAT);
        assert_eq!(
            to_cell(&float, &Value::Float(0.1), 100),
            Cell::Float {
                v: "0.1".to_owned()
            }
        );
        let double = plain(Mysql::MYSQL_TYPE_DOUBLE);
        assert_eq!(
            to_cell(&double, &Value::Double(0.1 + 0.2), 100),
            Cell::Float {
                v: "0.30000000000000004".to_owned()
            }
        );
        assert_eq!(
            to_cell(&double, &Value::Double(1e21), 100),
            Cell::Float {
                v: "1e21".to_owned()
            }
        );
    }

    #[test]
    fn text_and_binary_follow_the_character_set_not_the_type() {
        let text = column(
            Mysql::MYSQL_TYPE_BLOB,
            ColumnFlags::BLOB_FLAG,
            255,
            262_140,
            0,
        );
        assert_eq!(column_type(&text), ColumnType::Text);
        assert_eq!(type_name(&text), "mediumtext");
        assert_eq!(
            to_cell(&text, &Value::Bytes("šč日本🙂".as_bytes().to_vec()), 1000),
            Cell::text("šč日本🙂")
        );
        let blob = column(
            Mysql::MYSQL_TYPE_BLOB,
            ColumnFlags::BLOB_FLAG,
            63,
            65_535,
            0,
        );
        assert_eq!(column_type(&blob), ColumnType::Bytes);
        assert_eq!(type_name(&blob), "blob");
        assert_eq!(
            to_cell(&blob, &Value::Bytes(vec![0; 9]), 1000),
            Cell::Bytes { size: 9 }
        );
        let binary = column(
            Mysql::MYSQL_TYPE_STRING,
            ColumnFlags::BINARY_FLAG,
            63,
            16,
            0,
        );
        assert_eq!(column_type(&binary), ColumnType::Bytes);
        let latin = column(Mysql::MYSQL_TYPE_VAR_STRING, ColumnFlags::empty(), 8, 40, 0);
        assert_eq!(column_type(&latin), ColumnType::Text);
        let en = column(Mysql::MYSQL_TYPE_STRING, ColumnFlags::ENUM_FLAG, 255, 20, 0);
        assert_eq!(
            to_cell(&en, &Value::Bytes(b"a".to_vec()), 10),
            Cell::text("a")
        );
    }

    #[test]
    fn long_text_is_cut_on_a_character_boundary_and_keeps_its_size() {
        let text = column(
            Mysql::MYSQL_TYPE_VAR_STRING,
            ColumnFlags::empty(),
            255,
            400,
            0,
        );
        let value = Value::Bytes("日本語".as_bytes().to_vec());
        assert_eq!(
            to_cell(&text, &value, 4),
            Cell::Text {
                v: "日".to_owned(),
                truncated: true,
                bytes: 9
            }
        );
        let json = column(Mysql::MYSQL_TYPE_JSON, ColumnFlags::BLOB_FLAG, 255, 0, 0);
        assert_eq!(
            to_cell(&json, &Value::Bytes(b"{\"a\": 1}".to_vec()), 100),
            Cell::Json {
                v: "{\"a\": 1}".to_owned()
            }
        );
        assert!(matches!(
            to_cell(&json, &Value::Bytes(b"{\"a\": 1}".to_vec()), 3),
            Cell::Text {
                truncated: true,
                bytes: 8,
                ..
            }
        ));
    }

    #[test]
    fn dates_times_and_instants_keep_their_meaning() {
        let date = plain(Mysql::MYSQL_TYPE_DATE);
        assert_eq!(
            to_cell(&date, &Value::Date(2026, 12, 22, 0, 0, 0, 0), 10),
            Cell::Date {
                v: "2026-12-22".to_owned()
            }
        );
        assert_eq!(
            to_cell(&date, &Value::Date(0, 0, 0, 0, 0, 0, 0), 10),
            Cell::Date {
                v: "0000-00-00".to_owned()
            }
        );
        assert_eq!(
            to_cell(&date, &Value::Date(2024, 0, 15, 0, 0, 0, 0), 10),
            Cell::Date {
                v: "2024-00-15".to_owned()
            }
        );
        let datetime = column(Mysql::MYSQL_TYPE_DATETIME, ColumnFlags::empty(), 63, 26, 6);
        assert_eq!(
            to_cell(&datetime, &Value::Date(2026, 12, 22, 9, 0, 5, 120_000), 10),
            Cell::Timestamp {
                v: "2026-12-22T09:00:05.120000".to_owned(),
                zoned: false
            }
        );
        let stamp = column(Mysql::MYSQL_TYPE_TIMESTAMP, ColumnFlags::empty(), 63, 19, 0);
        assert_eq!(
            to_cell(&stamp, &Value::Date(2026, 12, 22, 9, 0, 0, 0), 10),
            Cell::Timestamp {
                v: "2026-12-22T09:00:00Z".to_owned(),
                zoned: true
            }
        );
        assert_eq!(
            to_cell(&stamp, &Value::Date(0, 0, 0, 0, 0, 0, 0), 10),
            Cell::Timestamp {
                v: "0000-00-00T00:00:00".to_owned(),
                zoned: false
            }
        );
        let time = column(Mysql::MYSQL_TYPE_TIME, ColumnFlags::empty(), 63, 17, 3);
        assert_eq!(
            to_cell(&time, &Value::Time(true, 34, 22, 59, 59, 500_000), 10),
            Cell::Time {
                v: "-838:59:59.500".to_owned()
            }
        );
        assert_eq!(
            to_cell(&time, &Value::Time(false, 0, 1, 2, 3, 0), 10),
            Cell::Time {
                v: "01:02:03.000".to_owned()
            }
        );
        // An expression reports no precision, so the value decides.
        let unknown = column(Mysql::MYSQL_TYPE_TIME, ColumnFlags::empty(), 63, 17, 31);
        assert_eq!(
            to_cell(&unknown, &Value::Time(false, 0, 0, 0, 1, 250_000), 10),
            Cell::Time {
                v: "00:00:01.25".to_owned()
            }
        );
    }

    #[test]
    fn geometry_has_no_better_form_than_unsupported() {
        let geometry = column(Mysql::MYSQL_TYPE_GEOMETRY, ColumnFlags::BLOB_FLAG, 63, 0, 0);
        assert_eq!(
            to_cell(&geometry, &Value::Bytes(vec![0, 0, 0, 0, 1]), 10),
            Cell::Unsupported {
                type_name: "geometry".to_owned()
            }
        );
        assert_eq!(column_type(&geometry), ColumnType::Unknown);
        assert_eq!(to_cell(&geometry, &Value::NULL, 10), Cell::Null);
    }

    #[test]
    fn bound_values_keep_their_type() {
        assert_eq!(
            to_param(&Cell::Bool { v: true }).expect("bool"),
            Value::Int(1)
        );
        assert_eq!(
            to_param(&Cell::Int {
                v: "18446744073709551615".to_owned()
            })
            .expect("u64"),
            Value::UInt(u64::MAX)
        );
        assert!(
            to_param(&Cell::Int {
                v: "18446744073709551616".to_owned()
            })
            .is_err()
        );
        assert_eq!(
            to_param(&Cell::Decimal { v: "12".to_owned() }).expect("whole"),
            Value::Int(12)
        );
        assert_eq!(
            to_param(&Cell::Decimal {
                v: "1.50".to_owned()
            })
            .expect("decimal"),
            Value::Bytes(b"1.50".to_vec())
        );
        for (given, sent) in [
            ("2026-12-22T09:00:00Z", "2026-12-22 09:00:00.000000"),
            ("2026-12-22T11:00:00.25+02:00", "2026-12-22 09:00:00.250000"),
            (
                "2026-12-22T04:00:00.123456789-05:00",
                "2026-12-22 09:00:00.123456",
            ),
        ] {
            assert_eq!(
                to_param(&Cell::Timestamp {
                    v: given.to_owned(),
                    zoned: true
                })
                .expect("instant"),
                Value::Bytes(sent.as_bytes().to_vec()),
                "{given}"
            );
        }
        assert!(
            to_param(&Cell::Timestamp {
                v: "yesterday".to_owned(),
                zoned: true
            })
            .is_err()
        );
        assert!(
            to_param(&Cell::Float {
                v: "NaN".to_owned()
            })
            .is_err()
        );
        assert!(to_param(&Cell::Bytes { size: 1 }).is_err());
        assert_eq!(to_param(&Cell::Null).expect("null"), Value::NULL);
    }
}
