//! Reads tables, views, columns, indexes, keys and triggers from SQLite's own metadata.
//!
//! Row counts come only from `sqlite_stat1` when `ANALYZE` has been run. The driver never counts rows.

use super::ddl;
use mirno_contracts::{CatalogColumn, CatalogForeignKey, CatalogIndex, CatalogTable, RelationKind};
use rusqlite::{Connection, params};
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
        // Connecting a virtual table can make its module try to write (an R-tree repairs its
        // root node); that is refused, so such a table is listed without columns.
        let columns = match columns(db, &object.name, &comments.columns) {
            Ok(columns) => columns,
            Err(_) if object.kind == RelationKind::Virtual => Vec::new(),
            Err(error) => return Err(error),
        };
        let (indexes, foreign_keys) = if object.kind == RelationKind::Table {
            (indexes(db, &object.name)?, foreign_keys(db, &object.name)?)
        } else {
            (Vec::new(), Vec::new())
        };
        tables.push(CatalogTable {
            schema: SCHEMA.to_owned(),
            approximate_rows: counts.get(&object.name).copied(),
            triggers: triggers.remove(&object.name).unwrap_or_default(),
            name: object.name,
            kind: object.kind,
            columns,
            indexes,
            foreign_keys,
            comment: comments.table,
        });
    }
    Ok(tables)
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

fn columns(
    db: &Connection,
    table: &str,
    comments: &HashMap<String, String>,
) -> rusqlite::Result<Vec<CatalogColumn>> {
    let mut statement = db.prepare(
        "SELECT name, type, \"notnull\", pk, hidden FROM pragma_table_xinfo(?1) WHERE hidden != 1 ORDER BY cid",
    )?;
    let mut rows = statement.query(params![table])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let name: String = row.get(0)?;
        let declared: String = row.get(1)?;
        let not_null: i64 = row.get(2)?;
        let pk: i64 = row.get(3)?;
        let hidden: i64 = row.get(4)?;
        out.push(CatalogColumn {
            comment: comments.get(&name.to_lowercase()).cloned(),
            name,
            database_type: declared,
            nullable: not_null == 0 && pk == 0,
            primary_key_position: u32::try_from(pk).ok().filter(|p| *p > 0),
            generated: hidden == 2 || hidden == 3,
            restricted: false,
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
