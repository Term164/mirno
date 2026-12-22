//! Judges a statement by the metadata locks it holds.
//!
//! The server locks every table a statement uses, behind views, in branches that never run and
//! inside functions, and keeps the locks until the transaction ends. Reading the lock list tells
//! the driver what a statement really touched, whatever its text looked like. This module is
//! the decision only; it does no I/O.

use super::grants::{Access, ProvenColumns, Rights, Violation};
use super::guard::engine;
use super::names::{Names, maybe_same, same_column};
use crate::{DeniedColumn, DriverError, ReadScope};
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
/// their own counter moves instead. `own_selects` is the number of plain reads the driver ran itself
/// between the two snapshots, so a statement that is a read adds at least one more to `Com_select`.
pub(crate) fn judge_counters(
    before: &std::collections::BTreeMap<String, u64>,
    after: &std::collections::BTreeMap<String, u64>,
    own_selects: u64,
) -> Result<(), Refusal> {
    // The same list must come back both times. A list that lost rows to a limit would hide the
    // counter of a statement that is not a read.
    if !before.keys().eq(after.keys()) {
        return Err(Refusal::StatusIncomplete);
    }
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
    if selects > own_selects {
        Ok(())
    } else {
        Err(Refusal::NotARead)
    }
}

/// The server could not record some metadata locks while the statement ran if this counter moved,
/// and a lock that was not recorded is missing from the lock list.
pub(crate) fn judge_lock_loss(before: u64, after: u64) -> Result<(), Refusal> {
    if before == after {
        Ok(())
    } else {
        Err(Refusal::LocksLost)
    }
}

/// Statements of its own that the check before a statement runs (the `EXPLAIN`), counted as
/// selects.
pub(crate) const PRECHECK_SELECTS: u64 = 1;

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

/// A column of a table in the connection's database, as the information schema lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ColumnRef {
    pub table: String,
    pub column: String,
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
    /// Columns of the tables the account can read in full. Those are listed completely.
    pub columns: Option<&'a [ColumnRef]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The statement uses a view over tables the account cannot read.
    UnreadableView,
    /// The lock list did not show the probe, so it cannot be trusted.
    ListUnavailable,
    TooManyLocks,
    /// A list that a decision depends on is longer than the driver reads.
    TooManyObjects,
    /// The plan has a table that is not an engine table, such as one that takes no lock, or the
    /// server could not plan the statement. The two share one answer: planning evaluates constant
    /// subqueries, so the difference would show what such a table holds.
    PlanNotProven,
    /// The server did not record every lock while the statement ran.
    LocksLost,
    /// The statement counters came back with other names than before.
    StatusIncomplete,
    /// The account is not a verified reader any more.
    Account(Violation),
    /// The account's rights were different before and after the statement.
    RightsChanged,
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
    /// What the account can read right now is not known well enough to rule the column out.
    Unproven,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    Allowed,
    Refused(Refusal),
    NeedViews,
    NeedGenerated(Vec<String>),
    NeedColumns,
}

