//! PostgreSQL values to contract cells.
//!
//! The server sends every value in its binary format. Types the driver knows become typed cells.
//! Arrays, ranges, multiranges and composite values become text in PostgreSQL's own literal
//! syntax, which keeps every element and can be pasted back into a statement. A type the driver
//! cannot decode makes [`decode`] answer [`Decoded::ServerText`]; the caller then asks the server
//! to render that one value, and falls back to `Unsupported` when that is not possible.
//!
//! Nothing here panics on bad input: every length is checked, and a value that does not parse is
//! handed to the server rather than guessed at.

use super::limits;
use mirno_contracts::{Cell, ColumnType};
use std::fmt::Write as _;
use tokio_postgres::types::{Kind, Type};

/// The outcome of decoding one value.
#[derive(Debug, PartialEq)]
pub(super) enum Decoded {
    Cell(Cell),
    /// The driver cannot read this type or shape. The server should render it as text.
    ServerText,
}

/// Memory held by the text buffers of one rendering, counted so a test can bound it.
#[derive(Debug, Default)]
pub(super) struct Meter {
    current: std::cell::Cell<usize>,
    peak: std::cell::Cell<usize>,
}

impl Meter {
    fn add(&self, bytes: usize) {
        let now = self.current.get() + bytes;
        self.current.set(now);
        self.peak.set(self.peak.get().max(now));
    }

    fn sub(&self, bytes: usize) {
        self.current.set(self.current.get().saturating_sub(bytes));
    }

    #[cfg(test)]
    fn peak(&self) -> usize {
        self.peak.get()
    }
}

/// Counts a temporary string against the meter while it lives.
struct Held(std::rc::Rc<Meter>, usize);

impl Held {
    fn new(meter: &std::rc::Rc<Meter>, bytes: usize) -> Self {
        meter.add(bytes);
        Self(std::rc::Rc::clone(meter), bytes)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.0.sub(self.1);
    }
}

/// Which characters a piece of text holds, for deciding whether a container must quote it.
#[derive(Debug, Default, Clone, Copy)]
struct Seen {
    space: bool,
    brace: bool,
    comma: bool,
    quote: bool,
    backslash: bool,
    paren: bool,
    bracket: bool,
}

impl Seen {
    fn note(&mut self, piece: &str) {
        for c in piece.chars() {
            match c {
                '{' | '}' => self.brace = true,
                ',' => self.comma = true,
                '"' => self.quote = true,
                '\\' => self.backslash = true,
                '(' | ')' => self.paren = true,
                '[' | ']' => self.bracket = true,
                c if c.is_whitespace() => self.space = true,
                _ => {}
            }
        }
    }

    fn merge(&mut self, other: Self) {
        self.space |= other.space;
        self.brace |= other.brace;
        self.comma |= other.comma;
        self.quote |= other.quote;
        self.backslash |= other.backslash;
        self.paren |= other.paren;
        self.bracket |= other.bracket;
    }
}

/// How a container writes an element that needs quotes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    /// Arrays: a quote or backslash gets a backslash in front.
    Array,
    /// Records and ranges: a quote or backslash is written twice.
    Record,
    Range,
}

/// Collects text but keeps only a prefix, while counting everything written. A rendering never
/// holds more than the prefix: a nested value is rendered into a child with the room that is left,
/// and what does not fit is counted and dropped, so escaping at every level cannot multiply memory.
pub(super) struct Out {
    text: String,
    total: usize,
    limit: usize,
    seen: Seen,
    head: [u8; 4],
    quotes: usize,
    backslashes: usize,
    meter: std::rc::Rc<Meter>,
}

impl Out {
    fn with_meter(limit: usize, meter: std::rc::Rc<Meter>) -> Self {
        Self {
            text: String::new(),
            total: 0,
            limit,
            seen: Seen::default(),
            head: [0; 4],
            quotes: 0,
            backslashes: 0,
            meter,
        }
    }

    /// A buffer for one nested value, with no more room than this one has left.
    fn child(&self) -> Self {
        Self::with_meter(
            self.limit.saturating_sub(self.text.len()),
            std::rc::Rc::clone(&self.meter),
        )
    }

