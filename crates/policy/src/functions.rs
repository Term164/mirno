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

/// What SQLite's `pragma_function_list` holds, less what is left out on purpose. Checked against
/// the engine by `sqlite_names_are_functions_of_the_engine` in the driver tests.
const SQLITE_SCALAR: &[&str] = &[
    "count",
    "sum",
    "avg",
    "min",
    "max",
    "total",
    "group_concat",
    "string_agg",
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
    "coalesce",
    "nullif",
    "ifnull",
    "iif",
    "if",
    "lower",
    "upper",
    "length",
    "octet_length",
    "substr",
    "substring",
    "trim",
    "ltrim",
    "rtrim",
    "replace",
    "concat",
    "concat_ws",
    "instr",
    "char",
    "hex",
    "unhex",
    "quote",
    "soundex",
    "unicode",
    "abs",
    "round",
    "sign",
    "random",
    "current_date",
    "current_time",
    "current_timestamp",
    "date",
    "time",
    "datetime",
    "strftime",
    "julianday",
    "unixepoch",
    "timediff",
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
    "format",
    "printf",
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
];

/// Functions of `pg_catalog`, less what is left out on purpose, and the names that are grammar
/// (`POSTGRES_GRAMMAR`). Checked against `pg_proc` by a driver test that needs a server.
const POSTGRES_SCALAR: &[&str] = &[
    "count",
    "sum",
    "avg",
    "min",
    "max",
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
    "coalesce",
    "nullif",
    "greatest",
    "least",
    "lower",
    "upper",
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
    "position",
    "ascii",
    "char",
    "starts_with",
    "abs",
    "ceil",
    "ceiling",
    "floor",
    "round",
    "trunc",
    "sign",
    "sqrt",
    "cbrt",
    "power",
    "pow",
    "exp",
    "ln",
    "log",
    "log10",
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
    "gcd",
    "lcm",
    "factorial",
    "width_bucket",
    "now",
    "current_date",
    "current_time",
    "current_timestamp",
    "localtime",
    "localtimestamp",
    "date",
    "time",
    "timestamp",
    "date_add",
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
    "extract",
    "json_object",
    "json_array_length",
    "format",
    "lpad",
    "rpad",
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

/// Built-in functions of MySQL 8.4, less what is left out on purpose, plus the operators that run
/// the function of the same name.
const MYSQL_SCALAR: &[&str] = &[
    "count",
    "sum",
    "avg",
    "min",
    "max",
    "group_concat",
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
    "coalesce",
    "nullif",
    "greatest",
    "least",
    "ifnull",
    "if",
    "isnull",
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
    "abs",
    "ceil",
    "ceiling",
    "floor",
    "round",
    "truncate",
    "sign",
    "sqrt",
    "power",
    "pow",
    "exp",
    "ln",
    "log",
    "log10",
    "log2",
    "mod",
    "sin",
    "cos",
    "tan",
    "cot",
    "asin",
    "acos",
    "atan",
    "atan2",
    "degrees",
    "radians",
    "pi",
    "rand",
    "now",
    "current_date",
    "current_time",
    "current_timestamp",
    "localtime",
    "localtimestamp",
    "date",
    "time",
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
    "timediff",
    "extract",
    "json_extract",
    "json_object",
    "json_array",
    "json_type",
    "json_valid",
    "json_set",
    "json_insert",
    "json_replace",
    "json_remove",
    "json_quote",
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
    "lpad",
    "rpad",
    "like",
    "regexp",
    "rlike",
    "format",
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
    "ord",
    "charset",
    "collation",
    "json_storage_size",
];

/// Names in `POSTGRES_SCALAR` that PostgreSQL's grammar reads, so the catalog has no function of
/// that name. Each is also a name a user-defined function could take, which the driver checks.
const POSTGRES_GRAMMAR: &[&str] = &[
    "coalesce",
    "greatest",
    "least",
    "nullif",
    "trim",
    "current_date",
    "current_time",
    "current_timestamp",
    "localtime",
    "localtimestamp",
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

const SQLITE_TABLE: &[&str] = &["json_each", "json_tree", "jsonb_each", "jsonb_tree"];

/// The approved names of one dialect.
struct FunctionSets {
    scalar: HashSet<&'static str>,
    table: HashSet<&'static str>,
}

fn collect(scalar: &[&'static str], table: &[&'static str]) -> FunctionSets {
    FunctionSets {
        scalar: scalar.iter().copied().collect(),
        table: table.iter().copied().collect(),
    }
}

static SQLITE: LazyLock<FunctionSets> = LazyLock::new(|| collect(SQLITE_SCALAR, SQLITE_TABLE));
static POSTGRES: LazyLock<FunctionSets> =
    LazyLock::new(|| collect(POSTGRES_SCALAR, POSTGRES_TABLE));
static MYSQL: LazyLock<FunctionSets> = LazyLock::new(|| collect(MYSQL_SCALAR, &[]));

fn sets(dialect: Dialect) -> &'static FunctionSets {
    match dialect {
        Dialect::Sqlite => &SQLITE,
        Dialect::Postgres => &POSTGRES,
        Dialect::Mysql => &MYSQL,
    }
}

/// Every name approved for the dialect, as a scalar or as a table, in sorted order.
pub(crate) fn approved_names(dialect: Dialect) -> Vec<&'static str> {
    let sets = sets(dialect);
    let mut all: Vec<&'static str> = sets
        .scalar
        .iter()
        .chain(sets.table.iter())
        .copied()
        .collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// Names approved as a table function in `FROM`, in sorted order.
pub(crate) fn table_names(dialect: Dialect) -> Vec<&'static str> {
    let mut all: Vec<&'static str> = sets(dialect).table.iter().copied().collect();
    all.sort_unstable();
    all
}

