//! Function allowlists. Anything not listed is refused.
//!
//! Left out on purpose: anything that writes, sleeps, locks, reads files, reaches the network,
//! changes configuration, advances sequences, uses large objects, runs dynamic SQL or crosses
//! into another database, plus string builders that can allocate without bound (`repeat`,
//! `space`, `zeroblob`, `randomblob`) and functions that take a relation name (`pg_relation_size`).

use std::collections::HashSet;
use std::sync::LazyLock;

use mirno_contracts::{Dialect, ErrorCode, ServiceError};
use sqlparser::ast::{Ident, ObjectName};

use crate::names::{echo, plain_parts};

/// Aggregates, windows, conditionals, strings, maths and date-time names every engine agrees on.
const COMMON: &[&str] = &[
    // aggregates
    "count",
    "sum",
    "avg",
    "min",
    "max",
    "total",
    "group_concat",
    "string_agg",
    "any_value",
    "bit_and",
    "bit_or",
    "bit_xor",
    "stddev",
    "stddev_pop",
    "stddev_samp",
    "variance",
    "var_pop",
    "var_samp",
    "std",
    "median",
    // windows
    "row_number",
    "rank",
    "dense_rank",
    "percent_rank",
    "cume_dist",
    "ntile",
    "lag",
    "lead",
    "first_value",
    "last_value",
    "nth_value",
    // conditional
    "coalesce",
    "nullif",
    "greatest",
    "least",
    "ifnull",
    "iif",
    "if",
    "isnull",
    // strings
    "lower",
    "upper",
    "lcase",
    "ucase",
    "length",
    "char_length",
    "character_length",
    "octet_length",
    "bit_length",
    "substr",
    "substring",
    "left",
    "right",
    "trim",
    "ltrim",
    "rtrim",
    "replace",
    "concat",
    "concat_ws",
    "reverse",
    "instr",
    "locate",
    "position",
    "ascii",
    "char",
    "hex",
    "unhex",
    "quote",
    "strcmp",
    "soundex",
    "unicode",
    "starts_with",
    // maths
    "abs",
    "ceil",
    "ceiling",
    "floor",
    "round",
    "trunc",
    "truncate",
    "sign",
    "sqrt",
    "cbrt",
    "power",
    "pow",
    "exp",
    "ln",
    "log",
    "log10",
    "log2",
    "mod",
    "div",
    "sin",
    "cos",
    "tan",
    "cot",
    "asin",
    "acos",
    "atan",
    "atan2",
    "sinh",
    "cosh",
    "tanh",
    "asinh",
    "acosh",
    "atanh",
    "degrees",
    "radians",
    "pi",
    "random",
    "rand",
    "gcd",
    "lcm",
    "factorial",
    "width_bucket",
    // date and time that only read the clock
    "now",
    "current_date",
    "current_time",
    "current_timestamp",
    "localtime",
    "localtimestamp",
    "date",
    "time",
    "datetime",
    "timestamp",
    "year",
    "month",
    "day",
    "hour",
    "minute",
    "second",
    "quarter",
    "week",
    "weekday",
    "dayofweek",
    "dayofmonth",
    "dayofyear",
    "weekofyear",
    "yearweek",
    "monthname",
    "dayname",
    "last_day",
    "curdate",
    "curtime",
    "date_add",
    "date_sub",
    "adddate",
    "subdate",
    "datediff",
    "timestampdiff",
    "timestampadd",
    "date_format",
    "time_format",
    "str_to_date",
    "from_unixtime",
    "unix_timestamp",
    "from_days",
    "to_days",
    "makedate",
    "maketime",
    "date_trunc",
    "date_part",
    "date_bin",
    "age",
    "make_date",
    "make_time",
    "make_timestamp",
    "make_interval",
    "to_char",
    "to_date",
    "to_timestamp",
    "to_number",
    "justify_days",
    "justify_hours",
    "justify_interval",
    "isfinite",
    "strftime",
    "julianday",
    "unixepoch",
    "timediff",
    "extract",
    // JSON
    "json_extract",
    "json_object",
    "json_array",
    "json_array_length",
    "json_type",
    "json_valid",
    "json_set",
    "json_insert",
    "json_replace",
    "json_remove",
    "json_quote",
    "json_group_array",
    "json_group_object",
    "json_pretty",
    "json_keys",
    "json_length",
    "json_contains",
    "json_contains_path",
    "json_search",
    "json_unquote",
    "json_value",
    "json_overlaps",
    "json_depth",
    "json_merge_patch",
    "json_merge_preserve",
    "json_arrayagg",
    "json_objectagg",
];

