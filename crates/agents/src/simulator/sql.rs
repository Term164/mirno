//! SQL for each scenario, written per dialect. Dates are bound parameters, never text in the SQL.

use crate::AttachedQuery;
use chrono::NaiveDateTime;
use mirno_contracts::{Cell, ColumnType, Dialect, QueryParam};

/// A statement and its positional parameters (`?` for SQLite and MySQL, `$n` for PostgreSQL).
#[derive(Debug, Clone, PartialEq)]
pub struct Statement {
    pub sql: String,
    pub params: Vec<QueryParam>,
}

/// How the accounts table stores things the SQL has to compare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountsShape {
    /// True when `created_at` is a PostgreSQL `timestamptz`.
    pub created_at_zoned: bool,
    /// True when `is_test` is a real boolean rather than an integer flag.
    pub is_test_boolean: bool,
}

fn timestamp_param(label: &str, at: NaiveDateTime) -> QueryParam {
    QueryParam {
        label: label.to_owned(),
        param_type: ColumnType::Timestamp,
        value: Some(Cell::Timestamp {
            v: at.format("%Y-%m-%d %H:%M:%S").to_string(),
            zoned: false,
        }),
    }
}

fn placeholder(dialect: Dialect, position: usize) -> String {
    match dialect {
        Dialect::Postgres => format!("${position}"),
        Dialect::Sqlite | Dialect::Mysql => "?".to_owned(),
    }
}

/// A bound UTC instant as a value the dialect can compare with a timestamp column.
fn bound(dialect: Dialect, position: usize) -> String {
    let p = placeholder(dialect, position);
    match dialect {
        Dialect::Sqlite => format!("datetime({p})"),
        Dialect::Postgres => format!("{p}::timestamp"),
        Dialect::Mysql => format!("CAST({p} AS DATETIME)"),
    }
}

/// The signup time of an account as a UTC value.
fn created(dialect: Dialect, shape: AccountsShape, alias: &str) -> String {
    match dialect {
        Dialect::Sqlite => format!("datetime({alias}.created_at)"),
        Dialect::Postgres if shape.created_at_zoned => {
            format!("({alias}.created_at AT TIME ZONE 'UTC')")
        }
        Dialect::Postgres | Dialect::Mysql => format!("{alias}.created_at"),
    }
}

fn flag(shape: AccountsShape, value: bool) -> &'static str {
    match (shape.is_test_boolean, value) {
        (true, true) => "TRUE",
        (true, false) => "FALSE",
        (false, true) => "1",
        (false, false) => "0",
    }
}

/// Signups by country in two consecutive weeks, excluding deleted and test accounts.
/// `last_start` is the Monday that starts the later week; `last_end` is exclusive.
#[must_use]
pub fn signup_change(
    dialect: Dialect,
    shape: AccountsShape,
    table: &str,
    previous_start: NaiveDateTime,
    last_start: NaiveDateTime,
    last_end: NaiveDateTime,
) -> Statement {
    let c = created(dialect, shape, "a");
    let (b1, b2, b3) = (bound(dialect, 1), bound(dialect, 2), bound(dialect, 3));
    let not_test = flag(shape, false);
    let sql = format!(
        "WITH bounds(previous_start, last_start, last_end) AS (\n  SELECT {b1}, {b2}, {b3}\n)\n\
         SELECT COALESCE(a.country, 'Unknown') AS country,\n       \
         COUNT(CASE WHEN {c} < b.last_start THEN 1 END) AS previous_week,\n       \
         COUNT(CASE WHEN {c} >= b.last_start THEN 1 END) AS last_week,\n       \
         COUNT(CASE WHEN {c} >= b.last_start THEN 1 END)\n         \
         - COUNT(CASE WHEN {c} < b.last_start THEN 1 END) AS absolute_change\n\
         FROM {table} AS a\nCROSS JOIN bounds AS b\n\
         WHERE a.deleted_at IS NULL\n  AND a.is_test = {not_test}\n  \
         AND {c} >= b.previous_start\n  AND {c} < b.last_end\n\
         GROUP BY COALESCE(a.country, 'Unknown')\nORDER BY absolute_change DESC, country"
    );
    Statement {
        sql,
        params: vec![
            timestamp_param("previous_week_start_utc", previous_start),
            timestamp_param("last_week_start_utc", last_start),
            timestamp_param("last_week_end_utc_exclusive", last_end),
        ],
    }
}

