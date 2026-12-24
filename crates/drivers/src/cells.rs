//! How the three engines show a value the same way: numbers, previews, text and UUIDs.
//!
//! A change to how a float or a long text is shown is made here, once.

use crate::limits::MAX_COLUMN_CHOICES;
use mirno_contracts::Cell;
use std::fmt::Write;

/// The values a column can be picked from, or none when there are too many to look through.
pub(crate) fn bounded_choices(values: Vec<String>) -> Vec<String> {
    if values.len() > MAX_COLUMN_CHOICES {
        Vec::new()
    } else {
        values
    }
}

/// Shortest text that parses back to the same `f64`.
pub(crate) fn float_text(value: f64) -> String {
    if value.is_nan() {
        "NaN".to_owned()
    } else if value.is_infinite() {
        if value > 0.0 { "Infinity" } else { "-Infinity" }.to_owned()
    } else {
        format!("{value:?}")
    }
}

/// Shortest text that parses back to the same `f32`. A single has its own shortest form, shorter
/// than the one of the double it widens to.
pub(crate) fn single_text(value: f32) -> String {
    if value.is_finite() {
        format!("{value:?}")
    } else {
        float_text(f64::from(value))
    }
}

/// Keeps at most `max` bytes without splitting a character, and says whether anything was cut.
/// Bytes that are not UTF-8 become U+FFFD.
pub(crate) fn preview(bytes: &[u8], max: usize) -> (String, bool) {
    let truncated = bytes.len() > max;
    let slice = &bytes[..bytes.len().min(max)];
    match std::str::from_utf8(slice) {
        Ok(text) => (text.to_owned(), truncated),
        Err(error) if truncated && error.error_len().is_none() => (
            String::from_utf8_lossy(&slice[..error.valid_up_to()]).into_owned(),
            true,
        ),
        Err(_) => (String::from_utf8_lossy(slice).into_owned(), truncated),
    }
}

/// What a person sees for text that is not valid UTF-8. The contract has no way to mark damaged
/// text, so each engine picks the one reading that suits where its text comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NotUtf8 {
    /// The bytes and their size, never replacement characters. SQLite keeps whatever bytes it was
    /// given, so text that is not UTF-8 is most often data of another kind, and the size says so.
    Bytes,
    /// The text with U+FFFD in place of each bad sequence. MySQL and PostgreSQL convert text to
    /// the connection's encoding, so what is left is text with a few bad characters.
    Replace,
}

/// A text value of `bytes`, cut to `max` bytes.
pub(crate) fn text_cell(bytes: &[u8], max: usize, rule: NotUtf8) -> Cell {
    if rule == NotUtf8::Bytes && std::str::from_utf8(bytes).is_err() {
        return Cell::Bytes {
            size: bytes.len() as u64,
        };
    }
    let (v, truncated) = preview(bytes, max);
    Cell::Text {
        v,
        truncated,
        bytes: bytes.len() as u64,
    }
}

/// The 16 bytes of a UUID as the usual hyphenated text, or `None` for any other length.
pub(crate) fn uuid_text(raw: &[u8]) -> Option<String> {
    if raw.len() != 16 {
        return None;
    }
    let mut out = String::with_capacity(36);
    for (index, byte) in raw.iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        let _ = write!(out, "{byte:02x}");
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_round_trip_and_name_the_special_values() {
        assert_eq!(float_text(0.1), "0.1");
        assert_eq!(float_text(1.0), "1.0");
        assert_eq!(float_text(f64::INFINITY), "Infinity");
        assert_eq!(float_text(f64::NEG_INFINITY), "-Infinity");
        assert_eq!(float_text(f64::NAN), "NaN");
        let tricky = 0.1 + 0.2;
        assert_eq!(float_text(tricky).parse::<f64>().ok(), Some(tricky));
        assert_eq!(float_text(f64::MAX).parse::<f64>().ok(), Some(f64::MAX));
        assert_eq!(float_text(5e-324).parse::<f64>().ok(), Some(5e-324));
    }

    #[test]
    fn a_single_keeps_its_own_short_form() {
        assert_eq!(single_text(0.1), "0.1");
        assert_eq!(single_text(f32::INFINITY), "Infinity");
        assert_eq!(single_text(f32::NAN), "NaN");
        assert_ne!(single_text(0.1), float_text(f64::from(0.1_f32)));
    }

    #[test]
    fn preview_cuts_on_a_character_boundary() {
        let text = "aé名🚀";
        for max in 0..=text.len() {
            let (cut, truncated) = preview(text.as_bytes(), max);
            assert!(text.starts_with(&cut), "{max}: {cut}");
            assert_eq!(truncated, max < text.len());
            assert!(cut.len() <= max);
        }
    }

    #[test]
    fn each_rule_shows_bad_text_its_own_way() {
        let bad = b"ab\xffcd";
        assert_eq!(text_cell(bad, 100, NotUtf8::Bytes), Cell::Bytes { size: 5 });
        assert_eq!(
            text_cell(bad, 100, NotUtf8::Replace),
            Cell::Text {
                v: "ab\u{fffd}cd".to_owned(),
                truncated: false,
                bytes: 5
            }
        );
        let good = "ab".as_bytes();
        assert_eq!(
            text_cell(good, 100, NotUtf8::Bytes),
            text_cell(good, 100, NotUtf8::Replace)
        );
    }

    #[test]
    fn uuids_are_hyphenated() {
        assert_eq!(
            uuid_text(&[
                0x12, 0x3e, 0x45, 0x67, 0xe8, 0x9b, 0x12, 0xd3, 0xa4, 0x56, 0x42, 0x66, 0x14, 0x17,
                0x40, 0x00
            ])
            .as_deref(),
            Some("123e4567-e89b-12d3-a456-426614174000")
        );
        assert_eq!(uuid_text(&[0; 15]), None);
    }
}
