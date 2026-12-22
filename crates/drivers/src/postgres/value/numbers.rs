//! Integers, floating point numbers and `numeric`.

use super::*;

pub(super) fn integer(ty: &Type, raw: &[u8]) -> Option<String> {
    Some(match *ty {
        Type::INT2 => i16::from_be_bytes(raw.try_into().ok()?).to_string(),
        Type::INT4 => i32::from_be_bytes(raw.try_into().ok()?).to_string(),
        Type::INT8 => i64::from_be_bytes(raw.try_into().ok()?).to_string(),
        Type::XID8 => u64::from_be_bytes(raw.try_into().ok()?).to_string(),
        _ => u32::from_be_bytes(raw.try_into().ok()?).to_string(),
    })
}

pub(super) fn uuid_text(raw: &[u8]) -> Option<String> {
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
pub(super) fn float_text(value: f64, single: Option<f32>) -> String {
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

/// The start of a text, and how long the whole of it is.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Rendered {
    pub text: String,
    pub full: usize,
}

impl Rendered {
    pub(super) fn whole(text: String) -> Self {
        let full = text.len();
        Self { text, full }
    }
}

/// Exact decimal text of a `numeric`, including `NaN` and the infinities. A few bytes can stand
/// for more than a hundred thousand digits, so no more than `max` of them are written.
pub(super) fn numeric(raw: &[u8], max: usize) -> Option<Rendered> {
    let ndigits = usize::from(u16::from_be_bytes(raw.get(0..2)?.try_into().ok()?));
    let weight = i32::from(be_i16(raw, 2)?);
    let sign = u16::from_be_bytes(raw.get(4..6)?.try_into().ok()?);
    let dscale = usize::from(u16::from_be_bytes(raw.get(6..8)?.try_into().ok()?));
    match sign {
        0xC000 => return Some(Rendered::whole("NaN".to_owned())),
        0xD000 => return Some(Rendered::whole("Infinity".to_owned())),
        0xF000 => return Some(Rendered::whole("-Infinity".to_owned())),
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
    // Four decimal digits; the first group stands `weight` groups before the point.
    let group = |index: i32| -> u16 {
        usize::try_from(index)
            .ok()
            .and_then(|i| digits.get(i))
            .copied()
            .unwrap_or(0)
    };
    let mut text = String::new();
    if sign == 0x4000 && ndigits > 0 {
        text.push('-');
    }
    let first = if weight < 0 { 0 } else { group(0) };
    let _ = write!(text, "{first}");
    let whole = text.len() + usize::try_from(weight).unwrap_or(0) * 4;
    let full = whole + if dscale > 0 { 1 + dscale } else { 0 };

    let mut index = 1;
    while index <= weight && text.len() < max {
        let _ = write!(text, "{:04}", group(index));
        index += 1;
    }
    if dscale > 0 && text.len() == whole {
        text.push('.');
        let mut index = weight + 1;
        while text.len() < full.min(max) {
            let _ = write!(text, "{:04}", group(index));
            index += 1;
        }
    }
    text.truncate(full.min(max));
    Some(Rendered { text, full })
}
