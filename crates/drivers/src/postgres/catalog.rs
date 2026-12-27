//! Reads tables, views, columns, indexes, keys and triggers from the system catalogs.
//!
//! Six set-based queries, whatever the number of tables, sent together inside one read-only
//! transaction so they describe one moment. Only non-system schemas are read. Partitions are left
//! out: they are listed through the partitioned table they belong to.
//!
//! What a materialized view or a foreign table shows is not derived from other tables at query
//! time, so it cannot be traced. The caller refuses them whenever a column is restricted.

use super::{
    error::{Failed, unexpected},
    limits,
    value::column_type,
};
use crate::{cells::bounded_choices, limits::MAX_COLUMN_CHOICES};
use mirno_contracts::{
    CatalogCheck, CatalogColumn, CatalogForeignKey, CatalogIndex, CatalogTable, ColumnType,
    Dialect, RelationKind,
};
use std::collections::HashMap;
use tokio_postgres::{
    Row, Transaction,
    types::{ToSql, Type},
};

/// A schema `n` that does not belong to the server.
pub(super) const NOT_SYSTEM: &str = "n.nspname <> 'information_schema' AND n.nspname !~ '^pg_'";

/// Ordinary relations outside the system schemas, as seen from `c` and `n`.
const SCOPE: &str = "c.relkind IN ('r', 'p', 'v', 'm', 'f') AND NOT c.relispartition \
                     AND n.nspname <> 'information_schema' AND n.nspname !~ '^pg_'";

fn relations() -> String {
    format!(
        "SELECT c.oid::int8, n.nspname::text, c.relname::text, c.relkind::text,
                CASE WHEN c.reltuples < 0 OR c.relkind = 'v' THEN NULL ELSE c.reltuples::float8 END,
                d.description
         FROM pg_catalog.pg_class c
         JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
         LEFT JOIN pg_catalog.pg_description d
           ON d.objoid = c.oid AND d.classoid = 'pg_catalog.pg_class'::regclass AND d.objsubid = 0
         WHERE {SCOPE}
         ORDER BY n.nspname, c.relname
         LIMIT $1"
    )
}

fn columns() -> String {
    let labels = MAX_COLUMN_CHOICES + 1;
    format!(
        "SELECT a.attrelid::int8, a.attname::text, pg_catalog.format_type(a.atttypid, a.atttypmod),
                a.attnotnull, a.attgenerated::text,
                (SELECT pg_catalog.array_position(pg_catalog.string_to_array(i.indkey::pg_catalog.text, ' ')::pg_catalog.int2[], a.attnum)
                 FROM pg_catalog.pg_index i WHERE i.indrelid = a.attrelid AND i.indisprimary),
                d.description,
                ARRAY(SELECT e.enumlabel::text FROM pg_catalog.pg_enum e
                      WHERE e.enumtypid = a.atttypid ORDER BY e.enumsortorder LIMIT {labels}),
                a.atttypid, a.atthasdef OR a.attidentity <> ''
         FROM pg_catalog.pg_attribute a
         JOIN pg_catalog.pg_class c ON c.oid = a.attrelid
         JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
         LEFT JOIN pg_catalog.pg_description d
           ON d.objoid = a.attrelid AND d.classoid = 'pg_catalog.pg_class'::regclass AND d.objsubid = a.attnum
         WHERE a.attnum > 0 AND NOT a.attisdropped AND {SCOPE}
         ORDER BY a.attrelid, a.attnum
         LIMIT $1"
    )
}

fn indexes() -> String {
    format!(
        "SELECT i.indrelid::int8, ic.relname::text, i.indisunique,
                ARRAY(SELECT pg_catalog.pg_get_indexdef(i.indexrelid, k, true)
                      FROM pg_catalog.generate_series(1, i.indnkeyatts::int) k ORDER BY k)
         FROM pg_catalog.pg_index i
         JOIN pg_catalog.pg_class ic ON ic.oid = i.indexrelid
         JOIN pg_catalog.pg_class c ON c.oid = i.indrelid
         JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
         WHERE NOT i.indisprimary AND i.indisvalid AND {SCOPE}
         ORDER BY i.indrelid, ic.relname
         LIMIT $1"
    )
}

fn foreign_keys() -> String {
    format!(
        "SELECT k.conrelid::int8, rn.nspname::text, rc.relname::text,
                ARRAY(SELECT a.attname::text
                      FROM pg_catalog.unnest(k.conkey) WITH ORDINALITY u(attnum, ord)
                      JOIN pg_catalog.pg_attribute a ON a.attrelid = k.conrelid AND a.attnum = u.attnum
                      ORDER BY u.ord),
                ARRAY(SELECT a.attname::text
                      FROM pg_catalog.unnest(k.confkey) WITH ORDINALITY u(attnum, ord)
                      JOIN pg_catalog.pg_attribute a ON a.attrelid = k.confrelid AND a.attnum = u.attnum
                      ORDER BY u.ord)
         FROM pg_catalog.pg_constraint k
         JOIN pg_catalog.pg_class c ON c.oid = k.conrelid
         JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
         JOIN pg_catalog.pg_class rc ON rc.oid = k.confrelid
         JOIN pg_catalog.pg_namespace rn ON rn.oid = rc.relnamespace
         WHERE k.contype = 'f' AND {SCOPE}
         ORDER BY k.conrelid, k.conname
         LIMIT $1"
    )
}

