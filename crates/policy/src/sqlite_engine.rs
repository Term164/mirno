//! The SQLite function names the driver's authorizer lets through, set against what the policy
//! approves. The policy's lists are the one source: the authorizer is those names, less the ones
//! the engine refuses on its own, plus the ones only the engine allows.

use mirno_contracts::Dialect;

use crate::functions::approved_names;

/// Names the policy approves that the authorizer refuses. SQLite reports `CURRENT_DATE`,
/// `CURRENT_TIME` and `CURRENT_TIMESTAMP` to it as calls of these names, and the engine's list has
/// never held them.
pub(crate) const POLICY_ONLY: &[&str] = &["current_date", "current_time", "current_timestamp"];

/// Names the authorizer allows that the policy does not approve. Each is harmless: it reads only
/// its arguments. The policy leaves them out until an agent needs one.
pub(crate) const ENGINE_ONLY: &[&str] = &[
    // The engine reports the JSON arrows as calls of these names.
    "->",
    "->>",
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
        .filter(|name| !POLICY_ONLY.contains(name))
        .chain(ENGINE_ONLY.iter().copied())
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}
