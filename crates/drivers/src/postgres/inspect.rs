//! What did the statement touch?
//!
//! The server holds a lock on every relation a statement uses until the transaction ends. That
//! covers tables behind a view, tables in a branch that never runs, partitions, and tables read by
//! a function such as `query_to_xml`. A second connection, logged in as the same account, reads
//! the first connection's lock list and compares it with the scope. It is a second connection on
//! purpose: reading the list on the session that holds the locks would add locks of its own on the
//! system catalogs, which could not then be told from a statement that reads them.
//!
//! The comparison is a pure function of what the server reports, so it is tested without one.

use super::{error::label, limits};
use crate::{DriverError, ReadScope};
use mirno_contracts::ErrorCode;
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use tokio_postgres::Client;

/// One relation the server reports, and how it hangs together with the others.
#[derive(Debug, Clone)]
pub(super) struct Info {
    pub schema: String,
    pub name: String,
    pub kind: char,
    /// The account can read it directly: a table privilege, or any column privilege.
    pub direct: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Edge {
    /// An index to its table.
    Index,
    /// A partition to the table it is a partition of.
    Partition,
    /// A TOAST table to the table that owns it.
    Toast,
}

/// The lock list, resolved.
#[derive(Debug, Default)]
pub(super) struct Locks {
    pub locked: Vec<i64>,
    pub info: HashMap<i64, Info>,
    pub parents: HashMap<i64, Vec<(i64, Edge)>>,
}

#[derive(Debug)]
pub(super) enum Failure {
    /// The statement reads something outside the scope.
    Refused {
        error: DriverError,
        /// Every refusal was about system catalogs, which the driver's own type lookups can cause.
        only_catalogs: bool,
    },
    /// The check itself could not be made, so the statement is not allowed either.
    Unavailable(DriverError),
}

const WALK: &str = "
WITH RECURSIVE locked AS (
  SELECT DISTINCT l.relation AS oid
  FROM pg_catalog.pg_locks l
  WHERE l.pid = $1 AND l.locktype = 'relation' AND l.relation IS NOT NULL
    AND (l.database = 0 OR l.database = (SELECT d.oid FROM pg_catalog.pg_database d WHERE d.datname = pg_catalog.current_database()))
),
walk(oid, child, edge) AS (
  SELECT oid, NULL::oid, NULL::\"char\" FROM locked
  UNION
  SELECT p.parent, w.oid, p.edge
  FROM walk w CROSS JOIN LATERAL (
    SELECT i.indrelid AS parent, 'i'::\"char\" AS edge FROM pg_catalog.pg_index i WHERE i.indexrelid = w.oid
    UNION ALL
    SELECT h.inhparent, 'p'::\"char\" FROM pg_catalog.pg_inherits h
      JOIN pg_catalog.pg_class pc ON pc.oid = h.inhrelid AND pc.relispartition
      WHERE h.inhrelid = w.oid
    UNION ALL
    SELECT t.oid, 't'::\"char\" FROM pg_catalog.pg_class t
      WHERE t.reltoastrelid = w.oid AND w.oid <> 0
        AND EXISTS (SELECT 1 FROM pg_catalog.pg_class x WHERE x.oid = w.oid AND x.relkind = 't')
  ) p
)
SELECT w.oid::int8, w.child::int8, w.edge::text, n.nspname::text, c.relname::text, c.relkind::text,
       COALESCE(pg_catalog.has_table_privilege(c.oid, 'SELECT') OR pg_catalog.has_any_column_privilege(c.oid, 'SELECT'), true)
FROM walk w
JOIN pg_catalog.pg_class c ON c.oid = w.oid
JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
";

const COLUMNS: &str = "
SELECT t.rel::int8, t.col::text,
  COALESCE(pg_catalog.has_column_privilege(t.rel, t.col, 'SELECT'), true),
  (SELECT string_agg(g.attname::text, ',')
   FROM pg_catalog.pg_attribute g
   JOIN pg_catalog.pg_attrdef d ON d.adrelid = g.attrelid AND d.adnum = g.attnum
   JOIN pg_catalog.pg_depend dep ON dep.classid = 'pg_catalog.pg_attrdef'::regclass
     AND dep.objid = d.oid AND dep.refobjid = t.rel AND dep.refobjsubid = a.attnum
   WHERE g.attrelid = t.rel AND g.attgenerated <> '' AND NOT g.attisdropped
     AND COALESCE(pg_catalog.has_column_privilege(t.rel, g.attnum, 'SELECT'), true))
FROM unnest($1::oid[], $2::text[]) AS t(rel, col)
JOIN pg_catalog.pg_attribute a ON a.attrelid = t.rel AND a.attname = t.col AND NOT a.attisdropped
";

fn unavailable() -> Failure {
    Failure::Unavailable(DriverError::new(
        ErrorCode::DatabaseError,
        "Mirno could not read which tables the statement uses, so it was not run.",
    ))
}

async fn bounded<T>(
    work: impl std::future::Future<Output = Result<T, tokio_postgres::Error>>,
) -> Result<T, Failure> {
    match tokio::time::timeout(Duration::from_millis(limits::CHECK_TIMEOUT_MS), work).await {
        Ok(Ok(value)) => Ok(value),
        _ => Err(unavailable()),
    }
}

/// Reads the lock list of backend `pid`.
pub(super) async fn read_locks(client: &Client, pid: i32) -> Result<Locks, Failure> {
    let rows = bounded(client.query(WALK, &[&pid])).await?;
    if rows.len() > limits::MAX_LOCKED_RELATIONS {
        return Err(Failure::Refused {
            error: DriverError::new(
                ErrorCode::PermissionDenied,
                "The statement uses more tables than Mirno can check, so it was not run.",
            ),
            only_catalogs: false,
        });
    }
    let mut locks = Locks::default();
    let mut seen = HashSet::new();
    for row in &rows {
        let read = || -> Result<_, tokio_postgres::Error> {
            Ok((
                row.try_get::<_, i64>(0)?,
                row.try_get::<_, Option<i64>>(1)?,
                row.try_get::<_, Option<String>>(2)?,
                row.try_get::<_, String>(3)?,
                row.try_get::<_, String>(4)?,
                row.try_get::<_, String>(5)?,
                row.try_get::<_, bool>(6)?,
            ))
        };
        let (oid, child, edge, schema, name, kind, direct) = read().map_err(|_| unavailable())?;
        locks.info.entry(oid).or_insert(Info {
            schema,
            name,
            kind: kind.chars().next().unwrap_or('?'),
            direct,
        });
        match (child, edge.as_deref()) {
            (None, _) => {
                if seen.insert(oid) {
                    locks.locked.push(oid);
                }
            }
            (Some(child), Some(edge)) => {
                let edge = match edge {
                    "i" => Edge::Index,
                    "p" => Edge::Partition,
                    "t" => Edge::Toast,
                    _ => return Err(unavailable()),
                };
                locks.parents.entry(child).or_default().push((oid, edge));
            }
            (Some(_), None) => return Err(unavailable()),
        }
    }
    Ok(locks)
}

fn is_system_schema(schema: &str) -> bool {
    matches!(schema, "pg_catalog" | "information_schema")
        || schema.starts_with("pg_toast")
        || schema.starts_with("pg_temp")
}

fn listed(scope: &ReadScope, info: &Info) -> bool {
    scope.tables.as_ref().is_some_and(|tables| {
        tables
            .iter()
            .any(|t| t.schema == info.schema && t.name == info.name)
    })
}

impl Locks {
    fn info(&self, oid: i64) -> Option<&Info> {
        self.info.get(&oid)
    }

