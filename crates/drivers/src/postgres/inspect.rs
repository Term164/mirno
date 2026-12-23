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

/// What `pg_class.relkind` says a relation is. A kind this code does not know is `Other`, which
/// is never allowed through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RelKind {
    Table,
    Partitioned,
    View,
    MaterializedView,
    ForeignTable,
    Sequence,
    CompositeType,
    Other,
}

impl RelKind {
    fn from_char(code: char) -> Self {
        match code {
            'r' => Self::Table,
            'p' => Self::Partitioned,
            'v' => Self::View,
            'm' => Self::MaterializedView,
            'f' => Self::ForeignTable,
            'S' => Self::Sequence,
            'c' => Self::CompositeType,
            _ => Self::Other,
        }
    }

    /// Relations that hold or show rows of columns a grant can restrict.
    fn is_table_like(self) -> bool {
        matches!(
            self,
            Self::Table
                | Self::Partitioned
                | Self::View
                | Self::MaterializedView
                | Self::ForeignTable
        )
    }
}

/// One relation the server reports, and how it hangs together with the others.
#[derive(Debug, Clone)]
pub(super) struct Info {
    pub schema: String,
    pub name: String,
    pub kind: RelKind,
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

/// One row of the walk: a locked relation (no child) or an edge from a relation to its parent.
struct WalkRow {
    oid: i64,
    child: Option<i64>,
    edge: Option<Edge>,
    info: Info,
}

fn edge_from(code: &str) -> Option<Edge> {
    match code {
        "i" => Some(Edge::Index),
        "p" => Some(Edge::Partition),
        "h" => Some(Edge::Inherit),
        "t" => Some(Edge::Toast),
        _ => None,
    }
}

fn too_many_relations() -> Failure {
    Failure::Refused {
        error: DriverError::new(
            ErrorCode::PermissionDenied,
            "The statement uses more tables than Mirno can check, so it was not run.",
        ),
        only_catalogs: false,
    }
}

/// Reads one row. `None` when the transaction is open and has locked no relation. A row that does
/// not read as expected makes the whole check unavailable.
fn read_walk_row(row: &tokio_postgres::Row) -> Result<Option<WalkRow>, Failure> {
    let open: bool = row.try_get(0).map_err(|_| unavailable())?;
    if !open {
        return Err(unavailable());
    }
    let Some(oid) = row
        .try_get::<_, Option<i64>>(1)
        .map_err(|_| unavailable())?
    else {
        return Ok(None);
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
    let edge = match (child, edge.as_deref()) {
        (None, _) => None,
        (Some(_), Some(code)) => Some(edge_from(code).ok_or_else(unavailable)?),
        (Some(_), None) => return Err(unavailable()),
    };
    Ok(Some(WalkRow {
        oid,
        child,
        edge,
        info: Info {
            schema,
            name,
            kind: kind
                .chars()
                .next()
                .map_or(RelKind::Other, RelKind::from_char),
            direct,
        },
    }))
}

/// Reads the lock list of backend `pid`. A backend that holds no virtual transaction lock is not
/// inside a transaction, so its list says nothing: that is "could not check", never "nothing locked".
pub(super) async fn read_locks(client: &Client, pid: i32) -> Result<Locks, Failure> {
    let rows = bounded(client.query(WALK, &[&pid])).await?;
    if rows.is_empty() {
        return Err(unavailable());
    }
    if rows.len() > limits::MAX_LOCKED_RELATIONS {
        return Err(too_many_relations());
    }
    let mut locks = Locks::default();
    let mut seen = HashSet::new();
    for row in &rows {
        let Some(WalkRow {
            oid,
            child,
            edge,
            info,
        }) = read_walk_row(row)?
        else {
            continue;
        };
        locks.info.entry(oid).or_insert(info);
        match (child, edge) {
            (Some(child), Some(edge)) => locks.parents.entry(child).or_default().push((oid, edge)),
            _ => {
                if seen.insert(oid) {
                    locks.locked.push(oid);
                }
            }
        }
    }
    Ok(locks)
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
            .is_some_and(|info| info.kind == RelKind::View && listed(scope, info))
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
        if super::session::is_system_schema(&base.schema) {
            // The lock list is read on the second connection, so no statement needs a system
            // relation, and `pg_locks` shows other sessions' work like any other.
            catalogs.get_or_insert_with(|| catalog(base));
            continue;
        }
        match base.kind {
            RelKind::CompositeType => continue,
            RelKind::Sequence => {}
            kind if kind.is_table_like() => {}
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
        if !info.kind.is_table_like() {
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
                if locks.info(*member).is_some_and(|i| i.kind.is_table_like())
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
    /// The generated columns the account may read that are computed from it.
    generated: Vec<String>,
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
        .find(|info| matches!(info.kind, RelKind::MaterializedView | RelKind::ForeignTable))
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
        .any(|info| info.kind == RelKind::View)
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
        if let Some(generated) = found.generated.first() {
            return Err(refusal(format!(
                "This account can read the generated column {schema}.{name}.{} that is computed from the restricted column {}. Revoke SELECT on it from the account.",
                label(generated),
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
            let generated: Vec<String> = attributes
                .iter()
                .filter(|g| {
                    g.relation == attribute.relation
                        && g.number != attribute.number
                        && g.readable
                        && g.computed_from(attribute.number)
                })
                .map(|g| g.name.clone())
                .collect();
            let found = Present {
                relation: attribute.relation,
                column: attribute.name.clone(),
                readable: attribute.readable,
                generated,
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
mod tests;

/// Tests that need the fixture servers. They read `MIRNO_SERVERS` and fail without it.
#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod server_tests;
