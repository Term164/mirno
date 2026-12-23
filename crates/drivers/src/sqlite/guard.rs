//! Read-only enforcement inside the driver. It enforces by its own means; only the function names
//! come from the policy crate, so the two cannot disagree about them.
//!
//! Layers: the file is opened `SQLITE_OPEN_READ_ONLY` with `mode=ro`; `query_only` is on; the schema
//! is untrusted; SQLite's own limits are tightened; an authorizer allows only reads and an allowlist
//! of functions; and statements that return no rows (for example `VACUUM INTO`, which the authorizer
//! cannot see) are never stepped.

use super::scope::ActiveScope;
use crate::DriverError;
use mirno_contracts::ErrorCode;
use rusqlite::{
    Connection,
    config::DbConfig,
    hooks::{AuthAction, AuthContext, Authorization},
    limits::Limit,
};
use std::{
    collections::HashSet,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicU8, Ordering},
    },
    time::Duration,
};

/// Engine hardening values. They bound hostile statements; they are not product limits.
pub(crate) mod engine {
    pub const SQL_LENGTH: i32 = 1_000_000;
    pub const EXPR_DEPTH: i32 = 200;
    pub const COMPOUND_SELECT: i32 = 100;
    pub const FUNCTION_ARG: i32 = 32;
    pub const LIKE_PATTERN_LENGTH: i32 = 64;
    pub const VARIABLE_NUMBER: i32 = 1_000;
    pub const COLUMN: i32 = 2_000;
    pub const VDBE_OP: i32 = 250_000;
    /// Largest string, blob or table row the connection reads or builds. A stored row above it
    /// fails with a clear error instead of a partial result.
    pub const LENGTH: i32 = 8 * 1024 * 1024;
    pub const BUSY_TIMEOUT_MS: u64 = 1_500;
    /// Ceiling for everything SQLite allocates in this process. SQLite keeps one count for all
    /// connections, so this bounds every query together, and it is never raised over a lower
    /// limit another part of the process set. Allocations past it fail with "out of memory".
    pub const HEAP_HARD_LIMIT_BYTES: i64 = 512 * 1024 * 1024;
    /// Past this, SQLite frees its caches before it asks for more memory.
    pub const HEAP_SOFT_LIMIT_BYTES: i64 = 256 * 1024 * 1024;
    /// How long a caller waits after a deadline or a cancel for the engine to stop. SQLite checks
    /// for a stop between instructions, never inside one function call, so a single call can run on.
    /// After this the caller gets its answer and the connection is given up.
    pub const STOP_GRACE_MS: u64 = 1_000;
    /// Worker threads that may still be inside one long call after being given up. Past this, new
    /// work is refused until some return.
    pub const MAX_STUCK_THREADS: usize = 4;
}

/// What the authorizer currently permits beyond plain reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Mode {
    /// The driver's own start-up pragmas.
    Setup = 0,
    /// Catalog and plan queries run by the driver.
    Internal = 1,
    /// Text that came from a caller.
    User = 2,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Denial {
    Function,
    Statement,
    /// A table outside the caller's scope, or a virtual table.
    Table(String),
    Column(String, String),
}

/// Holds a mode of the authorizer for as long as it lives.
pub(crate) struct ModeScope {
    guard: Arc<Guard>,
    previous: Mode,
}

impl Drop for ModeScope {
    fn drop(&mut self) {
        self.guard.set_mode(self.previous);
    }
}

/// Shared between the authorizer callback and the worker.
pub(crate) struct Guard {
    mode: AtomicU8,
    last_denial: Mutex<Option<Denial>>,
    scope: Mutex<Option<Arc<ActiveScope>>>,
}

