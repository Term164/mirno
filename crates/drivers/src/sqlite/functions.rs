//! Linear-time replacements for the built-in functions whose cost grows with the product of their
//! argument sizes (`instr`, `replace`, `trim`, `ltrim`, `rtrim`).
//!
//! They exist because SQLite checks for cancellation and deadlines between virtual-machine
//! instructions, never inside one function call, and `SQLITE_LIMIT_LENGTH` is no help: at the
//! length limit the built-in `instr` and `replace` still need minutes on two values that nearly
//! match everywhere (`aaaa...a` against `aaaa...b`), and `trim` needs time proportional to the
//! value times the set of characters. The versions here do the same work in time proportional to
//! the input, so the longest single call is bounded by the length limit.
//!
//! They must give the built-ins' answers for every input, including the ones nobody writes on
//! purpose: numbers (converted to text the way SQLite does), text that is not valid UTF-8 (SQLite
//! works on its bytes and finds characters by their lead byte), and the odd corners such as an empty
//! pattern. `tests::agree_with_the_built_ins` compares both on many values of every storage class.
//!
//! They carry `SQLITE_INNOCUOUS`: with `trusted_schema` off, SQLite refuses a function in a view or a
//! generated column unless it is marked so, and these only compute a value from their arguments.

use super::guard::engine;
use memchr::memmem;
use rusqlite::{
    Connection, Error, Result,
    functions::{Context, FunctionFlags},
    types::{ToSql, ValueRef},
};
use std::{
    borrow::Cow,
    collections::HashMap,
    sync::{Arc, Mutex},
};

/// Longest member of a trim set. A real character is at most four bytes; a longer member can only
/// be a lead byte followed by a run of stray continuation bytes. Each length that occurs in the
/// set is looked up at each position of the text, so allowing any length would make the work grow
/// with the product of the text and the set.
const MAX_TRIM_MEMBER_BYTES: usize = 4;

/// Longest character set `trim`, `ltrim` and `rtrim` accept.
const MAX_TRIM_SET_BYTES: usize = 4096;

fn too_big() -> Error {
    Error::UserFunctionError("string or blob too big".into())
}

/// A result that is text or NULL. Text is passed on as bytes, because SQLite does not require it
/// to be valid UTF-8.
enum Out {
    Null,
    Text(Vec<u8>),
}

impl ToSql for Out {
    fn to_sql(&self, assign: rusqlite::types::Assign) -> Result<()> {
        match self {
            Self::Null => ValueRef::Null.to_sql(assign),
            Self::Text(bytes) => ValueRef::Text(bytes).to_sql(assign),
        }
    }
}

/// Turns numbers into the text SQLite makes of them. The digits of a real number depend on the
/// SQLite version, so a private in-memory connection of the same build does the conversion
/// instead of a copy of its rules. It has no tables and runs nothing but one cast.
#[derive(Clone)]
struct Numbers(Arc<Mutex<Connection>>);

impl Numbers {
    fn new() -> Result<Self> {
        Ok(Self(Arc::new(Mutex::new(Connection::open_in_memory()?))))
    }

    fn real_text(&self, v: f64) -> Result<String> {
        let db = self
            .0
            .lock()
            .map_err(|_| Error::UserFunctionError("number conversion failed".into()))?;
        let mut statement = db.prepare_cached("SELECT CAST(?1 AS TEXT)")?;
        statement.query_row([v], |row| row.get::<_, String>(0))
    }

    /// The bytes SQLite sees when it reads a value as text.
    fn bytes<'a>(&self, value: ValueRef<'a>) -> Result<Option<Cow<'a, [u8]>>> {
        Ok(match value {
            ValueRef::Null => None,
            ValueRef::Integer(v) => Some(Cow::Owned(v.to_string().into_bytes())),
            ValueRef::Real(v) => Some(Cow::Owned(self.real_text(v)?.into_bytes())),
            ValueRef::Text(bytes) | ValueRef::Blob(bytes) => Some(Cow::Borrowed(bytes)),
        })
    }
}