/// CHECK conditions, with the column where a condition is about only one. A condition that is not
/// enforced says nothing.
fn checks() -> String {
    format!(
        "SELECT k.conrelid::int8, a.attname::text, pg_catalog.pg_get_expr(k.conbin, k.conrelid),
                k.conname::text
         FROM pg_catalog.pg_constraint k
         JOIN pg_catalog.pg_class c ON c.oid = k.conrelid
         JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
         LEFT JOIN pg_catalog.pg_attribute a
           ON a.attrelid = k.conrelid AND a.attnum = k.conkey[1] AND pg_catalog.cardinality(k.conkey) = 1
         WHERE k.contype = 'c'
           AND pg_catalog.pg_get_constraintdef(k.oid) !~ 'NOT ENFORCED$' AND {SCOPE}
         ORDER BY k.conrelid, k.conname
         LIMIT $1"
    )
}

fn triggers() -> String {
    format!(
        "SELECT t.tgrelid::int8, t.tgname::text
         FROM pg_catalog.pg_trigger t
         JOIN pg_catalog.pg_class c ON c.oid = t.tgrelid
         JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
         WHERE NOT t.tgisinternal AND {SCOPE}
         ORDER BY t.tgrelid, t.tgname
         LIMIT $1"
    )
}

fn kind(letter: &str) -> RelationKind {
    match letter {
        "v" => RelationKind::View,
        "m" => RelationKind::MaterializedView,
        "f" => RelationKind::ForeignTable,
        _ => RelationKind::Table,
    }
}

pub(super) fn get<'a, T: tokio_postgres::types::FromSql<'a>>(
    row: &'a Row,
    at: usize,
) -> Result<T, Failed> {
    row.try_get(at).map_err(|_| Failed::Driver(unexpected()))
}

/// The six lists one catalog read asks for, each bounded.
struct Fetched {
    relations: Vec<Row>,
    columns: Vec<Row>,
    indexes: Vec<Row>,
    keys: Vec<Row>,
    checks: Vec<Row>,
    triggers: Vec<Row>,
}

pub(super) fn too_many() -> Failed {
    Failed::Driver(crate::DriverError::new(
        mirno_contracts::ErrorCode::DatabaseError,
        "This database has more tables or columns than Mirno reads at once.",
    ))
}

/// Asks the server for all six lists at once. A list that is longer than a limit is an error,
/// because a catalog that was cut short would look complete.
async fn fetch(tx: &Transaction<'_>) -> Result<Fetched, Failed> {
    let relation_limit = i64::try_from(limits::MAX_CATALOG_RELATIONS + 1).unwrap_or(i64::MAX);
    let row_limit = i64::try_from(limits::MAX_CATALOG_ROWS + 1).unwrap_or(i64::MAX);
    let relation_params: [&(dyn ToSql + Sync); 1] = [&relation_limit];
    let row_params: [&(dyn ToSql + Sync); 1] = [&row_limit];
    let (relations_sql, columns_sql, indexes_sql, keys_sql, checks_sql, triggers_sql) = (
        relations(),
        columns(),
        indexes(),
        foreign_keys(),
        checks(),
        triggers(),
    );
    let (relations, columns, indexes, keys, checks, triggers) = tokio::try_join!(
        tx.query(relations_sql.as_str(), &relation_params),
        tx.query(columns_sql.as_str(), &row_params),
        tx.query(indexes_sql.as_str(), &row_params),
        tx.query(keys_sql.as_str(), &row_params),
        tx.query(checks_sql.as_str(), &row_params),
        tx.query(triggers_sql.as_str(), &row_params),
    )?;
    if relations.len() > limits::MAX_CATALOG_RELATIONS
        || [&columns, &indexes, &keys, &checks, &triggers]
            .iter()
            .any(|rows| rows.len() > limits::MAX_CATALOG_ROWS)
    {
        return Err(too_many());
    }
    Ok(Fetched {
        relations,
        columns,
        indexes,
        keys,
        checks,
        triggers,
    })
}

fn columns_by_relation(rows: &[Row]) -> Result<HashMap<i64, Vec<CatalogColumn>>, Failed> {
    let mut map: HashMap<i64, Vec<CatalogColumn>> = HashMap::new();
    for row in rows {
        let generated: String = get(row, 4)?;
        let key: Option<i32> = get(row, 5)?;
        let not_null: bool = get(row, 3)?;
        map.entry(get(row, 0)?).or_default().push(CatalogColumn {
            name: get(row, 1)?,
            database_type: get(row, 2)?,
            nullable: !not_null && key.is_none(),
            primary_key_position: key.and_then(|k| u32::try_from(k).ok()),
            generated: !generated.is_empty(),
            restricted: false,
            comment: get(row, 6)?,
            choices: bounded_choices(get(row, 7)?),
            // A type of the database's own, such as an enum, is written as text.
            column_type: Type::from_oid(get(row, 8)?)
                .map_or(ColumnType::Text, |known| column_type(&known)),
            has_default: get(row, 9)?,
        });
    }
    Ok(map)
}

