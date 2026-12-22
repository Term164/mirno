//! Linear-time replacements for the built-in functions whose cost grows with the product of their
//! argument sizes (`instr`, `replace`, `trim`, `ltrim`, `rtrim`).
//!
//! SQLite checks for cancellation and deadlines between virtual-machine instructions, never inside
//! one function call. With multi-megabyte values a quadratic built-in could run for minutes inside
//! a single call. These versions return the same results and stay linear in the input size, so the
//! longest single call is bounded by the engine length limit.

use super::guard::engine;
use rusqlite::{
    Connection, Error, Result,
    functions::{Context, FunctionFlags},
    types::ValueRef,
};
use std::{borrow::Cow, collections::HashSet};

/// Work allowed for a byte search, which has no linear algorithm in the standard library.
/// Longest character set `trim`, `ltrim` and `rtrim` accept.
const MAX_TRIM_SET_BYTES: usize = 4096;

const BLOB_SEARCH_BUDGET: u128 = 50_000_000;

fn too_big() -> Error {
    Error::UserFunctionError("string or blob too big".into())
}

fn as_text<'a>(value: ValueRef<'a>) -> Option<Cow<'a, str>> {
    match value {
        ValueRef::Null => None,
        ValueRef::Integer(v) => Some(Cow::Owned(v.to_string())),
        ValueRef::Real(v) => Some(Cow::Owned(format!("{v}"))),
        ValueRef::Text(bytes) | ValueRef::Blob(bytes) => Some(String::from_utf8_lossy(bytes)),
    }
}

fn instr(ctx: &Context<'_>) -> Result<Option<i64>> {
    let (haystack, needle) = (ctx.get_raw(0), ctx.get_raw(1));
    if matches!(haystack, ValueRef::Null) || matches!(needle, ValueRef::Null) {
        return Ok(None);
    }
    if let (ValueRef::Blob(h), ValueRef::Blob(n)) = (haystack, needle) {
        if n.is_empty() {
            return Ok(Some(1));
        }
        if (h.len() as u128) * (n.len() as u128) > BLOB_SEARCH_BUDGET && n.len() > 1 {
            return Err(too_big());
        }
        let found = h.windows(n.len()).position(|w| w == n);
        return Ok(Some(found.map_or(0, |p| p as i64 + 1)));
    }
    let (Some(h), Some(n)) = (as_text(haystack), as_text(needle)) else {
        return Ok(None);
    };
    Ok(Some(
        h.find(n.as_ref())
            .map_or(0, |byte| h[..byte].chars().count() as i64 + 1),
    ))
}

fn replace(ctx: &Context<'_>) -> Result<Option<String>> {
    let (Some(x), Some(y), Some(z)) = (
        as_text(ctx.get_raw(0)),
        as_text(ctx.get_raw(1)),
        as_text(ctx.get_raw(2)),
    ) else {
        return Ok(None);
    };
    if y.is_empty() {
        return Ok(Some(x.into_owned()));
    }
    let hits = x.matches(y.as_ref()).count();
    let size = x.len() as i128 + hits as i128 * (z.len() as i128 - y.len() as i128);
    if size > i128::from(engine::LENGTH) {
        return Err(too_big());
    }
    Ok(Some(x.replace(y.as_ref(), z.as_ref())))
}

#[derive(Clone, Copy)]
enum Side {
    Left,
    Right,
    Both,
}

fn trim(ctx: &Context<'_>, side: Side) -> Result<Option<String>> {
    let Some(x) = as_text(ctx.get_raw(0)) else {
        return Ok(None);
    };
    let set: HashSet<char> = if ctx.len() > 1 {
        match as_text(ctx.get_raw(1)) {
            Some(chars) => {
                // A character set this large is never a real trim; refusing it keeps the cost of
                // building the set small.
                if chars.len() > MAX_TRIM_SET_BYTES {
                    return Err(too_big());
                }
                chars.chars().collect()
            }
            None => return Ok(None),
        }
    } else {
        HashSet::from([' '])
    };
    let member = |c: char| set.contains(&c);
    let trimmed = match side {
        Side::Left => x.trim_start_matches(member),
        Side::Right => x.trim_end_matches(member),
        Side::Both => x.trim_matches(member),
    };
    Ok(Some(trimmed.to_owned()))
}

pub(crate) fn install(db: &Connection) -> Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
    db.create_scalar_function("instr", 2, flags, |ctx| instr(ctx))?;
    db.create_scalar_function("replace", 3, flags, |ctx| replace(ctx))?;
    for (name, side) in [
        ("trim", Side::Both),
        ("ltrim", Side::Left),
        ("rtrim", Side::Right),
    ] {
        for args in [1, 2] {
            db.create_scalar_function(name, args, flags, move |ctx| trim(ctx, side))?;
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
}
