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

/// Exact decimal text of a `numeric`, including `NaN` and the infinities.
pub(super) fn numeric(raw: &[u8]) -> Option<String> {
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
