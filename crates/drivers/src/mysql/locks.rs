//! Judges a statement by the metadata locks it holds.
//!
//! The server locks every table a statement uses, behind views, in branches that never run and
//! inside functions, and keeps the locks until the transaction ends. Reading the lock list tells
//! the driver what a statement really touched, whatever its text looked like. This module is
//! the decision only; it does no I/O.

use super::grants::{Access, Rights};
use super::guard::engine;
use super::names::{Names, maybe_same, same_column};
use crate::{DriverError, ReadScope};
use mirno_contracts::ErrorCode;

/// Reads the locks of another connection, by its connection id. The connection that is judged
/// never reads the lock list itself, so a statement that does is seen as one. A connection the
/// server does not instrument has no thread id, and then the list is empty and the probe is
/// missing.
pub(crate) fn lock_list_sql(connection_id: u32) -> String {
    format!(
        "SELECT OBJECT_TYPE, OBJECT_SCHEMA, OBJECT_NAME, LOCK_TYPE, LOCK_STATUS \
         FROM performance_schema.metadata_locks WHERE OWNER_THREAD_ID = PS_THREAD_ID({connection_id}) LIMIT {}",
        engine::MAX_LOCK_ROWS + 1
    )
}

/// What a statement may change in the session counters. Only reads of tables show up as
/// `Com_select`; the rest is what the driver itself runs around the statement.
const ALLOWED_COUNTERS: [&str; 6] = [
    // The server prepares the same statement again when a table it uses was reloaded.
    "Com_stmt_reprepare",
    "Com_begin",
    "Com_set_option",
    "Com_stmt_prepare",
    "Com_stmt_execute",
    "Com_stmt_close",
];

/// Compares the session's statement counters before and after one statement. Statements such as
/// `SHOW CREATE TABLE` or `SHOW PROCESSLIST` take no table lock, so the lock list cannot see them;
/// their own counter moves instead. The driver runs no plain read between the two snapshots, so a
/// statement that is a read adds at least one to `Com_select`.
pub(crate) fn judge_counters(
    before: &std::collections::BTreeMap<String, u64>,
    after: &std::collections::BTreeMap<String, u64>,
) -> Result<(), Refusal> {
    let mut selects = 0;
    for (name, value) in after {
        let delta = value.saturating_sub(before.get(name).copied().unwrap_or(0));
        if delta == 0 {
            continue;
        }
        match name.as_str() {
            "Com_select" => selects = delta,
            // The driver reads the counters once more after the statement.
            "Com_show_status" if delta == 1 => {}
            other if ALLOWED_COUNTERS.contains(&other) => {}
            _ => return Err(Refusal::NotARead),
        }
    }
    if selects >= 1 {
        Ok(())
    } else {
        Err(Refusal::NotARead)
    }
}

