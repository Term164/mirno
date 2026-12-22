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
mod tests;
