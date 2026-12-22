//! Functions that build text of a requested size. They are approved only when the size is written
//! in the statement and small, because one call could otherwise build a gigabyte on the server.

use mirno_contracts::{Dialect, ErrorCode, ServiceError};
use sqlparser::ast::{Expr, FunctionArg, FunctionArgExpr, FunctionArguments, Value, ValueWithSpan};

use crate::limits::MAX_PADDED_CHARACTERS;

fn too_open(name: &str, what: &str) -> ServiceError {
    ServiceError::new(
        ErrorCode::SqlFunctionNotApproved,
        format!(
            "The function {name} needs {what} written in the query, up to {MAX_PADDED_CHARACTERS}."
        ),
    )
}

fn value(argument: &FunctionArg) -> Option<&Value> {
    match argument {
        FunctionArg::Unnamed(FunctionArgExpr::Expr(Expr::Value(ValueWithSpan {
            value, ..
        }))) => Some(value),
        _ => None,
    }
}

fn small(digits: &str) -> Option<usize> {
    digits
        .parse()
        .ok()
        .filter(|size| *size <= MAX_PADDED_CHARACTERS)
}

/// Adds up the widths in a PostgreSQL `format` template. `None` when a width comes from an
/// argument or the total is too large.
fn template_width(template: &str) -> Option<usize> {
    let mut total = 0_usize;
    let mut rest = template;
    while let Some(at) = rest.find('%') {
        rest = &rest[at + 1..];
        if let Some(after) = rest.strip_prefix('%') {
            rest = after;
            continue;
        }
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        // `%2$` names an argument. Without the dollar sign the digits are the width.
        if let Some(after) = rest[digits..].strip_prefix('$') {
            rest = after;
        }
        rest = rest.trim_start_matches('-');
        if rest.starts_with('*') {
            return None;
        }
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if digits > 0 {
            total += small(&rest[..digits])?;
        }
        rest = &rest[digits..];
    }
    (total <= MAX_PADDED_CHARACTERS).then_some(total)
}

/// Checks a call that is already on the approved list. `name` is in lower case.
pub(crate) fn check_size(
    dialect: Dialect,
    name: &str,
    arguments: &FunctionArguments,
) -> Result<(), ServiceError> {
    let list = match arguments {
        FunctionArguments::List(list) => list.args.as_slice(),
        FunctionArguments::None | FunctionArguments::Subquery(_) => &[],
    };
    match (dialect, name) {
        (Dialect::Postgres | Dialect::Mysql, "lpad" | "rpad") => {
            let named = list.iter().any(|a| !matches!(a, FunctionArg::Unnamed(_)));
            match list.get(1).and_then(value) {
                Some(Value::Number(size, _)) if !named && small(size).is_some() => Ok(()),
                _ => Err(too_open(name, "a length")),
            }
        }
        (Dialect::Postgres, "format") => match list.first().and_then(value) {
            Some(Value::SingleQuotedString(template)) if template_width(template).is_some() => {
                Ok(())
            }
            _ => Err(too_open(name, "a template with any widths")),
        },
        _ => Ok(()),
    }
}
