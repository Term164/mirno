//! Turns SQLite values into contract cells.
//!
//! SQLite stores whatever it is given, so the *declared* column type decides how a value is read:
//! dates, JSON, booleans, UUIDs and decimals are recognised only when the column says so, and only
//! when the stored value really has that shape. Otherwise the plain storage class wins.

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime};
use mirno_contracts::{Cell, ColumnType};
use rusqlite::types::ValueRef;

/// Maps a declared type such as `DECIMAL(38,18)` or `TIMESTAMP WITH TIME ZONE` to a column type.
#[must_use]
pub(crate) fn column_type(declared: Option<&str>) -> ColumnType {
    let Some(declared) = declared else {
        return ColumnType::Unknown;
    };
    let upper = declared.to_ascii_uppercase();
    let words: Vec<&str> = upper
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|w| !w.is_empty())
        .collect();
    let has = |names: &[&str]| words.iter().any(|w| names.contains(w));
    if has(&["BOOL", "BOOLEAN"]) {
        ColumnType::Bool
    } else if has(&["UUID", "GUID"]) {
        ColumnType::Uuid
    } else if has(&["JSON", "JSONB"]) {
        ColumnType::Json
    } else if has(&["DECIMAL", "NUMERIC", "DEC", "MONEY"]) {
        ColumnType::Decimal
    } else if has(&["TIMESTAMP", "TIMESTAMPTZ", "DATETIME"]) {
        ColumnType::Timestamp
    } else if has(&["DATE"]) {
        ColumnType::Date
    } else if has(&["TIME", "TIMETZ"]) {
        ColumnType::Time
    } else if upper.contains("INT") {
        ColumnType::Int
    } else if upper.contains("BLOB") {
        ColumnType::Bytes
    } else if upper.contains("REAL") || upper.contains("FLOA") || upper.contains("DOUB") {
        ColumnType::Float
    } else if upper.contains("CHAR") || upper.contains("CLOB") || upper.contains("TEXT") {
        ColumnType::Text
    } else {
        ColumnType::Unknown
    }
}

/// Shortest text that parses back to the same `f64`.
fn float_text(value: f64) -> String {
    if value.is_nan() {
        "NaN".to_owned()
    } else if value.is_infinite() {
        if value > 0.0 { "Infinity" } else { "-Infinity" }.to_owned()
    } else {
        format!("{value:?}")
    }
}

/// Keeps at most `max` bytes without splitting a character.
/// Returns the text and whether anything was cut.
fn preview(text: &str, max: usize) -> (String, bool) {
    if text.len() <= max {
        return (text.to_owned(), false);
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (text[..end].to_owned(), true)
}

fn is_decimal_text(text: &str) -> bool {
    let body = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (mantissa, exponent) = match body.split_once(['e', 'E']) {
        Some((m, e)) => (m, Some(e)),
        None => (body, None),
    };
    let (integer, fraction) = mantissa
        .split_once('.')
        .map_or((mantissa, None), |(i, f)| (i, Some(f)));
    let digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    let mantissa_ok = (!integer.is_empty() || fraction.is_some_and(|f| !f.is_empty()))
        && digits(integer)
        && fraction.is_none_or(digits);
    let exponent_ok = exponent.is_none_or(|e| {
        let e = e.strip_prefix(['+', '-']).unwrap_or(e);
        !e.is_empty() && digits(e)
    });
    mantissa_ok && exponent_ok
}

fn is_uuid_text(text: &str) -> bool {
    let hex = |s: &str| s.bytes().all(|b| b.is_ascii_hexdigit());
    match text.len() {
        36 => {
            let parts: Vec<&str> = text.split('-').collect();
            parts.len() == 5
                && parts
                    .iter()
                    .zip([8, 4, 4, 4, 12])
                    .all(|(p, n)| p.len() == n && hex(p))
        }
        32 => hex(text),
        _ => false,
    }
}

fn bool_text(text: &str) -> Option<bool> {
    match text.to_ascii_lowercase().as_str() {
        "true" | "t" | "yes" | "y" | "1" => Some(true),
        "false" | "f" | "no" | "n" | "0" => Some(false),
        _ => None,
    }
}

/// `Some(zoned)` when the text is a timestamp.
fn timestamp_zoned(text: &str) -> Option<bool> {
    if DateTime::parse_from_rfc3339(text).is_ok() {
        return Some(true);
    }
    let spaced = text.replacen(' ', "T", 1);
    if DateTime::parse_from_rfc3339(&spaced).is_ok() {
        return Some(true);
    }
    if DateTime::parse_from_str(&spaced, "%Y-%m-%dT%H:%M:%S%.f%#z").is_ok() {
        return Some(true);
    }
    for format in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M"] {
        if NaiveDateTime::parse_from_str(&spaced, format).is_ok() {
            return Some(false);
        }
    }
    None
}