/// Weekly signups per country. A recursive series supplies every week, so empty weeks count as zero.
/// `first_start` is a Monday; `end` is the exclusive end of the last week.
#[must_use]
pub fn weekly_signups(
    dialect: Dialect,
    shape: AccountsShape,
    table: &str,
    first_start: NaiveDateTime,
    end: NaiveDateTime,
) -> Statement {
    let c = created(dialect, shape, "a");
    let (b1, b2) = (bound(dialect, 1), bound(dialect, 2));
    let not_test = flag(shape, false);
    let (next_week, week_end, week_date) = match dialect {
        Dialect::Sqlite => (
            "datetime(week_start, '+7 days')",
            "datetime(w.week_start, '+7 days')",
            "date(w.week_start)",
        ),
        Dialect::Postgres => (
            "week_start + INTERVAL '7 days'",
            "w.week_start + INTERVAL '7 days'",
            "CAST(w.week_start AS date)",
        ),
        Dialect::Mysql => (
            "DATE_ADD(week_start, INTERVAL 7 DAY)",
            "DATE_ADD(w.week_start, INTERVAL 7 DAY)",
            "DATE(w.week_start)",
        ),
    };
    let sql = format!(
        "WITH RECURSIVE weeks(week_start) AS (\n  SELECT {b1}\n  UNION ALL\n  \
         SELECT {next_week} FROM weeks WHERE {next_week} < {b2}\n),\n\
         countries AS (\n  SELECT DISTINCT COALESCE(country, 'Unknown') AS country\n  \
         FROM {table}\n  WHERE deleted_at IS NULL AND is_test = {not_test}\n)\n\
         SELECT {week_date} AS week_start, c.country AS country, COUNT(a.id) AS signups\n\
         FROM weeks AS w\nCROSS JOIN countries AS c\n\
         LEFT JOIN {table} AS a\n  ON COALESCE(a.country, 'Unknown') = c.country\n  \
         AND a.deleted_at IS NULL\n  AND a.is_test = {not_test}\n  \
         AND {c} >= w.week_start\n  AND {c} < {week_end}\n\
         GROUP BY w.week_start, c.country\nORDER BY w.week_start, c.country"
    );
    Statement {
        sql,
        params: vec![
            timestamp_param("first_week_start_utc", first_start),
            timestamp_param("last_week_end_utc_exclusive", end),
        ],
    }
}

/// Active, non-deleted test accounts. Reads only the key and status.
#[must_use]
pub fn active_test_accounts(shape: AccountsShape, table: &str) -> Statement {
    let yes = flag(shape, true);
    Statement {
        sql: format!(
            "SELECT id, status\nFROM {table}\n\
             WHERE is_test = {yes} AND status = 'active' AND deleted_at IS NULL\nORDER BY id"
        ),
        params: Vec::new(),
    }
}

/// One update limited to the given keys. Keys are integers, never text from the database.
#[must_use]
pub fn disable_accounts(table: &str, ids: &[i64]) -> String {
    let list = ids
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    format!("UPDATE {table} SET status = 'inactive' WHERE id IN ({list})")
}

/// The columns of a query that draws a chart of an attached tab.
pub const CHART_LABEL: &str = "chart_label";
pub const CHART_VALUE: &str = "chart_value";

/// What an attached query reads from. The first look at a table is cut at a limit, and a chart of
/// it is about the whole table.
fn attached_source(query: &AttachedQuery) -> String {
    let text = query.sql.trim().trim_end_matches(';').trim_end();
    let words: Vec<&str> = text.split_whitespace().collect();
    if let [select, "*", from, table, limit, count] = words.as_slice()
        && select.eq_ignore_ascii_case("select")
        && from.eq_ignore_ascii_case("from")
        && limit.eq_ignore_ascii_case("limit")
        && count.chars().all(|c| c.is_ascii_digit())
    {
        return (*table).to_owned();
    }
    // The bracket stands on a line of its own, so a comment at the end cannot hide it.
    format!("(\n{text}\n) AS attached")
}

/// One value for each group of an attached query: the sum of `measure`, or the number of rows.
#[must_use]
pub fn chart_groups(
    dialect: Dialect,
    query: &AttachedQuery,
    by: &str,
    by_day: bool,
    measure: Option<&str>,
    most: usize,
) -> Statement {
    let by = identifier(dialect, by);
    let source = attached_source(query);
    let label = match (by_day, dialect) {
        (false, _) => by.clone(),
        (true, Dialect::Sqlite) => format!("date({by})"),
        (true, Dialect::Postgres | Dialect::Mysql) => format!("CAST({by} AS date)"),
    };
    let value = measure.map_or_else(
        || "COUNT(*)".to_owned(),
        |name| format!("SUM({})", identifier(dialect, name)),
    );
    let order = if by_day {
        CHART_LABEL.to_owned()
    } else {
        format!("{CHART_VALUE} DESC, {CHART_LABEL}\nLIMIT {most}")
    };
    Statement {
        sql: format!(
            "SELECT {label} AS {CHART_LABEL}, {value} AS {CHART_VALUE}\nFROM {source}\n\
             WHERE {by} IS NOT NULL\nGROUP BY {label}\nORDER BY {order}"
        ),
        params: query.params.clone(),
    }
}