fn is_continuation(byte: u8) -> bool {
    byte & 0xC0 == 0x80
}

/// Length of the character that starts at `bytes[0]`: its lead byte and the continuation bytes
/// after it. Only a lead byte from 0xC0 up takes any.
fn character_len(bytes: &[u8]) -> usize {
    match bytes.first() {
        Some(&lead) if lead >= 0xC0 => {
            1 + bytes[1..]
                .iter()
                .take_while(|b| is_continuation(**b))
                .count()
        }
        Some(_) => 1,
        None => 0,
    }
}

fn instr(numbers: &Numbers, ctx: &Context<'_>) -> Result<Option<i64>> {
    let (haystack, needle) = (ctx.get_raw(0), ctx.get_raw(1));
    let (Some(h), Some(n)) = (numbers.bytes(haystack)?, numbers.bytes(needle)?) else {
        return Ok(None);
    };
    let by_bytes = matches!((haystack, needle), (ValueRef::Blob(_), ValueRef::Blob(_)));
    if n.is_empty() {
        return Ok(Some(1));
    }
    // In text a match counts only where a character starts. A needle that starts with a
    // continuation byte can therefore match only at the very start.
    let position = if !by_bytes && is_continuation(n[0]) {
        h.starts_with(&n).then_some(0)
    } else {
        memmem::find(&h, &n)
    };
    let Some(position) = position else {
        return Ok(Some(0));
    };
    let before = if by_bytes {
        position
    } else {
        h[1..=position]
            .iter()
            .filter(|b| !is_continuation(**b))
            .count()
    };
    Ok(Some(i64::try_from(before).map_err(|_| too_big())? + 1))
}

fn replace(numbers: &Numbers, ctx: &Context<'_>) -> Result<Out> {
    let Some(x) = numbers.bytes(ctx.get_raw(0))? else {
        return Ok(Out::Null);
    };
    let Some(y) = numbers.bytes(ctx.get_raw(1))? else {
        return Ok(Out::Null);
    };
    if y.is_empty() {
        // Even a number or a blob comes back as the text SQLite read it as.
        return Ok(Out::Text(x.into_owned()));
    }
    let Some(z) = numbers.bytes(ctx.get_raw(2))? else {
        return Ok(Out::Null);
    };
    let finder = memmem::Finder::new(y.as_ref());
    let limit = usize::try_from(engine::LENGTH).unwrap_or(usize::MAX);
    let mut out = Vec::new();
    let mut from = 0;
    for hit in finder.find_iter(&x) {
        out.extend_from_slice(&x[from..hit]);
        out.extend_from_slice(&z);
        from = hit + y.len();
        // The output only grows, so once it is past the limit the result is too big, and it never
        // holds more than the limit and one piece.
        if out.len() > limit {
            return Err(too_big());
        }
    }
    out.extend_from_slice(&x[from..]);
    if out.len() > limit {
        return Err(too_big());
    }
    Ok(Out::Text(out))
}

#[derive(Clone, Copy)]
enum Side {
    Left,
    Right,
    Both,
}

/// The characters to remove, found by their bytes. When several match at one place the one that
/// comes first in the set wins, as in SQLite.
struct TrimSet<'a> {
    order: HashMap<&'a [u8], usize>,
    lengths: Vec<usize>,
}

impl<'a> TrimSet<'a> {
    fn new(set: &'a [u8]) -> Result<Self> {
        let mut order = HashMap::new();
        let mut rest = set;
        while !rest.is_empty() {
            let len = character_len(rest);
            if len > MAX_TRIM_MEMBER_BYTES {
                return Err(too_big());
            }
            let next = order.len();
            order.entry(&rest[..len]).or_insert(next);
            rest = &rest[len..];
        }
        let mut lengths: Vec<usize> = order.keys().map(|c| c.len()).collect();
        lengths.sort_unstable();
        lengths.dedup();
        Ok(Self { order, lengths })
    }

