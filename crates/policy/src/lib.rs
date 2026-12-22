//! Classification, grants and decision reasons. Pure functions, no I/O.
//!
//! Parsing is defence in depth. The restricted reader and the engine's own read-only
//! controls enforce the same rules independently.

use mirno_contracts::{
    Actor, Classification, Dialect, Environment, Grant, GrantAction, Permission, ServiceError,
    StatementSpan, TableRef, Target,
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
}

/// Accepts exactly one understood, read-only statement. Anything uncertain is refused.
pub fn classify_read(_dialect: Dialect, _sql: &str) -> Result<ReadStatement, ServiceError> {
    Err(ServiceError::new(
        mirno_contracts::ErrorCode::SqlNotUnderstood,
        "SQL classification is not built yet.",
    ))
}

/// Splits a script for the editor. Offsets are UTF-8 bytes into `sql`.
#[must_use]
pub fn analyze(_dialect: Dialect, _sql: &str) -> Vec<StatementSpan> {
    Vec::new()
}

#[must_use]
pub fn classify(_dialect: Dialect, _sql: &str) -> Classification {
    Classification::Rejected {
        error: ServiceError::new(
            mirno_contracts::ErrorCode::SqlNotUnderstood,
            "SQL classification is not built yet.",
        ),
    }
}

/// Permission label for an environment while no writer exists.
#[must_use]
pub fn permission_for(environment: Environment) -> Permission {
    match environment {
        Environment::Local | Environment::Sandbox | Environment::ProductionDump => {
            Permission::ReviewChanges
        }
        Environment::Production => Permission::ReadOnly,
        Environment::Unclassified => Permission::Restricted,
    }
}

/// Checks an actor against live grants. People reading in the desktop app do not need a grant.
pub fn authorize(
    _actor: &Actor,
    _target: &Target,
    _action: GrantAction,
    _tables: &[TableRef],
    _columns: &[String],
    _grants: &[Grant],
    _now: chrono::DateTime<chrono::Utc>,
) -> Result<(), ServiceError> {
    Err(ServiceError::new(
        mirno_contracts::ErrorCode::GrantRequired,
        "Grants are not built yet.",
    ))
}
