//! Numbers and fixed texts the MySQL driver depends on, in one place.

use crate::change::only_tested_on;
use std::sync::LazyLock;

/// Session `sql_mode` for every statement. Without `ANSI_QUOTES`, `PIPES_AS_CONCAT` and
/// `NO_BACKSLASH_ESCAPES`, so SQL text means the same to the server as to any reader of it.
pub(crate) const SQL_MODE: &str = "ONLY_FULL_GROUP_BY,STRICT_TRANS_TABLES,NO_ZERO_IN_DATE,NO_ZERO_DATE,ERROR_FOR_DIVISION_BY_ZERO,NO_ENGINE_SUBSTITUTION";
/// The oldest server this driver was written for. The lock list functions and `EXPLAIN
/// FORMAT=TREE` arrive in 8.0.16. Enforcement was checked on 8.4 only.
pub(crate) const MIN_VERSION: (u32, u32, u32) = (8, 0, 16);
/// The release lines changes were tested on, as major and minor version. No other one is written
/// to. Add a line only after the server tests passed on it. A line before 8.0.19 cannot work: named
/// columns of a derived table and `CAST(... AS FLOAT)` and `CAST(... AS DOUBLE)` arrive by then.
pub(crate) const CHANGE_VERSIONS: [(u32, u32); 1] = [(8, 4)];
pub(crate) static CHANGE_VERSION_UNTESTED: LazyLock<String> = LazyLock::new(|| {
    only_tested_on(
        "MySQL",
        CHANGE_VERSIONS.map(|(major, minor)| format!("{major}.{minor}")),
    )
});
/// How many rows of a change are read with one statement. More saves time on a slow line, and
/// makes the text of the statement longer.
pub(crate) const ROWS_PER_QUESTION: usize = 20;
/// Largest packet the connection will read, which bounds one row. PostgreSQL counts a row
/// and MySQL a packet, so the numbers differ (`limits::MAX_ROW_BYTES`). A larger row ends the
/// statement with a clear error instead of being held in memory.
pub(crate) const MAX_ROW_PACKET: usize = 32 * 1024 * 1024;
/// A statement that holds more metadata locks than this is refused rather than judged. A row
/// is an object and a kind of lock, not a relation as on PostgreSQL.
pub(crate) const MAX_LOCK_ROWS: usize = 2_000;
/// Longest wait for a metadata lock held by another session, in seconds.
pub(crate) const MAX_LOCK_WAIT_SECS: u64 = 5;
/// The one system table an account must read, and the only one a statement may touch.
pub(crate) const LOCK_SCHEMA: &str = "performance_schema";
pub(crate) const LOCK_TABLE: &str = "metadata_locks";
/// `GROUP_CONCAT` cuts its result at this length and says nothing, so the limit is generous.
pub(crate) const GROUP_CONCAT_MAX_LEN: u64 = 16 * 1024 * 1024;
/// Every list that a decision depends on (views, generated columns, columns, the catalog) is
/// asked for with this many rows plus one. A list that fills the extra row is cut short, and
/// the decision is refused: a row that is missing from a cut list proves nothing.
pub(crate) const MAX_CATALOG_ROWS: usize = 500_000;
/// `sql_select_limit` that means no limit. Every connection sets it, because the server's
/// own default is whatever an administrator made it, and `DEFAULT` means that value.
pub(crate) const NO_SELECT_LIMIT: u64 = u64::MAX;

/// The settings that do not depend on a statement, set on every connection the driver opens
/// and again before every job. All values are explicit: none leaves the choice to the server.
pub(crate) fn fixed_session_settings() -> String {
    format!(
        "SET NAMES utf8mb4 COLLATE utf8mb4_0900_ai_ci; \
         SET SESSION sql_mode = '{SQL_MODE}', time_zone = '+00:00', \
         sql_select_limit = {NO_SELECT_LIMIT}, group_concat_max_len = {GROUP_CONCAT_MAX_LEN}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fixed_settings_leave_nothing_to_the_servers_defaults() {
        let sql = fixed_session_settings();
        assert!(!sql.to_uppercase().contains("DEFAULT"), "{sql}");
        assert!(
            sql.contains("sql_select_limit = 18446744073709551615"),
            "{sql}"
        );
        assert!(sql.contains("time_zone = '+00:00'"), "{sql}");
        assert!(sql.contains(SQL_MODE), "{sql}");
    }

    /// The form for a connection refuses them early. The driver refuses them whatever it says.
    #[test]
    fn the_form_for_a_connection_knows_every_system_schema() {
        let known = &mirno_contracts::defaults().setup.system_names;
        for schema in mirno_policy::MYSQL_SYSTEM_SCHEMAS {
            assert!(known.iter().any(|name| name == schema), "{schema}");
        }
    }

    #[test]
    fn the_reason_names_every_version_that_was_tested() {
        assert_eq!(
            *CHANGE_VERSION_UNTESTED,
            "Changing data was only tested on MySQL 8.4. This server runs another version, so Mirno only reads here."
        );
    }
}