const POSTGRES_ONLY: &[&str] = &[
    // Approved only with a small written size. See `builders`.
    "format",
    "lpad",
    "rpad",
    // aggregates
    "array_agg",
    "json_agg",
    "jsonb_agg",
    "json_object_agg",
    "jsonb_object_agg",
    "bool_and",
    "bool_or",
    "every",
    "corr",
    "covar_pop",
    "covar_samp",
    "regr_avgx",
    "regr_avgy",
    "regr_count",
    "regr_intercept",
    "regr_r2",
    "regr_slope",
    "regr_sxx",
    "regr_sxy",
    "regr_syy",
    "percentile_cont",
    "percentile_disc",
    "mode",
    // strings
    "btrim",
    "initcap",
    "split_part",
    "strpos",
    "translate",
    "md5",
    "sha224",
    "sha256",
    "sha384",
    "sha512",
    "encode",
    "decode",
    "convert_from",
    "convert_to",
    "chr",
    "to_hex",
    "quote_ident",
    "quote_literal",
    "quote_nullable",
    "regexp_replace",
    "regexp_match",
    "regexp_matches",
    "regexp_count",
    "regexp_instr",
    "regexp_substr",
    "regexp_like",
    "regexp_split_to_array",
    "regexp_split_to_table",
    "string_to_array",
    "string_to_table",
    "num_nonnulls",
    "num_nulls",
    "pg_typeof",
    "pg_size_pretty",
    "gen_random_uuid",
    "timeofday",
    "statement_timestamp",
    "transaction_timestamp",
    "clock_timestamp",
    "timezone",
    "scale",
    "min_scale",
    "trim_scale",
    "setweight",
    // arrays
    "array_length",
    "array_upper",
    "array_lower",
    "array_ndims",
    "array_dims",
    "cardinality",
    "array_cat",
    "array_append",
    "array_prepend",
    "array_remove",
    "array_replace",
    "array_position",
    "array_positions",
    "array_to_string",
    "unnest",
    "generate_series",
    "generate_subscripts",
    "trim_array",
    // JSON
    "json_build_array",
    "json_build_object",
    "jsonb_build_array",
    "jsonb_build_object",
    "json_extract_path",
    "json_extract_path_text",
    "jsonb_extract_path",
    "jsonb_extract_path_text",
    "jsonb_array_length",
    "jsonb_typeof",
    "json_typeof",
    "jsonb_pretty",
    "jsonb_set",
    "jsonb_set_lax",
    "jsonb_insert",
    "jsonb_path_exists",
    "jsonb_path_match",
    "jsonb_path_query",
    "jsonb_path_query_array",
    "jsonb_path_query_first",
    "jsonb_strip_nulls",
    "json_strip_nulls",
    "to_json",
    "to_jsonb",
    "row_to_json",
    "array_to_json",
    "jsonb_object_keys",
    "json_object_keys",
    "jsonb_each",
    "jsonb_each_text",
    "json_each",
    "json_each_text",
    "jsonb_array_elements",
    "jsonb_array_elements_text",
    "json_array_elements",
    "json_array_elements_text",
    "jsonb_object",
    "jsonb_agg_strict",
    // ranges and text search
    "isempty",
    "lower_inc",
    "upper_inc",
    "lower_inf",
    "upper_inf",
    "to_tsvector",
    "to_tsquery",
    "plainto_tsquery",
    "phraseto_tsquery",
    "websearch_to_tsquery",
    "ts_rank",
    "ts_rank_cd",
    "ts_headline",
];

const MYSQL_ONLY: &[&str] = &[
    // Approved only with a small written size. See `builders`.
    "lpad",
    "rpad",
    // Operators that run the function of the same name, and a safe number formatter.
    "like",
    "regexp",
    "rlike",
    "format",
    "ifnull",
    "field",
    "find_in_set",
    "elt",
    "mid",
    "substring_index",
    "bin",
    "oct",
    "conv",
    "inet_aton",
    "inet_ntoa",
    "inet6_aton",
    "inet6_ntoa",
    "md5",
    "sha1",
    "sha",
    "sha2",
    "regexp_like",
    "regexp_replace",
    "regexp_substr",
    "regexp_instr",
    "crc32",
    "bit_count",
    "addtime",
    "subtime",
    "convert_tz",
    "period_add",
    "period_diff",
    "timestamp",
    "ord",
    "charset",
    "collation",
    "json_storage_size",
];

const SQLITE_ONLY: &[&str] = &[
    // The engine's length and memory limits bound what these two can build.
    "format",
    "printf",
    // Full-text search. See `reads_every_column`.
    "match",
    "bm25",
    "highlight",
    "snippet",
    "glob",
    "like",
    "likelihood",
    "likely",
    "unlikely",
    "typeof",
    "sqlite_version",
    "json",
    "jsonb",
    "jsonb_array",
    "jsonb_object",
    "jsonb_extract",
    "jsonb_set",
    "jsonb_insert",
    "jsonb_replace",
    "jsonb_remove",
    "jsonb_group_array",
    "jsonb_group_object",
    "json_tree",
    "json_each",
    "jsonb_each",
    "jsonb_tree",
    "generate_series",
];

