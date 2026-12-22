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
    /// A table that inherits from another, without being a partition.
    Inherit,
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
    SELECT h.inhparent, 'h'::\"char\" FROM pg_catalog.pg_inherits h
      JOIN pg_catalog.pg_class pc ON pc.oid = h.inhrelid AND NOT pc.relispartition
      WHERE h.inhrelid = w.oid
    UNION ALL
    SELECT t.oid, 't'::\"char\" FROM pg_catalog.pg_class t
      WHERE t.reltoastrelid = w.oid AND w.oid <> 0
        AND EXISTS (SELECT 1 FROM pg_catalog.pg_class x WHERE x.oid = w.oid AND x.relkind = 't')
  ) p
)
SELECT o.open, w.oid::int8, w.child::int8, w.edge::text, w.nspname, w.relname, w.relkind, w.direct
FROM (SELECT EXISTS (SELECT 1 FROM pg_catalog.pg_locks t WHERE t.pid = $1 AND t.locktype = 'virtualxid') AS open) o
LEFT JOIN (
  SELECT w.oid, w.child, w.edge, n.nspname::text AS nspname, c.relname::text AS relname, c.relkind::text AS relkind,
         COALESCE(pg_catalog.has_table_privilege(c.oid, 'SELECT') OR pg_catalog.has_any_column_privilege(c.oid, 'SELECT'), true) AS direct
  FROM walk w
  JOIN pg_catalog.pg_class c ON c.oid = w.oid
  JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
) w ON true
";

/// Every column of the relations asked about, as the server spells it: whether the account can
/// read it, whether it is a generated column, and which columns it is computed from. Names are
/// compared in Rust and nowhere else, so what matches does not depend on the database's locale.
/// `pg_attribute` lists every column whatever the account's privileges. Newer servers record what a
/// generated column is computed from on its expression, and older ones on the column itself, so
/// both are read. One more row than the bound is asked for, so that going over it can be told.
const COLUMNS: &str = "
SELECT a.attrelid::int8, a.attname::text,
  COALESCE(pg_catalog.has_column_privilege(a.attrelid, a.attnum, 'SELECT'), true),
  a.attgenerated <> '',
  COALESCE((SELECT array_agg(dep.refobjsubid::int4)
   FROM pg_catalog.pg_depend dep
   WHERE a.attgenerated <> ''
     AND dep.refclassid = 'pg_catalog.pg_class'::regclass AND dep.refobjid = a.attrelid
     AND dep.refobjsubid > 0 AND dep.refobjsubid <> a.attnum
     AND ((dep.classid = 'pg_catalog.pg_class'::regclass
           AND dep.objid = a.attrelid AND dep.objsubid = a.attnum)
       OR (dep.classid = 'pg_catalog.pg_attrdef'::regclass
           AND dep.objid IN (SELECT d.oid FROM pg_catalog.pg_attrdef d
                             WHERE d.adrelid = a.attrelid AND d.adnum = a.attnum)))), '{}'::int4[]),
  a.attnum::int4
FROM pg_catalog.pg_attribute a
WHERE a.attrelid = ANY($1::oid[]) AND a.attnum > 0 AND NOT a.attisdropped
ORDER BY a.attrelid, a.attnum
LIMIT $2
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
    match tokio::time::timeout(Duration::from_millis(crate::limits::CHECK_TIMEOUT_MS), work).await {
        Ok(Ok(value)) => Ok(value),
        _ => Err(unavailable()),
    }
}

