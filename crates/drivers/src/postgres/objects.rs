//! Reads what a database defines besides its relations: functions, types and sequences. The code of
//! one of them, or of a view or trigger, is read on its own when a person asks for it.
//!
//! What an extension brought along is left out, because nobody here wrote it.

use super::{
    catalog::{NOT_SYSTEM, get, too_many},
    error::Failed,
    limits,
};
use crate::limits::MAX_COLUMN_CHOICES;
use mirno_contracts::{
    CatalogRoutine, CatalogSequence, CatalogType, DatabaseObjects, DefinedObject, RoutineKind,
    TypeShape,
};
use tokio_postgres::{Row, Transaction, types::ToSql};

/// Whether an extension owns the object with this id in this system table.
fn of_extension(table: &str, id: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM pg_catalog.pg_depend e
                 WHERE e.classid = 'pg_catalog.{table}'::regclass AND e.objid = {id} AND e.deptype = 'e')"
    )
}

fn routines() -> String {
    format!(
        "SELECT n.nspname::text, p.proname::text, p.prokind::text,
                pg_catalog.pg_get_function_identity_arguments(p.oid),
                pg_catalog.pg_get_function_result(p.oid), l.lanname::text, d.description
         FROM pg_catalog.pg_proc p
         JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace
         JOIN pg_catalog.pg_language l ON l.oid = p.prolang
         LEFT JOIN pg_catalog.pg_description d
           ON d.objoid = p.oid AND d.classoid = 'pg_catalog.pg_proc'::regclass AND d.objsubid = 0
         WHERE {NOT_SYSTEM} AND NOT {}
         ORDER BY n.nspname, p.proname, 4
         LIMIT $1",
        of_extension("pg_proc", "p.oid")
    )
}

fn types() -> String {
    let labels = MAX_COLUMN_CHOICES + 1;
    format!(
        "SELECT n.nspname::text, t.typname::text,
                CASE WHEN t.typtype = 'd' THEN pg_catalog.format_type(t.typbasetype, t.typtypmod) END,
                ARRAY(SELECT e.enumlabel::text FROM pg_catalog.pg_enum e
                      WHERE e.enumtypid = t.oid ORDER BY e.enumsortorder LIMIT {labels})
         FROM pg_catalog.pg_type t
         JOIN pg_catalog.pg_namespace n ON n.oid = t.typnamespace
         WHERE t.typtype IN ('d', 'e') AND {NOT_SYSTEM} AND NOT {}
         ORDER BY n.nspname, t.typname
         LIMIT $1",
        of_extension("pg_type", "t.oid")
    )
}

/// The owner of a sequence is the column that it was made for, by `serial` or as an identity.
fn sequences() -> String {
    format!(
        "SELECT n.nspname::text, c.relname::text,
                (SELECT o.relname::text || '.' || a.attname::text
                 FROM pg_catalog.pg_depend w
                 JOIN pg_catalog.pg_class o ON o.oid = w.refobjid
                 JOIN pg_catalog.pg_attribute a ON a.attrelid = w.refobjid AND a.attnum = w.refobjsubid
                 WHERE w.classid = 'pg_catalog.pg_class'::regclass AND w.objid = c.oid
                   AND w.refclassid = 'pg_catalog.pg_class'::regclass AND w.deptype IN ('a', 'i')
                 LIMIT 1)
         FROM pg_catalog.pg_class c
         JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
         WHERE c.relkind = 'S' AND {NOT_SYSTEM} AND NOT {}
         ORDER BY n.nspname, c.relname
         LIMIT $1",
        of_extension("pg_class", "c.oid")
    )
}

fn routine_kind(letter: &str) -> RoutineKind {
    match letter {
        "p" => RoutineKind::Procedure,
        "a" => RoutineKind::Aggregate,
        _ => RoutineKind::Function,
    }
}

fn routine(row: &Row) -> Result<CatalogRoutine, Failed> {
    Ok(CatalogRoutine {
        schema: get(row, 0)?,
        name: get(row, 1)?,
        kind: routine_kind(&get::<String>(row, 2)?),
        arguments: get(row, 3)?,
        returns: get(row, 4)?,
        language: get(row, 5)?,
        comment: get(row, 6)?,
    })
}

