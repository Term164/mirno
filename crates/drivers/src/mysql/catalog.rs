//! Reads the catalog of the connection's database with a handful of set-based queries.
//!
//! Only the connection's own database is listed, because a target is one database and the scope
//! uses its name as the schema. Other databases the account can read are not shown. The
//! information schema lists only what the account has some right on, so a column the account may
//! not read does not appear.

use super::declared::{declared_type, enum_members, plain_condition};
use super::engine;
use super::rows::{ask, opt_text, opt_uint, text};
use crate::cells::bounded_choices;
use mirno_contracts::{
    CatalogCheck, CatalogColumn, CatalogForeignKey, CatalogIndex, CatalogTable, Dialect,
    RelationKind,
};
use mysql_async::{Conn, Error, Row};
use std::collections::BTreeMap;

const TABLES: &str = "SELECT TABLE_NAME, TABLE_TYPE, TABLE_ROWS, TABLE_COMMENT \
    FROM information_schema.TABLES WHERE TABLE_SCHEMA = ? AND TABLE_TYPE IN ('BASE TABLE', 'VIEW')";
const COLUMNS: &str = "SELECT TABLE_NAME, COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, GENERATION_EXPRESSION, COLUMN_COMMENT, \
    COLUMN_DEFAULT IS NOT NULL OR EXTRA LIKE '%auto_increment%' \
    FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = ? ORDER BY TABLE_NAME, ORDINAL_POSITION";
const INDEXES: &str = "SELECT TABLE_NAME, INDEX_NAME, SEQ_IN_INDEX, COLUMN_NAME, EXPRESSION, NON_UNIQUE \
    FROM information_schema.STATISTICS WHERE TABLE_SCHEMA = ? ORDER BY TABLE_NAME, INDEX_NAME, SEQ_IN_INDEX";
const FOREIGN_KEYS: &str = "SELECT TABLE_NAME, CONSTRAINT_NAME, COLUMN_NAME, REFERENCED_TABLE_SCHEMA, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME \
    FROM information_schema.KEY_COLUMN_USAGE WHERE TABLE_SCHEMA = ? AND REFERENCED_TABLE_NAME IS NOT NULL \
    ORDER BY TABLE_NAME, CONSTRAINT_NAME, ORDINAL_POSITION";
const TRIGGERS: &str = "SELECT EVENT_OBJECT_TABLE, TRIGGER_NAME \
    FROM information_schema.TRIGGERS WHERE EVENT_OBJECT_SCHEMA = ? ORDER BY EVENT_OBJECT_TABLE, ACTION_ORDER";
const CHECKS: &str = "SELECT t.TABLE_NAME, c.CHECK_CLAUSE, t.CONSTRAINT_NAME \
    FROM information_schema.TABLE_CONSTRAINTS t JOIN information_schema.CHECK_CONSTRAINTS c \
      ON c.CONSTRAINT_SCHEMA = t.CONSTRAINT_SCHEMA AND c.CONSTRAINT_NAME = t.CONSTRAINT_NAME \
    WHERE t.TABLE_SCHEMA = ? AND t.CONSTRAINT_TYPE = 'CHECK' AND t.ENFORCED = 'YES' \
    ORDER BY t.TABLE_NAME, t.CONSTRAINT_NAME";

/// What a bounded list came back as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Listed<T> {
    Complete(T),
    /// The list has more rows than the driver reads. What it would have held is not known.
    TooMany,
}

/// Runs a list query with an explicit upper limit, which takes precedence over the session's
/// `sql_select_limit`. A list that fills the extra row was cut short.
pub(crate) async fn fetch(
    conn: &mut Conn,
    sql: &str,
    database: &str,
) -> Result<Listed<Vec<Row>>, Error> {
    fetch_up_to(conn, sql, database, engine::MAX_CATALOG_ROWS).await
}

pub(crate) async fn fetch_up_to(
    conn: &mut Conn,
    sql: &str,
    database: &str,
    most: usize,
) -> Result<Listed<Vec<Row>>, Error> {
    let bounded = format!("{sql} LIMIT {}", most + 1);
    let rows = ask(conn, &bounded, (database.to_owned(),)).await?;
    Ok(if rows.len() > most {
        Listed::TooMany
    } else {
        Listed::Complete(rows)
    })
}

/// Reads tables, views, columns, indexes, foreign keys and triggers of `database`.
pub(crate) async fn load(
    conn: &mut Conn,
    database: &str,
) -> Result<Listed<Vec<CatalogTable>>, Error> {
    macro_rules! list {
        ($sql:expr) => {
            match fetch(conn, $sql, database).await? {
                Listed::Complete(rows) => rows,
                Listed::TooMany => return Ok(Listed::TooMany),
            }
        };
    }
    let table_rows = list!(TABLES);
    let column_rows = list!(COLUMNS);
    let index_rows = list!(INDEXES);
    let key_rows = list!(FOREIGN_KEYS);
    let trigger_rows = list!(TRIGGERS);
    let check_rows = list!(CHECKS);
    if table_rows.len() + column_rows.len() + index_rows.len() > engine::MAX_CATALOG_ROWS {
        return Ok(Listed::TooMany);
    }

    let mut tables = table_entries(&table_rows, database);
    let indexes = IndexRows::read(&index_rows);
    add_columns(&mut tables, &column_rows, &indexes.key_positions);
    for ((table, name), (unique, columns)) in indexes.grouped {
        if let Some(entry) = tables.get_mut(&table) {
            entry.indexes.push(CatalogIndex {
                name,
                columns,
                unique,
            });
        }
    }
    add_foreign_keys(&mut tables, &key_rows, database);
    add_choices(&mut tables, &check_rows);
    for row in &check_rows {
        if let Some(entry) = tables.get_mut(&text(row, 0)) {
            let clause = text(row, 1);
            entry.checks.push(CatalogCheck {
                name: Some(text(row, 2)),
                condition: plain_condition(&clause).unwrap_or(clause),
            });
        }
    }
    for row in &trigger_rows {
        if let Some(entry) = tables.get_mut(&text(row, 0)) {
            entry.triggers.push(text(row, 1));
        }
    }
    Ok(Listed::Complete(tables.into_values().collect()))
}

