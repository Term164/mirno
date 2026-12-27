//! Reads tables, views, columns, indexes, keys and triggers from SQLite's own metadata.
//!
//! Row counts come only from `sqlite_stat1` when `ANALYZE` has been run. The driver never counts rows.

use super::{ddl, value::column_type};
use crate::cells::bounded_choices;
use mirno_contracts::{
    CatalogCheck, CatalogColumn, CatalogForeignKey, CatalogIndex, CatalogTable, DefinedObject,
    Dialect, RelationKind,
};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{HashMap, HashSet};

/// The schema name SQLite uses for the main database.
pub(crate) const SCHEMA: &str = "main";

struct Object {
    name: String,
    kind: RelationKind,
    sql: Option<String>,
}

/// Virtual tables and their shadow tables, by lowercase name.
fn virtual_names(db: &Connection) -> rusqlite::Result<HashSet<String>> {
    let mut statement = db.prepare(
        "SELECT name FROM pragma_table_list WHERE schema = 'main' AND type IN ('virtual', 'shadow')",
    )?;
    statement
        .query_map([], |row| row.get::<_, String>(0))?
        .map(|name| name.map(|n| n.to_ascii_lowercase()))
        .collect()
}

pub(crate) fn load(db: &Connection) -> rusqlite::Result<Vec<CatalogTable>> {
    let virtuals = virtual_names(db)?;
    let mut objects: Vec<Object> = Vec::new();
    let mut triggers: HashMap<String, Vec<String>> = HashMap::new();
    {
        let mut statement = db.prepare(
            "SELECT type, name, tbl_name, sql FROM sqlite_schema \
             WHERE type IN ('table', 'view', 'trigger') AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' \
             ORDER BY name",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let kind: String = row.get(0)?;
            let name: String = row.get(1)?;
            let table: String = row.get(2)?;
            let sql: Option<String> = row.get(3)?;
            match kind.as_str() {
                "table" => objects.push(Object {
                    kind: if virtuals.contains(&name.to_ascii_lowercase()) {
                        RelationKind::Virtual
                    } else {
                        RelationKind::Table
                    },
                    name,
                    sql,
                }),
                "view" => objects.push(Object {
                    name,
                    kind: RelationKind::View,
                    sql,
                }),
                _ => triggers.entry(table).or_default().push(name),
            }
        }
    }
    let counts = approximate_rows(db)?;
    let mut tables = Vec::with_capacity(objects.len());
    for object in objects {
        let comments = object
            .sql
            .as_deref()
            .map(|sql| ddl::extract(sql, object.kind == RelationKind::View))
            .unwrap_or_default();
        let mut columns = columns_of(db, &object, &comments.columns)?;
        let checks = if object.kind == RelationKind::Table {
            read_checks(&mut columns, object.sql.as_deref().unwrap_or_default())
        } else {
            Vec::new()
        };
        let (indexes, foreign_keys) = if object.kind == RelationKind::Table {
            (indexes(db, &object.name)?, foreign_keys(db, &object.name)?)
        } else {
            (Vec::new(), Vec::new())
        };
        tables.push(CatalogTable {
            has_restricted_columns: false,
            schema: SCHEMA.to_owned(),
            approximate_rows: counts.get(&object.name).copied(),
            triggers: triggers.remove(&object.name).unwrap_or_default(),
            name: object.name,
            kind: object.kind,
            columns,
            indexes,
            foreign_keys,
            checks,
            comment: comments.table,
        });
    }
    Ok(tables)
}

/// The CHECK conditions of a table, and the lists of values among them for the columns. Most tables
/// have none, so their definition is not parsed.
fn read_checks(columns: &mut [CatalogColumn], create: &str) -> Vec<CatalogCheck> {
    if !create.to_ascii_lowercase().contains("check") {
        return Vec::new();
    }
    let mut checks = Vec::new();
    for check in mirno_policy::checks_of_table(Dialect::Sqlite, create) {
        if let Some(found) = check.choices {
            let column = columns
                .iter_mut()
                .find(|column| column.name.eq_ignore_ascii_case(&found.column));
            if let Some(column) = column.filter(|column| column.choices.is_empty()) {
                column.choices = bounded_choices(found.values);
            }
        }
        checks.push(CatalogCheck {
            name: check.name,
            condition: check.condition,
        });
    }
    checks
}

