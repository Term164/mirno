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
use crate::{DeniedColumn, DriverError, ReadScope};
use mirno_contracts::{ErrorCode, TableRef};
use rusqlite::{Connection, params};
use std::collections::HashSet;

const MAIN: &str = "main";

/// Table-valued functions the policy approves in `FROM`. The authorizer reports a read of each as
/// if it were a table, but they hold no stored data: what they return comes from their arguments,
/// and a column an argument reads is reported on its own.
const TABLE_FUNCTIONS: &[&str] = &["json_each", "json_tree", "jsonb_each", "jsonb_tree"];

pub(crate) struct ActiveScope {
    /// Lowercase names of the approved table functions that no real table, view or virtual table
    /// in `main` replaces. A real object of the same name is read as the table it is.
    functions: HashSet<String>,
    tables: Option<Vec<(String, String)>>,
    denied: Vec<DeniedColumn>,
    /// Lowercase names of virtual and shadow tables. Only filled when a column is denied.
    blocked: HashSet<String>,
    /// `(table, column)` generated columns that may depend on a denied column.
    generated: Vec<(String, String)>,
    /// Lowercase names of the real views in `main`.
    views: HashSet<String>,
    /// Lowercase names of views whose definition uses `USING` or `NATURAL`, or cannot be read.
    unreportable: HashSet<String>,
    /// `PRAGMA schema_version` the facts above were read under.
    schema_version: i64,
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn label(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(64).collect()
}

/// What the authorizer cannot see: the views in `main`, split by whether their body can be judged.
struct Views {
    all: HashSet<String>,
    unreportable: HashSet<String>,
}

fn catalog_failed(_: rusqlite::Error) -> DriverError {
    DriverError::new(
        ErrorCode::DatabaseError,
        "The scope for this read could not be established.",
    )
}

/// The first column of a query, as lowercase names.
fn lowercase_names(db: &Connection, sql: &str) -> Result<Vec<String>, DriverError> {
    let mut statement = db.prepare(sql).map_err(catalog_failed)?;
    let names = statement
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(catalog_failed)?;
    names
        .map(|name| name.map(|n| n.to_ascii_lowercase()).map_err(catalog_failed))
        .collect()
}

/// The approved table functions that no real table, view or virtual table in `main` replaces.
fn unshadowed_functions(db: &Connection) -> Result<HashSet<String>, DriverError> {
    let mut functions: HashSet<String> = TABLE_FUNCTIONS
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    for name in lowercase_names(
        db,
        "SELECT name FROM pragma_table_list WHERE schema = 'main'",
    )? {
        functions.remove(&name);
    }
    Ok(functions)
}

fn read_views(db: &Connection) -> Result<Views, DriverError> {
    // A view body compares columns the same way a statement does, so a definition that uses
    // USING or NATURAL can read a restricted column or table with nothing reported.
    let mut statement = db
        .prepare("SELECT name, sql FROM main.sqlite_schema WHERE type = 'view'")
        .map_err(catalog_failed)?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })
        .map_err(catalog_failed)?;
    let mut views = Views {
        all: HashSet::new(),
        unreportable: HashSet::new(),
    };
    for row in rows {
        let (name, definition) = row.map_err(catalog_failed)?;
        let name = name.to_ascii_lowercase();
        if definition.as_deref().is_none_or(uses_unreported_join) {
            views.unreportable.insert(name.clone());
        }
        views.all.insert(name);
    }
    Ok(views)
}

/// The authorizer reports reads inside a CTE exactly as it reports reads inside a view of the same
/// name, so a CTE could borrow a listed view's exemption. Names cannot be lexed reliably (a string
/// literal is accepted as a CTE name), so with any listed view the keyword is refused outright.
fn refuse_with_beside_listed_views(
    tables: &[TableRef],
    views: &HashSet<String>,
    sql: &str,
) -> Result<(), DriverError> {
    let listed_view = tables.iter().any(|t| {
        t.schema.eq_ignore_ascii_case(MAIN) && views.contains(&t.name.to_ascii_lowercase())
    });
    if listed_view && contains_word(sql, "with") {
        return Err(DriverError::new(
            ErrorCode::PermissionDenied,
            "WITH cannot be combined with granted views. Use a subquery instead.",
        ));
    }
    Ok(())
}