    /// The length of the member that `candidates` yields first, for each length that exists.
    fn first(&self, candidates: impl Iterator<Item = &'a [u8]>) -> Option<usize> {
        candidates
            .filter_map(|c| self.order.get(c).map(|rank| (*rank, c.len())))
            .min()
            .map(|(_, len)| len)
    }
}

fn trim(numbers: &Numbers, ctx: &Context<'_>, side: Side) -> Result<Out> {
    let Some(x) = numbers.bytes(ctx.get_raw(0))? else {
        return Ok(Out::Null);
    };
    let set_bytes = if ctx.len() > 1 {
        let Some(chars) = numbers.bytes(ctx.get_raw(1))? else {
            return Ok(Out::Null);
        };
        // A character set this large is never a real trim; refusing it keeps the cost of building
        // the table small.
        if chars.len() > MAX_TRIM_SET_BYTES {
            return Err(too_big());
        }
        chars
    } else {
        Cow::Borrowed(&b" "[..])
    };
    let set = TrimSet::new(&set_bytes)?;
    let (mut start, mut end) = (0, x.len());
    if matches!(side, Side::Left | Side::Both) {
        while start < end {
            let here = &x[start..end];
            let Some(len) = set.first(
                set.lengths
                    .iter()
                    .take_while(|len| **len <= here.len())
                    .map(|len| &here[..*len]),
            ) else {
                break;
            };
            start += len;
        }
    }
    if matches!(side, Side::Right | Side::Both) {
        while start < end {
            let here = &x[start..end];
            let Some(len) = set.first(
                set.lengths
                    .iter()
                    .take_while(|len| **len <= here.len())
                    .map(|len| &here[here.len() - *len..]),
            ) else {
                break;
            };
            end -= len;
        }
    }
    Ok(Out::Text(x[start..end].to_vec()))
}