    /// Follows an index to its table, and a TOAST table to its owner.
    fn base(&self, mut oid: i64) -> i64 {
        for _ in 0..8 {
            let hop = self.parents.get(&oid).and_then(|parents| {
                parents
                    .iter()
                    .find(|(_, edge)| matches!(edge, Edge::Index | Edge::Toast))
            });
            match hop {
                Some((parent, _)) => oid = *parent,
                None => break,
            }
        }
        oid
    }

    /// The relation and every partitioned table above it.
    fn with_partition_ancestors(&self, oid: i64) -> Vec<i64> {
        let mut found = vec![oid];
        let mut at = 0;
        while at < found.len() && found.len() < 64 {
            if let Some(parents) = self.parents.get(&found[at]) {
                for (parent, edge) in parents {
                    if *edge == Edge::Partition && !found.contains(parent) {
                        found.push(*parent);
                    }
                }
            }
            at += 1;
        }
        found
    }

    /// Every relation `oid` leads to through any link, itself included.
    fn lineage(&self, oid: i64) -> Vec<i64> {
        let mut found = vec![oid];
        let mut at = 0;
        while at < found.len() && found.len() < 256 {
            if let Some(parents) = self.parents.get(&found[at]) {
                for (parent, _) in parents {
                    if !found.contains(parent) {
                        found.push(*parent);
                    }
                }
            }
            at += 1;
        }
        found
    }
}

fn table_error(info: &Info) -> DriverError {
    DriverError::new(
        ErrorCode::PermissionDenied,
        format!(
            "Reading table {}.{} is not allowed here.",
            label(&info.schema),
            label(&info.name)
        ),
    )
}

/// Compares the locked relations with the scope. Returns the relations that matter for denied
/// columns when everything else is in order.
fn compare(locks: &Locks, scope: &ReadScope) -> Result<(), Failure> {
    let catalog = |_: &Info| Failure::Refused {
        error: DriverError::new(
            ErrorCode::PermissionDenied,
            "Reading system tables is not allowed here.",
        ),
        only_catalogs: true,
    };
    let refuse = |error: DriverError| Failure::Refused {
        error,
        only_catalogs: false,
    };
    // A granted view among the locks is what lets a table the account cannot read directly through.
    let view_granted = locks.locked.iter().any(|oid| {
        locks
            .info(*oid)
            .is_some_and(|info| info.kind == 'v' && listed(scope, info))
    });
    let mut catalogs: Option<Failure> = None;
    for oid in &locks.locked {
        if locks.info(*oid).is_none() {
            return Err(unavailable());
        }
        let base_oid = locks.base(*oid);
        let Some(base) = locks.info(base_oid) else {
            return Err(unavailable());
        };
        if is_system_schema(&base.schema) {
            // The lock list itself is the one system relation a statement may read.
            if base.schema == "pg_catalog" && base.name == "pg_locks" {
                continue;
            }
            catalogs.get_or_insert_with(|| catalog(base));
            continue;
        }
        match base.kind {
            'c' => continue,
            'r' | 'p' | 'v' | 'm' | 'f' | 'S' => {}
            _ => return Err(refuse(table_error(base))),
        }
        if scope.tables.is_none() {
            continue;
        }
        let allowed = locks
            .with_partition_ancestors(base_oid)
            .into_iter()
            .filter_map(|o| locks.info(o))
            .any(|info| listed(scope, info));
        if allowed || (!base.direct && view_granted) {
            continue;
        }
        return Err(refuse(table_error(base)));
    }
    match catalogs {
        Some(failure) => Err(failure),
        None => Ok(()),
    }
}

/// Denied columns of the tables the statement touches: which relations, and which columns.
struct Touch {
    table: Info,
    relations: Vec<i64>,
    columns: Vec<String>,
}

fn denied_touches(locks: &Locks, scope: &ReadScope) -> Vec<Touch> {
    let mut touches: Vec<Touch> = Vec::new();
    for (oid, info) in &locks.info {
        let columns: Vec<String> = scope
            .denied_columns
            .iter()
            .filter(|d| d.table.schema == info.schema && d.table.name == info.name)
            .map(|d| d.column.clone())
            .collect();
        if columns.is_empty() {
            continue;
        }
        let mut relations: Vec<i64> = locks
            .locked
            .iter()
            .copied()
            .filter(|locked| locks.lineage(*locked).contains(oid))
            .collect();
        if relations.is_empty() {
            continue;
        }
        relations.sort_unstable();
        touches.push(Touch {
            table: info.clone(),
            relations,
            columns,
        });
    }
    touches
}

/// Checks the denied columns against the account's rights.
async fn check_denied(
    client: &Client,
    locks: &Locks,
    scope: &ReadScope,
) -> Result<(), Failure> {
    let refuse = |message: String| Failure::Refused {
        error: DriverError::new(ErrorCode::PermissionDenied, message),
        only_catalogs: false,
    };
    // A materialized view or foreign table holds or reaches data this code cannot trace.
    if let Some(info) = locks
        .locked
        .iter()
        .filter_map(|oid| locks.info(*oid))
        .find(|info| matches!(info.kind, 'm' | 'f'))
    {
        return Err(refuse(format!(
            "Reading {}.{} is not allowed while columns are restricted, because Mirno cannot trace what it holds.",
            label(&info.schema),
            label(&info.name)
        )));
    }
    let touches = denied_touches(locks, scope);
    let Some(first) = touches.first() else {
        return Ok(());
    };
    if locks
        .locked
        .iter()
        .filter_map(|oid| locks.info(*oid))
        .any(|info| info.kind == 'v')
    {
        return Err(refuse(format!(
            "This statement reads a view while {}.{} has restricted columns. Mirno cannot tell what a view exposes, so it was not run.",
            label(&first.table.schema),
            label(&first.table.name)
        )));
    }
    let mut relations: Vec<u32> = Vec::new();
    let mut columns: Vec<String> = Vec::new();
    let mut owner: HashMap<(u32, String), &Info> = HashMap::new();
    for touch in &touches {
        for relation in &touch.relations {
            let oid = u32::try_from(*relation).map_err(|_| unavailable())?;
            for column in &touch.columns {
                relations.push(oid);
                columns.push(column.clone());
                owner.insert((oid, column.clone()), &touch.table);
            }
        }
    }
    let rows = bounded(client.query(COLUMNS, &[&relations, &columns])).await?;
    for row in &rows {
        let relation = row.try_get::<_, i64>(0).map_err(|_| unavailable())?;
        let column = row.try_get::<_, String>(1).map_err(|_| unavailable())?;
        let readable = row.try_get::<_, bool>(2).map_err(|_| unavailable())?;
        let generated = row
            .try_get::<_, Option<String>>(3)
            .map_err(|_| unavailable())?;
        let table = u32::try_from(relation)
            .ok()
            .and_then(|oid| owner.get(&(oid, column.clone())).copied())
            .ok_or_else(unavailable)?;
        let (schema, name) = (label(&table.schema), label(&table.name));
        if readable {
            return Err(refuse(format!(
                "This account can read the restricted column {schema}.{name}.{}. Revoke SELECT on that column from the account.",
                label(&column)
            )));
        }
        if let Some(generated) = generated {
            return Err(refuse(format!(
                "This account can read the generated column {schema}.{name}.{} that is computed from the restricted column {}. Revoke SELECT on it from the account.",
                label(generated.split(',').next().unwrap_or_default()),
                label(&column)
            )));
        }
    }
    Ok(())
}

/// The whole check for one point in a statement's life.
pub(super) async fn check(client: &Client, pid: i32, scope: &ReadScope) -> Result<(), Failure> {
    let locks = read_locks(client, pid).await?;
    compare(&locks, scope)?;
    if !scope.denied_columns.is_empty() {
        check_denied(client, &locks, scope).await?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;
    use crate::DeniedColumn;

    fn info(schema: &str, name: &str, kind: char, direct: bool) -> Info {
        Info {
            schema: schema.to_owned(),
            name: name.to_owned(),
            kind,
            direct,
        }
    }

    fn table(name: &str) -> mirno_contracts::TableRef {
        mirno_contracts::TableRef {
            schema: "core".to_owned(),
            name: name.to_owned(),
        }
    }

    /// 1 accounts (table), 2 its index, 3 its toast table, 4 the toast index, 5 events,
    /// 6 a view over events, 7 pg_class, 8 pg_locks, 9 a partition of 10, 10 a partitioned table.
    fn world(locked: &[i64]) -> Locks {
        let mut locks = Locks::default();
        for (oid, i) in [
            (1, info("core", "accounts", 'r', true)),
            (2, info("core", "accounts_pkey", 'i', true)),
            (3, info("pg_toast", "pg_toast_1", 't', false)),
            (4, info("pg_toast", "pg_toast_1_index", 'i', false)),
            (5, info("core", "events", 'r', false)),
            (6, info("core", "recent_events", 'v', true)),
            (7, info("pg_catalog", "pg_class", 'r', true)),
            (8, info("pg_catalog", "pg_locks", 'v', true)),
            (9, info("core", "metrics_2026", 'r', true)),
            (10, info("core", "metrics", 'p', true)),
        ] {
            locks.info.insert(oid, i);
        }
        for (child, parent, edge) in [
            (2, 1, Edge::Index),
            (3, 1, Edge::Toast),
            (4, 3, Edge::Index),
            (9, 10, Edge::Partition),
        ] {
            locks.parents.entry(child).or_default().push((parent, edge));
        }
        locks.locked = locked.to_vec();
        locks
    }

    fn scope(tables: Option<&[&str]>) -> ReadScope {
        ReadScope {
            tables: tables.map(|t| t.iter().map(|n| table(n)).collect()),
            denied_columns: Vec::new(),
        }
    }

    fn refused(locks: &Locks, scope: &ReadScope) -> Option<(String, bool)> {
        match compare(locks, scope) {
            Ok(()) => None,
            Err(Failure::Refused {
                error,
                only_catalogs,
            }) => Some((error.message, only_catalogs)),
            Err(Failure::Unavailable(error)) => panic!("{error}"),
        }
    }

    #[test]
    fn an_open_scope_allows_ordinary_relations_and_their_indexes_and_toast() {
        let open = scope(None);
        assert!(refused(&world(&[1, 2, 3, 4, 5, 6]), &open).is_none());
        assert!(refused(&world(&[]), &open).is_none());
    }

    #[test]
    fn system_catalogs_are_refused_except_the_lock_list() {
        let open = scope(None);
        let (message, only) = refused(&world(&[1, 7]), &open).expect("refused");
        assert_eq!(message, "Reading system tables is not allowed here.");
        assert!(only);
        assert!(refused(&world(&[8]), &open).is_none());
    }

    #[test]
    fn a_listed_scope_allows_listed_tables_and_what_belongs_to_them() {
        let only = scope(Some(&["accounts", "metrics"]));
        assert!(refused(&world(&[1, 2, 3, 4]), &only).is_none());
        // A partition is allowed through its parent, and refused without it.
        assert!(refused(&world(&[9, 10]), &only).is_none());
        assert!(refused(&world(&[9]), &only).is_none());
        let narrow = scope(Some(&["accounts"]));
        let (message, only) = refused(&world(&[1, 9]), &narrow).expect("refused");
        assert_eq!(message, "Reading table core.metrics_2026 is not allowed here.");
        assert!(!only);
        let (message, _) = refused(&world(&[5]), &narrow).expect("refused");
        assert!(message.contains("core.events"));
        // An index or TOAST table is judged by its table, so a table outside the list takes its
        // index with it.
        assert!(refused(&world(&[2]), &scope(Some(&["events"]))).is_some());
    }

    #[test]
    fn a_table_behind_a_granted_view_passes_only_when_the_account_cannot_read_it_directly() {
        let granted = scope(Some(&["recent_events"]));
        // events: not readable directly, and the granted view is locked too.
        assert!(refused(&world(&[5, 6]), &granted).is_none());
        // Without the view among the locks the table is a plain outsider.
        assert!(refused(&world(&[5]), &granted).is_some());
        // accounts is readable directly, so the view does not carry it.
        assert!(refused(&world(&[1, 6]), &granted).is_some());
        // An unlisted view carries nothing.
        assert!(refused(&world(&[5, 6]), &scope(Some(&["accounts"]))).is_some());
    }

    #[test]
    fn an_unknown_relation_is_never_a_pass() {
        let mut locks = world(&[1]);
        locks.locked.push(99);
        assert!(matches!(
            compare(&locks, &scope(None)),
            Err(Failure::Unavailable(_))
        ));
        let mut odd = world(&[1]);
        odd.info.insert(1, info("core", "accounts", 'x', true));
        assert!(refused(&odd, &scope(None)).is_some());
    }

    #[test]
    fn denied_columns_are_found_through_indexes_toast_and_partitions() {
        let denied = ReadScope {
            tables: None,
            denied_columns: vec![
                DeniedColumn {
                    table: table("accounts"),
                    column: "recovery_code".to_owned(),
                },
                DeniedColumn {
                    table: table("metrics"),
                    column: "secret".to_owned(),
                },
            ],
        };
        let touches = denied_touches(&world(&[2, 4]), &denied);
        assert_eq!(touches.len(), 1);
        assert_eq!(touches[0].table.name, "accounts");
        assert_eq!(touches[0].relations, vec![2, 4]);
        let touches = denied_touches(&world(&[9]), &denied);
        assert_eq!(touches.len(), 1);
        assert_eq!(touches[0].table.name, "metrics");
        assert_eq!(touches[0].relations, vec![9]);
        assert!(denied_touches(&world(&[5]), &denied).is_empty());
    }
}