/// The statement that made a view or a trigger. SQLite keeps no functions in the file.
pub(crate) fn definition(
    db: &Connection,
    object: &DefinedObject,
) -> rusqlite::Result<Option<String>> {
    let (kind, name) = match object {
        DefinedObject::View { name, .. } => ("view", name),
        DefinedObject::Trigger { name, .. } => ("trigger", name),
        DefinedObject::Routine { .. } => return Ok(None),
    };
    db.query_row(
        "SELECT sql FROM sqlite_schema WHERE type = ?1 AND name = ?2",
        params![kind, name],
        |row| row.get::<_, Option<String>>(0),
    )
    .optional()
    .map(Option::flatten)
}

/// The columns of a table or view. A virtual table whose module cannot say is listed without
/// columns; any other failure, a stop or an interrupt included, is passed on.
fn columns_of(
    db: &Connection,
    object: &Object,
    comments: &HashMap<String, String>,
) -> rusqlite::Result<Vec<CatalogColumn>> {
    match columns(db, &object.name, comments) {
        Err(error) if object.kind == RelationKind::Virtual && module_cannot_say(&error) => {
            Ok(Vec::new())
        }
        found => found,
    }
}

/// Whether a virtual table's module is what failed. Its table is then listed without columns, so
/// one broken table does not hide the rest. A module can try to write when it connects (an R-tree
/// repairs its root node), which the authorizer refuses. A module that is missing, or that does
/// not accept its own declaration, answers with a plain error, and one that finds its data damaged
/// with a code of its own.
fn module_cannot_say(error: &rusqlite::Error) -> bool {
    let rusqlite::Error::SqliteFailure(failure, _) = error else {
        return false;
    };
    matches!(
        failure.extended_code.get(),
        rusqlite::ffi::SQLITE_AUTH
            | rusqlite::ffi::SQLITE_ERROR
            | rusqlite::ffi::SQLITE_CORRUPT_VTAB
    )
}

fn approximate_rows(db: &Connection) -> rusqlite::Result<HashMap<String, u64>> {
    let exists: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'sqlite_stat1')",
        [],
        |row| row.get(0),
    )?;
    let mut counts = HashMap::new();
    if !exists {
        return Ok(counts);
    }
    let mut statement = db.prepare("SELECT tbl, stat FROM sqlite_stat1")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let table: String = row.get(0)?;
        let stat: String = row.get(1)?;
        if let Some(count) = stat
            .split_whitespace()
            .next()
            .and_then(|n| n.parse::<u64>().ok())
        {
            let slot = counts.entry(table).or_insert(0);
            *slot = (*slot).max(count);
        }
    }
    Ok(counts)
}

/// The key column that SQLite gives the next number when a new row leaves it out. That is only the
/// one column that is another name for the number of the row.
pub(super) fn numbered_key(db: &Connection, table: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT max(c.name) FROM pragma_table_list AS t, pragma_table_xinfo(t.name) AS c \
         WHERE t.schema = 'main' AND t.name = ?1 COLLATE NOCASE AND t.wr = 0 AND c.pk > 0 \
         HAVING count(*) = 1 AND max(upper(c.type)) = 'INTEGER'",
        params![table],
        |row| row.get(0),
    )
    .optional()
    .map(Option::flatten)
}

fn columns(
    db: &Connection,
    table: &str,
    comments: &HashMap<String, String>,
) -> rusqlite::Result<Vec<CatalogColumn>> {
    let mut statement = db.prepare(
        "SELECT name, type, \"notnull\", pk, hidden, dflt_value IS NOT NULL \
         FROM pragma_table_xinfo(?1) WHERE hidden != 1 ORDER BY cid",
    )?;
    let numbered = numbered_key(db, table)?;
    let mut rows = statement.query(params![table])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let name: String = row.get(0)?;
        let declared: String = row.get(1)?;
        let not_null: i64 = row.get(2)?;
        let pk: i64 = row.get(3)?;
        let hidden: i64 = row.get(4)?;
        out.push(CatalogColumn {
            column_type: column_type(Some(&declared)),
            has_default: row.get(5)? || numbered.as_ref() == Some(&name),
            comment: comments.get(&name.to_lowercase()).cloned(),
            name,
            database_type: declared,
            nullable: not_null == 0 && pk == 0,
            primary_key_position: u32::try_from(pk).ok().filter(|p| *p > 0),
            generated: hidden == 2 || hidden == 3,
            restricted: false,
            choices: Vec::new(),
        });
    }
    Ok(out)
}

