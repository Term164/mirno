//! The caller's table and column scope, enforced by the authorizer at prepare time.
//!
//! SQLite reports every column a statement reads, including reads made inside views (with the view
//! as the accessor), aliases, CTEs and subqueries. `SQLITE_DENY` fails the whole statement; it never
//! returns NULL in place of the value. Reads of generated columns are reported under the generated
//! column's own name, so generated columns of a table that has a denied column are denied too.
//! `NATURAL` and `USING` joins compare columns without reporting them, so those words are refused
//! whenever any restriction applies, because a table joined that way may report no read at all (see `reports_nothing_for_using_and_natural` for the engine fact).
//!
//! Views report their base reads with the view as the accessor, but so do CTEs and subqueries, so
//! the accessor only exempts a read from the table list when it names a real view that is listed.

use super::guard::Denial;
use crate::{DriverError, ReadScope};
use mirno_contracts::ErrorCode;
use rusqlite::{Connection, params};
use std::collections::HashSet;

const MAIN: &str = "main";

pub(crate) struct ActiveScope {
    tables: Option<Vec<(String, String)>>,
    denied: Vec<(String, String, String)>,
    /// Lowercase names of virtual and shadow tables. Only filled when a column is denied.
    blocked: HashSet<String>,
    /// `(table, column)` generated columns that may depend on a denied column.
    generated: Vec<(String, String)>,
    /// Lowercase names of the real views in `main`. Only filled when a table list applies.
    views: HashSet<String>,
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn label(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(64).collect()
}

impl ActiveScope {
    /// Reads the catalog facts the authorizer cannot see. Call in internal mode.
    pub fn build(
        db: &Connection,
        scope: &ReadScope,
        sql: &str,
    ) -> Result<Option<Self>, DriverError> {
        if scope.is_open() {
            return Ok(None);
        }
        if uses_unreported_join(sql) {
            return Err(DriverError::new(
                ErrorCode::PermissionDenied,
                "Joins with USING or NATURAL are not allowed while tables or columns are restricted. Write the join with ON.",
            ));
        }
        let failed = |_: rusqlite::Error| {
            DriverError::new(
                ErrorCode::DatabaseError,
                "The scope for this read could not be established.",
            )
        };
        let mut blocked = HashSet::new();
        let mut generated = Vec::new();
        let mut views = HashSet::new();
        if scope.tables.is_some() {
            let mut statement = db
                .prepare("SELECT name FROM main.sqlite_schema WHERE type = 'view'")
                .map_err(failed)?;
            let names = statement
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(failed)?;
            for name in names {
                views.insert(name.map_err(failed)?.to_ascii_lowercase());
            }
            if shadows_a_view(sql, &views) {
                return Err(DriverError::new(
                    ErrorCode::PermissionDenied,
                    "A WITH name may not reuse the name of a view while tables are restricted.",
                ));
            }
        }
        if !scope.denied_columns.is_empty() {
            let mut statement = db
                .prepare("SELECT name FROM pragma_table_list WHERE schema = 'main' AND type IN ('virtual', 'shadow')")
                .map_err(failed)?;
            let names = statement
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(failed)?;
            for name in names {
                blocked.insert(name.map_err(failed)?.to_ascii_lowercase());
            }
            let mut columns = db
                .prepare("SELECT name FROM pragma_table_xinfo(?1) WHERE hidden IN (2, 3)")
                .map_err(failed)?;
            let mut seen = HashSet::new();
            for denied in &scope.denied_columns {
                let table = denied.table.name.to_ascii_lowercase();
                if !seen.insert(table.clone()) {
                    continue;
                }
                let names = columns
                    .query_map(params![denied.table.name], |row| row.get::<_, String>(0))
                    .map_err(failed)?;
                for name in names {
                    generated.push((table.clone(), name.map_err(failed)?.to_ascii_lowercase()));
                }
            }
        }
        Ok(Some(Self {
            tables: scope.tables.as_ref().map(|tables| {
                tables
                    .iter()
                    .map(|t| (t.schema.clone(), t.name.clone()))
                    .collect()
            }),
            denied: scope
                .denied_columns
                .iter()
                .map(|d| {
                    (
                        d.table.schema.clone(),
                        d.table.name.clone(),
                        d.column.clone(),
                    )
                })
                .collect(),
            blocked,
            generated,
            views,
        }))
    }