/// Approved names that the dialect's grammar reads, so no function of that name is built in.
pub(crate) fn grammar_names(dialect: Dialect) -> &'static [&'static str] {
    match dialect {
        Dialect::Postgres => POSTGRES_GRAMMAR,
        Dialect::Sqlite | Dialect::Mysql => &[],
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
    sets(dialect).scalar.contains(name)
}

/// Approved PostgreSQL functions that accept a whole row. `t.f` stands for `f(t)`, so these show
/// every column of `t` (as JSON, as text or as an array) however the grants read. A test against
/// the server lists every approved function whose argument can be a row, and each is either here
/// or in [`ROW_INERT`].
pub(crate) const ROW_READERS: &[&str] = &[
    "any_value",
    "array_agg",
    "concat",
    "first_value",
    "json_agg",
    "json_build_array",
    "json_build_object",
    "jsonb_agg",
    "jsonb_agg_strict",
    "jsonb_build_array",
    "jsonb_build_object",
    "lag",
    "last_value",
    "lead",
    "max",
    "min",
    "mode",
    "quote_literal",
    "quote_nullable",
    "row_to_json",
    "to_json",
    "to_jsonb",
];

/// Approved PostgreSQL functions that accept a row and return nothing of it: they count it, give
/// its type or rank.
pub(crate) const ROW_INERT: &[&str] = &[
    "count",
    "cume_dist",
    "dense_rank",
    "num_nonnulls",
    "num_nulls",
    "percent_rank",
    "pg_typeof",
    "rank",
];

/// Whether `name` after a dot, as in `x.name`, is an approved function that cannot show more than
/// the value it is applied to. Such a name needs no look at the columns.
pub(crate) fn reads_one_value(name: &str) -> bool {
    is_approved(Dialect::Postgres, name) && !ROW_READERS.contains(&name)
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
            "an operator calls it, and it is not among the built-in functions that Mirno knows to only read",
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
        Position::Scalar => &sets(dialect).scalar,
        Position::Table => &sets(dialect).table,
    };
    if approved.contains(normal.as_str()) {
        Ok(normal)
    } else if position == Position::Table && sets(dialect).scalar.contains(normal.as_str()) {
        Err(refused(&shown, "it cannot be used as a table"))
    } else {
        Err(refused(
            &shown,
            "it is not among the built-in functions that Mirno knows to only read",
        ))
    }
}