pub(crate) fn install(db: &Connection) -> Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8
        | FunctionFlags::SQLITE_DETERMINISTIC
        | FunctionFlags::SQLITE_INNOCUOUS;
    let numbers = Numbers::new()?;
    let shared = numbers.clone();
    db.create_scalar_function("instr", 2, flags, move |ctx| instr(&shared, ctx))?;
    let shared = numbers.clone();
    db.create_scalar_function("replace", 3, flags, move |ctx| replace(&shared, ctx))?;
    for (name, side) in [
        ("trim", Side::Both),
        ("ltrim", Side::Left),
        ("rtrim", Side::Right),
    ] {
        for args in [1, 2] {
            let shared = numbers.clone();
            db.create_scalar_function(name, args, flags, move |ctx| trim(&shared, ctx, side))?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;

    fn eval(sql: &str) -> Option<String> {
        let db = Connection::open_in_memory().expect("memory");
        install(&db).expect("install");
        let expr = sql.trim_start_matches("SELECT ");
        db.query_row(&format!("SELECT CAST(({expr}) AS TEXT)"), [], |row| {
            row.get::<_, Option<String>>(0)
        })
        .expect("row")
    }

    #[test]
    fn behave_like_the_built_ins() {
        assert_eq!(
            eval("SELECT instr('hello wörld', 'wör')").as_deref(),
            Some("7")
        );
        assert_eq!(eval("SELECT instr('abc', 'zz')").as_deref(), Some("0"));
        assert_eq!(eval("SELECT instr('abc', '')").as_deref(), Some("1"));
        assert_eq!(
            eval("SELECT instr(x'010203', x'0203')").as_deref(),
            Some("2")
        );
        assert_eq!(eval("SELECT instr(NULL, 'a')"), None);
        assert_eq!(
            eval("SELECT replace('a-b-c', '-', '--')").as_deref(),
            Some("a--b--c")
        );
        assert_eq!(
            eval("SELECT replace('abc', '', 'x')").as_deref(),
            Some("abc")
        );
        assert_eq!(eval("SELECT replace('abc', 'b', NULL)"), None);
        assert_eq!(eval("SELECT trim('  x  ')").as_deref(), Some("x"));
        assert_eq!(eval("SELECT ltrim('xxyx', 'x')").as_deref(), Some("yx"));
        assert_eq!(eval("SELECT rtrim('xyxx', 'x')").as_deref(), Some("xy"));
        assert_eq!(eval("SELECT trim('éaé', 'é')").as_deref(), Some("a"));
        assert_eq!(eval("SELECT trim('abc', NULL)"), None);
    }

    #[test]
    fn oversized_results_are_an_error_not_an_allocation() {
        let db = Connection::open_in_memory().expect("memory");
        install(&db).expect("install");
        let result = db.query_row(
            "SELECT length(replace(hex(zeroblob(4000000)), '0', hex(zeroblob(4000000))))",
            [],
            |row| row.get::<_, i64>(0),
        );
        assert!(result.is_err());
    }

    /// A deterministic source of numbers, so a failure can be reproduced.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, n: usize) -> usize {
            usize::try_from(self.next() % n as u64).expect("small")
        }
    }

    /// Bytes that make the corners: ASCII, spaces, whole characters, lone lead and continuation
    /// bytes, and bytes that are never valid.
    const PIECES: &[&[u8]] = &[
        b"a",
        b"b",
        b"ab",
        b" ",
        b"  ",
        b"\xC3\xA9",
        b"\xE2\x9A\xA1",
        b"\xC3",
        b"\xA9",
        b"\x80",
        b"\xFF",
        b"\xE2\x9A",
        b"0",
        b"-",
        b".",
    ];

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02X}")).collect()
    }

    /// A value of one of the five storage classes, as an SQL expression.
    fn value(rng: &mut Rng) -> (String, Vec<u8>) {
        const NUMBERS: &[&str] = &[
            "0",
            "1",
            "-5",
            "42",
            "123456789012",
            "9223372036854775807",
            "0.0",
            "-0.0",
            "5.0",
            "0.1",
            "0.30000000000000004",
            "1.5",
            "-2.25",
            "1e15",
            "1e14",
            "123456789012345.0",
            "1e20",
            "-1e20",
            "1.5e300",
            "2.5e-7",
            "0.0001",
            "0.00001",
            "123456789.123456789",
            "1e-300",
            "9e999",
            "-9e999",
            "3.141592653589793",
            "100.0",
            "1234567890123456789.0",
        ];
        match rng.below(8) {
            0 => ("NULL".to_owned(), Vec::new()),
            1 | 2 => (NUMBERS[rng.below(NUMBERS.len())].to_owned(), Vec::new()),
            kind => {
                let mut bytes = Vec::new();
                for _ in 0..rng.below(7) {
                    bytes.extend_from_slice(PIECES[rng.below(PIECES.len())]);
                }
                let sql = if kind == 3 {
                    format!("x'{}'", hex(&bytes))
                } else {
                    format!("CAST(x'{}' AS TEXT)", hex(&bytes))
                };
                (sql, bytes)
            }
        }
    }

    fn outcome(db: &Connection, call: &str) -> Result<String, String> {
        db.query_row(
            &format!("SELECT typeof(r) || ':' || hex(r) FROM (SELECT {call} AS r)"),
            [],
            |row| row.get::<_, String>(0),
        )
        .map_err(|error| error.to_string())
    }

    #[test]
    fn agree_with_the_built_ins() {
        let built_in = Connection::open_in_memory().expect("memory");
        let ours = Connection::open_in_memory().expect("memory");
        install(&ours).expect("install");
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let mut refusals = 0;
        for round in 0..20_000 {
            let ((a, _), (b, set), (c, _)) = (value(&mut rng), value(&mut rng), value(&mut rng));
            let mut long_member = false;
            let mut rest = set.as_slice();
            while !rest.is_empty() {
                let len = character_len(rest);
                long_member |= len > MAX_TRIM_MEMBER_BYTES;
                rest = &rest[len..];
            }
            for call in [
                format!("instr({a}, {b})"),
                format!("replace({a}, {b}, {c})"),
                format!("trim({a})"),
                format!("ltrim({a})"),
                format!("rtrim({a})"),
                format!("trim({a}, {b})"),
                format!("ltrim({a}, {b})"),
                format!("rtrim({a}, {b})"),
            ] {
                if long_member
                    && call.contains(&format!("({a}, {b})"))
                    && !call.starts_with("instr")
                    && !call.starts_with("replace")
                    && outcome(&ours, &call).is_err()
                {
                    // The one place the replacements refuse what the built-ins answer.
                    refusals += 1;
                    continue;
                }
                assert_eq!(
                    outcome(&ours, &call),
                    outcome(&built_in, &call),
                    "round {round}: {call}"
                );
            }
        }
        assert!(refusals > 0, "the long-member refusal was never exercised");
    }

    #[test]
    fn work_inside_views_and_generated_columns_with_an_untrusted_schema() {
        let db = Connection::open_in_memory().expect("memory");
        install(&db).expect("install");
        db.execute_batch(
            "PRAGMA trusted_schema = OFF;
             CREATE TABLE t (a TEXT, g TEXT GENERATED ALWAYS AS (trim(a)) VIRTUAL, h TEXT GENERATED ALWAYS AS (replace(a, 'x', 'y')) STORED);
             INSERT INTO t (a) VALUES ('  xx ');
             CREATE VIEW v AS SELECT instr(a, 'x') AS i, ltrim(a) AS l, rtrim(a) AS r FROM t;",
        )
        .expect("schema");
        let row: (String, String, i64, String, String) = db
            .query_row("SELECT g, h, i, l, r FROM t, v", [], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })
            .expect("row");
        assert_eq!(
            row,
            ("xx".into(), "  yy ".into(), 3, "xx ".into(), "  xx".into())
        );
    }

    #[test]
    fn the_worst_case_for_the_built_ins_stays_fast() {
        let db = Connection::open_in_memory().expect("memory");
        install(&db).expect("install");
        let started = std::time::Instant::now();
        let found: i64 = db
            .query_row(
                "SELECT instr(replace(hex(zeroblob(2000000)), '0', 'a'), replace(hex(zeroblob(1000000)), '0', 'a') || 'b')",
                [],
                |row| row.get(0),
            )
            .expect("instr");
        assert_eq!(found, 0);
        assert!(started.elapsed() < std::time::Duration::from_secs(30));
    }

    #[test]
    fn a_set_of_malformed_characters_cannot_make_trim_slow() {
        // Members of every length from 1 up: a lead byte and a growing run of continuation bytes.
        // Text that ends in a run of them keeps every length in play at every position.
        let db = Connection::open_in_memory().expect("memory");
        install(&db).expect("install");
        let mut set = Vec::new();
        let mut run = 0;
        while set.len() + run + 1 <= MAX_TRIM_SET_BYTES {
            set.push(0xC3);
            set.extend(std::iter::repeat_n(0x80, run));
            run += 1;
        }
        let started = std::time::Instant::now();
        let result = db.query_row(
            &format!(
                "SELECT length(trim(replace(hex(zeroblob(4000000)), '0', CAST(x'C3' AS TEXT)), CAST(x'{}' AS TEXT)))",
                hex(&set)
            ),
            [],
            |row| row.get::<_, i64>(0),
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(30),
            "took {:?}",
            started.elapsed()
        );
        assert!(result.is_err());
    }

    #[test]
    fn a_full_set_of_real_characters_stays_fast() {
        let db = Connection::open_in_memory().expect("memory");
        install(&db).expect("install");
        let set: String = ('\u{80}'..).take(1300).collect();
        assert!(set.len() <= MAX_TRIM_SET_BYTES);
        let started = std::time::Instant::now();
        let length: i64 = db
            .query_row(
                "SELECT length(trim(replace(hex(zeroblob(2000000)), '0', 'é'), ?1))",
                [&set],
                |row| row.get(0),
            )
            .expect("trim");
        assert_eq!(length, 0);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(30),
            "took {:?}",
            started.elapsed()
        );
    }
}