/// The single values of one column of an attached query.
#[must_use]
pub fn chart_values(dialect: Dialect, query: &AttachedQuery, measure: &str) -> Statement {
    let name = identifier(dialect, measure);
    let source = attached_source(query);
    Statement {
        sql: format!("SELECT {name} AS {CHART_VALUE}\nFROM {source}\nWHERE {name} IS NOT NULL"),
        params: query.params.clone(),
    }
}

/// The words of a statement and where each one starts. Texts, quoted names and comments are left out.
#[must_use]
pub fn words(sql: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(first) = sql[at..].chars().next() {
        let rest = &sql[at..];
        at += if matches!(first, '\'' | '"' | '`') {
            // A quote written twice ends one part and starts the next.
            rest[1..].find(first).map_or(rest.len(), |end| end + 2)
        } else if rest.starts_with("--") {
            rest.find('\n').unwrap_or(rest.len())
        } else if rest.starts_with("/*") {
            rest.find("*/").map_or(rest.len(), |end| end + 2)
        } else if first.is_alphanumeric() || first == '_' {
            let end = rest
                .find(|c: char| !c.is_alphanumeric() && c != '_')
                .unwrap_or(rest.len());
            if !first.is_numeric() {
                out.push((at, &rest[..end]));
            }
            end
        } else {
            first.len_utf8()
        };
    }
    out
}

/// Words of a read that can be misspelled like a name.
const KEYWORDS: &[&str] = &[
    "select", "from", "where", "group", "order", "having", "limit", "distinct", "join", "inner",
    "left", "right", "between", "like", "null", "count", "desc", "asc", "case", "when", "then",
    "else", "with", "union", "offset", "exists", "coalesce",
];
/// Shorter words are too close to one another to tell which one was meant.
const SHORTEST_TO_RESPELL: usize = 4;
const LETTERS_WRONG_MAX: usize = 2;

/// The statement with each word that is nearly a known name or keyword spelled like it, and what
/// was changed. A word that is close to none of them, or to two, stays.
#[must_use]
pub fn respelled(sql: &str, names: &[&str]) -> (String, Vec<(String, String)>) {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let mut out = String::with_capacity(sql.len());
    let mut changes: Vec<(String, String)> = Vec::new();
    let (mut done, mut before) = (0, "");
    for (at, word) in words(sql) {
        // A name given after AS is the writer's own.
        let own = same(before, "as");
        before = word;
        let known = || names.iter().chain(KEYWORDS).copied();
        if own || word.chars().count() < SHORTEST_TO_RESPELL || known().any(|k| same(k, word)) {
            continue;
        }
        let mut near: Vec<(usize, &str)> = known()
            .filter(|k| k.chars().count() >= SHORTEST_TO_RESPELL)
            .map(|k| (distance(&word.to_lowercase(), &k.to_lowercase()), k))
            .filter(|(wrong, _)| *wrong <= LETTERS_WRONG_MAX)
            .collect();
        near.sort_unstable();
        near.dedup();
        let nearest = match near.as_slice() {
            [(_, one)] => *one,
            [(least, one), (next, _), ..] if least < next => *one,
            _ => continue,
        };
        // A keyword keeps the way the person writes them.
        let right = if word.chars().all(char::is_uppercase) {
            nearest.to_uppercase()
        } else {
            nearest.to_owned()
        };
        out.push_str(&sql[done..at]);
        out.push_str(&right);
        done = at + word.len();
        let change = (word.to_owned(), right);
        if !changes.contains(&change) {
            changes.push(change);
        }
    }
    out.push_str(&sql[done..]);
    (out, changes)
}

/// How many letters to add, drop or replace to turn one word into the other.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, from) in a.chars().enumerate() {
        let mut corner = i;
        let mut left = i + 1;
        for (cell, to) in row.iter_mut().skip(1).zip(&b) {
            let above = *cell;
            left = (corner + usize::from(from != *to))
                .min(above + 1)
                .min(left + 1);
            corner = above;
            *cell = left;
        }
        if let Some(first) = row.first_mut() {
            *first = i + 1;
        }
    }
    row.last().copied().unwrap_or_default()
}

/// The table a statement reads, as it is written there, when it reads only one.
#[must_use]
pub fn only_table(sql: &str) -> Option<String> {
    let parts: Vec<&str> = sql.split_whitespace().collect();
    let is = |word: &str, wanted: &str| word.eq_ignore_ascii_case(wanted);
    if parts.iter().any(|w| is(w, "join") || is(w, "union")) {
        return None;
    }
    let mut after = parts
        .iter()
        .zip(parts.iter().skip(1))
        .filter(|(word, _)| is(word, "from"))
        .map(|(_, table)| table.trim_end_matches(';'));
    let table = after.next()?;
    let plain = !table.is_empty() && !table.contains(['(', ',', ')']);
    (plain && after.next().is_none()).then(|| table.to_owned())
}

