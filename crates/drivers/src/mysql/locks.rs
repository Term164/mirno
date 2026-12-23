//! Judges a statement by the metadata locks it holds.
//!
//! The server locks every table a statement uses, behind views, in branches that never run and
//! inside functions, and keeps the locks until the transaction ends. Reading the lock list tells
//! the driver what a statement really touched, whatever its text looked like. This module is
//! the decision only; it does no I/O.

use super::engine;
use super::grants::{Access, Proven, ProvenColumns, Rights, Violation};
use super::names::{Names, is_system_schema, maybe_same, same_column};
use crate::{DeniedColumn, DriverError, ReadScope};
use mirno_contracts::{ErrorCode, TableRef};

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
const ALLOWED_COUNTERS: &[&str] = &[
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
    NeedGenerated,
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
            Self::NotARead => crate::messages::only_reads(),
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

/// Why the locks of an update do not let it run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WriteRefusal {
    /// The list does not show the lock of the table itself, so it cannot be trusted.
    ListUnavailable,
    /// The update would write to, or run, something that is not in the review.
    ReachesOther,
}

impl WriteRefusal {
    pub fn reason(self) -> &'static str {
        match self {
            Self::ListUnavailable => {
                "The server did not report the locks of this change, so Mirno could not see whether it reaches other tables."
            }
            Self::ReachesOther => {
                "The change would also reach another table, through a trigger or a foreign key that the account cannot see. That could not be reviewed."
            }
        }
    }
}

/// Judges the locks that a connection holds once the server planned an update of `table`. The
/// server takes those of every table that a trigger or a foreign key could write to, and none for
/// a trigger that only changes the row itself. `related` are the tables that visible foreign keys
/// lead to: they are held whether or not the change touches them.
pub(crate) fn judge_write_locks(
    held: &[LockRow],
    names: Names,
    table: &TableRef,
    related: impl Fn(&TableRef) -> bool,
) -> Result<(), WriteRefusal> {
    let mut own = false;
    if held.len() > engine::MAX_LOCK_ROWS {
        return Err(WriteRefusal::ReachesOther);
    }
    for lock in held {
        let (Some(schema), name) = (lock.schema.as_deref(), lock.name.as_deref()) else {
            return Err(WriteRefusal::ReachesOther);
        };
        let locked = TableRef {
            schema: schema.to_owned(),
            name: name.unwrap_or_default().to_owned(),
        };
        let allowed = match lock.object_type.as_str() {
            "TABLE"
                if names.same(schema, &table.schema) && names.same(&locked.name, &table.name) =>
            {
                own |= lock.status == "GRANTED" && lock.lock_type == "SHARED_WRITE";
                true
            }
            "TABLE" => is_read_lock(&lock.lock_type) || related(&locked),
            "SCHEMA" => lock.lock_type == "INTENTION_EXCLUSIVE",
            _ => false,
        };
        if !allowed || lock.status != "GRANTED" {
            return Err(WriteRefusal::ReachesOther);
        }
    }
    if own {
        Ok(())
    } else {
        Err(WriteRefusal::ListUnavailable)
    }
}

/// Compares the locks with the scope. Returns what else it needs to know when it cannot decide yet.
pub(crate) fn judge(locks: &[LockRow], scope: &ReadScope, facts: &Facts<'_>) -> Outcome {
    if locks.len() > engine::MAX_LOCK_ROWS {
        return Outcome::Refused(Refusal::TooManyLocks);
    }
    match locked_tables(locks, facts) {
        Ok(tables) => Judging {
            scope,
            facts,
            tables,
        }
        .decide(),
        Err(refusal) => Outcome::Refused(refusal),
    }
}