    fn push(&mut self, piece: &str) {
        self.seen.note(piece);
        for byte in piece.bytes() {
            match byte {
                b'"' => self.quotes += 1,
                b'\\' => self.backslashes += 1,
                _ => {}
            }
        }
        self.store(piece);
    }

    /// Stores what fits and counts the rest, without looking at what the text holds.
    fn store(&mut self, piece: &str) {
        for (offset, byte) in piece.bytes().take(4).enumerate() {
            if self.total + offset < 4 {
                self.head[self.total + offset] = byte;
            }
        }
        self.total += piece.len();
        let room = self.limit.saturating_sub(self.text.len());
        if room == 0 {
            return;
        }
        let mut cut = piece.len().min(room);
        while !piece.is_char_boundary(cut) {
            cut -= 1;
        }
        self.text.push_str(&piece[..cut]);
        self.meter.add(cut);
    }

    fn push_char(&mut self, c: char) {
        let mut buffer = [0_u8; 4];
        self.push(c.encode_utf8(&mut buffer));
    }

    fn is_null_word(&self) -> bool {
        self.total == 4 && self.head.eq_ignore_ascii_case(b"null")
    }

    fn needs_quotes(&self, style: Style) -> bool {
        let seen = &self.seen;
        self.total == 0
            || seen.space
            || seen.comma
            || seen.quote
            || seen.backslash
            || match style {
                Style::Array => seen.brace || self.is_null_word(),
                Style::Record => seen.paren,
                Style::Range => seen.paren || seen.bracket,
            }
    }

    /// Writes a nested value, quoted when `style` says it must be. The value is escaped as it is
    /// copied, and only as much of it as fits is kept. Its size and what it holds are still counted
    /// in full, so the size reported at the end is the size of the whole rendering.
    fn push_nested(&mut self, inner: &Self, style: Style) {
        if !inner.needs_quotes(style) {
            self.seen.merge(inner.seen);
            self.quotes += inner.quotes;
            self.backslashes += inner.backslashes;
            self.store_flagged(&inner.text, inner.total - inner.text.len());
            return;
        }
        let escape = |c: char, into: &mut String| match (c, style) {
            ('"', Style::Array) => into.push_str("\\\""),
            ('"', _) => into.push_str("\"\""),
            ('\\', _) => into.push_str("\\\\"),
            (c, _) => into.push(c),
        };
        self.push_char('"');
        let mut prefix_quotes = 0;
        let mut prefix_backslashes = 0;
        let mut piece = String::new();
        for c in inner.text.chars() {
            piece.clear();
            escape(c, &mut piece);
            match c {
                '"' => prefix_quotes += 1,
                '\\' => prefix_backslashes += 1,
                _ => {}
            }
            self.push(&piece);
        }
        // What the child did not keep, as it reads once escaped.
        let rest = inner.total - inner.text.len();
        let rest_quotes = inner.quotes - prefix_quotes;
        let rest_backslashes = inner.backslashes - prefix_backslashes;
        let (more_quotes, more_backslashes) = match style {
            Style::Array => (rest_quotes, rest_backslashes * 2 + rest_quotes),
            _ => (rest_quotes * 2, rest_backslashes * 2),
        };
        self.seen.merge(inner.seen);
        self.quotes += more_quotes;
        self.backslashes += more_backslashes;
        self.store_flagged("", rest + rest_quotes + rest_backslashes);
        self.push_char('"');
    }

    /// Stores `kept`, and counts `dropped` more bytes that were not kept.
    fn store_flagged(&mut self, kept: &str, dropped: usize) {
        self.store(kept);
        self.total += dropped;
    }

    fn into_cell(mut self) -> Cell {
        let kept = std::mem::take(&mut self.text);
        self.meter.sub(kept.len());
        Cell::Text {
            truncated: self.total > kept.len(),
            bytes: self.total as u64,
            v: kept,
        }
    }
}

impl Drop for Out {
    fn drop(&mut self) {
        self.meter.sub(self.text.len());
    }
}