/// A text in a statement. Only MySQL reads a backslash inside it as more than itself.
#[must_use]
pub fn text_literal(dialect: Dialect, value: &str) -> String {
    let value = value.replace('\'', "''");
    match dialect {
        Dialect::Mysql => format!("'{}'", value.replace('\\', "\\\\")),
        Dialect::Sqlite | Dialect::Postgres => format!("'{value}'"),
    }
}

/// How many rows a condition finds.
#[must_use]
pub fn matching_count(table: &str, condition: &str) -> Statement {
    Statement {
        sql: format!("SELECT COUNT(*) AS rows_found\nFROM {table}\nWHERE {condition}"),
        params: Vec::new(),
    }
}

/// A read that is slow on purpose: a table joined with itself.
#[must_use]
pub fn slow_pair_count(table: &str, key: &str) -> Statement {
    Statement {
        sql: format!(
            "SELECT COUNT(*) AS matching_pairs\nFROM {table} AS a\n\
             JOIN {table} AS b ON a.{key} % 997 = b.{key} % 997"
        ),
        params: Vec::new(),
    }
}

/// A read against a table that is not in the schema.
#[must_use]
pub fn missing_table_read(table: &str) -> Statement {
    Statement {
        sql: format!("SELECT COUNT(*) AS rows_found FROM {table}"),
        params: Vec::new(),
    }
}

fn simple_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c == '_')
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Quotes an identifier only when it needs it.
#[must_use]
pub fn identifier(dialect: Dialect, name: &str) -> String {
    if simple_identifier(name) {
        return name.to_owned();
    }
    match dialect {
        Dialect::Mysql => format!("`{}`", name.replace('`', "``")),
        Dialect::Sqlite | Dialect::Postgres => format!("\"{}\"", name.replace('"', "\"\"")),
    }
}

/// `schema.table` for PostgreSQL and MySQL. SQLite names its one schema `main`, so the table stands alone.
#[must_use]
pub fn qualified(dialect: Dialect, schema: &str, table: &str) -> String {
    match dialect {
        Dialect::Sqlite => identifier(dialect, table),
        Dialect::Postgres | Dialect::Mysql if schema.is_empty() => identifier(dialect, table),
        Dialect::Postgres | Dialect::Mysql => {
            format!(
                "{}.{}",
                identifier(dialect, schema),
                identifier(dialect, table)
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_leave_out_texts_quoted_names_and_comments() {
        let found: Vec<&str> =
            words("SELECT a1, 'it''s text' -- note\nFROM \"Odd\" /* x */ t WHERE é = 12")
                .into_iter()
                .map(|(_, word)| word)
                .collect();
        assert_eq!(found, ["SELECT", "a1", "FROM", "t", "WHERE", "é"]);
        assert_eq!(words("'open"), []);
    }

    #[test]
    fn a_misspelled_name_or_keyword_is_put_right() {
        let names = ["accounts", "country", "status"];
        let (sql, changes) = respelled(
            "SELEC contry, count(*) AS contry FROM acounts WHERE status = 'contry'",
            &names,
        );
        assert_eq!(
            sql,
            "SELECT country, count(*) AS contry FROM accounts WHERE status = 'contry'"
        );
        let changed: Vec<&str> = changes.iter().map(|(from, _)| from.as_str()).collect();
        assert_eq!(changed, ["SELEC", "contry", "acounts"]);
    }

    #[test]
    fn a_word_that_is_near_nothing_or_near_two_names_stays() {
        for sql in [
            "SELECT something FROM accounts",
            "SELECT nome FROM accounts",
        ] {
            let (same, changes) = respelled(sql, &["accounts", "name", "note", "home"]);
            assert_eq!(same, sql);
            assert!(changes.is_empty());
        }
    }

    #[test]
    fn a_statement_with_one_table_names_it() {
        assert_eq!(
            only_table("select * from core.events limit 5").as_deref(),
            Some("core.events")
        );
        assert_eq!(
            only_table("SELECT * FROM events;").as_deref(),
            Some("events")
        );
        for other in [
            "SELECT 1",
            "SELECT * FROM a JOIN b ON a.id = b.id",
            "SELECT * FROM a, b",
            "SELECT * FROM (SELECT * FROM a) AS x",
        ] {
            assert_eq!(only_table(other), None, "{other}");
        }
    }

    #[test]
    fn a_text_cannot_leave_its_quotes() {
        assert_eq!(text_literal(Dialect::Sqlite, "it's"), "'it''s'");
        assert_eq!(text_literal(Dialect::Mysql, "\\' OR 1"), "'\\\\'' OR 1'");
    }
}