/// Takes a named user lock before every checked statement. The lock list must show it. A server
/// whose lock instrumentation is off shows nothing, and then the check cannot be trusted. The name
/// is unique to the session, so a statement cannot fake the probe by taking a lock of its own
/// without knowing the name, and any other user lock is refused.
pub(crate) fn probe_sql(name: &str) -> String {
    format!("SELECT GET_LOCK('{name}', 0)")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LockRow {
    pub object_type: String,
    pub schema: Option<String>,
    pub name: Option<String>,
    pub lock_type: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GeneratedColumn {
    pub table: String,
    pub column: String,
    pub expression: String,
}

/// What the decision knows beyond the lock list. `None` means "not fetched yet".
pub(crate) struct Facts<'a> {
    pub database: &'a str,
    /// Name of the user lock taken before the statement.
    pub probe: &'a str,
    pub names: Names,
    pub rights: &'a Rights,
    /// Names of the views in the connection's database.
    pub views: Option<&'a [String]>,
    /// Generated columns of the tables that have a denied column.
    pub generated: Option<&'a [GeneratedColumn]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The lock list did not show the probe, so it cannot be trusted.
    ListUnavailable,
    TooManyLocks,
    /// A lock that a read does not take.
    NotARead,
    Table(String),
    OtherDatabase,
    Column {
        table: String,
        column: String,
        why: ColumnWhy,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ColumnWhy {
    WholeTable,
    ColumnRight,
    Generated(String),
    ThroughView,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    Allowed,
    Refused(Refusal),
    NeedViews,
    NeedGenerated(Vec<String>),
}

impl Refusal {
    pub fn into_error(self) -> DriverError {
        match self {
            Self::ListUnavailable => DriverError::new(
                ErrorCode::CapabilityDisabled,
                "The server did not report the locks of this connection, so the statement cannot be checked.",
            ),
            Self::TooManyLocks => DriverError::new(
                ErrorCode::PermissionDenied,
                "The statement uses more tables than can be checked.",
            ),
            Self::NotARead => DriverError::new(
                ErrorCode::SqlNotReadOnly,
                "Only reads are allowed on this connection.",
            ),
            Self::Table(table) => DriverError::new(
                ErrorCode::PermissionDenied,
                format!("Reading table {table} is not allowed here."),
            ),
            Self::OtherDatabase => DriverError::new(
                ErrorCode::PermissionDenied,
                "This connection reads one database only.",
            ),
            Self::Column { table, column, why } => {
                let reason = match why {
                    ColumnWhy::WholeTable => format!(
                        "this account can read all of {table}. Remove its table-wide SELECT and grant the other columns"
                    ),
                    ColumnWhy::ColumnRight => {
                        format!("this account can read it. Remove its SELECT on {table}.{column}")
                    }
                    ColumnWhy::Generated(generated) => format!(
                        "the generated column {table}.{generated} is computed from it and this account can read it. Remove its SELECT on {table}.{generated}"
                    ),
                    ColumnWhy::ThroughView => {
                        "a view in this statement can show it with the view owner's rights".to_owned()
                    }
                };
                DriverError::new(
                    ErrorCode::PermissionDenied,
                    format!("Column {table}.{column} is restricted, but {reason}."),
                )
            }
        }
    }
}

/// Lock types a plain read takes on a table. Anything else means the statement wants to change
/// the table or hold it against others.
fn is_read_lock(lock_type: &str) -> bool {
    matches!(lock_type, "SHARED_READ" | "SHARED_HIGH_PRIO" | "SHARED")
}

fn is_system_schema(schema: &str) -> bool {
    engine::SYSTEM_SCHEMAS
        .iter()
        .any(|system| maybe_same(system, schema))
}

/// Compares the locks with the scope. Returns what else it needs to know when it cannot decide yet.
pub(crate) fn judge(locks: &[LockRow], scope: &ReadScope, facts: &Facts<'_>) -> Outcome {
    if locks.len() > engine::MAX_LOCK_ROWS {
        return Outcome::Refused(Refusal::TooManyLocks);
    }
    let mut probe = false;
    let mut tables: Vec<&str> = Vec::new();
    for lock in locks {
        if lock.status != "GRANTED" {
            return Outcome::Refused(Refusal::NotARead);
        }
        match lock.object_type.as_str() {
            "TABLE" => {
                let (Some(schema), Some(name)) = (lock.schema.as_deref(), lock.name.as_deref())
                else {
                    return Outcome::Refused(Refusal::NotARead);
                };
                if !is_read_lock(&lock.lock_type) {
                    return Outcome::Refused(Refusal::NotARead);
                }
                if is_system_schema(schema) {
                    return Outcome::Refused(Refusal::Table(format!("{schema}.{name}")));
                } else if !facts.names.same(schema, facts.database) {
                    return Outcome::Refused(Refusal::OtherDatabase);
                } else if !tables.contains(&name) {
                    tables.push(name);
                }
            }
            "USER LEVEL LOCK"
                if lock.name.as_deref() == Some(facts.probe) && lock.lock_type == "EXCLUSIVE" =>
            {
                probe = true;
            }
            "SCHEMA" if matches!(lock.lock_type.as_str(), "INTENTION_EXCLUSIVE" | "SHARED") => {}
            _ => return Outcome::Refused(Refusal::NotARead),
        }
    }
    if !probe {
        return Outcome::Refused(Refusal::ListUnavailable);
    }

    let in_scope = |table: &str| match &scope.tables {
        None => true,
        Some(list) => list.iter().any(|t| {
            facts.names.same(&t.schema, facts.database) && facts.names.same(&t.name, table)
        }),
    };
    let outside: Vec<&str> = tables.iter().copied().filter(|t| !in_scope(t)).collect();
    // A table that is read directly and is not in the scope is refused at once.
    for table in &outside {
        if facts.rights.select_access(facts.database, table) != Access::None {
            return Outcome::Refused(Refusal::Table((*table).to_owned()));
        }
    }
    let denied_tables: Vec<&str> = tables
        .iter()
        .copied()
        .filter(|t| {
            scope.denied_columns.iter().any(|d| {
                maybe_same(&d.table.schema, facts.database) && maybe_same(&d.table.name, t)
            })
        })
        .collect();
    if outside.is_empty() && denied_tables.is_empty() {
        return Outcome::Allowed;
    }
    let Some(views) = facts.views else {
        return Outcome::NeedViews;
    };
    let is_view = |table: &str| views.iter().any(|v| facts.names.same(v, table));
    if !outside.is_empty() {
        // Not readable directly, so it can only have been reached through a view that is in scope.
        let through_scoped_view = tables.iter().any(|t| is_view(t) && in_scope(t));
        if !through_scoped_view {
            return Outcome::Refused(Refusal::Table(outside[0].to_owned()));
        }
    }
    if denied_tables.is_empty() {
        return Outcome::Allowed;
    }
    let Some(generated) = facts.generated else {
        return Outcome::NeedGenerated(denied_tables.iter().map(|t| (*t).to_owned()).collect());
    };
    for table in &denied_tables {
        for denied in scope.denied_columns.iter().filter(|d| {
            maybe_same(&d.table.schema, facts.database) && maybe_same(&d.table.name, table)
        }) {
            let refuse = |why| {
                Outcome::Refused(Refusal::Column {
                    table: (*table).to_owned(),
                    column: denied.column.clone(),
                    why,
                })
            };
            match facts.rights.select_access(facts.database, table) {
                Access::Full => return refuse(ColumnWhy::WholeTable),
                Access::Columns(granted) => {
                    if granted.iter().any(|g| same_column(g, &denied.column)) {
                        return refuse(ColumnWhy::ColumnRight);
                    }
                    if let Some(column) =
                        tainted_column(&granted, generated, table, &denied.column, facts.names)
                    {
                        return refuse(ColumnWhy::Generated(column));
                    }
                }
                Access::None => {}
            }
            if tables.iter().any(|t| is_view(t)) {
                return refuse(ColumnWhy::ThroughView);
            }
        }
    }
    Outcome::Allowed
}

/// A granted generated column that may be computed from `denied`, directly or through another
/// generated column. A generated column that mentions a column the account cannot see is treated
/// as tainted, because that hidden column may itself be generated from `denied`.
fn tainted_column(
    granted: &[String],
    generated: &[GeneratedColumn],
    table: &str,
    denied: &str,
    names: Names,
) -> Option<String> {
    let columns: Vec<&GeneratedColumn> = generated
        .iter()
        .filter(|g| names.same(&g.table, table) && granted.iter().any(|c| same_column(c, &g.column)))
        .collect();
    let mut tainted: Vec<&str> = Vec::new();
    loop {
        let before = tainted.len();
        for column in &columns {
            if tainted.contains(&column.column.as_str()) {
                continue;
            }
            let identifiers = identifiers(&column.expression);
            let mentions_denied = identifiers.iter().any(|i| same_column(i, denied));
            let mentions_tainted = identifiers
                .iter()
                .any(|i| tainted.iter().any(|t| same_column(t, i)));
            let mentions_hidden = identifiers.iter().any(|i| {
                !granted.iter().any(|g| same_column(g, i)) && !same_column(i, denied)
            });
            if mentions_denied || mentions_tainted || mentions_hidden {
                tainted.push(&column.column);
            }
        }
        if tainted.len() == before {
            break;
        }
    }
    tainted.first().map(|c| (*c).to_owned())
}

/// Every quoted or bare identifier-like word in an expression. Function names are included, which
/// only makes the comparison stricter.
fn identifiers(expression: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut chars = expression.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '`' {
            let mut name = String::new();
            while let Some(next) = chars.next() {
                if next == '`' {
                    if chars.peek() == Some(&'`') {
                        chars.next();
                        name.push('`');
                    } else {
                        break;
                    }
                } else {
                    name.push(next);
                }
            }
            found.push(name);
        } else if c == '\'' {
            // String literals hold no names.
            while let Some(next) = chars.next() {
                if next == '\\' {
                    chars.next();
                } else if next == '\'' {
                    if chars.peek() == Some(&'\'') {
                        chars.next();
                    } else {
                        break;
                    }
                }
            }
        } else if c.is_alphabetic() || c == '_' {
            let mut word = String::from(c);
            while let Some(&next) = chars.peek() {
                if next.is_alphanumeric() || next == '_' || next == '$' {
                    word.push(next);
                    chars.next();
                } else {
                    break;
                }
            }
            found.push(word);
        }
    }
    found
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;
    use crate::DeniedColumn;
    use crate::mysql::grants::{assess, parse_line};
    use mirno_contracts::TableRef;

    fn rights(lines: &[&str]) -> Rights {
        let parsed: Vec<_> = lines
            .iter()
            .map(|l| parse_line(l).expect("parse"))
            .collect();
        assess(&parsed, true).0
    }

    fn lock(kind: &str, schema: &str, name: &str, lock_type: &str) -> LockRow {
        LockRow {
            object_type: kind.to_owned(),
            schema: Some(schema.to_owned()),
            name: (!name.is_empty()).then(|| name.to_owned()),
            lock_type: lock_type.to_owned(),
            status: "GRANTED".to_owned(),
        }
    }

    fn read(schema: &str, name: &str) -> LockRow {
        lock("TABLE", schema, name, "SHARED_READ")
    }

    fn base() -> Vec<LockRow> {
        vec![
            lock("USER LEVEL LOCK", "", "probe", "EXCLUSIVE"),
        ]
    }

    fn table(name: &str) -> TableRef {
        TableRef {
            schema: "app".to_owned(),
            name: name.to_owned(),
        }
    }

    const LOCK_GRANT: &str = "GRANT SELECT ON `performance_schema`.`metadata_locks` TO `r`@`%`";

    fn decide(
        locks: &[LockRow],
        scope: &ReadScope,
        rights: &Rights,
        views: &[&str],
        generated: &[GeneratedColumn],
    ) -> Outcome {
        let views: Vec<String> = views.iter().map(|v| (*v).to_owned()).collect();
        let facts = Facts {
            database: "app",
            probe: "probe",
            names: Names::from_variable(0).expect("names"),
            rights,
            views: Some(&views),
            generated: Some(generated),
        };
        judge(locks, scope, &facts)
    }

    #[test]
    fn a_probe_must_be_present_or_the_list_is_not_trusted() {
        let scope = ReadScope::default();
        let rights = rights(&[LOCK_GRANT]);
        let outcome = decide(&[read("app", "events")], &scope, &rights, &[], &[]);
        assert_eq!(outcome, Outcome::Refused(Refusal::ListUnavailable));
        let mut locks = base();
        locks.push(read("app", "events"));
        assert_eq!(decide(&locks, &scope, &rights, &[], &[]), Outcome::Allowed);
    }

    #[test]
    fn system_tables_other_databases_and_non_read_locks_are_refused() {
        let scope = ReadScope::default();
        let rights = rights(&[LOCK_GRANT]);
        for (extra, expected) in [
            (
                read("mysql", "user"),
                Refusal::Table("mysql.user".to_owned()),
            ),
            (
                read("information_schema", "COLUMN_STATISTICS"),
                Refusal::Table("information_schema.COLUMN_STATISTICS".to_owned()),
            ),
            (
                read("performance_schema", "threads"),
                Refusal::Table("performance_schema.threads".to_owned()),
            ),
            (read("other", "t"), Refusal::OtherDatabase),
            (lock("TABLE", "app", "t", "SHARED_WRITE"), Refusal::NotARead),
            (lock("TABLE", "app", "t", "EXCLUSIVE"), Refusal::NotARead),
            (lock("GLOBAL", "", "", "INTENTION_EXCLUSIVE"), Refusal::NotARead),
            (lock("USER LEVEL LOCK", "", "x", "EXCLUSIVE"), Refusal::NotARead),
            (read("performance_schema", "metadata_locks"), Refusal::Table("performance_schema.metadata_locks".to_owned())),
            (lock("FUNCTION", "app", "f", "SHARED"), Refusal::NotARead),
            (lock("SCHEMA", "app", "", "EXCLUSIVE"), Refusal::NotARead),
        ] {
            let mut locks = base();
            locks.push(extra.clone());
            assert_eq!(
                decide(&locks, &scope, &rights, &[], &[]),
                Outcome::Refused(expected),
                "{extra:?}"
            );
        }
        let mut pending = base();
        let mut waiting = read("app", "t");
        waiting.status = "PENDING".to_owned();
        pending.push(waiting);
        assert_eq!(
            decide(&pending, &scope, &rights, &[], &[]),
            Outcome::Refused(Refusal::NotARead)
        );
    }

    #[test]
    fn a_listed_scope_allows_listed_tables_and_views_over_unreadable_bases() {
        let scope = ReadScope {
            tables: Some(vec![table("events"), table("v_events")]),
            denied_columns: Vec::new(),
        };
        let rights = rights(&[
            "GRANT SELECT ON `app`.`events` TO `r`@`%`",
            "GRANT SELECT ON `app`.`v_events` TO `r`@`%`",
            LOCK_GRANT,
        ]);
        let with = |names: &[&str]| {
            let mut locks = base();
            locks.extend(names.iter().map(|n| read("app", n)));
            locks
        };
        let views = ["v_events"];
        assert_eq!(
            decide(&with(&["events"]), &scope, &rights, &views, &[]),
            Outcome::Allowed
        );
        // The base table behind the view is not readable directly.
        assert_eq!(
            decide(&with(&["v_events", "hidden"]), &scope, &rights, &views, &[]),
            Outcome::Allowed
        );
        // Without a listed view among the locks, an unlisted table is refused.
        assert_eq!(
            decide(&with(&["hidden"]), &scope, &rights, &views, &[]),
            Outcome::Refused(Refusal::Table("hidden".to_owned()))
        );
        // An unlisted table the account can read is refused even next to a view.
        let readable = self::rights(&[
            "GRANT SELECT ON `app`.* TO `r`@`%`",
            LOCK_GRANT,
        ]);
        assert_eq!(
            decide(&with(&["v_events", "hidden"]), &scope, &readable, &views, &[]),
            Outcome::Refused(Refusal::Table("hidden".to_owned()))
        );
        // The view may not be known yet.
        let facts = Facts {
            database: "app",
            probe: "probe",
            names: Names::from_variable(0).expect("names"),
            rights: &rights,
            views: None,
            generated: None,
        };
        assert_eq!(
            judge(&with(&["hidden"]), &scope, &facts),
            Outcome::NeedViews
        );
    }

    #[test]
    fn denied_columns_need_the_account_to_lack_every_way_to_read_them() {
        let scope = ReadScope {
            tables: None,
            denied_columns: vec![DeniedColumn {
                table: table("accounts"),
                column: "ssn".to_owned(),
            }],
        };
        let mut locks = base();
        locks.push(read("app", "accounts"));
        let column_only = rights(&["GRANT SELECT (`id`, `name`) ON `app`.`accounts` TO `r`@`%`", LOCK_GRANT]);
        assert_eq!(decide(&locks, &scope, &column_only, &[], &[]), Outcome::Allowed);

        let whole = rights(&["GRANT SELECT ON `app`.`accounts` TO `r`@`%`", LOCK_GRANT]);
        assert!(matches!(
            decide(&locks, &scope, &whole, &[], &[]),
            Outcome::Refused(Refusal::Column { why: ColumnWhy::WholeTable, .. })
        ));
        let schema_wide = rights(&["GRANT SELECT ON `app`.* TO `r`@`%`", LOCK_GRANT]);
        assert!(matches!(
            decide(&locks, &scope, &schema_wide, &[], &[]),
            Outcome::Refused(Refusal::Column { why: ColumnWhy::WholeTable, .. })
        ));
        let direct = rights(&["GRANT SELECT (`id`, `SSN`) ON `app`.`accounts` TO `r`@`%`", LOCK_GRANT]);
        assert!(matches!(
            decide(&locks, &scope, &direct, &[], &[]),
            Outcome::Refused(Refusal::Column { why: ColumnWhy::ColumnRight, .. })
        ));

        // A generated column computed from it, directly, through another one, or from a column
        // the account cannot see.
        let with_generated = rights(&[
            "GRANT SELECT (`id`, `g1`, `g2`) ON `app`.`accounts` TO `r`@`%`",
            LOCK_GRANT,
        ]);
        let generated = |expr: &str| GeneratedColumn {
            table: "accounts".to_owned(),
            column: "g1".to_owned(),
            expression: expr.to_owned(),
        };
        let g2 = |expr: &str| GeneratedColumn {
            table: "accounts".to_owned(),
            column: "g2".to_owned(),
            expression: expr.to_owned(),
        };
        for columns in [
            vec![generated("substr(`ssn`,1,3)")],
            vec![generated("upper(SSN)")],
            vec![generated("(`g2` + 1)"), g2("length(`ssn`)")],
            vec![generated("concat(`id`, `hidden`)")],
        ] {
            assert!(
                matches!(
                    decide(&locks, &scope, &with_generated, &[], &columns),
                    Outcome::Refused(Refusal::Column { why: ColumnWhy::Generated(_), .. })
                ),
                "{columns:?}"
            );
        }
        assert_eq!(
            decide(
                &locks,
                &scope,
                &with_generated,
                &[],
                &[generated("(`id` * 2)"), g2("(`id` > 'ssn')")]
            ),
            Outcome::Allowed
        );

        // A view among the locks can show the column with its owner's rights.
        let mut through = locks.clone();
        through.push(read("app", "v_accounts"));
        assert!(matches!(
            decide(&through, &scope, &column_only, &["v_accounts"], &[]),
            Outcome::Refused(Refusal::Column { why: ColumnWhy::ThroughView, .. })
        ));
        // A statement that does not touch the table is not affected.
        let mut other = base();
        other.push(read("app", "events"));
        assert_eq!(decide(&other, &scope, &whole, &[], &[]), Outcome::Allowed);
        // Names that differ only in case are treated as the same table when that refuses.
        let mut cased = base();
        cased.push(read("app", "Accounts"));
        assert!(matches!(
            decide(&cased, &scope, &whole, &[], &[]),
            Outcome::Refused(Refusal::Column { .. })
        ));
    }

    #[test]
    fn statement_kinds_without_a_lock_are_caught_by_their_counters() {
        use std::collections::BTreeMap;
        let counters = |pairs: &[(&str, u64)]| -> BTreeMap<String, u64> {
            pairs.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect()
        };
        let before = counters(&[("Com_select", 4), ("Com_show_status", 1)]);
        let read = counters(&[
            ("Com_select", 5),
            ("Com_show_status", 2),
            ("Com_begin", 1),
            ("Com_set_option", 2),
            ("Com_stmt_prepare", 1),
            ("Com_stmt_execute", 1),
        ]);
        assert_eq!(judge_counters(&before, &read), Ok(()));
        // Not a SELECT: its own counter moves and Com_select does not.
        let show_create = counters(&[("Com_select", 4), ("Com_show_status", 2), ("Com_show_create_table", 1)]);
        assert_eq!(judge_counters(&before, &show_create), Err(Refusal::NotARead));
        // A statement kind with its own counter is refused even when a SELECT also ran.
        let processlist = counters(&[("Com_select", 5), ("Com_show_status", 2), ("Com_show_processlist", 1)]);
        assert_eq!(judge_counters(&before, &processlist), Err(Refusal::NotARead));
        // A second SHOW STATUS is the statement's own.
        let status = counters(&[("Com_select", 5), ("Com_show_status", 3)]);
        assert_eq!(judge_counters(&before, &status), Err(Refusal::NotARead));
        // No write counters pass, whatever else is in the window.
        for write in ["Com_insert", "Com_update", "Com_delete", "Com_call_procedure", "Com_analyze", "Com_checksum"] {
            let after = counters(&[("Com_select", 5), ("Com_show_status", 2), (write, 1)]);
            assert_eq!(judge_counters(&before, &after), Err(Refusal::NotARead), "{write}");
        }
    }

    #[test]
    fn identifiers_come_from_quoted_and_bare_words_but_not_string_literals() {
        assert_eq!(
            identifiers("concat(`a`, 'not_a_column', `b``c`, d1)"),
            ["concat", "a", "b`c", "d1"]
        );
    }

    #[test]
    fn refusals_never_carry_user_names_or_values() {
        let error = Refusal::Column {
            table: "accounts".to_owned(),
            column: "ssn".to_owned(),
            why: ColumnWhy::ColumnRight,
        }
        .into_error();
        assert_eq!(error.code, ErrorCode::PermissionDenied);
        assert!(error.message.contains("accounts.ssn"));
        assert!(!error.session_lost);
    }
}