/// One entry per table or view, without its parts.
fn table_entries(rows: &[Row], database: &str) -> BTreeMap<String, CatalogTable> {
    let mut tables = BTreeMap::new();
    for row in rows {
        let name = text(row, 0);
        let view = text(row, 1) == "VIEW";
        let comment = opt_text(row, 3).filter(|c| !c.is_empty() && !view);
        tables.insert(
            name.clone(),
            CatalogTable {
                has_restricted_columns: false,
                schema: database.to_owned(),
                name,
                kind: if view {
                    RelationKind::View
                } else {
                    RelationKind::Table
                },
                columns: Vec::new(),
                indexes: Vec::new(),
                foreign_keys: Vec::new(),
                triggers: Vec::new(),
                checks: Vec::new(),
                approximate_rows: if view { None } else { opt_uint(row, 2) },
                comment,
            },
        );
    }
    tables
}

/// The index rows, grouped by index, and the place of each column in the primary key.
struct IndexRows {
    /// Position of each column in the primary key, by table and column.
    key_positions: BTreeMap<(String, String), u32>,
    /// Whether the index is unique and its columns, by table and index.
    grouped: BTreeMap<(String, String), (bool, Vec<String>)>,
}

impl IndexRows {
    fn read(rows: &[Row]) -> Self {
        let mut key_positions = BTreeMap::new();
        let mut grouped: BTreeMap<(String, String), (bool, Vec<String>)> = BTreeMap::new();
        for row in rows {
            let table = text(row, 0);
            let index = text(row, 1);
            let position = opt_uint(row, 2)
                .and_then(|p| u32::try_from(p).ok())
                .unwrap_or(0);
            let column = match (opt_text(row, 3), opt_text(row, 4)) {
                (Some(column), _) => column,
                (None, Some(expression)) => format!("({expression})"),
                (None, None) => String::new(),
            };
            if index == "PRIMARY" {
                key_positions.insert((table.clone(), column.clone()), position);
            }
            let unique = opt_uint(row, 5) == Some(0);
            grouped
                .entry((table, index))
                .or_insert_with(|| (unique, Vec::new()))
                .1
                .push(column);
        }
        Self {
            key_positions,
            grouped,
        }
    }
}

fn add_columns(
    tables: &mut BTreeMap<String, CatalogTable>,
    rows: &[Row],
    key_positions: &BTreeMap<(String, String), u32>,
) {
    for row in rows {
        let table = text(row, 0);
        let Some(entry) = tables.get_mut(&table) else {
            continue;
        };
        let name = text(row, 1);
        let declared = text(row, 2);
        let generated = opt_text(row, 4).is_some_and(|e| !e.is_empty());
        entry.columns.push(CatalogColumn {
            primary_key_position: key_positions.get(&(table, name.clone())).copied(),
            name,
            choices: bounded_choices(enum_members(&declared).unwrap_or_default()),
            column_type: declared_type(&declared),
            has_default: opt_uint(row, 6) == Some(1),
            database_type: declared,
            nullable: text(row, 3) == "YES",
            generated,
            restricted: false,
            comment: opt_text(row, 5).filter(|c| !c.is_empty()),
        });
    }
}

/// The lists of values in CHECK conditions. The members of an enum say more, so they stay.
fn add_choices(tables: &mut BTreeMap<String, CatalogTable>, rows: &[Row]) {
    for row in rows {
        let Some(entry) = tables.get_mut(&text(row, 0)) else {
            continue;
        };
        let found = plain_condition(&text(row, 1))
            .and_then(|clause| mirno_policy::choices_of_condition(Dialect::Mysql, &clause));
        let Some(found) = found else {
            continue;
        };
        let column = entry
            .columns
            .iter_mut()
            .find(|column| column.name.eq_ignore_ascii_case(&found.column));
        if let Some(column) = column.filter(|column| column.choices.is_empty()) {
            column.choices = bounded_choices(found.values);
        }
    }
}

fn add_foreign_keys(tables: &mut BTreeMap<String, CatalogTable>, rows: &[Row], database: &str) {
    let mut keys: BTreeMap<(String, String), CatalogForeignKey> = BTreeMap::new();
    for row in rows {
        let table = text(row, 0);
        let constraint = text(row, 1);
        let referenced_schema = text(row, 3);
        let referenced_name = text(row, 4);
        let key = keys
            .entry((table, constraint))
            .or_insert_with(|| CatalogForeignKey {
                columns: Vec::new(),
                referenced_table: if referenced_schema == database {
                    referenced_name.clone()
                } else {
                    format!("{referenced_schema}.{referenced_name}")
                },
                referenced_columns: Vec::new(),
            });
        key.columns.push(text(row, 2));
        key.referenced_columns.push(text(row, 5));
    }
    for ((table, _), key) in keys {
        if let Some(entry) = tables.get_mut(&table) {
            entry.foreign_keys.push(key);
        }
    }
}
