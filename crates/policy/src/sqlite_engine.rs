//! The SQLite function names the driver's authorizer lets through, set against what the policy
//! approves. The policy's lists are the one source: the authorizer is those names, plus the ones only
//! the engine allows.

use mirno_contracts::Dialect;

use crate::functions::approved_names;

/// Names the authorizer allows that the policy does not approve. Each is harmless: it reads only
/// its arguments, or makes up a value. The policy leaves them out until an agent needs one.
pub(crate) const ENGINE_ONLY: &[&str] = &[
    // The engine reports the JSON arrows as calls of these names.
    "->",
    "->>",
    // The engine reports the functions in the defaults of a table to every read of all its columns,
    // although a read never calls them. The policy refuses this one in the text of a statement, and
    // the length limit bounds what one call makes.
    "randomblob",
    // Maths functions. Present only when SQLite is built with them.
    "acos",
    "acosh",
    "asin",
    "asinh",
    "atan",
    "atan2",
    "atanh",
    "ceil",
    "ceiling",
    "cos",
    "cosh",
    "degrees",
    "exp",
    "floor",
    "ln",
    "log",
    "log10",
    "log2",
    "mod",
    "pi",
    "pow",
    "power",
    "radians",
    "sin",
    "sinh",
    "sqrt",
    "tan",
    "tanh",
    "trunc",
    // Statistics aggregates of newer SQLite releases.
    "median",
    "mode",
    "percentile",
    "percentile_cont",
    "percentile_disc",
    // Other pure helpers.
    "json_error_position",
    "subtype",
    "unistr",
    "unistr_quote",
];

/// Every name the authorizer allows, in sorted order.
pub(crate) fn engine_names() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = approved_names(Dialect::Sqlite)
        .into_iter()
        .chain(ENGINE_ONLY.iter().copied())
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}