const POSTGRES_TABLE: &[&str] = &[
    "generate_series",
    "generate_subscripts",
    "unnest",
    "json_each",
    "json_each_text",
    "jsonb_each",
    "jsonb_each_text",
    "json_array_elements",
    "json_array_elements_text",
    "jsonb_array_elements",
    "jsonb_array_elements_text",
    "json_object_keys",
    "jsonb_object_keys",
    "regexp_matches",
    "regexp_split_to_table",
    "string_to_table",
    "jsonb_path_query",
];

const SQLITE_TABLE: &[&str] = &[
    "json_each",
    "json_tree",
    "jsonb_each",
    "jsonb_tree",
    "generate_series",
];

fn set(common: bool, extra: &[&'static str]) -> HashSet<&'static str> {
    let mut all: HashSet<&'static str> = extra.iter().copied().collect();
    if common {
        all.extend(COMMON.iter().copied());
    }
    all
}

static SCALAR: LazyLock<[HashSet<&'static str>; 3]> = LazyLock::new(|| {
    [
        set(true, SQLITE_ONLY),
        set(true, POSTGRES_ONLY),
        set(true, MYSQL_ONLY),
    ]
});

static TABLE: LazyLock<[HashSet<&'static str>; 3]> = LazyLock::new(|| {
    [
        set(false, SQLITE_TABLE),
        set(false, POSTGRES_TABLE),
        set(false, &[]),
    ]
});

fn index(dialect: Dialect) -> usize {
    match dialect {
        Dialect::Sqlite => 0,
        Dialect::Postgres => 1,
        Dialect::Mysql => 2,
    }
}

/// Where a function name appears.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Position {
    /// In an expression.
    Scalar,
    /// In `FROM`, where it produces rows.
    Table,
}

fn refused(name: &str, why: &str) -> ServiceError {
    ServiceError::new(
        ErrorCode::SqlFunctionNotApproved,
        format!("The function {} is not allowed: {why}.", echo(name)),
    )
}

fn is_pg_catalog(schema: &Ident) -> bool {
    if schema.quote_style.is_some() {
        schema.value == "pg_catalog"
    } else {
        schema.value.eq_ignore_ascii_case("pg_catalog")
    }
}

/// Whether `name` is an approved scalar function for the dialect.
pub(crate) fn is_approved(dialect: Dialect, name: &str) -> bool {
    SCALAR[index(dialect)].contains(name)
}

/// Full-text functions choose columns by number or by search text, so no argument tells which
/// column they read. Every call counts as reading all of them, however it is written.
pub(crate) fn reads_every_column(dialect: Dialect, name: &str) -> bool {
    dialect == Dialect::Sqlite && matches!(name, "match" | "bm25" | "highlight" | "snippet")
}

/// Checks the function an operator calls (`LIKE`, `REGEXP`, `GLOB`, `MATCH`, `->`).
pub(crate) fn operator(dialect: Dialect, name: &str) -> Result<String, ServiceError> {
    if is_approved(dialect, name) {
        Ok(name.to_owned())
    } else {
        Err(refused(
            name,
            "the operator that calls it is not on the approved list",
        ))
    }
}

/// Returns the normalised function name when the call is approved for this dialect.
///
/// Schema-qualified names are refused, except `pg_catalog.` on PostgreSQL where it names the
/// built-in function. A quoted PostgreSQL name that is not already lower case is a different
/// function from the built-in one, so it is refused.
pub(crate) fn check(
    dialect: Dialect,
    name: &ObjectName,
    position: Position,
) -> Result<String, ServiceError> {
    let shown = name.to_string();
    let parts =
        plain_parts(name).ok_or_else(|| refused(&shown, "the name is not a plain identifier"))?;
    let Some(last) = parts.last() else {
        return Err(refused(&shown, "the name is empty"));
    };
    match (dialect, parts.len()) {
        (_, 1) => {}
        (Dialect::Postgres, 2) if is_pg_catalog(parts[0]) => {}
        _ => {
            return Err(refused(
                &shown,
                "only built-in functions can be called, not ones in a schema",
            ));
        }
    }
    if dialect == Dialect::Postgres
        && last.quote_style.is_some()
        && last.value != last.value.to_ascii_lowercase()
    {
        return Err(refused(
            &shown,
            "this spelling is not the built-in function",
        ));
    }
    let normal = last.value.to_ascii_lowercase();
    let approved = match position {
        Position::Scalar => &SCALAR[index(dialect)],
        Position::Table => &TABLE[index(dialect)],
    };
    if approved.contains(normal.as_str()) {
        Ok(normal)
    } else if position == Position::Table && SCALAR[index(dialect)].contains(normal.as_str()) {
        Err(refused(&shown, "it cannot be used as a table"))
    } else {
        Err(refused(&shown, "it is not on the approved list"))
    }
}