/// Keeps at most `max` bytes without splitting a character. Invalid UTF-8 becomes U+FFFD.
fn preview(bytes: &[u8], max: usize) -> (String, bool) {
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

fn text_cell(bytes: &[u8], max: usize) -> Cell {
    let (v, truncated) = preview(bytes, max);
    Cell::Text {
        v,
        truncated,
        bytes: bytes.len() as u64,
    }
}

/// The type a value is stored as: a domain is its base type.
fn base(ty: &Type) -> &Type {
    let mut current = ty;
    while let Kind::Domain(inner) = current.kind() {
        current = inner;
    }
    current
}

/// Name for people. Builtin types get their SQL names, so a result column and the catalog agree.
pub(super) fn type_name(ty: &Type) -> String {
    if let Kind::Array(element) = ty.kind() {
        return format!("{}[]", type_name(element));
    }
    let name = match *ty {
        Type::BOOL => "boolean",
        Type::INT2 => "smallint",
        Type::INT4 => "integer",
        Type::INT8 => "bigint",
        Type::FLOAT4 => "real",
        Type::FLOAT8 => "double precision",
        Type::BPCHAR => "character",
        Type::VARCHAR => "character varying",
        Type::TIMESTAMP => "timestamp without time zone",
        Type::TIMESTAMPTZ => "timestamp with time zone",
        Type::TIME => "time without time zone",
        Type::TIMETZ => "time with time zone",
        Type::BIT => "bit",
        Type::VARBIT => "bit varying",
        _ => {
            return match ty.schema() {
                "pg_catalog" | "public" | "" => ty.name().to_owned(),
                schema => format!("{schema}.{}", ty.name()),
            };
        }
    };
    name.to_owned()
}

/// How a column is presented, decided from its type alone.
pub(super) fn column_type(ty: &Type) -> ColumnType {
    let ty = base(ty);
    match ty.kind() {
        Kind::Simple => match *ty {
            Type::BOOL => ColumnType::Bool,
            Type::INT2
            | Type::INT4
            | Type::INT8
            | Type::OID
            | Type::XID
            | Type::CID
            | Type::XID8 => ColumnType::Int,
            Type::NUMERIC => ColumnType::Decimal,
            Type::FLOAT4 | Type::FLOAT8 => ColumnType::Float,
            Type::JSON | Type::JSONB => ColumnType::Json,
            Type::DATE => ColumnType::Date,
            Type::TIME | Type::TIMETZ => ColumnType::Time,
            Type::TIMESTAMP | Type::TIMESTAMPTZ => ColumnType::Timestamp,
            Type::UUID => ColumnType::Uuid,
            Type::BYTEA => ColumnType::Bytes,
            _ => ColumnType::Text,
        },
        Kind::Pseudo if *ty == Type::RECORD => ColumnType::Text,
        Kind::Pseudo => ColumnType::Unknown,
        _ => ColumnType::Text,
    }
}

/// Types the server has no binary output for, so a statement returning them cannot be read.
pub(super) fn has_no_binary_form(ty: &Type) -> bool {
    match base(ty).kind() {
        Kind::Array(element) => has_no_binary_form(element),
        _ => base(ty).name() == "aclitem",
    }
}

/// True when every value of the type is short, so a first fetch can be large.
pub(super) fn is_bounded(ty: &Type) -> bool {
    let ty = base(ty);
    match ty.kind() {
        Kind::Enum(_) => true,
        Kind::Simple => matches!(
            *ty,
            Type::BOOL
                | Type::INT2
                | Type::INT4
                | Type::INT8
                | Type::OID
                | Type::XID
                | Type::CID
                | Type::XID8
                | Type::FLOAT4
                | Type::FLOAT8
                | Type::DATE
                | Type::TIME
                | Type::TIMETZ
                | Type::TIMESTAMP
                | Type::TIMESTAMPTZ
                | Type::INTERVAL
                | Type::UUID
                | Type::INET
                | Type::CIDR
                | Type::MACADDR
                | Type::MACADDR8
                | Type::PG_LSN
                | Type::TID
                | Type::CHAR
                | Type::NAME
        ),
        _ => false,
    }
}

pub(super) fn decode(ty: &Type, raw: Option<&[u8]>, preview_bytes: usize) -> Decoded {
    decode_metered(ty, raw, preview_bytes, &std::rc::Rc::default())
}

/// [`decode`], counting the memory its text buffers hold in `meter`.
fn decode_metered(
    ty: &Type,
    raw: Option<&[u8]>,
    preview_bytes: usize,
    meter: &std::rc::Rc<Meter>,
) -> Decoded {
    let Some(raw) = raw else {
        return Decoded::Cell(Cell::Null);
    };
    let ty = base(ty);
    match ty.kind() {
        Kind::Simple => scalar(ty, raw, preview_bytes),
        Kind::Enum(_) => Decoded::Cell(text_cell(raw, preview_bytes)),
        Kind::Array(_) | Kind::Range(_) | Kind::Multirange(_) | Kind::Composite(_) => {
            let mut out = Out::with_meter(preview_bytes, std::rc::Rc::clone(meter));
            match render(ty, raw, &mut out, 0) {
                Some(()) => Decoded::Cell(out.into_cell()),
                None => Decoded::ServerText,
            }
        }
        Kind::Pseudo if *ty == Type::RECORD => {
            let mut out = Out::with_meter(preview_bytes, std::rc::Rc::clone(meter));
            match render_record(None, raw, &mut out, 0) {
                Some(()) => Decoded::Cell(out.into_cell()),
                None => Decoded::ServerText,
            }
        }
        _ => Decoded::ServerText,
    }
}

/// A value the server rendered as text.
pub(super) fn server_text_cell(text: &str, preview_bytes: usize) -> Cell {
    text_cell(text.as_bytes(), preview_bytes)
}

fn json_cell(bytes: &[u8], preview_bytes: usize) -> Cell {
    match std::str::from_utf8(bytes) {
        Ok(text) if bytes.len() <= preview_bytes => Cell::Json { v: text.to_owned() },
        _ => text_cell(bytes, preview_bytes),
    }
}

fn scalar(ty: &Type, raw: &[u8], preview_bytes: usize) -> Decoded {
    let cell = match *ty {
        Type::BOOL => match raw {
            [b] => Cell::Bool { v: *b != 0 },
            _ => return Decoded::ServerText,
        },
        Type::BYTEA => Cell::Bytes {
            size: raw.len() as u64,
        },
        Type::TEXT | Type::VARCHAR | Type::BPCHAR | Type::NAME | Type::UNKNOWN | Type::XML => {
            text_cell(raw, preview_bytes)
        }
        Type::JSON => json_cell(raw, preview_bytes),
        Type::JSONB => match raw.split_first() {
            Some((1, body)) => json_cell(body, preview_bytes),
            _ => return Decoded::ServerText,
        },
        Type::UUID => match uuid_text(raw) {
            Some(v) => Cell::Uuid { v },
            None => return Decoded::ServerText,
        },
        Type::FLOAT4 => match <[u8; 4]>::try_from(raw) {
            Ok(b) => Cell::Float {
                v: float_text(
                    f64::from(f32::from_be_bytes(b)),
                    Some(f32::from_be_bytes(b)),
                ),
            },
            Err(_) => return Decoded::ServerText,
        },
        Type::FLOAT8 => match <[u8; 8]>::try_from(raw) {
            Ok(b) => Cell::Float {
                v: float_text(f64::from_be_bytes(b), None),
            },
            Err(_) => return Decoded::ServerText,
        },
        Type::NUMERIC => match numeric(raw) {
            Some(v) => Cell::Decimal { v },
            None => return Decoded::ServerText,
        },
        Type::DATE => match date(raw) {
            Some(v) => Cell::Date { v },
            None => return Decoded::ServerText,
        },
        Type::TIME => match time(raw) {
            Some(v) => Cell::Time { v },
            None => return Decoded::ServerText,
        },
        Type::TIMETZ => match timetz(raw) {
            Some(v) => Cell::Time { v },
            None => return Decoded::ServerText,
        },
        Type::TIMESTAMP => match timestamp(raw, false) {
            Some(v) => Cell::Timestamp { v, zoned: false },
            None => return Decoded::ServerText,
        },
        Type::TIMESTAMPTZ => match timestamp(raw, true) {
            Some(v) => Cell::Timestamp { v, zoned: true },
            None => return Decoded::ServerText,
        },
        Type::INT2 | Type::INT4 | Type::INT8 | Type::OID | Type::XID | Type::CID | Type::XID8 => {
            match integer(ty, raw) {
                Some(v) => Cell::Int { v },
                None => return Decoded::ServerText,
            }
        }
        _ => match small_text(ty, raw) {
            Some(text) => text_cell(text.as_bytes(), preview_bytes),
            None => return Decoded::ServerText,
        },
    };
    Decoded::Cell(cell)
}

fn integer(ty: &Type, raw: &[u8]) -> Option<String> {
    Some(match *ty {
        Type::INT2 => i16::from_be_bytes(raw.try_into().ok()?).to_string(),
        Type::INT4 => i32::from_be_bytes(raw.try_into().ok()?).to_string(),
        Type::INT8 => i64::from_be_bytes(raw.try_into().ok()?).to_string(),
        Type::XID8 => u64::from_be_bytes(raw.try_into().ok()?).to_string(),
        _ => u32::from_be_bytes(raw.try_into().ok()?).to_string(),
    })
}

fn uuid_text(raw: &[u8]) -> Option<String> {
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

/// Shortest text that parses back to the same number. `single` carries a `real`, which has its
/// own shortest form.
fn float_text(value: f64, single: Option<f32>) -> String {
    if value.is_nan() {
        "NaN".to_owned()
    } else if value.is_infinite() {
        if value > 0.0 { "Infinity" } else { "-Infinity" }.to_owned()
    } else if let Some(single) = single {
        format!("{single:?}")
    } else {
        format!("{value:?}")
    }
}

fn be_i16(raw: &[u8], at: usize) -> Option<i16> {
    Some(i16::from_be_bytes(raw.get(at..at + 2)?.try_into().ok()?))
}

fn be_i32(raw: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_be_bytes(raw.get(at..at + 4)?.try_into().ok()?))
}

fn be_i64(raw: &[u8], at: usize) -> Option<i64> {
    Some(i64::from_be_bytes(raw.get(at..at + 8)?.try_into().ok()?))
}

/// Exact decimal text of a `numeric`, including `NaN` and the infinities.
fn numeric(raw: &[u8]) -> Option<String> {
    let ndigits = usize::from(u16::from_be_bytes(raw.get(0..2)?.try_into().ok()?));
    let weight = i32::from(be_i16(raw, 2)?);
    let sign = u16::from_be_bytes(raw.get(4..6)?.try_into().ok()?);
    let dscale = usize::from(u16::from_be_bytes(raw.get(6..8)?.try_into().ok()?));
    match sign {
        0xC000 => return Some("NaN".to_owned()),
        0xD000 => return Some("Infinity".to_owned()),
        0xF000 => return Some("-Infinity".to_owned()),
        0x0000 | 0x4000 => {}
        _ => return None,
    }
    if raw.len() != 8 + ndigits * 2 || dscale > 16_383 {
        return None;
    }
    let digits: Vec<u16> = raw[8..]
        .chunks_exact(2)
        .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
        .collect();
    if digits.iter().any(|d| *d > 9_999) {
        return None;
    }
    let group = |index: i32| -> u16 {
        usize::try_from(index)
            .ok()
            .and_then(|i| digits.get(i))
            .copied()
            .unwrap_or(0)
    };
    let mut out = String::new();
    if sign == 0x4000 && ndigits > 0 {
        out.push('-');
    }
    if weight < 0 {
        out.push('0');
    } else {
        for index in 0..=weight {
            if index == 0 {
                let _ = write!(out, "{}", group(index));
            } else {
                let _ = write!(out, "{:04}", group(index));
            }
        }
    }
    if dscale > 0 {
        out.push('.');
        let mut written = 0;
        let mut index = weight + 1;
        while written < dscale {
            let text = format!("{:04}", group(index));
            let take = (dscale - written).min(4);
            out.push_str(&text[..take]);
            written += take;
            index += 1;
        }
    }
    Some(out)
}

const MICROS_PER_DAY: i64 = 86_400_000_000;
/// Julian day of 2000-01-01, the day PostgreSQL counts from.
const POSTGRES_EPOCH_JDATE: i64 = 2_451_545;

/// Julian day number of 1970-01-01.
const UNIX_EPOCH_JDATE: i64 = 2_440_588;

/// Proleptic Gregorian date of a Julian day number, with astronomical year numbering (year 0 is 1
/// BC). Works far outside the range of common date libraries.
fn j2date(jd: i64) -> Option<(i64, i64, i64)> {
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

fn fraction(out: &mut String, micros: i64) {
    if micros != 0 {
        let text = format!("{micros:06}");
        out.push('.');
        out.push_str(text.trim_end_matches('0'));
    }
}

fn clock(micros: i64) -> String {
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

fn date(raw: &[u8]) -> Option<String> {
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

fn time(raw: &[u8]) -> Option<String> {
    let micros = i64::from_be_bytes(raw.try_into().ok()?);
    (0..=MICROS_PER_DAY)
        .contains(&micros)
        .then(|| clock(micros))
}

fn timetz(raw: &[u8]) -> Option<String> {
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
fn timestamp(raw: &[u8], zoned: bool) -> Option<String> {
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
fn interval(raw: &[u8]) -> Option<String> {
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

fn inet(raw: &[u8], cidr_type: bool) -> Option<String> {
    let (&family, rest) = raw.split_first()?;
    let (&bits, rest) = rest.split_first()?;
    let (&is_cidr, rest) = rest.split_first()?;
    let (&count, address) = rest.split_first()?;
    if usize::from(count) != address.len() {
        return None;
    }
    let (text, max) = match (family, address.len()) {
        (2, 4) => (
            std::net::Ipv4Addr::new(address[0], address[1], address[2], address[3]).to_string(),
            32,
        ),
        (3, 16) => (
            std::net::Ipv6Addr::from(<[u8; 16]>::try_from(address).ok()?).to_string(),
            128,
        ),
        _ => return None,
    };
    if bits > max {
        return None;
    }
    Some(if cidr_type || is_cidr != 0 || bits != max {
        format!("{text}/{bits}")
    } else {
        text
    })
}

fn macaddr(raw: &[u8], size: usize) -> Option<String> {
    (raw.len() == size).then(|| {
        raw.iter()
            .map(|b| format!("{b:02x}"))
            .collect::<Vec<_>>()
            .join(":")
    })
}

fn bit_string(raw: &[u8]) -> Option<String> {
    let bits = usize::try_from(be_i32(raw, 0)?).ok()?;
    let data = raw.get(4..)?;
    if data.len() != bits.div_ceil(8) {
        return None;
    }
    Some(
        (0..bits)
            .map(|i| {
                if data[i / 8] >> (7 - i % 8) & 1 == 1 {
                    '1'
                } else {
                    '0'
                }
            })
            .collect(),
    )
}

/// Types whose text is short and simple.
fn small_text(ty: &Type, raw: &[u8]) -> Option<String> {
    Some(match *ty {
        Type::CHAR => match raw {
            [b] if b.is_ascii() => char::from(*b).to_string(),
            [b] => format!("\\{b:03o}"),
            _ => return None,
        },
        Type::TID => {
            if raw.len() != 6 {
                return None;
            }
            let block = u32::from_be_bytes(raw[0..4].try_into().ok()?);
            let offset = u16::from_be_bytes(raw[4..6].try_into().ok()?);
            format!("({block},{offset})")
        }
        Type::PG_LSN => {
            let value = u64::from_be_bytes(raw.try_into().ok()?);
            format!("{:X}/{:X}", value >> 32, value & 0xFFFF_FFFF)
        }
        Type::INTERVAL => interval(raw)?,
        Type::INET => inet(raw, false)?,
        Type::CIDR => inet(raw, true)?,
        Type::MACADDR => macaddr(raw, 6)?,
        Type::MACADDR8 => macaddr(raw, 8)?,
        Type::BIT | Type::VARBIT => bit_string(raw)?,
        Type::JSONPATH => match raw.split_first() {
            Some((1, body)) => String::from_utf8_lossy(body).into_owned(),
            _ => return None,
        },
        _ if ty.name() == "citext" => String::from_utf8_lossy(raw).into_owned(),
        _ => return None,
    })
}

/// Text of a value that is not a container.
fn leaf_text(ty: &Type, raw: &[u8]) -> Option<String> {
    match ty.kind() {
        Kind::Simple => match *ty {
            Type::BOOL => match raw {
                [b] => Some(if *b != 0 { "t" } else { "f" }.to_owned()),
                _ => None,
            },
            Type::BYTEA => {
                let mut out = String::with_capacity(raw.len() * 2 + 2);
                out.push_str("\\x");
                for byte in raw {
                    let _ = write!(out, "{byte:02x}");
                }
                Some(out)
            }
            Type::TEXT | Type::VARCHAR | Type::BPCHAR | Type::NAME | Type::UNKNOWN | Type::XML => {
                Some(String::from_utf8_lossy(raw).into_owned())
            }
            Type::JSON => Some(String::from_utf8_lossy(raw).into_owned()),
            Type::JSONB => match raw.split_first() {
                Some((1, body)) => Some(String::from_utf8_lossy(body).into_owned()),
                _ => None,
            },
            Type::UUID => uuid_text(raw),
            Type::FLOAT4 => {
                let single = f32::from_be_bytes(raw.try_into().ok()?);
                Some(float_text(f64::from(single), Some(single)))
            }
            Type::FLOAT8 => Some(float_text(f64::from_be_bytes(raw.try_into().ok()?), None)),
            Type::NUMERIC => numeric(raw),
            Type::DATE => date(raw),
            Type::TIME => time(raw),
            Type::TIMETZ => timetz(raw),
            Type::TIMESTAMP => timestamp(raw, false),
            Type::TIMESTAMPTZ => timestamp(raw, true),
            Type::INT2
            | Type::INT4
            | Type::INT8
            | Type::OID
            | Type::XID
            | Type::CID
            | Type::XID8 => integer(ty, raw),
            _ => small_text(ty, raw),
        },
        Kind::Enum(_) => Some(String::from_utf8_lossy(raw).into_owned()),
        _ => None,
    }
}

/// Writes one value inside a container into `out`, quoted the way `style` says.
fn write_element(ty: &Type, raw: &[u8], out: &mut Out, style: Style, depth: usize) -> Option<()> {
    let ty = base(ty);
    let mut inner = out.child();
    match ty.kind() {
        Kind::Simple | Kind::Enum(_) => {
            let text = leaf_text(ty, raw)?;
            let _held = Held::new(&out.meter, text.len());
            inner.push(&text);
            out.push_nested(&inner, style);
            return Some(());
        }
        Kind::Pseudo if *ty == Type::RECORD => render_record(None, raw, &mut inner, depth + 1)?,
        _ => render(ty, raw, &mut inner, depth + 1)?,
    }
    out.push_nested(&inner, style);
    Some(())
}

/// Renders an array, range, multirange or composite value as a PostgreSQL literal.
fn render(ty: &Type, raw: &[u8], out: &mut Out, depth: usize) -> Option<()> {
    if depth > limits::MAX_NESTING {
        return None;
    }
    match ty.kind() {
        Kind::Array(element) => render_array(element, raw, out, depth),
        Kind::Range(subtype) => render_range(subtype, raw, out, depth),
        Kind::Multirange(range) => {
            // The library names the range's subtype here; accept the range type as well.
            let subtype = match range.kind() {
                Kind::Range(subtype) => subtype,
                _ => range,
            };
            let count = usize::try_from(be_i32(raw, 0)?).ok()?;
            let mut at = 4;
            out.push_char('{');
            for index in 0..count {
                let length = usize::try_from(be_i32(raw, at)?).ok()?;
                let body = raw.get(at + 4..at + 4 + length)?;
                if index > 0 {
                    out.push_char(',');
                }
                render_range(subtype, body, out, depth)?;
                at += 4 + length;
            }
            out.push_char('}');
            (at == raw.len()).then_some(())
        }
        Kind::Composite(fields) => {
            let types: Vec<&Type> = fields
                .iter()
                .map(tokio_postgres::types::Field::type_)
                .collect();
            render_record(Some(&types), raw, out, depth)
        }
        _ => None,
    }
}

fn render_array(element: &Type, raw: &[u8], out: &mut Out, depth: usize) -> Option<()> {
    let ndim = usize::try_from(be_i32(raw, 0)?).ok()?;
    let elem_oid = be_i32(raw, 8)? as u32;
    if ndim > 6 || elem_oid != element.oid() {
        return None;
    }
    if ndim == 0 {
        out.push("{}");
        return (raw.len() == 12).then_some(());
    }
    let mut dims = Vec::with_capacity(ndim);
    let mut at = 12;
    let mut count: usize = 1;
    for _ in 0..ndim {
        let length = usize::try_from(be_i32(raw, at)?).ok()?;
        let lower = be_i32(raw, at + 4)?;
        dims.push((length, lower));
        count = count.checked_mul(length)?;
        at += 8;
    }
    // Every element carries at least its four length bytes.
    if count > raw.len().saturating_sub(at) / 4 {
        return None;
    }
    if dims.iter().any(|(_, lower)| *lower != 1) {
        for (length, lower) in &dims {
            let upper = i64::from(*lower) + i64::try_from(*length).ok()? - 1;
            out.push(&format!("[{lower}:{upper}]"));
        }
        out.push_char('=');
    }
    let mut cursor = at;
    write_level(element, raw, &dims, 0, &mut cursor, out, depth)?;
    (cursor == raw.len()).then_some(())
}

fn write_level(
    element: &Type,
    raw: &[u8],
    dims: &[(usize, i32)],
    level: usize,
    cursor: &mut usize,
    out: &mut Out,
    depth: usize,
) -> Option<()> {
    out.push_char('{');
    for index in 0..dims[level].0 {
        if index > 0 {
            out.push_char(',');
        }
        if level + 1 < dims.len() {
            write_level(element, raw, dims, level + 1, cursor, out, depth)?;
            continue;
        }
        let length = be_i32(raw, *cursor)?;
        *cursor += 4;
        if length < 0 {
            out.push("NULL");
            continue;
        }
        let length = usize::try_from(length).ok()?;
        let body = raw.get(*cursor..*cursor + length)?;
        *cursor += length;
        write_element(element, body, out, Style::Array, depth)?;
    }
    out.push_char('}');
    Some(())
}

fn render_range(subtype: &Type, raw: &[u8], out: &mut Out, depth: usize) -> Option<()> {
    let flags = *raw.first()?;
    if flags & 0x01 != 0 {
        out.push("empty");
        return (raw.len() == 1).then_some(());
    }
    let mut at = 1;
    let mut bound = |present: bool| -> Option<Option<&[u8]>> {
        if !present {
            return Some(None);
        }
        let length = usize::try_from(be_i32(raw, at)?).ok()?;
        let body = raw.get(at + 4..at + 4 + length)?;
        at += 4 + length;
        Some(Some(body))
    };
    let lower = bound(flags & 0x08 == 0)?;
    let upper = bound(flags & 0x10 == 0)?;
    if at != raw.len() {
        return None;
    }
    out.push_char(if flags & 0x02 != 0 { '[' } else { '(' });
    for (index, body) in [lower, upper].into_iter().enumerate() {
        if index == 1 {
            out.push_char(',');
        }
        if let Some(body) = body {
            write_element(subtype, body, out, Style::Range, depth)?;
        }
    }
    out.push_char(if flags & 0x04 != 0 { ']' } else { ')' });
    Some(())
}

/// A composite or anonymous record. `types` is `None` for a record, whose fields carry only an
/// object id, which must then name a builtin type.
fn render_record(types: Option<&[&Type]>, raw: &[u8], out: &mut Out, depth: usize) -> Option<()> {
    if depth > limits::MAX_NESTING {
        return None;
    }
    let count = usize::try_from(be_i32(raw, 0)?).ok()?;
    if types.is_some_and(|t| t.len() != count) || count > raw.len() / 8 {
        return None;
    }
    let mut at = 4;
    out.push_char('(');
    for index in 0..count {
        let oid = be_i32(raw, at)? as u32;
        let length = be_i32(raw, at + 4)?;
        at += 8;
        let owned;
        let ty: &Type = match types {
            Some(types) => {
                let ty = types[index];
                if ty.oid() != oid {
                    return None;
                }
                ty
            }
            None => {
                owned = Type::from_oid(oid)?;
                &owned
            }
        };
        if index > 0 {
            out.push_char(',');
        }
        if length < 0 {
            continue;
        }
        let length = usize::try_from(length).ok()?;
        let body = raw.get(at..at + length)?;
        at += length;
        write_element(ty, body, out, Style::Record, depth)?;
    }
    out.push_char(')');
    (at == raw.len()).then_some(())
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests;
