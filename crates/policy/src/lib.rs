//! Classification, grants and decision reasons. Pure functions, no I/O.
//!
//! Parsing is defence in depth. The restricted reader and the engine's own read-only
//! controls enforce the same rules independently.

mod analyze;
mod ast_identity;
mod builders;
mod change;
mod choices;
mod classify;
mod dialect;
mod environment;
mod functions;
mod grants;
mod limits;
mod names;
mod origin;
mod prepare;
mod read;
mod scan;
mod spell;
mod sqlite_engine;
mod walk;

pub use dialect::MYSQL_SYSTEM_SCHEMAS;
pub use environment::EnvironmentRules;

use mirno_contracts::{
    Actor, Classification, Dialect, Grant, GrantAction, ServiceError, StatementSpan, TableRef,
    Target,
};

/// What a statement was found to touch once it is known to be a read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadStatement {
    pub parameters: u32,
    /// Base relations, excluding CTE names. Schema is empty when the text did not name one.
    pub tables: Vec<TableRef>,
    /// Lower-cased column identifiers mentioned anywhere, plus `*` for wildcards.
    pub columns: Vec<String>,
    pub functions: Vec<String>,
    /// Empty for every engine but PostgreSQL.
    pub names: SpelledNames,
}

/// The names a PostgreSQL statement spells, as the server reads them. The driver compares them
/// with the functions of the connection's schema.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SpelledNames {
    /// Every name, keywords included.
    pub all: Vec<String>,
    /// The names that directly follow a dot and are not followed by `(`. A name written like that,
    /// `x.f`, is a column, or when there is no such column the call `f(x)`. Names of approved
    /// functions that read one value are left out.
    pub after_dot: Vec<String>,
}

/// Accepts exactly one understood, read-only statement. Anything uncertain is refused.
///
/// The classifier has no catalog. It cannot expand a view into the tables and columns behind it,
/// and it cannot know that a generated column is computed from other columns. A query on a view
/// therefore reports the view as a table and nothing else. The driver's scope check in the engine
/// is what enforces table and column rules for views and generated columns, so a grant that
/// restricts them must not rely on this function alone.
///
/// Names are reported as written for SQLite and MySQL, and folded for PostgreSQL. Constructs
/// that read columns without naming them (wildcards, `NATURAL JOIN`, whole-row references,
/// `rowid`, `MATCH`-style table names) are reported as `*`.
///
/// # Errors
/// Returns the reason the text was refused: more than one statement, a change, a function that is
/// not approved, or text that could not be understood.
pub fn classify_read(dialect: Dialect, sql: &str) -> Result<ReadStatement, ServiceError> {
    read::classify_read(dialect, sql)
}

/// One change of the rows of one table, taken apart. Its texts are written out of the parsed
/// statement and hold together only inside [`ChangeStatement::values_query`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeStatement {
    /// Schema is empty when the text did not name one.
    pub table: TableRef,
    /// The table as the statement names it, with its alias.
    pub source: String,
    pub change: StatedChange,
}

/// What a [`ChangeStatement`] does to its table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatedChange {
    Update {
        /// Column names and the SQL of their new values, in order. No column appears twice.
        assignments: Vec<(String, String)>,
        condition: Option<String>,
    },
    Insert {
        /// Never empty. No column appears twice.
        columns: Vec<String>,
        /// The SQL of the values, for each row one of each column. Never empty.
        rows: Vec<Vec<String>>,
    },
    Delete {
        condition: Option<String>,
    },
}

/// Accepts exactly one UPDATE, INSERT or DELETE of one table whose conditions and new values pass
/// [`classify_read`]. The statement itself is never run.
///
/// # Errors
/// Says why the change cannot be reviewed.
pub fn read_change(dialect: Dialect, sql: &str) -> Result<ChangeStatement, ServiceError> {
    change::read_change(dialect, sql)
}

/// What one item of a SELECT list shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShownColumn {
    /// A column by its name, as the text spells it. It may still not be one of the table.
    Named(String),
    /// Every column of the table, in its order.
    Every,
    /// Something the query works out.
    Computed,
}

/// The one table whose rows a query shows, each as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowOrigin {
    /// Schema is empty when the text did not name one.
    pub table: TableRef,
    pub columns: Vec<ShownColumn>,
}

/// Finds the table that the rows of a query come from, when each is one row of one table.
///
/// # Errors
/// Says in a sentence for people why the rows cannot be traced.
pub fn row_origin(dialect: Dialect, sql: &str) -> Result<RowOrigin, &'static str> {
    origin::row_origin(dialect, sql)
}

