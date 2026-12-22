//! Arrays, ranges, multiranges and records as PostgreSQL writes them, within a memory bound.

use super::*;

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
    pub(super) fn peak(&self) -> usize {
        self.peak.get()
    }
}

/// Counts a temporary string against the meter while it lives.
pub(super) struct Held(std::rc::Rc<Meter>, usize);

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
pub(super) struct Seen {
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
pub(super) enum Style {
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
    pub(super) fn with_meter(limit: usize, meter: std::rc::Rc<Meter>) -> Self {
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

    pub(super) fn into_cell(mut self) -> Cell {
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

/// Writes one value inside a container into `out`, quoted the way `style` says.
pub(super) fn write_element(
    ty: &Type,
    raw: &[u8],
    out: &mut Out,
    style: Style,
    depth: usize,
) -> Option<()> {
    let ty = base(ty);
    let mut inner = out.child();
    match ty.kind() {
        Kind::Simple | Kind::Enum(_) => {
            let leaf = if *ty == Type::NUMERIC {
                numeric(raw, inner.limit)?
            } else {
                Rendered::whole(leaf_text(ty, raw)?)
            };
            let _held = Held::new(&out.meter, leaf.text.len());
            inner.push(&leaf.text);
            // Only digits are ever left out, and those need no quotes.
            inner.store_flagged("", leaf.full - leaf.text.len());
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
pub(super) fn render(ty: &Type, raw: &[u8], out: &mut Out, depth: usize) -> Option<()> {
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

pub(super) fn render_array(element: &Type, raw: &[u8], out: &mut Out, depth: usize) -> Option<()> {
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
        // An empty array has no dimensions at all. A length of zero would also make the count
        // below say nothing about the other lengths.
        if length == 0 {
            return None;
        }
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

pub(super) fn write_level(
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

pub(super) fn render_range(subtype: &Type, raw: &[u8], out: &mut Out, depth: usize) -> Option<()> {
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
pub(super) fn render_record(
    types: Option<&[&Type]>,
    raw: &[u8],
    out: &mut Out,
    depth: usize,
) -> Option<()> {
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