impl Guard {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            mode: AtomicU8::new(Mode::Setup as u8),
            last_denial: Mutex::new(None),
            scope: Mutex::new(None),
        })
    }

    /// Puts the authorizer in `mode` until the returned value is dropped, then back in the mode it
    /// was in, whichever way the caller leaves.
    pub fn enter(self: &Arc<Self>, mode: Mode) -> ModeScope {
        let previous = self.mode();
        self.set_mode(mode);
        ModeScope {
            guard: Arc::clone(self),
            previous,
        }
    }

    pub fn set_mode(&self, mode: Mode) {
        self.mode.store(mode as u8, Ordering::SeqCst);
        self.record(None);
    }

    fn mode(&self) -> Mode {
        match self.mode.load(Ordering::SeqCst) {
            0 => Mode::Setup,
            1 => Mode::Internal,
            _ => Mode::User,
        }
    }

    fn record(&self, denial: Option<Denial>) {
        if let Ok(mut slot) = self.last_denial.lock() {
            *slot = denial;
        }
    }

    pub fn last_denial(&self) -> Option<Denial> {
        self.last_denial.lock().ok().and_then(|slot| slot.clone())
    }

    /// Installs the scope for the job that is about to prepare statements. Always cleared when the
    /// job ends, so one query's scope cannot reach the next.
    pub fn set_scope(&self, scope: Option<Arc<ActiveScope>>) {
        if let Ok(mut slot) = self.scope.lock() {
            *slot = scope;
        }
    }

    /// The schema version the live scope was built under, if a scope is live.
    pub fn scope_schema_version(&self) -> Option<i64> {
        self.scope().map(|scope| scope.schema_version())
    }

    fn scope(&self) -> Option<Arc<ActiveScope>> {
        self.scope.lock().ok().and_then(|slot| slot.clone())
    }
}

/// Functions a read may call, by lower-case name. The names are the policy's, set out in
/// `mirno_policy::sqlite_engine_functions`. Anything else, including `load_extension`, `readfile`,
/// `writefile`, `fts3_tokenizer` and `edit`, is refused.
static ALLOWED_FUNCTIONS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    mirno_policy::sqlite_engine_functions()
        .into_iter()
        .collect()
});

pub(crate) fn function_allowed(name: &str) -> bool {
    ALLOWED_FUNCTIONS.contains(name.to_ascii_lowercase().as_str())
}

const SETUP_PRAGMAS: &[&str] = &[
    "query_only",
    "trusted_schema",
    "mmap_size",
    "cell_size_check",
    "hard_heap_limit",
    "soft_heap_limit",
];
const INTERNAL_PRAGMAS: &[&str] = &[
    "table_xinfo",
    "table_list",
    "schema_version",
    "application_id",
    "table_info",
    "index_list",
    "index_xinfo",
    "index_info",
    "foreign_key_list",
];

pub(crate) fn pragma_allowed(mode: Mode, name: &str) -> bool {
    let list = match mode {
        Mode::Setup => SETUP_PRAGMAS,
        Mode::Internal => INTERNAL_PRAGMAS,
        Mode::User => return false,
    };
    list.iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(name))
}

fn authorize(guard: &Guard, context: &AuthContext<'_>) -> Authorization {
    let mode = guard.mode();
    let verdict = match context.action {
        AuthAction::Select | AuthAction::Recursive => Ok(()),
        AuthAction::Read {
            table_name,
            column_name,
        } => match (mode, guard.scope()) {
            (Mode::User, Some(scope)) => scope.check_read(
                context.database_name,
                context.accessor,
                table_name,
                column_name,
            ),
            _ => Ok(()),
        },
        AuthAction::Function { function_name } => {
            if function_allowed(function_name) {
                Ok(())
            } else {
                Err(Denial::Function)
            }
        }
        AuthAction::Pragma { pragma_name, .. } => {
            if pragma_allowed(mode, pragma_name) {
                Ok(())
            } else {
                Err(Denial::Statement)
            }
        }
        // The driver's own read transaction. No text of a caller can begin or end one.
        AuthAction::Transaction { .. } if mode == Mode::Internal => Ok(()),
        _ => Err(Denial::Statement),
    };
    match verdict {
        Ok(()) => Authorization::Allow,
        Err(denial) => {
            guard.record(Some(denial));
            Authorization::Deny
        }
    }
}

/// Applies every in-engine control. Fails closed: if one cannot be set, the session is not opened.
pub(crate) fn harden(db: &mut Connection, guard: &Arc<Guard>) -> Result<(), DriverError> {
    let failed = |_: rusqlite::Error| {
        DriverError::new(
            ErrorCode::ConnectionFailed,
            "Read-only protection could not be established, so the connection was not opened.",
        )
    };
    let callback_guard = Arc::clone(guard);
    db.authorizer(Some(move |context: AuthContext<'_>| {
        authorize(&callback_guard, &context)
    }))
    .map_err(failed)?;
    super::functions::install(db).map_err(failed)?;
    db.busy_timeout(Duration::from_millis(engine::BUSY_TIMEOUT_MS))
        .map_err(failed)?;
    db.execute_batch("PRAGMA query_only = ON").map_err(failed)?;
    bound(db).map_err(failed)?;
    let query_only: i64 = db
        .query_row("PRAGMA query_only", [], |row| row.get(0))
        .map_err(failed)?;
    if query_only != 1 {
        return Err(DriverError::new(
            ErrorCode::ConnectionFailed,
            "Read-only protection could not be established, so the connection was not opened.",
        ));
    }
    Ok(())
}