impl Refusal {
    pub fn into_error(self) -> DriverError {
        match self {
            Self::ListUnavailable => DriverError::new(
                ErrorCode::CapabilityDisabled,
                "The server did not report the locks of this connection, so the statement cannot be checked.",
            ),
            Self::UnreadableView => DriverError::new(
                ErrorCode::PermissionDenied,
                "This query uses a view over tables this account cannot read, so Mirno cannot check which tables it touches. Query the tables directly, or ask an administrator to give the account SELECT on the tables behind the view.",
            ),
            Self::TooManyLocks => DriverError::new(
                ErrorCode::PermissionDenied,
                "The statement uses more tables than can be checked.",
            ),
            Self::TooManyObjects => DriverError::new(
                ErrorCode::PermissionDenied,
                "This database has more tables and columns than can be checked.",
            ),
            Self::PlanNotProven => DriverError::new(
                ErrorCode::PermissionDenied,
                "Mirno could not check the plan of this statement, so it was not run. It may read one of the server's own information tables, or fail on a value.",
            ),
            Self::LocksLost => DriverError::new(
                ErrorCode::PermissionDenied,
                "The server could not record every table this statement used, so its result was dropped. Try again.",
            ),
            Self::StatusIncomplete => DriverError::new(
                ErrorCode::CapabilityDisabled,
                "The server did not report the statement counters in full, so the statement cannot be checked.",
            ),
            Self::Account(violation) => DriverError::new(
                ErrorCode::PermissionDenied,
                format!(
                    "This account is no longer a safe reader, so the statement was not run. {}",
                    violation.reason()
                ),
            ),
            Self::RightsChanged => DriverError::new(
                ErrorCode::PermissionDenied,
                "The rights of this account changed while the statement ran, so its result was dropped. Try again.",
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
                        "a view in this statement can show it with the view owner's rights"
                            .to_owned()
                    }
                    ColumnWhy::Unproven => {
                        "the rights of this account are not known well enough to rule out reading it"
                            .to_owned()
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
    // The lock list has no order of its own. The answer must not depend on it.
    tables.sort_unstable();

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
    let applies = |denied: &DeniedColumn, table: &str| match &denied.table {
        None => true,
        Some(named) => maybe_same(&named.schema, facts.database) && maybe_same(&named.name, table),
    };
    let denied_tables: Vec<&str> = tables
        .iter()
        .copied()
        .filter(|t| scope.denied_columns.iter().any(|d| applies(d, t)))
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
    // Letting a table through depends on what the account is certain to hold. What it could
    // reach, with roles it has not activated and names matched loosely, is only used to refuse.
    let proven = facts.rights.proven(facts.names);
    for table in &denied_tables {
        for denied in scope.denied_columns.iter().filter(|d| applies(d, table)) {
            let refuse = |why| {
                Outcome::Refused(Refusal::Column {
                    table: (*table).to_owned(),
                    column: denied.column.clone(),
                    why,
                })
            };
            let loose = facts.rights.select_access(facts.database, table);
            if let Access::Columns(granted) = &loose
                && granted.iter().any(|g| same_column(g, &denied.column))
            {
                return refuse(ColumnWhy::ColumnRight);
            }
            if proven.reads_whole_table(facts.database, table) {
                // The list holds what the active rights see, and those rights give the whole
                // table, so it is complete. A column that is not in it does not exist here.
                let Some(columns) = facts.columns else {
                    return Outcome::NeedColumns;
                };
                let exists = columns
                    .iter()
                    .any(|c| maybe_same(&c.table, table) && same_column(&c.column, &denied.column));
                if exists {
                    return refuse(ColumnWhy::WholeTable);
                }
                continue;
            }
            // Not proven to be read in full. A table that could be read in full, or that nothing
            // proves is absent from the account's own view, may have the column.
            if loose == Access::Full {
                return refuse(ColumnWhy::WholeTable);
            }
            // Two questions with two inputs. Which generated columns could be reached is answered
            // by every column grant, inactive roles included. Which columns they mention are
            // visible is answered by the active grants alone, and when those are not known
            // nothing is visible and nothing can be ruled out.
            let Some(visible) = proven.column_grants(facts.database, table) else {
                return refuse(ColumnWhy::Unproven);
            };
            let reachable: &[String] = match &loose {
                Access::Columns(granted) => granted,
                _ => &[],
            };
            if let Some(column) = tainted_column(
                reachable,
                &visible,
                generated,
                table,
                &denied.column,
                facts.names,
            ) {
                return refuse(ColumnWhy::Generated(column));
            }
            // The account holds no right on this table of its own, so the statement reached it
            // with the rights of a view or routine, and that can show anything.
            if loose == Access::None {
                return refuse(ColumnWhy::ThroughView);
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
    reachable: &[String],
    visible: &ProvenColumns,
    generated: &[GeneratedColumn],
    table: &str,
    denied: &str,
    names: Names,
) -> Option<String> {
    let columns: Vec<&GeneratedColumn> = generated
        .iter()
        .filter(|g| {
            names.same(&g.table, table) && reachable.iter().any(|c| same_column(c, &g.column))
        })
        .collect();
    let mut tainted: Vec<&str> = Vec::new();
    loop {
        let before = tainted.len();
        for column in &columns {
            if tainted.contains(&column.column.as_str()) {
                continue;
            }
            let words = identifiers(&column.expression);
            let mentions_denied = mentions(&column.expression, &words, denied);
            let mentions_tainted = tainted
                .iter()
                .any(|t| mentions(&column.expression, &words, t));
            let mentions_hidden = words
                .iter()
                .any(|i| !visible.contains(i) && !same_column(i, denied))
                || !only_visible_names(&column.expression, visible);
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

/// Every word in an expression, as the information schema prints it. Nothing is skipped: the text
/// is an escaped copy of the expression, so a literal ends with a backslash and a quote, and no
/// reading of quotes is certain across servers. A word inside a literal counts as a mention, which
/// can only make the answer stricter. Function names and keywords count too, for the same reason.
/// Characters above ASCII are part of a word, as they are part of an unquoted name.
fn identifiers(expression: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut word = String::new();
    for c in expression.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '$' || !c.is_ascii() {
            word.push(c);
        } else if !word.is_empty() {
            found.push(std::mem::take(&mut word));
        }
    }
    if !word.is_empty() {
        found.push(word);
    }
    found
}

/// Whether everything between backticks is a column the account sees. The server prints each column
/// of an expression between backticks, and the words of a hidden name such as `a b` can each be a
/// visible column. A name with a backtick in it, and a literal with one that shifts the pairs, do
/// not read as visible names, so both are refused.
fn only_visible_names(expression: &str, visible: &ProvenColumns) -> bool {
    let parts: Vec<&str> = expression.split('`').collect();
    let last = parts.len() - 1;
    last.is_multiple_of(2)
        && parts.iter().enumerate().all(|(at, part)| {
            if at.is_multiple_of(2) {
                // Nothing between two names is a doubled backtick inside one name.
                at == 0 || at == last || !part.is_empty()
            } else {
                visible.contains(part)
            }
        })
}

/// A name that only a quoted identifier can spell: anything but letters, digits, `_` and `$`.
fn needs_quotes(name: &str) -> bool {
    name.chars()
        .any(|c| !(c.is_ascii_alphanumeric() || c == '_' || c == '$' || !c.is_ascii()))
}

/// Whether the expression may mention the column. A plain name is a mention when it is one of the
/// words. A name with other characters is a mention when the text contains it at all, because its
/// words alone do not spell it.
fn mentions(expression: &str, words: &[String], name: &str) -> bool {
    if needs_quotes(name) {
        // A backtick inside a quoted name is written twice.
        let text = expression.to_lowercase();
        let plain = name.to_lowercase();
        text.contains(&plain) || text.contains(&plain.replace('`', "``"))
    } else {
        words.iter().any(|word| same_column(word, name))
    }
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
        assess(&parsed, true)
            .0
            .all_active()
            .with_partial_revokes(Some(false))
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

    /// The columns the information schema lists for tables the account reads in full.
    const COLUMNS: [(&str, &str); 9] = [
        ("accounts", "id"),
        ("accounts", "name"),
        ("accounts", "ssn"),
        ("accounts", "g1"),
        ("accounts", "g2"),
        ("accounts", "hidden"),
        ("events", "id"),
        ("v_accounts", "id"),
        ("v_accounts", "ssn"),
    ];

    fn base() -> Vec<LockRow> {
        vec![lock("USER LEVEL LOCK", "", "probe", "EXCLUSIVE")]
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
            columns: Some(
                &COLUMNS
                    .iter()
                    .map(|(t, c)| ColumnRef {
                        table: (*t).to_owned(),
                        column: (*c).to_owned(),
                    })
                    .collect::<Vec<_>>(),
            ),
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
            (
                lock("GLOBAL", "", "", "INTENTION_EXCLUSIVE"),
                Refusal::NotARead,
            ),
            (
                lock("USER LEVEL LOCK", "", "x", "EXCLUSIVE"),
                Refusal::NotARead,
            ),
            (
                read("performance_schema", "metadata_locks"),
                Refusal::Table("performance_schema.metadata_locks".to_owned()),
            ),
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
        let readable = self::rights(&["GRANT SELECT ON `app`.* TO `r`@`%`", LOCK_GRANT]);
        assert_eq!(
            decide(
                &with(&["v_events", "hidden"]),
                &scope,
                &readable,
                &views,
                &[]
            ),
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
            columns: None,
        };
        assert_eq!(
            judge(&with(&["hidden"]), &scope, &facts),
            Outcome::NeedViews
        );
    }

    #[test]
    fn a_denied_column_without_a_table_applies_to_every_table_that_has_it() {
        let by_name = |column: &str| ReadScope {
            tables: None,
            denied_columns: vec![DeniedColumn {
                table: None,
                column: column.to_owned(),
            }],
        };
        let mut locks = base();
        locks.push(read("app", "accounts"));
        let whole = rights(&["GRANT SELECT ON `app`.* TO `r`@`%`", LOCK_GRANT]);
        // The account reads a table that has the column in full.
        assert!(matches!(
            decide(&locks, &by_name("ssn"), &whole, &[], &[]),
            Outcome::Refused(Refusal::Column {
                why: ColumnWhy::WholeTable,
                ..
            })
        ));
        assert!(matches!(
            decide(&locks, &by_name("SSN"), &whole, &[], &[]),
            Outcome::Refused(Refusal::Column {
                why: ColumnWhy::WholeTable,
                ..
            })
        ));
        // A column that no touched table has is not there to read, so nothing is refused.
        assert_eq!(
            decide(&locks, &by_name("nope"), &whole, &[], &[]),
            Outcome::Allowed
        );
        // A table that does not have it is not refused because another one does.
        let mut events = base();
        events.push(read("app", "events"));
        assert_eq!(
            decide(&events, &by_name("ssn"), &whole, &[], &[]),
            Outcome::Allowed
        );

        // With only a column list the account may not read the name, but the table may have a
        // column of that name that a view shows: no view may be among the locks.
        let listed = rights(&[
            "GRANT SELECT (`id`) ON `app`.`accounts` TO `r`@`%`",
            LOCK_GRANT,
        ]);
        assert_eq!(
            decide(&locks, &by_name("ssn"), &listed, &["v_accounts"], &[]),
            Outcome::Allowed
        );
        assert_eq!(
            decide(&locks, &by_name("whatever"), &listed, &["v_accounts"], &[]),
            Outcome::Allowed
        );
        let mut through = locks.clone();
        through.push(read("app", "v_accounts"));
        let both = rights(&[
            "GRANT SELECT (`id`) ON `app`.`accounts` TO `r`@`%`",
            "GRANT SELECT ON `app`.`v_accounts` TO `r`@`%`",
            LOCK_GRANT,
        ]);
        assert!(matches!(
            decide(&through, &by_name("whatever"), &both, &["v_accounts"], &[]),
            Outcome::Refused(Refusal::Column {
                why: ColumnWhy::ThroughView,
                ..
            })
        ));
        // The same with a named table, whether or not the column is on its list.
        let named = ReadScope {
            tables: None,
            denied_columns: vec![DeniedColumn {
                table: Some(table("accounts")),
                column: "not_a_column".to_owned(),
            }],
        };
        assert!(matches!(
            decide(&through, &named, &both, &["v_accounts"], &[]),
            Outcome::Refused(Refusal::Column {
                why: ColumnWhy::ThroughView,
                ..
            })
        ));
        assert_eq!(decide(&locks, &named, &listed, &[], &[]), Outcome::Allowed);
        // Full access and a column that the table lacks: it does not exist there.
        assert_eq!(decide(&locks, &named, &whole, &[], &[]), Outcome::Allowed);
        // The columns are asked for only when needed.
        let facts = Facts {
            database: "app",
            probe: "probe",
            names: Names::from_variable(0).expect("names"),
            rights: &whole,
            views: Some(&[]),
            generated: Some(&[]),
            columns: None,
        };
        assert_eq!(judge(&locks, &by_name("ssn"), &facts), Outcome::NeedColumns);
    }

    #[test]
    fn a_whole_table_from_a_role_that_is_not_active_does_not_make_a_column_absent() {
        let parse = |lines: &[&str]| -> Vec<_> {
            lines
                .iter()
                .map(|l| parse_line(l).expect("parse"))
                .collect()
        };
        // Every granted role gives the whole table, but only the account's own list is active.
        let every = parse(&[
            "GRANT SELECT (`id`) ON `app`.`accounts` TO `r`@`%`",
            "GRANT SELECT ON `app`.`accounts` TO `role`@`%`",
            LOCK_GRANT,
        ]);
        let now = parse(&[
            "GRANT SELECT (`id`) ON `app`.`accounts` TO `r`@`%`",
            LOCK_GRANT,
        ]);
        let inactive = assess(&every, true).0.with_active(assess(&now, true).0);
        let active = assess(&every, true).0.all_active();
        let unknown_active = assess(&every, true).0;
        let mut locks = base();
        locks.push(read("app", "accounts"));
        for table in [None, Some(table("accounts"))] {
            let scope = ReadScope {
                tables: None,
                denied_columns: vec![DeniedColumn {
                    table: table.clone(),
                    column: "not_a_column".to_owned(),
                }],
            };
            for rights in [&inactive, &unknown_active] {
                assert!(
                    matches!(
                        decide(&locks, &scope, rights, &[], &[]),
                        Outcome::Refused(Refusal::Column {
                            why: ColumnWhy::WholeTable,
                            ..
                        })
                    ),
                    "{table:?}"
                );
            }
            assert_eq!(
                decide(&locks, &scope, &active, &[], &[]),
                Outcome::Allowed,
                "{table:?}"
            );
        }
        // Rights that were not all understood are no proof either.
        let partial = assess(&every, true).0.with_active(assess(&now, false).0);
        let scope = ReadScope {
            tables: None,
            denied_columns: vec![DeniedColumn {
                table: None,
                column: "not_a_column".to_owned(),
            }],
        };
        assert!(matches!(
            decide(&locks, &scope, &partial, &[], &[]),
            Outcome::Refused(Refusal::Column { .. })
        ));
    }

    #[test]
    fn a_grant_in_another_case_proves_nothing_where_the_server_tells_cases_apart() {
        let rights = rights(&[
            "GRANT SELECT ON `app`.`Accounts` TO `r`@`%`",
            "GRANT SELECT (`id`) ON `app`.`accounts` TO `r`@`%`",
            LOCK_GRANT,
        ]);
        let mut locks = base();
        locks.push(read("app", "accounts"));
        for table in [None, Some(table("accounts"))] {
            let scope = ReadScope {
                tables: None,
                denied_columns: vec![DeniedColumn {
                    table,
                    column: "ssn".to_owned(),
                }],
            };
            // Case matters: `Accounts` is another table, so `accounts` has only a column list.
            let facts = |mode| Facts {
                database: "app",
                probe: "probe",
                names: Names::from_variable(mode).expect("names"),
                rights: &rights,
                views: Some(&[]),
                generated: Some(&[]),
                columns: Some(&[]),
            };
            assert!(
                matches!(
                    judge(&locks, &scope, &facts(0)),
                    Outcome::Refused(Refusal::Column {
                        why: ColumnWhy::WholeTable,
                        ..
                    })
                ),
                "{scope:?}"
            );
            // Where the server ignores case the same grant is the table's own.
            assert_eq!(judge(&locks, &scope, &facts(1)), Outcome::Allowed);
        }
        assert!(
            !rights
                .proven(Names::from_variable(0).expect("names"))
                .reads_whole_table("APP", "x")
        );
    }

    fn column_scope(table: Option<TableRef>, column: &str) -> ReadScope {
        ReadScope {
            tables: None,
            denied_columns: vec![DeniedColumn {
                table,
                column: column.to_owned(),
            }],
        }
    }

    #[test]
    fn only_a_schema_grant_that_names_the_schema_proves_the_whole_table() {
        let names = Names::from_variable(0).expect("names");
        let mut locks = base();
        locks.push(read("app", "accounts"));
        let scope = column_scope(None, "not_a_column");
        for (grant, proven) in [
            ("GRANT SELECT ON `app`.* TO `r`@`%`", true),
            ("GRANT SELECT ON `ap%`.* TO `r`@`%`", false),
            ("GRANT SELECT ON `a_p`.* TO `r`@`%`", false),
            ("GRANT SELECT ON `%`.* TO `r`@`%`", false),
            ("GRANT SELECT ON `a\\_p`.* TO `r`@`%`", false),
        ] {
            let rights = rights(&[grant, LOCK_GRANT]);
            let outcome = decide_with(&locks, &scope, &rights, names);
            assert_eq!(outcome == Outcome::Allowed, proven, "{grant}: {outcome:?}");
        }
        // Escapes stand for the characters themselves.
        let escaped = rights(&["GRANT SELECT ON `a\\_p`.* TO `r`@`%`", LOCK_GRANT]);
        assert!(escaped.proven(names).reads_whole_table("a_p", "t"));
        assert!(!escaped.proven(names).reads_whole_table("axp", "t"));
    }

    fn decide_with(locks: &[LockRow], scope: &ReadScope, rights: &Rights, names: Names) -> Outcome {
        let columns: Vec<ColumnRef> = COLUMNS
            .iter()
            .map(|(t, c)| ColumnRef {
                table: (*t).to_owned(),
                column: (*c).to_owned(),
            })
            .collect();
        let facts = Facts {
            database: "app",
            probe: "probe",
            names,
            rights,
            views: Some(&[]),
            generated: Some(&[]),
            columns: Some(&columns),
        };
        judge(locks, scope, &facts)
    }

    #[test]
    fn a_hidden_column_from_an_inactive_role_is_still_hidden_for_a_generated_column() {
        // `shadow` is generated from the denied `ssn`, but the account's own view does not list
        // it, because only an inactive role grants it. `visible` is generated from `shadow`.
        let generated = [GeneratedColumn {
            table: "accounts".to_owned(),
            column: "visible".to_owned(),
            expression: "`shadow`".to_owned(),
        }];
        let every = [
            "GRANT SELECT (`id`, `visible`) ON `app`.`accounts` TO `r`@`%`",
            "GRANT SELECT (`shadow`) ON `app`.`accounts` TO `role`@`%`",
            LOCK_GRANT,
        ];
        let now = [
            "GRANT SELECT (`id`, `visible`) ON `app`.`accounts` TO `r`@`%`",
            LOCK_GRANT,
        ];
        let parse = |lines: &[&str]| -> Vec<_> {
            lines
                .iter()
                .map(|l| parse_line(l).expect("parse"))
                .collect()
        };
        let inactive = assess(&parse(&every), true)
            .0
            .with_active(assess(&parse(&now), true).0);
        let mut locks = base();
        locks.push(read("app", "accounts"));
        for table in [None, Some(table("accounts"))] {
            let scope = column_scope(table, "ssn");
            let facts = |rights| Facts {
                database: "app",
                probe: "probe",
                names: Names::from_variable(0).expect("names"),
                rights,
                views: Some(&[]),
                generated: Some(&generated),
                columns: Some(&[]),
            };
            assert!(matches!(
                judge(&locks, &scope, &facts(&inactive)),
                Outcome::Refused(Refusal::Column {
                    why: ColumnWhy::Generated(_),
                    ..
                })
            ));
            // With the role active the account's own view lists `shadow` with its expression,
            // which mentions the denied column, and the answer is the same.
            let active = assess(&parse(&every), true).0.all_active();
            let mut listed = generated.to_vec();
            listed.push(GeneratedColumn {
                table: "accounts".to_owned(),
                column: "shadow".to_owned(),
                expression: "`ssn`".to_owned(),
            });
            let facts_listed = Facts {
                generated: Some(&listed),
                ..facts(&active)
            };
            assert!(matches!(
                judge(&locks, &scope, &facts_listed),
                Outcome::Refused(Refusal::Column {
                    why: ColumnWhy::Generated(_),
                    ..
                })
            ));
        }
    }

    #[test]
    fn unknown_active_rights_refuse_a_denied_column_that_a_generated_column_mentions() {
        let parse = |lines: &[&str]| -> Vec<_> {
            lines
                .iter()
                .map(|l| parse_line(l).expect("parse"))
                .collect()
        };
        let every = parse(&[
            "GRANT SELECT (`id`, `g1`) ON `app`.`accounts` TO `r`@`%`",
            LOCK_GRANT,
        ]);
        // The grants the account holds now could not all be read, but the whole set could.
        let unknown_now = assess(&every, true).0.with_active(assess(&every, false).0);
        let generated = [GeneratedColumn {
            table: "accounts".to_owned(),
            column: "g1".to_owned(),
            expression: "`ssn`".to_owned(),
        }];
        let mut locks = base();
        locks.push(read("app", "accounts"));
        for table in [None, Some(table("accounts"))] {
            let scope = column_scope(table, "ssn");
            let facts = Facts {
                database: "app",
                probe: "probe",
                names: Names::from_variable(0).expect("names"),
                rights: &unknown_now,
                views: Some(&[]),
                generated: Some(&generated),
                columns: Some(&[]),
            };
            assert!(
                matches!(
                    judge(&locks, &scope, &facts),
                    Outcome::Refused(Refusal::Column { .. })
                ),
                "{scope:?}"
            );
        }
    }

    #[test]
    fn a_table_the_account_has_no_right_on_is_reached_with_someone_elses_rights() {
        // A routine runs with its owner's rights and can read a table the account cannot, with
        // no view among the locks.
        let mut locks = base();
        locks.push(read("app", "events"));
        locks.push(read("app", "accounts"));
        let rights = rights(&["GRANT SELECT ON `app`.`events` TO `r`@`%`", LOCK_GRANT]);
        let names = Names::from_variable(0).expect("names");
        for table in [None, Some(table("accounts"))] {
            assert!(matches!(
                decide_with(&locks, &column_scope(table, "ssn"), &rights, names),
                Outcome::Refused(Refusal::Column {
                    why: ColumnWhy::ThroughView,
                    ..
                })
            ));
        }
    }

    #[test]
    fn denied_columns_need_the_account_to_lack_every_way_to_read_them() {
        let scope = ReadScope {
            tables: None,
            denied_columns: vec![DeniedColumn {
                table: Some(table("accounts")),
                column: "ssn".to_owned(),
            }],
        };
        let mut locks = base();
        locks.push(read("app", "accounts"));
        let column_only = rights(&[
            "GRANT SELECT (`id`, `name`) ON `app`.`accounts` TO `r`@`%`",
            LOCK_GRANT,
        ]);
        assert_eq!(
            decide(&locks, &scope, &column_only, &[], &[]),
            Outcome::Allowed
        );

        let whole = rights(&["GRANT SELECT ON `app`.`accounts` TO `r`@`%`", LOCK_GRANT]);
        assert!(matches!(
            decide(&locks, &scope, &whole, &[], &[]),
            Outcome::Refused(Refusal::Column {
                why: ColumnWhy::WholeTable,
                ..
            })
        ));
        let schema_wide = rights(&["GRANT SELECT ON `app`.* TO `r`@`%`", LOCK_GRANT]);
        assert!(matches!(
            decide(&locks, &scope, &schema_wide, &[], &[]),
            Outcome::Refused(Refusal::Column {
                why: ColumnWhy::WholeTable,
                ..
            })
        ));
        let direct = rights(&[
            "GRANT SELECT (`id`, `SSN`) ON `app`.`accounts` TO `r`@`%`",
            LOCK_GRANT,
        ]);
        assert!(matches!(
            decide(&locks, &scope, &direct, &[], &[]),
            Outcome::Refused(Refusal::Column {
                why: ColumnWhy::ColumnRight,
                ..
            })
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
            // The words of a hidden name can each be a column the account sees.
            vec![generated("(`id g2` + `id`)")],
            vec![generated("(`id``g2` + `id`)")],
        ] {
            assert!(
                matches!(
                    decide(&locks, &scope, &with_generated, &[], &columns),
                    Outcome::Refused(Refusal::Column {
                        why: ColumnWhy::Generated(_),
                        ..
                    })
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
                &[generated("(`id` * `id`)"), g2("(`id` > `id`)")]
            ),
            Outcome::Allowed
        );
        // A word in a literal counts as a mention: no reading of quotes is certain.
        assert!(matches!(
            decide(
                &locks,
                &scope,
                &with_generated,
                &[],
                &[generated("(`id` * 2)"), g2("(`id` > 'ssn')")]
            ),
            Outcome::Refused(Refusal::Column {
                why: ColumnWhy::Generated(_),
                ..
            })
        ));

        // A view among the locks can show the column with its owner's rights.
        let mut through = locks.clone();
        through.push(read("app", "v_accounts"));
        assert!(matches!(
            decide(&through, &scope, &column_only, &["v_accounts"], &[]),
            Outcome::Refused(Refusal::Column {
                why: ColumnWhy::ThroughView,
                ..
            })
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

    /// The server lists every counter, those that are still zero too, every time it is asked.
    fn counters(pairs: &[(&str, u64)]) -> std::collections::BTreeMap<String, u64> {
        let mut all: std::collections::BTreeMap<String, u64> = [
            "Com_select",
            "Com_show_status",
            "Com_begin",
            "Com_set_option",
            "Com_stmt_prepare",
            "Com_stmt_execute",
            "Com_stmt_reprepare",
            "Com_stmt_close",
            "Com_show_create_table",
            "Com_show_processlist",
            "Com_insert",
            "Com_update",
            "Com_delete",
            "Com_call_procedure",
            "Com_analyze",
            "Com_checksum",
        ]
        .iter()
        .map(|name| ((*name).to_owned(), 0))
        .collect();
        for (name, value) in pairs {
            all.insert((*name).to_owned(), *value);
        }
        all
    }

    #[test]
    fn statement_kinds_without_a_lock_are_caught_by_their_counters() {
        let before = counters(&[("Com_select", 4), ("Com_show_status", 1)]);
        let read = counters(&[
            ("Com_select", 5),
            ("Com_show_status", 2),
            ("Com_begin", 1),
            ("Com_set_option", 2),
            ("Com_stmt_prepare", 1),
            ("Com_stmt_execute", 1),
        ]);
        assert_eq!(judge_counters(&before, &read, 0), Ok(()));
        // Not a SELECT: its own counter moves and Com_select does not.
        let show_create = counters(&[
            ("Com_select", 4),
            ("Com_show_status", 2),
            ("Com_show_create_table", 1),
        ]);
        assert_eq!(
            judge_counters(&before, &show_create, 0),
            Err(Refusal::NotARead)
        );
        // A statement kind with its own counter is refused even when a SELECT also ran.
        let processlist = counters(&[
            ("Com_select", 5),
            ("Com_show_status", 2),
            ("Com_show_processlist", 1),
        ]);
        assert_eq!(
            judge_counters(&before, &processlist, 0),
            Err(Refusal::NotARead)
        );
        // A second SHOW STATUS is the statement's own.
        let status = counters(&[("Com_select", 5), ("Com_show_status", 3)]);
        assert_eq!(judge_counters(&before, &status, 0), Err(Refusal::NotARead));
        // Reads the driver ran itself do not count as the statement.
        assert_eq!(judge_counters(&before, &read, 1), Err(Refusal::NotARead));
        let two = counters(&[("Com_select", 6), ("Com_show_status", 2)]);
        assert_eq!(judge_counters(&before, &two, 1), Ok(()));
        // No write counters pass, whatever else is in the window.
        for write in [
            "Com_insert",
            "Com_update",
            "Com_delete",
            "Com_call_procedure",
            "Com_analyze",
            "Com_checksum",
        ] {
            let after = counters(&[("Com_select", 5), ("Com_show_status", 2), (write, 1)]);
            assert_eq!(
                judge_counters(&before, &after, 0),
                Err(Refusal::NotARead),
                "{write}"
            );
        }
    }

    #[test]
    fn every_word_of_an_expression_counts_whatever_the_quoting() {
        // As the information schema prints it: the delimiters of a literal are a backslash and a
        // quote, and a quote or a backslash inside the literal has one more backslash in front.
        let printed = r#"concat(`a`,_latin1\'it\\\'s \\\\ \\\' "q"\',`ssn`)"#;
        let words = identifiers(printed);
        for expected in ["concat", "a", "latin1", "ssn"] {
            assert!(
                words.iter().any(|w| w.trim_start_matches('_') == expected),
                "{expected} in {words:?}"
            );
        }
        // A literal that holds a backtick does not hide the name after it.
        let tick = r"concat(`a`,_latin1\'`\',`ssn`)";
        assert!(identifiers(tick).iter().any(|w| w == "ssn"), "{tick}");
        // Characters above ASCII belong to a word, as in an unquoted name.
        assert_eq!(identifiers("a\u{20ac}b + c"), ["a\u{20ac}b", "c"]);
    }

    #[test]
    fn a_name_with_other_characters_is_found_by_its_text() {
        let expression = "concat(`we``ird`,'x')";
        let words = identifiers(expression);
        assert!(mentions(expression, &words, "we`ird"));
        assert!(mentions(expression, &words, "WE`IRD"));
        assert!(!mentions(expression, &words, "we`ird2"));
        assert!(mentions(expression, &words, "CONCAT"));
        assert!(!mentions(expression, &words, "ssn"));
        assert!(needs_quotes("a b"));
        assert!(!needs_quotes("a_b$1"));
    }

    #[test]
    fn counters_are_compared_by_name_as_well_as_by_value() {
        let before = counters(&[("Com_select", 1)]);
        let mut after = counters(&[("Com_select", 3)]);
        assert_eq!(judge_counters(&before, &after, 1), Ok(()));
        // A list cut short has lost the counter of a kind of statement that is not a read.
        after.remove("Com_show_create_table");
        assert_eq!(
            judge_counters(&before, &after, 1),
            Err(Refusal::StatusIncomplete)
        );
    }

    #[test]
    fn locks_that_were_lost_make_the_list_incomplete() {
        assert_eq!(judge_lock_loss(4, 4), Ok(()));
        assert_eq!(judge_lock_loss(4, 5), Err(Refusal::LocksLost));
        assert_eq!(judge_lock_loss(5, 4), Err(Refusal::LocksLost));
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