/// `(table, column)` of every generated column in a table that may hold a denied column.
fn generated_columns(
    db: &Connection,
    denied: &[DeniedColumn],
) -> Result<Vec<(String, String)>, DriverError> {
    let mut tables: HashSet<String> = denied
        .iter()
        .filter_map(|d| d.table.as_ref())
        .map(|t| t.name.to_ascii_lowercase())
        .collect();
    tables.extend(tables_with_any(db, denied).map_err(catalog_failed)?);
    let mut columns = db
        .prepare("SELECT name FROM pragma_table_xinfo(?1) WHERE hidden IN (2, 3)")
        .map_err(catalog_failed)?;
    let mut generated = Vec::new();
    for table in tables {
        let names = columns
            .query_map(params![table], |row| row.get::<_, String>(0))
            .map_err(catalog_failed)?;
        for name in names {
            generated.push((
                table.clone(),
                name.map_err(catalog_failed)?.to_ascii_lowercase(),
            ));
        }
    }
    Ok(generated)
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
        let functions = unshadowed_functions(db)?;
        let schema_version: i64 = db
            .query_row("PRAGMA schema_version", [], |row| row.get(0))
            .map_err(catalog_failed)?;
        let views = read_views(db)?;
        if let Some(tables) = &scope.tables {
            refuse_with_beside_listed_views(tables, &views.all, sql)?;
        }
        let mut blocked = HashSet::new();
        let mut generated = Vec::new();
        if !scope.denied_columns.is_empty() {
            blocked = lowercase_names(
                db,
                "SELECT name FROM pragma_table_list WHERE schema = 'main' AND type IN ('virtual', 'shadow')",
            )?
            .into_iter()
            .collect();
            generated = generated_columns(db, &scope.denied_columns)?;
        }
        Ok(Some(Self {
            tables: scope.tables.as_ref().map(|tables| {
                tables
                    .iter()
                    .map(|t| (t.schema.clone(), t.name.clone()))
                    .collect()
            }),
            denied: scope.denied_columns.clone(),
            functions,
            blocked,
            generated,
            views: views.all,
            unreportable: views.unreportable,
            schema_version,
        }))
    }

    pub fn schema_version(&self) -> i64 {
        self.schema_version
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
        if self.functions.contains(&table.to_ascii_lowercase()) {
            return Ok(());
        }
        // Statistics tables hold sampled values, the schema table holds SQL text with literals,
        // and the eponymous modules expose engine internals.
        let lower = table.to_ascii_lowercase();
        if lower.starts_with("sqlite_") || lower.starts_with("pragma_") || lower == "dbstat" {
            return Err(table_denied());
        }
        let hidden = |name: &str| self.unreportable.contains(&name.to_ascii_lowercase());
        if hidden(table) || accessor.is_some_and(hidden) {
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
        let hit = self.denied.iter().any(|d| {
            let here = d
                .table
                .as_ref()
                .is_none_or(|t| same(&t.schema, schema) && same(&t.name, table));
            here && same(&d.column, column)
        }) || self
            .generated
            .iter()
            .any(|(t, c)| same(t, table) && same(c, column));
        if hit {
            return Err(Denial::Column(label(table), label(column)));
        }
        Ok(())
    }
}

/// Lowercase names of the ordinary tables that have a column denied in every table.
fn tables_with_any(
    db: &Connection,
    denied: &[DeniedColumn],
) -> Result<Vec<String>, rusqlite::Error> {
    let anywhere: Vec<&str> = denied
        .iter()
        .filter(|d| d.table.is_none())
        .map(|d| d.column.as_str())
        .collect();
    if anywhere.is_empty() {
        return Ok(Vec::new());
    }
    let mut listing =
        db.prepare("SELECT name FROM pragma_table_list WHERE schema = 'main' AND type = 'table'")?;
    let tables = listing
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut columns = db.prepare("SELECT name FROM pragma_table_xinfo(?1)")?;
    let mut found = Vec::new();
    for table in tables {
        let names = columns
            .query_map(params![table], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        if names.iter().any(|n| anywhere.iter().any(|a| same(n, a))) {
            found.push(table.to_ascii_lowercase());
        }
    }
    Ok(found)
}

/// `USING` and `NATURAL` compare columns without the engine reporting them. This fails closed: it
/// ignores quoting and comments completely and refuses the bare word anywhere in the text.
pub(crate) fn uses_unreported_join(sql: &str) -> bool {
    sql.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .any(|word| word.eq_ignore_ascii_case("using") || word.eq_ignore_ascii_case("natural"))
}

/// True when the bare word appears anywhere in the text, ignoring quoting and comments. Non-ASCII
/// letters, digits, `_` and `$` belong to a word, as they do in the engine's identifiers.
pub(crate) fn contains_word(sql: &str, word: &str) -> bool {
    sql.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .any(|found| found.eq_ignore_ascii_case(word))
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;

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
    fn with_is_found_whatever_surrounds_it() {
        for sql in [
            "WITH 'va' AS (SELECT 1) SELECT 1",
            "with x as (select 1) select 1",
            "SELECT 1 /* ' */ WITH",
            "--\nWITH",
            "(WITH x AS (SELECT 1) SELECT 1)",
        ] {
            assert!(contains_word(sql, "with"), "{sql}");
        }
        let sql = "SELECT withdrawn, without, with_x, \u{e9}with FROM t";
        assert!(!contains_word(sql, "with"), "{sql}");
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