fn indexes(db: &Connection, table: &str) -> rusqlite::Result<Vec<CatalogIndex>> {
    let mut list =
        db.prepare("SELECT name, \"unique\", origin FROM pragma_index_list(?1) ORDER BY seq")?;
    let mut rows = list.query(params![table])?;
    let mut found = Vec::new();
    while let Some(row) = rows.next()? {
        let name: String = row.get(0)?;
        let unique: i64 = row.get(1)?;
        let origin: String = row.get(2)?;
        if origin != "pk" {
            found.push((name, unique != 0));
        }
    }
    let mut out = Vec::with_capacity(found.len());
    for (name, unique) in found {
        let mut statement =
            db.prepare("SELECT name FROM pragma_index_xinfo(?1) WHERE key = 1 ORDER BY seqno")?;
        let columns = statement
            .query_map(params![name], |row| row.get::<_, Option<String>>(0))?
            .map(|name| name.map(|n| n.unwrap_or_else(|| "(expression)".to_owned())))
            .collect::<rusqlite::Result<Vec<_>>>()?;
        out.push(CatalogIndex {
            name,
            columns,
            unique,
        });
    }
    Ok(out)
}

fn primary_key(db: &Connection, table: &str) -> rusqlite::Result<Vec<String>> {
    let mut statement =
        db.prepare("SELECT name FROM pragma_table_xinfo(?1) WHERE pk > 0 ORDER BY pk")?;
    statement
        .query_map(params![table], |row| row.get::<_, String>(0))?
        .collect()
}

/// One foreign key: its id, the referenced table, local columns and referenced columns (if named).
type KeyGroup = (i64, String, Vec<String>, Vec<Option<String>>);

fn foreign_keys(db: &Connection, table: &str) -> rusqlite::Result<Vec<CatalogForeignKey>> {
    let mut statement = db.prepare(
        "SELECT id, \"table\", \"from\", \"to\" FROM pragma_foreign_key_list(?1) ORDER BY id, seq",
    )?;
    let mut rows = statement.query(params![table])?;
    let mut grouped: Vec<KeyGroup> = Vec::new();
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let referenced: String = row.get(1)?;
        let from: String = row.get(2)?;
        let to: Option<String> = row.get(3)?;
        match grouped.last_mut() {
            Some(last) if last.0 == id => {
                last.2.push(from);
                last.3.push(to);
            }
            _ => grouped.push((id, referenced, vec![from], vec![to])),
        }
    }
    let mut out = Vec::with_capacity(grouped.len());
    for (_, referenced, columns, targets) in grouped {
        let referenced_columns = if targets.iter().all(Option::is_some) {
            targets.into_iter().flatten().collect()
        } else {
            primary_key(db, &referenced)?
        };
        out.push(CatalogForeignKey {
            columns,
            referenced_table: referenced,
            referenced_columns,
        });
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;
    use rusqlite::ffi;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    fn failure(code: i32, message: Option<&str>) -> rusqlite::Error {
        rusqlite::Error::SqliteFailure(ffi::Error::new(code), message.map(str::to_owned))
    }

    #[test]
    fn only_a_failure_of_the_module_means_no_columns() {
        for code in [
            ffi::SQLITE_AUTH,
            ffi::SQLITE_ERROR,
            ffi::SQLITE_CORRUPT_VTAB,
        ] {
            assert!(module_cannot_say(&failure(code, None)), "{code}");
        }
        for code in [
            ffi::SQLITE_INTERRUPT,
            ffi::SQLITE_BUSY,
            ffi::SQLITE_CORRUPT,
            ffi::SQLITE_IOERR,
        ] {
            assert!(!module_cannot_say(&failure(code, None)), "{code}");
        }
        assert!(!module_cannot_say(&rusqlite::Error::QueryReturnedNoRows));
    }

    /// An interrupt that lands while a virtual table's columns are read reaches the caller. It was
    /// once taken for a table without columns, and the catalog came back with a gap and no error.
    #[test]
    fn an_interrupt_while_reading_a_virtual_table_is_passed_on() {
        let mut db = Connection::open_in_memory().expect("memory");
        db.execute_batch("CREATE VIRTUAL TABLE r USING rtree(id, x0, x1)")
            .expect("rtree");
        let object = Object {
            name: "r".to_owned(),
            kind: RelationKind::Virtual,
            sql: None,
        };
        let comments = HashMap::new();
        let columns = columns_of(&db, &object, &comments).expect("columns");
        assert_eq!(columns.len(), 3);

        let armed = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&armed);
        db.progress_handler(1, Some(move || flag.load(Ordering::SeqCst)))
            .expect("handler");
        armed.store(true, Ordering::SeqCst);
        let error = columns_of(&db, &object, &comments).expect_err("interrupted");
        assert!(matches!(
            error,
            rusqlite::Error::SqliteFailure(ref failure, _)
                if failure.code == rusqlite::ErrorCode::OperationInterrupted
        ));
    }
}