/// What holds for every connection, the one that writes included: the schema is not trusted, no
/// trigger runs, and statements and memory are bounded.
pub(crate) fn bound(db: &Connection) -> rusqlite::Result<()> {
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    for (limit, value) in [
        (Limit::SQLITE_LIMIT_ATTACHED, 0),
        (Limit::SQLITE_LIMIT_SQL_LENGTH, engine::SQL_LENGTH),
        (Limit::SQLITE_LIMIT_EXPR_DEPTH, engine::EXPR_DEPTH),
        (Limit::SQLITE_LIMIT_COMPOUND_SELECT, engine::COMPOUND_SELECT),
        (Limit::SQLITE_LIMIT_FUNCTION_ARG, engine::FUNCTION_ARG),
        (
            Limit::SQLITE_LIMIT_LIKE_PATTERN_LENGTH,
            engine::LIKE_PATTERN_LENGTH,
        ),
        (Limit::SQLITE_LIMIT_VARIABLE_NUMBER, engine::VARIABLE_NUMBER),
        (Limit::SQLITE_LIMIT_COLUMN, engine::COLUMN),
        (Limit::SQLITE_LIMIT_VDBE_OP, engine::VDBE_OP),
        (Limit::SQLITE_LIMIT_LENGTH, engine::LENGTH),
        (Limit::SQLITE_LIMIT_TRIGGER_DEPTH, 0),
        (Limit::SQLITE_LIMIT_WORKER_THREADS, 0),
    ] {
        db.set_limit(limit, value)?;
    }
    db.execute_batch(
        "PRAGMA trusted_schema = OFF; PRAGMA mmap_size = 0; PRAGMA cell_size_check = ON;",
    )?;
    for (pragma, wanted) in [
        ("hard_heap_limit", engine::HEAP_HARD_LIMIT_BYTES),
        ("soft_heap_limit", engine::HEAP_SOFT_LIMIT_BYTES),
    ] {
        // 0 means no limit yet. A lower limit set elsewhere in the process stays.
        let current: i64 = db.query_row(&format!("PRAGMA {pragma}"), [], |row| row.get(0))?;
        if current <= 0 || current > wanted {
            db.query_row(&format!("PRAGMA {pragma} = {wanted}"), [], |row| {
                row.get::<_, i64>(0)
            })?;
        }
    }
    Ok(())
}

/// Rejects empty text and anything after the first statement, so a read cannot smuggle a second
/// statement. Understands quotes, brackets and both comment styles.
pub(crate) fn require_single_statement(sql: &str) -> Result<(), DriverError> {
    let bytes = sql.as_bytes();
    let mut seen_code = false;
    let mut ended = false;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        let next = bytes.get(index + 1).copied();
        match byte {
            b if b.is_ascii_whitespace() => index += 1,
            b';' => {
                ended |= seen_code;
                index += 1;
            }
            b'-' if next == Some(b'-') => {
                index = bytes[index..]
                    .iter()
                    .position(|&b| b == b'\n')
                    .map_or(bytes.len(), |offset| index + offset + 1);
            }
            b'/' if next == Some(b'*') => {
                index = sql[index + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |offset| index + 2 + offset + 2);
            }
            _ => {
                if ended {
                    return Err(DriverError::new(
                        ErrorCode::SqlMultipleStatements,
                        "Run one statement at a time.",
                    ));
                }
                seen_code = true;
                index = match byte {
                    quote @ (b'\'' | b'"' | b'`') => skip_quoted(bytes, index + 1, quote),
                    b'[' => bytes[index..]
                        .iter()
                        .position(|&b| b == b']')
                        .map_or(bytes.len(), |offset| index + offset + 1),
                    _ => index + 1,
                };
            }
        }
    }
    if seen_code {
        Ok(())
    } else {
        Err(DriverError::new(
            ErrorCode::InvalidRequest,
            "Enter a statement to run.",
        ))
    }
}