/// The only values that a CHECK condition lets a column hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnChoices {
    pub column: String,
    /// As a person would type them, in the order of the definition.
    pub values: Vec<String>,
}

/// Reads a CHECK condition that is a list of values. `None` when it is anything else.
#[must_use]
pub fn choices_of_condition(dialect: Dialect, condition: &str) -> Option<ColumnChoices> {
    choices::of_condition(dialect, condition)
}

/// One CHECK of a table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableCheck {
    pub name: Option<String>,
    pub condition: String,
    /// The values it lists, when it is nothing but such a list.
    pub choices: Option<ColumnChoices>,
}

/// Reads the enforced conditions out of a `CREATE TABLE`. Empty when the text cannot be read.
#[must_use]
pub fn checks_of_table(dialect: Dialect, create: &str) -> Vec<TableCheck> {
    choices::checks_of_table(dialect, create)
}

/// A name as an identifier that means exactly this name.
#[must_use]
pub fn quoted_name(dialect: Dialect, name: &str) -> String {
    spell::quoted_name(dialect, name)
}

/// A text as an expression with exactly this value, which [`read_change`] accepts. `None` for a
/// text that no statement can hold.
#[must_use]
pub fn text_literal(dialect: Dialect, text: &str) -> Option<String> {
    spell::text_literal(dialect, text)
}

/// Every function name approved for the dialect, in sorted order. Each is a function the engine
/// has built in, or one of the names in [`grammar_functions`]; a test per engine checks that.
#[must_use]
pub fn approved_functions(dialect: Dialect) -> Vec<&'static str> {
    functions::approved_names(dialect)
}

/// Approved table functions of the dialect, in sorted order. The engine reports a read of each as
/// if it were a table.
#[must_use]
pub fn approved_table_functions(dialect: Dialect) -> Vec<&'static str> {
    functions::table_names(dialect)
}

/// Every function name the SQLite driver's authorizer allows, in sorted order. It is what
/// [`approved_functions`] holds, plus [`sqlite_engine_only_functions`].
#[must_use]
pub fn sqlite_engine_functions() -> Vec<&'static str> {
    sqlite_engine::engine_names()
}

/// SQLite names the authorizer allows and the policy does not approve.
#[must_use]
pub fn sqlite_engine_only_functions() -> &'static [&'static str] {
    sqlite_engine::ENGINE_ONLY
}

/// Approved names that the engine's grammar reads, so the engine has no function of that name.
#[must_use]
pub fn grammar_functions(dialect: Dialect) -> &'static [&'static str] {
    functions::grammar_names(dialect)
}

/// Approved PostgreSQL functions that accept a row and return all of it, so `x.name` on a row `x`
/// without a column `name` must not be allowed. See `functions::ROW_READERS`.
#[must_use]
pub fn row_reading_functions() -> &'static [&'static str] {
    functions::ROW_READERS
}

/// Approved PostgreSQL functions that accept a row and return nothing of it.
#[must_use]
pub fn row_inert_functions() -> &'static [&'static str] {
    functions::ROW_INERT
}

/// Splits a script for the editor. Offsets are UTF-8 bytes into `sql`.
#[must_use]
pub fn analyze(dialect: Dialect, sql: &str) -> Vec<StatementSpan> {
    analyze::analyze(dialect, sql)
}

/// Says whether a single statement is a read, a change or refused.
#[must_use]
pub fn classify(dialect: Dialect, sql: &str) -> Classification {
    classify::classify(dialect, sql)
}

/// Checks an actor against live grants. People reading in the desktop app do not need a grant.
///
/// # Errors
/// `GrantRequired` when no grant matches, `GrantExpired` when the matching grant ran out, and
/// `PermissionDenied` when the grant leaves out a table or denies a column.
pub fn authorize(
    actor: &Actor,
    target: &Target,
    action: GrantAction,
    tables: &[TableRef],
    columns: &[String],
    grants: &[Grant],
    now: chrono::DateTime<chrono::Utc>,
) -> Result<(), ServiceError> {
    grants::authorize(actor, target, action, tables, columns, grants, now)
}

/// Whether a grant is in force at `now`: not revoked, started, and not past its end.
#[must_use]
pub fn grant_in_force(grant: &Grant, now: chrono::DateTime<chrono::Utc>) -> bool {
    grants::in_force(grant, now)
}