/// The tables a statement read, once every lock is known to be one a plain read takes. The list
/// has no order of its own, and the answer must not depend on it, so the names are sorted.
fn locked_tables<'a>(locks: &'a [LockRow], facts: &Facts<'_>) -> Result<Vec<&'a str>, Refusal> {
    let mut probe = false;
    let mut tables: Vec<&str> = Vec::new();
    for lock in locks {
        if lock.status != "GRANTED" {
            return Err(Refusal::NotARead);
        }
        match lock.object_type.as_str() {
            "TABLE" => {
                let (Some(schema), Some(name)) = (lock.schema.as_deref(), lock.name.as_deref())
                else {
                    return Err(Refusal::NotARead);
                };
                if !is_read_lock(&lock.lock_type) {
                    return Err(Refusal::NotARead);
                }
                if is_system_schema(schema) {
                    return Err(Refusal::Table(format!("{schema}.{name}")));
                } else if !facts.names.same(schema, facts.database) {
                    return Err(Refusal::OtherDatabase);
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
            _ => return Err(Refusal::NotARead),
        }
    }
    if !probe {
        return Err(Refusal::ListUnavailable);
    }
    tables.sort_unstable();
    Ok(tables)
}

/// The tables a statement read, set against the scope and what is known about the account.
struct Judging<'a> {
    scope: &'a ReadScope,
    facts: &'a Facts<'a>,
    tables: Vec<&'a str>,
}

impl Judging<'_> {
    fn in_scope(&self, table: &str) -> bool {
        match &self.scope.tables {
            None => true,
            Some(list) => list.iter().any(|t| {
                self.facts.names.same(&t.schema, self.facts.database)
                    && self.facts.names.same(&t.name, table)
            }),
        }
    }

    fn applies(&self, denied: &DeniedColumn, table: &str) -> bool {
        match &denied.table {
            None => true,
            Some(named) => {
                maybe_same(&named.schema, self.facts.database) && maybe_same(&named.name, table)
            }
        }
    }

    fn denied_for<'s>(&'s self, table: &'s str) -> impl Iterator<Item = &'s DeniedColumn> {
        self.scope
            .denied_columns
            .iter()
            .filter(move |d| self.applies(d, table))
    }

    fn is_view(views: &[String], names: Names, table: &str) -> bool {
        views.iter().any(|v| names.same(v, table))
    }

    fn decide(&self) -> Outcome {
        let outside: Vec<&str> = self
            .tables
            .iter()
            .copied()
            .filter(|t| !self.in_scope(t))
            .collect();
        // A table that is read directly and is not in the scope is refused at once.
        for table in &outside {
            if self.facts.rights.select_access(self.facts.database, table) != Access::None {
                return Outcome::Refused(Refusal::Table((*table).to_owned()));
            }
        }
        let denied_tables: Vec<&str> = self
            .tables
            .iter()
            .copied()
            .filter(|t| self.denied_for(t).next().is_some())
            .collect();
        if outside.is_empty() && denied_tables.is_empty() {
            return Outcome::Allowed;
        }
        let Some(views) = self.facts.views else {
            return Outcome::NeedViews;
        };
        if let Some(refusal) = self.refuse_outside(&outside, views) {
            return Outcome::Refused(refusal);
        }
        if denied_tables.is_empty() {
            return Outcome::Allowed;
        }
        let Some(generated) = self.facts.generated else {
            return Outcome::NeedGenerated;
        };
        self.judge_denied(&denied_tables, generated, views)
    }

    /// Tables outside the scope that the account cannot read directly can only have been reached
    /// through a view that is in scope. Without one the first of them is refused.
    fn refuse_outside(&self, outside: &[&str], views: &[String]) -> Option<Refusal> {
        let first = outside.first()?;
        let names = self.facts.names;
        let through_scoped_view = self
            .tables
            .iter()
            .any(|t| Self::is_view(views, names, t) && self.in_scope(t));
        (!through_scoped_view).then(|| Refusal::Table((*first).to_owned()))
    }

    /// The rules for denied columns, table by table and column by column.
    fn judge_denied(
        &self,
        denied_tables: &[&str],
        generated: &[GeneratedColumn],
        views: &[String],
    ) -> Outcome {
        // Letting a table through depends on what the account is certain to hold. What it could
        // reach, with roles it has not activated and names matched loosely, is only used to
        // refuse.
        let proven = self.facts.rights.proven(self.facts.names);
        let reads_a_view = self
            .tables
            .iter()
            .any(|t| Self::is_view(views, self.facts.names, t));
        for table in denied_tables {
            for denied in self.denied_for(table) {
                let step = self.judge_denied_column(
                    table,
                    &denied.column,
                    &proven,
                    generated,
                    reads_a_view,
                );
                match step {
                    Ok(()) => {}
                    Err(Judged::Why(why)) => {
                        return Outcome::Refused(Refusal::Column {
                            table: (*table).to_owned(),
                            column: denied.column.clone(),
                            why,
                        });
                    }
                    Err(Judged::NeedColumns) => return Outcome::NeedColumns,
                }
            }
        }
        Outcome::Allowed
    }

    /// One denied column of one table the statement read.
    fn judge_denied_column(
        &self,
        table: &str,
        column: &str,
        proven: &Proven,
        generated: &[GeneratedColumn],
        reads_a_view: bool,
    ) -> Result<(), Judged> {
        let facts = self.facts;
        let loose = facts.rights.select_access(facts.database, table);
        if let Access::Columns(granted) = &loose
            && granted.iter().any(|g| same_column(g, column))
        {
            return Err(Judged::Why(ColumnWhy::ColumnRight));
        }
        if proven.reads_whole_table(facts.database, table) {
            // The list holds what the active rights see, and those rights give the whole table,
            // so it is complete. A column that is not in it does not exist here.
            let Some(columns) = facts.columns else {
                return Err(Judged::NeedColumns);
            };
            let exists = columns
                .iter()
                .any(|c| maybe_same(&c.table, table) && same_column(&c.column, column));
            return if exists {
                Err(Judged::Why(ColumnWhy::WholeTable))
            } else {
                Ok(())
            };
        }
        // Not proven to be read in full. A table that could be read in full, or that nothing
        // proves is absent from the account's own view, may have the column.
        if loose == Access::Full {
            return Err(Judged::Why(ColumnWhy::WholeTable));
        }
        // Two questions with two inputs. Which generated columns could be reached is answered by
        // every column grant, inactive roles included. Which columns they mention are visible is
        // answered by the active grants alone, and when those are not known nothing is visible
        // and nothing can be ruled out.
        let Some(visible) = proven.column_grants(facts.database, table) else {
            return Err(Judged::Why(ColumnWhy::Unproven));
        };
        let reachable: &[String] = match &loose {
            Access::Columns(granted) => granted,
            _ => &[],
        };
        if let Some(tainted) =
            tainted_column(reachable, &visible, generated, table, column, facts.names)
        {
            return Err(Judged::Why(ColumnWhy::Generated(tainted)));
        }
        // The account holds no right on this table of its own, so the statement reached it with
        // the rights of a view or routine, and that can show anything.
        if loose == Access::None || reads_a_view {
            return Err(Judged::Why(ColumnWhy::ThroughView));
        }
        Ok(())
    }
}

/// Why a denied column stops the statement, or that more must be read to tell.
enum Judged {
    Why(ColumnWhy),
    NeedColumns,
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