/// A plan is only offered for statements that begin like a read. `EXPLAIN QUERY PLAN` never runs
/// the statement, but a plan for a write or `VACUUM` is not something this connection offers.
pub(crate) fn require_read_keyword(sql: &str) -> Result<(), DriverError> {
    let mut rest = sql.trim_start();
    loop {
        if let Some(after) = rest.strip_prefix("--") {
            rest = after
                .split_once('\n')
                .map_or("", |(_, tail)| tail)
                .trim_start();
        } else if let Some(after) = rest.strip_prefix("/*") {
            rest = after
                .split_once("*/")
                .map_or("", |(_, tail)| tail)
                .trim_start();
        } else {
            break;
        }
    }
    let word: String = rest.chars().take_while(char::is_ascii_alphabetic).collect();
    if ["select", "with", "values"]
        .iter()
        .any(|k| word.eq_ignore_ascii_case(k))
    {
        Ok(())
    } else {
        Err(crate::messages::only_reads())
    }
}

/// Returns the index after the closing quote. A doubled quote is an escaped quote.
fn skip_quoted(bytes: &[u8], mut index: usize, quote: u8) -> usize {
    while index < bytes.len() {
        if bytes[index] == quote {
            if bytes.get(index + 1) == Some(&quote) {
                index += 2;
                continue;
            }
            return index + 1;
        }
        index += 1;
    }
    bytes.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(sql: &str) -> Option<ErrorCode> {
        require_single_statement(sql).err().map(|e| e.code)
    }

    #[test]
    fn one_statement_is_fine() {
        for sql in [
            "SELECT 1",
            "SELECT 1;",
            "  SELECT 1 ;  ",
            "SELECT ';' ; -- done",
            "SELECT 1; /* nothing */",
            "SELECT \"a;b\" FROM [t;x] -- ; \n",
            "SELECT 'it''s; fine'",
            "-- lead\nSELECT 1",
            "SELECT 1 /* ; */",
        ] {
            assert_eq!(code(sql), None, "{sql}");
        }
    }

    #[test]
    fn a_second_statement_is_refused() {
        for sql in [
            "SELECT 1; SELECT 2",
            "SELECT 1;DROP TABLE accounts",
            "SELECT 1; -- c\nSELECT 2",
            "SELECT 1;;SELECT 2",
            "SELECT 1; 'x'",
            "SELECT 1; \"x\"",
        ] {
            assert_eq!(code(sql), Some(ErrorCode::SqlMultipleStatements), "{sql}");
        }
    }

    #[test]
    fn empty_text_is_refused() {
        for sql in ["", "   ", ";", "-- only a comment", "/* x */ ;"] {
            assert_eq!(code(sql), Some(ErrorCode::InvalidRequest), "{sql}");
        }
    }

    #[test]
    fn the_authorizer_is_the_policy_names_less_the_policy_only_ones_plus_the_engine_only_ones() {
        use mirno_contracts::Dialect;
        use mirno_policy::{
            approved_functions, sqlite_engine_only_functions, sqlite_policy_only_functions,
        };
        let approved = approved_functions(Dialect::Sqlite);
        for name in &approved {
            assert_eq!(
                function_allowed(name),
                !sqlite_policy_only_functions().contains(name),
                "{name}"
            );
        }
        for name in sqlite_engine_only_functions() {
            assert!(
                !approved.contains(name),
                "{name} is approved and engine-only"
            );
            assert!(function_allowed(name), "{name}");
        }
        for name in sqlite_policy_only_functions() {
            assert!(approved.contains(name), "{name} is not approved");
        }
        assert_eq!(
            ALLOWED_FUNCTIONS.len(),
            approved.len() - sqlite_policy_only_functions().len()
                + sqlite_engine_only_functions().len()
        );
    }

    #[test]
    fn a_mode_scope_puts_the_mode_back_however_it_is_left() {
        let guard = Guard::new();
        guard.set_mode(Mode::User);
        let early_return = |guard: &Arc<Guard>| -> Result<(), ()> {
            let _internal = guard.enter(Mode::Internal);
            assert_eq!(guard.mode(), Mode::Internal);
            Err(())
        };
        assert!(early_return(&guard).is_err());
        assert_eq!(guard.mode(), Mode::User);
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _setup = guard.enter(Mode::Setup);
            panic!("work failed");
        }));
        assert!(unwound.is_err());
        assert_eq!(guard.mode(), Mode::User);
    }

    #[test]
    fn function_allowlist_is_case_insensitive() {
        assert!(function_allowed("COUNT"));
        assert!(function_allowed("json_extract"));
        assert!(!function_allowed("load_extension"));
        assert!(!function_allowed("readfile"));
        assert!(!function_allowed("fts3_tokenizer"));
    }
}