/// Reads the lock list of backend `pid`. A backend that holds no virtual transaction lock is not
/// inside a transaction, so its list says nothing: that is "could not check", never "nothing locked".
pub(super) async fn read_locks(client: &Client, pid: i32) -> Result<Locks, Failure> {
    let rows = bounded(client.query(WALK, &[&pid])).await?;
    if rows.is_empty() {
        return Err(unavailable());
    }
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
        let open: bool = row.try_get(0).map_err(|_| unavailable())?;
        if !open {
            return Err(unavailable());
        }
        let Some(oid) = row
            .try_get::<_, Option<i64>>(1)
            .map_err(|_| unavailable())?
        else {
            // The transaction is open and has locked no relation.
            continue;
        };
        let read = || -> Result<_, tokio_postgres::Error> {
            Ok((
                row.try_get::<_, Option<i64>>(2)?,
                row.try_get::<_, Option<String>>(3)?,
                row.try_get::<_, String>(4)?,
                row.try_get::<_, String>(5)?,
                row.try_get::<_, String>(6)?,
                row.try_get::<_, bool>(7)?,
            ))
        };
        let (child, edge, schema, name, kind, direct) = read().map_err(|_| unavailable())?;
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
                    "h" => Edge::Inherit,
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
        for _ in 0..limits::MAX_BASE_HOPS {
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

    /// The relation and every table above it, through partitions and ordinary inheritance alike.
    /// `None` when the hierarchy is larger than the check will follow, which is a refusal.
    fn all_ancestors(&self, oid: i64) -> Option<Vec<i64>> {
        let mut found = vec![oid];
        let mut at = 0;
        while at < found.len() {
            if let Some(parents) = self.parents.get(&found[at]) {
                for (parent, edge) in parents {
                    if matches!(edge, Edge::Partition | Edge::Inherit) && !found.contains(parent) {
                        found.push(*parent);
                        if found.len() > limits::MAX_HIERARCHY {
                            return None;
                        }
                    }
                }
            }
            at += 1;
        }
        Some(found)
    }

    /// The relation and every partitioned table above it.
    fn with_partition_ancestors(&self, oid: i64) -> Vec<i64> {
        let mut found = vec![oid];
        let mut at = 0;
        while at < found.len() && found.len() < limits::MAX_HIERARCHY {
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
            // The lock list is read on the second connection, so no statement needs a system
            // relation, and `pg_locks` shows other sessions' work like any other.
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

/// One relation the statement locked, and a denied column that may belong to it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Candidate {
    relation: i64,
    column: String,
}

fn table_like(kind: char) -> bool {
    matches!(kind, 'r' | 'p' | 'v' | 'm' | 'f')
}

fn same_name(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

/// Which (relation, column) pairs could be a denied column. A denial that names a table covers
/// that table, its partitions and its inheritance children; one that does not covers every
/// relation. PostgreSQL checks the privileges of the table a statement names, not of the children
/// it reads along, so a denied column is judged on the relation and on every table above it.
/// Names compare without regard to case, in [`same_name`]. Duplicates are removed only when exactly
/// equal. Whether a relation has the column at all is read from the server in [`COLUMNS`].
fn candidates(locks: &Locks, scope: &ReadScope) -> Result<Vec<Candidate>, Failure> {
    let mut found: Vec<Candidate> = Vec::new();
    for oid in &locks.locked {
        let Some(info) = locks.info(*oid) else {
            continue;
        };
        if !table_like(info.kind) {
            continue;
        }
        let family = locks.all_ancestors(*oid).ok_or_else(|| {
            refusal("The statement uses a table hierarchy larger than Mirno can check, so it was not run.".to_owned())
        })?;
        for denied in &scope.denied_columns {
            let applies = match &denied.table {
                None => true,
                Some(table) => family.iter().filter_map(|o| locks.info(*o)).any(|i| {
                    same_name(&i.schema, &table.schema) && same_name(&i.name, &table.name)
                }),
            };
            if !applies {
                continue;
            }
            for member in &family {
                if locks.info(*member).is_some_and(|i| table_like(i.kind))
                    && !found
                        .iter()
                        .any(|c| c.relation == *member && c.column == denied.column)
                {
                    found.push(Candidate {
                        relation: *member,
                        column: denied.column.clone(),
                    });
                }
            }
        }
    }
    Ok(found)
}

/// A denied column that exists on a relation the statement locked.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Present {
    relation: i64,
    column: String,
    /// The account may read it.
    readable: bool,
    /// A generated column the account may read that is computed from it.
    generated: Option<String>,
}

fn refusal(message: String) -> Failure {
    Failure::Refused {
        error: DriverError::new(ErrorCode::PermissionDenied, message),
        only_catalogs: false,
    }
}

/// The rules for denied columns, given which of them exist on what the statement locked.
fn judge(locks: &Locks, present: &[Present]) -> Result<(), Failure> {
    // A materialized view or foreign table holds or reaches data this code cannot trace.
    if let Some(info) = locks
        .locked
        .iter()
        .filter_map(|oid| locks.info(*oid))
        .find(|info| matches!(info.kind, 'm' | 'f'))
    {
        return Err(refusal(format!(
            "Reading {}.{} is not allowed while columns are restricted, because Mirno cannot trace what it holds.",
            label(&info.schema),
            label(&info.name)
        )));
    }
    let name_of = |relation: i64| -> (String, String) {
        locks
            .info(relation)
            .map(|i| (label(&i.schema), label(&i.name)))
            .unwrap_or_default()
    };
    let Some(first) = present.first() else {
        return Ok(());
    };
    // A column the account cannot read still counts here: a view can show it.
    if locks
        .locked
        .iter()
        .filter_map(|oid| locks.info(*oid))
        .any(|info| info.kind == 'v')
    {
        let (schema, name) = name_of(first.relation);
        return Err(refusal(format!(
            "This statement reads a view while {schema}.{name} has restricted columns. Mirno cannot tell what a view exposes, so it was not run."
        )));
    }
    for found in present {
        let (schema, name) = name_of(found.relation);
        if found.readable {
            return Err(refusal(format!(
                "This account can read the restricted column {schema}.{name}.{}. Revoke SELECT on that column from the account.",
                label(&found.column)
            )));
        }
        if let Some(generated) = &found.generated {
            return Err(refusal(format!(
                "This account can read the generated column {schema}.{name}.{} that is computed from the restricted column {}. Revoke SELECT on it from the account.",
                label(generated.split(',').next().unwrap_or_default()),
                label(&found.column)
            )));
        }
    }
    Ok(())
}

/// Checks the denied columns against what exists and what the account may read.
async fn check_denied(client: &Client, locks: &Locks, scope: &ReadScope) -> Result<(), Failure> {
    let wanted = candidates(locks, scope)?;
    let mut present = Vec::new();
    if !wanted.is_empty() {
        let mut relations = Vec::new();
        for candidate in &wanted {
            let oid = u32::try_from(candidate.relation).map_err(|_| unavailable())?;
            if !relations.contains(&oid) {
                relations.push(oid);
            }
        }
        let cap = i64::try_from(limits::MAX_ATTRIBUTES).map_err(|_| unavailable())?;
        let rows = bounded(client.query(COLUMNS, &[&relations, &(cap + 1)])).await?;
        if rows.len() > limits::MAX_ATTRIBUTES {
            return Err(refusal(
                "The statement uses tables with more columns than Mirno can check, so it was not run."
                    .to_owned(),
            ));
        }
        let mut attributes = Vec::with_capacity(rows.len());
        for row in &rows {
            let depends: Vec<i32> = row.try_get(4).map_err(|_| unavailable())?;
            attributes.push(Attribute {
                relation: row.try_get(0).map_err(|_| unavailable())?,
                name: row.try_get(1).map_err(|_| unavailable())?,
                readable: row.try_get(2).map_err(|_| unavailable())?,
                generated: row.try_get(3).map_err(|_| unavailable())?,
                number: row.try_get(5).map_err(|_| unavailable())?,
                depends,
            });
        }
        present = match_denied(&wanted, &attributes);
    }
    judge(locks, &present)
}

/// One column of a locked relation, as the server reports it.
#[derive(Debug, Clone)]
struct Attribute {
    relation: i64,
    name: String,
    number: i32,
    readable: bool,
    generated: bool,
    /// The numbers of the other columns a generated column is computed from, as recorded.
    depends: Vec<i32>,
}

impl Attribute {
    /// Whether this generated column can show the column with that number. One with no recorded
    /// source counts as computed from every column, because the record may be kept elsewhere.
    fn computed_from(&self, number: i32) -> bool {
        self.generated && (self.depends.is_empty() || self.depends.contains(&number))
    }
}

/// Which of the candidates are columns of their relation, by [`same_name`], and what the account
/// can read of them. Matching more than the exact name only refuses more.
fn match_denied(wanted: &[Candidate], attributes: &[Attribute]) -> Vec<Present> {
    let mut present: Vec<Present> = Vec::new();
    for candidate in wanted {
        for attribute in attributes
            .iter()
            .filter(|a| a.relation == candidate.relation && same_name(&a.name, &candidate.column))
        {
            let generated = attributes
                .iter()
                .filter(|g| {
                    g.relation == attribute.relation
                        && g.number != attribute.number
                        && g.readable
                        && g.computed_from(attribute.number)
                })
                .map(|g| g.name.clone())
                .collect::<Vec<_>>();
            let found = Present {
                relation: attribute.relation,
                column: attribute.name.clone(),
                readable: attribute.readable,
                generated: (!generated.is_empty()).then(|| generated.join(",")),
            };
            if !present
                .iter()
                .any(|p| p.relation == found.relation && p.column == found.column)
            {
                present.push(found);
            }
        }
    }
    present.sort_by(|a, b| (a.relation, &a.column).cmp(&(b.relation, &b.column)));
    present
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
    fn system_catalogs_are_refused_including_the_lock_list() {
        let open = scope(None);
        let (message, only) = refused(&world(&[1, 7]), &open).expect("refused");
        assert_eq!(message, "Reading system tables is not allowed here.");
        assert!(only);
        assert!(refused(&world(&[8]), &open).is_some());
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
        assert_eq!(
            message,
            "Reading table core.metrics_2026 is not allowed here."
        );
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

    fn named(table: Option<&str>, column: &str) -> DeniedColumn {
        DeniedColumn {
            table: table.map(self::table),
            column: column.to_owned(),
        }
    }

    fn scope_with(denied: Vec<DeniedColumn>) -> ReadScope {
        ReadScope {
            tables: None,
            denied_columns: denied,
        }
    }

    fn pair(relation: i64, column: &str) -> Candidate {
        Candidate {
            relation,
            column: column.to_owned(),
        }
    }

    #[test]
    fn a_denial_with_a_table_covers_that_table_and_its_partitions() {
        let denied = scope_with(vec![
            named(Some("accounts"), "recovery_code"),
            named(Some("metrics"), "secret"),
        ]);
        let found = |locked: &[i64]| candidates(&world(locked), &denied).expect("candidates");
        assert_eq!(found(&[1, 2]), [pair(1, "recovery_code")]);
        // A partition read on its own carries the denial of the table it belongs to, and the
        // table above it is judged too, because that is where PostgreSQL checks privileges.
        assert_eq!(found(&[9]), [pair(9, "secret"), pair(10, "secret")]);
        assert!(found(&[5]).is_empty());
    }

    #[test]
    fn a_denial_without_a_table_covers_every_relation_that_may_have_the_column() {
        let denied = scope_with(vec![named(None, "ssn")]);
        assert_eq!(
            candidates(&world(&[1, 5, 6, 2]), &denied).expect("candidates"),
            [pair(1, "ssn"), pair(5, "ssn"), pair(6, "ssn")],
            "tables and views, never indexes"
        );
    }

    /// 20 is the top of a chain 21 <- 22 <- 23 of ordinary inheritance, 24 a partition of 22.
    fn chain() -> Locks {
        let mut locks = world(&[]);
        for (oid, name, kind) in [
            (20, "top", 'r'),
            (21, "mid", 'r'),
            (22, "leaf", 'r'),
            (23, "part", 'r'),
        ] {
            locks.info.insert(oid, info("core", name, kind, true));
        }
        locks
            .parents
            .entry(21)
            .or_default()
            .push((20, Edge::Inherit));
        locks
            .parents
            .entry(22)
            .or_default()
            .push((21, Edge::Inherit));
        locks
            .parents
            .entry(23)
            .or_default()
            .push((22, Edge::Partition));
        locks
    }

    #[test]
    fn a_denial_on_a_child_is_judged_on_every_table_above_it() {
        let mut locks = chain();
        locks.locked = vec![22];
        let denied = scope_with(vec![named(Some("leaf"), "secret")]);
        assert_eq!(
            candidates(&locks, &denied).expect("candidates"),
            [pair(22, "secret"), pair(21, "secret"), pair(20, "secret")]
        );
        // Through two levels and a partition.
        locks.locked = vec![23];
        let denied = scope_with(vec![named(Some("part"), "secret")]);
        let found = candidates(&locks, &denied).expect("candidates");
        assert_eq!(found.len(), 4, "{found:?}");
        // Inheritance does not widen what a grant allows: only partitions count for that.
        assert_eq!(locks.with_partition_ancestors(23), [23, 22]);
        assert_eq!(
            locks.all_ancestors(23).expect("ancestors"),
            [23, 22, 21, 20]
        );
    }

    #[test]
    fn a_hierarchy_larger_than_the_cap_is_refused_not_cut_short() {
        let mut locks = Locks::default();
        for oid in 1..=(limits::MAX_HIERARCHY as i64 + 5) {
            locks
                .info
                .insert(oid, info("core", &format!("t{oid}"), 'r', true));
            if oid > 1 {
                locks
                    .parents
                    .entry(oid - 1)
                    .or_default()
                    .push((oid, Edge::Inherit));
            }
        }
        locks.locked = vec![1];
        let denied = scope_with(vec![named(None, "secret")]);
        assert!(matches!(
            candidates(&locks, &denied),
            Err(Failure::Refused { .. })
        ));
        assert!(locks.all_ancestors(1).is_none());
    }

    fn attribute(relation: i64, name: &str, number: i32, readable: bool) -> Attribute {
        Attribute {
            relation,
            name: name.to_owned(),
            number,
            readable,
            generated: false,
            depends: vec![],
        }
    }

    #[test]
    fn duplicates_go_only_when_exactly_equal_and_matching_is_done_here() {
        let mut locks = world(&[1]);
        locks.info.insert(1, info("core", "accounts", 'r', true));
        let denied = scope_with(vec![
            named(None, "\u{c9}COLE"),
            named(None, "\u{e9}cole"),
            named(None, "\u{e9}cole"),
        ]);
        let found = candidates(&locks, &denied).expect("candidates");
        assert_eq!(found, [pair(1, "\u{c9}COLE"), pair(1, "\u{e9}cole")]);
        // Whatever the database's locale does to the names, the match is made here.
        let attributes = [
            attribute(1, "\u{e9}cole", 2, false),
            attribute(1, "id", 1, true),
        ];
        let present = match_denied(&found, &attributes);
        assert_eq!(present.len(), 1);
        assert_eq!(present[0].column, "\u{e9}cole");
        assert!(!present[0].readable);
    }

    #[test]
    fn a_generated_column_with_no_recorded_source_counts_as_computed_from_the_denied_one() {
        let mut unknown = attribute(1, "shout", 3, true);
        unknown.generated = true;
        let mut other = attribute(1, "doubled", 4, true);
        other.generated = true;
        other.depends = vec![1];
        let attributes = [attribute(1, "ssn", 2, false), unknown, other];
        let present = match_denied(&[pair(1, "ssn")], &attributes);
        assert_eq!(present[0].generated.as_deref(), Some("shout"));
    }

    #[test]
    fn a_readable_column_computed_from_a_denied_one_is_found() {
        let mut computed = attribute(1, "shout", 3, true);
        computed.generated = true;
        computed.depends = vec![2];
        let attributes = [attribute(1, "ssn", 2, false), computed];
        let present = match_denied(&[pair(1, "SSN")], &attributes);
        assert_eq!(present[0].generated.as_deref(), Some("shout"));
    }

    #[test]
    fn denied_names_match_without_regard_to_case_and_grants_do_not() {
        let mut locks = world(&[1]);
        locks.info.insert(1, info("core", "Accounts", 'r', true));
        let denied = scope_with(vec![DeniedColumn {
            table: Some(mirno_contracts::TableRef {
                schema: "CORE".to_owned(),
                name: "accounts".to_owned(),
            }),
            column: "SSN".to_owned(),
        }]);
        assert_eq!(
            candidates(&locks, &denied).expect("candidates"),
            [pair(1, "SSN")]
        );
        // A grant for "Accounts" is not one for "accounts".
        let granted = scope(Some(&["accounts"]));
        assert!(refused(&locks, &granted).is_some());
        assert!(refused(&locks, &scope(Some(&["Accounts"]))).is_none());
    }

    fn present(relation: i64, column: &str, readable: bool, generated: Option<&str>) -> Present {
        Present {
            relation,
            column: column.to_owned(),
            readable,
            generated: generated.map(str::to_owned),
        }
    }

    #[test]
    fn a_denied_column_that_does_not_exist_on_what_was_touched_refuses_nothing() {
        // The server found no such column on any locked relation, so nothing is "present", not even
        // with a view among the locks.
        assert!(judge(&world(&[1, 6]), &[]).is_ok());
        assert!(judge(&world(&[1]), &[]).is_ok());
    }

    #[test]
    fn a_column_that_exists_and_cannot_be_read_still_counts_for_views() {
        let hidden = [present(1, "recovery_code", false, None)];
        assert!(judge(&world(&[1]), &hidden).is_ok());
        let error = judge(&world(&[1, 6]), &hidden).expect_err("view");
        let Failure::Refused { error, .. } = error else {
            panic!("refused expected");
        };
        assert!(error.message.contains("view"), "{error:?}");
    }

    #[test]
    fn a_readable_or_derived_denied_column_is_refused() {
        let readable = [present(1, "recovery_code", true, None)];
        assert!(judge(&world(&[1]), &readable).is_err());
        let derived = [present(1, "recovery_code", false, Some("upper_code"))];
        assert!(judge(&world(&[1]), &derived).is_err());
        assert!(judge(&world(&[1]), &[present(1, "recovery_code", false, None)]).is_ok());
    }

    #[test]
    fn matviews_and_foreign_tables_are_refused_while_columns_are_restricted() {
        let mut locks = world(&[5]);
        locks.info.insert(11, info("core", "snapshot", 'm', true));
        locks.locked.push(11);
        assert!(judge(&locks, &[]).is_err());
    }
}

/// Tests that need the fixture servers. They read `MIRNO_SERVERS` and fail without it.
#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod server_tests {
    use super::*;
    use mirno_fixtures::Servers;
    use tokio_postgres::NoTls;

    async fn connect(user: &str, password: &str) -> (Client, i32) {
        let servers = Servers::from_env().expect("MIRNO_SERVERS describes the fixture servers");
        let mut config = tokio_postgres::Config::new();
        config
            .host(&servers.postgres.host)
            .port(servers.postgres.port)
            .user(user)
            .password(password)
            .dbname("lumen_local");
        let (client, connection) = config.connect(NoTls).await.expect("connect");
        tokio::spawn(connection);
        let pid = client
            .query_one("SELECT pg_backend_pid()", &[])
            .await
            .expect("pid")
            .get(0);
        (client, pid)
    }

    async fn reader() -> (Client, i32) {
        let servers = Servers::from_env().expect("MIRNO_SERVERS");
        let login = servers.postgres.readers.get("lumen_local").expect("reader");
        connect(&login.user, &login.password).await
    }

    #[tokio::test]
    #[ignore = "needs a server"]
    async fn the_lock_list_of_a_backend_without_a_transaction_is_not_an_answer() {
        let (inspector, _) = reader().await;
        let (_idle, idle_pid) = reader().await;
        let outcome = read_locks(&inspector, idle_pid).await;
        assert!(
            matches!(outcome, Err(Failure::Unavailable(_))),
            "{outcome:?}"
        );
        // A pid that belongs to nobody is the same.
        let outcome = read_locks(&inspector, 2_000_000_000).await;
        assert!(
            matches!(outcome, Err(Failure::Unavailable(_))),
            "{outcome:?}"
        );
        // The full check refuses to pass it, whatever the scope.
        let outcome = check(&inspector, idle_pid, &ReadScope::default()).await;
        assert!(
            matches!(outcome, Err(Failure::Unavailable(_))),
            "{outcome:?}"
        );
    }

    #[tokio::test]
    #[ignore = "needs a server"]
    async fn the_lock_list_of_a_backend_in_a_transaction_is_read() {
        let (inspector, _) = reader().await;
        let (busy, pid) = reader().await;
        busy.batch_execute("BEGIN READ ONLY").await.expect("begin");
        let empty = read_locks(&inspector, pid)
            .await
            .expect("open, nothing locked");
        assert!(empty.locked.is_empty());
        busy.batch_execute("SELECT id FROM core.accounts LIMIT 1")
            .await
            .expect("read");
        let locks = read_locks(&inspector, pid).await.expect("locks");
        assert!(
            locks
                .locked
                .iter()
                .filter_map(|oid| locks.info(*oid))
                .any(|i| i.schema == "core" && i.name == "accounts"),
            "{locks:?}"
        );
        busy.batch_execute("ROLLBACK").await.expect("rollback");
        let outcome = read_locks(&inspector, pid).await;
        assert!(
            matches!(outcome, Err(Failure::Unavailable(_))),
            "{outcome:?}"
        );
    }
}