fn shaped(row: &Row) -> Result<CatalogType, Failed> {
    let base: Option<String> = get(row, 2)?;
    let mut values: Vec<String> = get(row, 3)?;
    let complete = values.len() <= MAX_COLUMN_CHOICES;
    values.truncate(MAX_COLUMN_CHOICES);
    Ok(CatalogType {
        schema: get(row, 0)?,
        name: get(row, 1)?,
        shape: match base {
            Some(base) => TypeShape::Domain { base },
            None => TypeShape::Enum { values, complete },
        },
    })
}

fn sequence(row: &Row) -> Result<CatalogSequence, Failed> {
    Ok(CatalogSequence {
        schema: get(row, 0)?,
        name: get(row, 1)?,
        owner: get(row, 2)?,
    })
}

pub(super) async fn load(tx: &Transaction<'_>) -> Result<DatabaseObjects, Failed> {
    let limit = i64::try_from(limits::MAX_CATALOG_RELATIONS + 1).unwrap_or(i64::MAX);
    let params: [&(dyn ToSql + Sync); 1] = [&limit];
    let (routines_sql, types_sql, sequences_sql) = (routines(), types(), sequences());
    let (routines, types, sequences) = tokio::try_join!(
        tx.query(routines_sql.as_str(), &params),
        tx.query(types_sql.as_str(), &params),
        tx.query(sequences_sql.as_str(), &params),
    )?;
    if [&routines, &types, &sequences]
        .iter()
        .any(|rows| rows.len() > limits::MAX_CATALOG_RELATIONS)
    {
        return Err(too_many());
    }
    Ok(DatabaseObjects {
        routines: routines.iter().map(routine).collect::<Result<_, _>>()?,
        types: types.iter().map(shaped).collect::<Result<_, _>>()?,
        sequences: sequences.iter().map(sequence).collect::<Result<_, _>>()?,
        incomplete: None,
    })
}

/// The databases this account may open, without the templates new ones are copied from.
const DATABASES: &str = "SELECT d.datname::text FROM pg_catalog.pg_database d
         WHERE d.datallowconn AND NOT d.datistemplate
           AND pg_catalog.has_database_privilege(d.oid, 'CONNECT')
         ORDER BY d.datname
         LIMIT $1";

pub(super) async fn databases(tx: &Transaction<'_>) -> Result<Vec<String>, Failed> {
    let limit = i64::try_from(limits::MAX_DATABASES).unwrap_or(i64::MAX);
    let rows = tx.query(DATABASES, &[&limit]).await?;
    rows.iter().map(|row| get(row, 0)).collect()
}

/// The code of one object as the server writes it. `None` when it is gone or has none: an
/// aggregate is put together from other functions.
pub(super) async fn definition(
    tx: &Transaction<'_>,
    object: &DefinedObject,
) -> Result<Option<String>, Failed> {
    let row = match object {
        DefinedObject::View { schema, name } => {
            tx.query_opt(
                "SELECT pg_catalog.pg_get_viewdef(c.oid, true)
                 FROM pg_catalog.pg_class c
                 JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                 WHERE n.nspname::text = $1 AND c.relname::text = $2 AND c.relkind IN ('v', 'm')",
                &[schema, name],
            )
            .await?
        }
        DefinedObject::Routine {
            schema,
            name,
            arguments,
            routine: _,
        } => {
            tx.query_opt(
                "SELECT pg_catalog.pg_get_functiondef(p.oid)
                 FROM pg_catalog.pg_proc p
                 JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace
                 WHERE n.nspname::text = $1 AND p.proname::text = $2 AND p.prokind <> 'a'
                   AND pg_catalog.pg_get_function_identity_arguments(p.oid) = $3",
                &[schema, name, arguments],
            )
            .await?
        }
        DefinedObject::Trigger {
            schema,
            table,
            name,
        } => {
            tx.query_opt(
                "SELECT pg_catalog.pg_get_triggerdef(t.oid, true)
                 FROM pg_catalog.pg_trigger t
                 JOIN pg_catalog.pg_class c ON c.oid = t.tgrelid
                 JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                 WHERE n.nspname::text = $1 AND c.relname::text = $2 AND t.tgname::text = $3
                   AND NOT t.tgisinternal",
                &[schema, table, name],
            )
            .await?
        }
    };
    row.map_or(Ok(None), |row| get(&row, 0))
}