fn blob_uuid(bytes: &[u8]) -> Option<String> {
    if bytes.len() != 16 {
        return None;
    }
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Some(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

/// Converts one stored value. `preview_bytes` caps text length.
#[must_use]
pub(crate) fn to_cell(value: ValueRef<'_>, declared: ColumnType, preview_bytes: usize) -> Cell {
    match value {
        ValueRef::Null => Cell::Null,
        ValueRef::Integer(v) => match declared {
            // Any other integer is shown as it is stored, not guessed to mean true.
            ColumnType::Bool if v == 0 || v == 1 => Cell::Bool { v: v == 1 },
            ColumnType::Decimal => Cell::Decimal { v: v.to_string() },
            _ => Cell::int(v),
        },
        ValueRef::Real(v) => match declared {
            ColumnType::Decimal if v.is_finite() => Cell::Decimal { v: format!("{v}") },
            _ => Cell::Float { v: float_text(v) },
        },
        ValueRef::Blob(bytes) => match declared {
            ColumnType::Uuid => blob_uuid(bytes).map_or(
                Cell::Bytes {
                    size: bytes.len() as u64,
                },
                |v| Cell::Uuid { v },
            ),
            _ => Cell::Bytes {
                size: bytes.len() as u64,
            },
        },
        ValueRef::Text(bytes) => text_cell(bytes, declared, preview_bytes),
    }
}

fn text_cell(bytes: &[u8], declared: ColumnType, preview_bytes: usize) -> Cell {
    // The contract has no way to mark damaged text, so text that is not UTF-8 is shown as the bytes
    // it is, with its size, never with replacement characters.
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Cell::Bytes {
            size: bytes.len() as u64,
        };
    };
    let plain = || {
        let (v, truncated) = preview(text, preview_bytes);
        Cell::Text {
            v,
            truncated,
            bytes: bytes.len() as u64,
        }
    };
    if bytes.len() > preview_bytes {
        return plain();
    }
    match declared {
        ColumnType::Decimal if is_decimal_text(text) => Cell::Decimal { v: text.to_owned() },
        ColumnType::Bool => bool_text(text).map_or_else(plain, |v| Cell::Bool { v }),
        ColumnType::Uuid if is_uuid_text(text) => Cell::Uuid { v: text.to_owned() },
        ColumnType::Json if serde_json::from_str::<serde_json::Value>(text).is_ok() => {
            Cell::Json { v: text.to_owned() }
        }
        ColumnType::Date if NaiveDate::parse_from_str(text, "%Y-%m-%d").is_ok() => {
            Cell::Date { v: text.to_owned() }
        }
        ColumnType::Time
            if ["%H:%M:%S%.f", "%H:%M"]
                .iter()
                .any(|f| NaiveTime::parse_from_str(text, f).is_ok()) =>
        {
            Cell::Time { v: text.to_owned() }
        }
        ColumnType::Timestamp => {
            timestamp_zoned(text).map_or_else(plain, |zoned| Cell::Timestamp {
                v: text.to_owned(),
                zoned,
            })
        }
        _ => plain(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declared_types() {
        let t = |s: &str| column_type(Some(s));
        assert_eq!(t("DECIMAL(38,18)"), ColumnType::Decimal);
        assert_eq!(t("DECIMAL TEXT(38,18)"), ColumnType::Decimal);
        assert_eq!(t("numeric"), ColumnType::Decimal);
        assert_eq!(t("TIMESTAMP WITH TIME ZONE"), ColumnType::Timestamp);
        assert_eq!(t("DATETIME"), ColumnType::Timestamp);
        assert_eq!(t("TIMESTAMPTZ"), ColumnType::Timestamp);
        assert_eq!(t("DATE"), ColumnType::Date);
        assert_eq!(t("TIME"), ColumnType::Time);
        assert_eq!(t("BOOLEAN"), ColumnType::Bool);
        assert_eq!(t("JSON"), ColumnType::Json);
        assert_eq!(t("UNSIGNED BIG INT"), ColumnType::Int);
        assert_eq!(t("VARCHAR(20)"), ColumnType::Text);
        assert_eq!(t("DOUBLE PRECISION"), ColumnType::Float);
        assert_eq!(t("BLOB"), ColumnType::Bytes);
        assert_eq!(column_type(None), ColumnType::Unknown);
        assert_eq!(t(""), ColumnType::Unknown);
    }

    #[test]
    fn floats_round_trip_and_name_specials() {
        assert_eq!(float_text(0.1), "0.1");
        assert_eq!(float_text(1.0), "1.0");
        assert_eq!(float_text(f64::INFINITY), "Infinity");
        assert_eq!(float_text(f64::NEG_INFINITY), "-Infinity");
        assert_eq!(float_text(f64::NAN), "NaN");
        let tricky = 0.1_f64 + 0.2_f64;
        assert_eq!(float_text(tricky).parse::<f64>().ok(), Some(tricky));
        assert_eq!(float_text(f64::MAX).parse::<f64>().ok(), Some(f64::MAX));
        assert_eq!(float_text(5e-324).parse::<f64>().ok(), Some(5e-324));
    }

    #[test]
    fn preview_cuts_on_a_character_boundary() {
        let text = "aé名🚀";
        for max in 0..=text.len() {
            let (cut, truncated) = preview(text, max);
            assert!(text.starts_with(&cut), "{max}: {cut}");
            assert_eq!(truncated, max < text.len());
            assert!(cut.len() <= max);
        }
    }

    #[test]
    fn text_that_is_not_utf8_is_shown_as_bytes_not_as_damaged_text() {
        for bytes in [&b"ab\xffcd"[..], b"ab\xe5\x90", b"\xc3"] {
            for preview_bytes in [0, 2, 100] {
                assert_eq!(
                    to_cell(ValueRef::Text(bytes), ColumnType::Text, preview_bytes),
                    Cell::Bytes {
                        size: bytes.len() as u64
                    },
                    "{bytes:?} with {preview_bytes}"
                );
            }
        }
        let long = [b"a".repeat(50).as_slice(), b"\xff"].concat();
        assert_eq!(
            to_cell(ValueRef::Text(&long), ColumnType::Text, 10),
            Cell::Bytes { size: 51 }
        );
    }

    #[test]
    fn a_boolean_column_shows_an_integer_that_is_not_zero_or_one() {
        let cell = |v: i64| to_cell(ValueRef::Integer(v), ColumnType::Bool, 100);
        assert_eq!(cell(0), Cell::Bool { v: false });
        assert_eq!(cell(1), Cell::Bool { v: true });
        assert_eq!(cell(2), Cell::int(2));
        assert_eq!(cell(-1), Cell::int(-1));
    }

    #[test]
    fn decimal_shapes() {
        for ok in [
            "0",
            "-1.5",
            "+2",
            ".5",
            "5.",
            "1e10",
            "1.5E-3",
            "12345678901234567890.123456789012345678",
        ] {
            assert!(is_decimal_text(ok), "{ok}");
        }
        for bad in ["", "-", ".", "abc", "1.2.3", "1e", "0x10", "1 2", "NaN"] {
            assert!(!is_decimal_text(bad), "{bad}");
        }
    }

    #[test]
    fn timestamps_report_whether_they_carry_an_offset() {
        assert_eq!(timestamp_zoned("2026-12-22T09:00:00Z"), Some(true));
        assert_eq!(timestamp_zoned("2026-12-22 09:00:00+01:00"), Some(true));
        assert_eq!(timestamp_zoned("2026-12-22 09:00:00"), Some(false));
        assert_eq!(timestamp_zoned("2026-12-22T09:00:00.250"), Some(false));
        assert_eq!(timestamp_zoned("yesterday"), None);
        assert_eq!(timestamp_zoned("2026-12-22"), None);
    }

    #[test]
    fn uuids() {
        assert!(is_uuid_text("123e4567-e89b-12d3-a456-426614174000"));
        assert!(is_uuid_text("123e4567e89b12d3a456426614174000"));
        assert!(!is_uuid_text("123e4567-e89b-12d3-a456-42661417400"));
        assert_eq!(
            blob_uuid(&[
                0x12, 0x3e, 0x45, 0x67, 0xe8, 0x9b, 0x12, 0xd3, 0xa4, 0x56, 0x42, 0x66, 0x14, 0x17,
                0x40, 0x00
            ])
            .as_deref(),
            Some("123e4567-e89b-12d3-a456-426614174000")
        );
    }
}