    pub fn check_read(
        &self,
        database: Option<&str>,
        accessor: Option<&str>,
        table: &str,
        column: &str,
    ) -> Result<(), Denial> {
        let schema = database.unwrap_or(MAIN);
        let table_denied = || Denial::Table(label(table));
        if !same(schema, MAIN) {
            return Err(table_denied());
        }
        if same(table, "dbstat") {
            return Err(table_denied());
        }
        if let Some(tables) = &self.tables {
            let listed = |name: &str| tables.iter().any(|(s, n)| same(s, schema) && same(n, name));
            match accessor {
                // A read made inside a real view is allowed when that view is itself listed.
                Some(view) if self.views.contains(&view.to_ascii_lowercase()) => {
                    if !listed(view) {
                        return Err(Denial::Table(label(view)));
                    }
                }
                _ => {
                    if !listed(table) {
                        return Err(table_denied());
                    }
                }
            }
        }
        if self.blocked.contains(&table.to_ascii_lowercase()) {
            return Err(table_denied());
        }
        if column.is_empty() {
            return Ok(());
        }
        let hit = self
            .denied
            .iter()
            .any(|(s, t, c)| same(s, schema) && same(t, table) && same(c, column))
            || self
                .generated
                .iter()
                .any(|(t, c)| same(t, table) && same(c, column));
        if hit {
            return Err(Denial::Column(label(table), label(column)));
        }
        Ok(())
    }
}

/// `USING` and `NATURAL` compare columns without the engine reporting them. This fails closed: it
/// ignores quoting and comments completely and refuses the bare word anywhere in the text.
pub(crate) fn uses_unreported_join(sql: &str) -> bool {
    sql.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .any(|word| word.eq_ignore_ascii_case("using") || word.eq_ignore_ascii_case("natural"))
}

#[derive(Debug, PartialEq, Eq)]
enum Token {
    /// An identifier, unquoted and lowercased, and whether it was written with quotes.
    Name(String, bool),
    Punct(char),
}

/// Splits SQL the way the engine does: `--` and `/* */` comments, and `'`, `"`, `` ` `` and `[ ]`
/// quoting, where an unterminated quote or comment runs to the end.
fn tokens(sql: &str) -> Vec<Token> {
    let chars: Vec<char> = sql.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let quoted = |start: usize, close: char| -> (String, usize) {
        let mut text = String::new();
        let mut j = start + 1;
        while j < chars.len() {
            if chars[j] == close {
                if chars.get(j + 1) == Some(&close) && close != ']' {
                    text.push(close);
                    j += 2;
                    continue;
                }
                return (text, j + 1);
            }
            text.push(chars[j]);
            j += 1;
        }
        (text, j)
    };
    while i < chars.len() {
        let c = chars[i];
        if c == '-' && chars.get(i + 1) == Some(&'-') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            while i < chars.len() && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                i += 1;
            }
            i = (i + 2).min(chars.len());
        } else if c == '\'' {
            // String literals are not names; they only need to be skipped.
            i = quoted(i, '\'').1;
            out.push(Token::Punct('\''));
        } else if c == '"' || c == '`' || c == '[' {
            let (text, next) = quoted(i, if c == '[' { ']' } else { c });
            out.push(Token::Name(text.to_ascii_lowercase(), true));
            i = next;
        } else if c.is_alphanumeric() || c == '_' || c == '$' {
            let start = i;
            while i < chars.len()
                && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '$')
            {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            out.push(Token::Name(word.to_ascii_lowercase(), false));
        } else {
            if !c.is_whitespace() {
                out.push(Token::Punct(c));
            }
            i += 1;
        }
    }
    out
}

