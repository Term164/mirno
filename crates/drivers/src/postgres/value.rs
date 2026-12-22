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

mod containers;
mod network;
mod numbers;
mod temporal;

use containers::{Meter, Out, render, render_record};
use network::{inet, macaddr};
use numbers::{Rendered, float_text, integer, numeric, uuid_text};
use temporal::{date, interval, time, timestamp, timetz};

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
        Type::NUMERIC => match numeric(raw, preview_bytes) {
            Some(Rendered { text, full }) if text.len() == full => Cell::Decimal { v: text },
            Some(Rendered { text, full }) => Cell::Text {
                v: text,
                truncated: true,
                bytes: full as u64,
            },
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

fn be_i16(raw: &[u8], at: usize) -> Option<i16> {
    Some(i16::from_be_bytes(raw.get(at..at + 2)?.try_into().ok()?))
}

fn be_i32(raw: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_be_bytes(raw.get(at..at + 4)?.try_into().ok()?))
}

fn be_i64(raw: &[u8], at: usize) -> Option<i64> {
    Some(i64::from_be_bytes(raw.get(at..at + 8)?.try_into().ok()?))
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

/// Text of a value that is not a container or a `numeric`.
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

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests;