/// The lists of values in CHECK conditions. The members of an enum say more, so they stay.
fn add_choices(
    columns: &mut HashMap<i64, Vec<CatalogColumn>>,
    checks: &[Row],
) -> Result<(), Failed> {
    for row in checks {
        let relation: i64 = get(row, 0)?;
        let Some(name) = get::<Option<String>>(row, 1)? else {
            continue;
        };
        let condition: Option<String> = get(row, 2)?;
        let found =
            condition.and_then(|text| mirno_policy::choices_of_condition(Dialect::Postgres, &text));
        let column = columns
            .get_mut(&relation)
            .and_then(|columns| columns.iter_mut().find(|column| column.name == name));
        if let (Some(found), Some(column)) = (found, column)
            && found.column == name
            && column.choices.is_empty()
        {
            column.choices = bounded_choices(found.values);
        }
    }
    Ok(())
}

fn checks_by_relation(rows: &[Row]) -> Result<HashMap<i64, Vec<CatalogCheck>>, Failed> {
    let mut map: HashMap<i64, Vec<CatalogCheck>> = HashMap::new();
    for row in rows {
        if let Some(condition) = get(row, 2)? {
            map.entry(get(row, 0)?).or_default().push(CatalogCheck {
                name: get(row, 3)?,
                condition,
            });
        }
    }
    Ok(map)
}

fn indexes_by_relation(rows: &[Row]) -> Result<HashMap<i64, Vec<CatalogIndex>>, Failed> {
    let mut map: HashMap<i64, Vec<CatalogIndex>> = HashMap::new();
    for row in rows {
        map.entry(get(row, 0)?).or_default().push(CatalogIndex {
            name: get(row, 1)?,
            unique: get(row, 2)?,
            columns: get(row, 3)?,
        });
    }
    Ok(map)
}

fn triggers_by_relation(rows: &[Row]) -> Result<HashMap<i64, Vec<String>>, Failed> {
    let mut map: HashMap<i64, Vec<String>> = HashMap::new();
    for row in rows {
        map.entry(get(row, 0)?).or_default().push(get(row, 1)?);
    }
    Ok(map)
}

/// Foreign keys by the relation that owns them. A referenced table in the owner's own schema is
/// named without the schema.
fn keys_by_relation(
    keys: &[Row],
    relations: &[Row],
) -> Result<HashMap<i64, Vec<CatalogForeignKey>>, Failed> {
    let owners: HashMap<i64, String> = relations
        .iter()
        .map(|row| Ok((get::<i64>(row, 0)?, get::<String>(row, 1)?)))
        .collect::<Result<_, Failed>>()?;
    let mut map: HashMap<i64, Vec<CatalogForeignKey>> = HashMap::new();
    for row in keys {
        let owner: i64 = get(row, 0)?;
        let schema: String = get(row, 1)?;
        let name: String = get(row, 2)?;
        let same = owners.get(&owner).is_some_and(|own| *own == schema);
        map.entry(owner).or_default().push(CatalogForeignKey {
            columns: get(row, 3)?,
            referenced_table: if same {
                name
            } else {
                format!("{schema}.{name}")
            },
            referenced_columns: get(row, 4)?,
        });
    }
    Ok(map)
}

pub(super) async fn load(tx: &Transaction<'_>) -> Result<Vec<CatalogTable>, Failed> {
    let fetched = fetch(tx).await?;
    let mut column_map = columns_by_relation(&fetched.columns)?;
    add_choices(&mut column_map, &fetched.checks)?;
    let mut check_map = checks_by_relation(&fetched.checks)?;
    let mut index_map = indexes_by_relation(&fetched.indexes)?;
    let mut trigger_map = triggers_by_relation(&fetched.triggers)?;
    let mut key_map = keys_by_relation(&fetched.keys, &fetched.relations)?;

    let mut tables = Vec::with_capacity(fetched.relations.len());
    for row in &fetched.relations {
        let oid: i64 = get(row, 0)?;
        let letter: String = get(row, 3)?;
        let rows: Option<f64> = get(row, 4)?;
        let kind = kind(&letter);
        let ordinary = kind == RelationKind::Table;
        tables.push(CatalogTable {
            has_restricted_columns: false,
            schema: get(row, 1)?,
            name: get(row, 2)?,
            kind,
            columns: column_map.remove(&oid).unwrap_or_default(),
            indexes: index_map.remove(&oid).unwrap_or_default(),
            foreign_keys: if ordinary {
                key_map.remove(&oid).unwrap_or_default()
            } else {
                Vec::new()
            },
            triggers: trigger_map.remove(&oid).unwrap_or_default(),
            checks: check_map.remove(&oid).unwrap_or_default(),
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "reltuples is a non-negative estimate"
            )]
            approximate_rows: rows
                .filter(|r| r.is_finite() && *r >= 0.0)
                .map(|r| r.round() as u64),
            comment: get(row, 5)?,
        });
    }
    Ok(tables)
}