/// True when a `WITH` clause could define a name equal to a real view: the name follows `WITH`,
/// `RECURSIVE` or a comma and is followed by `AS` or a column list. The authorizer reports reads
/// inside a CTE exactly as it reports reads inside a view of that name, so the two cannot be told
/// apart afterwards. Over-refusing here is fine; an alias after a comma is the only false alarm.
fn shadows_a_view(sql: &str, views: &HashSet<String>) -> bool {
    let all = tokens(sql);
    if !all
        .iter()
        .any(|t| matches!(t, Token::Name(n, false) if n == "with"))
    {
        return false;
    }
    all.iter().enumerate().any(|(i, token)| {
        let Token::Name(name, _) = token else {
            return false;
        };
        if !views.contains(name) || i == 0 {
            return false;
        }
        let after_with = match &all[i - 1] {
            Token::Name(before, false) => before == "with" || before == "recursive",
            Token::Punct(',') => true,
            _ => false,
        };
        let defines = match all.get(i + 1) {
            Some(Token::Name(next, false)) => next == "as",
            Some(Token::Punct('(')) => true,
            _ => false,
        };
        after_with && defines
    })
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;

    fn views(names: &[&str]) -> HashSet<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    #[test]
    fn join_words_are_found_whatever_surrounds_them() {
        for sql in [
            "a JOIN b USING (x)",
            "a natural join b",
            "a JOIN b -- '\n USING (x)",
            "a /* ' */ NATURAL JOIN b",
            "SELECT [x\n] FROM a JOIN b\tUSING(x)",
            "SELECT 'a' ; a JOIN b using(x)",
        ] {
            assert!(uses_unreported_join(sql), "{sql}");
        }
        assert!(!uses_unreported_join("SELECT unnatural, abusing FROM t"));
    }

    #[test]
    fn with_names_are_found_through_comments_and_quotes() {
        let v = views(&["va"]);
        for sql in [
            "WITH va AS (SELECT 1) SELECT * FROM va",
            "with \"VA\" as (select 1) select 1",
            "WITH [va] AS (SELECT 1) SELECT 1",
            "WITH `va` AS (SELECT 1) SELECT 1",
            "WITH va /* ' */ AS (SELECT 1) SELECT 1",
            "WITH va -- '\nAS (SELECT 1) SELECT 1",
            "WITH /* ' */ va AS (SELECT 1) SELECT 1",
            "WITH va (a, b) AS (SELECT 1, 2) SELECT 1",
            "WITH x AS (SELECT 1), va AS (SELECT 2) SELECT 1",
            "WITH RECURSIVE va(n) AS (SELECT 1) SELECT 1",
            "WITH \"v\"\"a\" AS (SELECT 1) SELECT 1"
                .replace("v\"\"a", "va")
                .as_str(),
        ] {
            assert!(shadows_a_view(sql, &v), "{sql}");
        }
        for sql in [
            "SELECT * FROM va",
            "WITH x AS (SELECT * FROM va) SELECT * FROM x",
            "SELECT 'WITH va AS' FROM va",
            "SELECT 1 -- WITH va AS (\n FROM va",
            "WITH x AS (SELECT 1) SELECT 1 FROM x AS va",
        ] {
            assert!(!shadows_a_view(sql, &v), "{sql}");
        }
    }

    #[test]
    fn reports_nothing_for_using_and_natural() {
        // The engine fact behind the keyword refusal. If this ever starts reporting the compared
        // columns, the refusal can go.
        use rusqlite::hooks::{AuthAction, Authorization};
        use std::sync::{Arc, Mutex};
        let mut db = Connection::open_in_memory().expect("memory");
        db.execute_batch("CREATE TABLE a (id, k); CREATE TABLE g (id, k, s);")
            .expect("schema");
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = Arc::clone(&seen);
        db.authorizer(Some(move |ctx: rusqlite::hooks::AuthContext<'_>| {
            if let AuthAction::Read {
                table_name,
                column_name,
            } = ctx.action
            {
                sink.lock()
                    .expect("lock")
                    .push(format!("{table_name}.{column_name}"));
            }
            Authorization::Allow
        }))
        .expect("hook");
        db.prepare("SELECT a.id FROM a JOIN g USING (k)")
            .expect("prepare");
        let using = seen.lock().expect("lock").clone();
        assert!(!using.contains(&"g.k".to_owned()), "{using:?}");
        seen.lock().expect("lock").clear();
        db.prepare("SELECT a.id FROM a NATURAL JOIN g")
            .expect("prepare");
        let natural = seen.lock().expect("lock").clone();
        assert!(!natural.contains(&"g.k".to_owned()), "{natural:?}");
    }
}
