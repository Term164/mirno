//! Numbers and fixed texts the MySQL driver depends on, in one place.

pub(crate) mod engine {
    /// Session `sql_mode` for every statement. Without `ANSI_QUOTES`, `PIPES_AS_CONCAT` and
    /// `NO_BACKSLASH_ESCAPES`, so SQL text means the same to the server as to any reader of it.
    pub const SQL_MODE: &str = "ONLY_FULL_GROUP_BY,STRICT_TRANS_TABLES,NO_ZERO_IN_DATE,NO_ZERO_DATE,ERROR_FOR_DIVISION_BY_ZERO,NO_ENGINE_SUBSTITUTION";
    /// The oldest server this driver was written for. The lock list functions and `EXPLAIN
    /// FORMAT=TREE` arrive in 8.0.16. Enforcement was checked on 8.4 only.
    pub const MIN_VERSION: (u32, u32, u32) = (8, 0, 16);
    /// Largest packet the connection will read, which bounds one row. A larger row ends the
    /// statement with a clear error instead of being held in memory.
    pub const MAX_ROW_PACKET: usize = 32 * 1024 * 1024;
    /// How long a caller waits for the server to stop a statement after it was killed. Past this
    /// the connection is given up.
    pub const STOP_GRACE_MS: u64 = 2_000;
    /// One round trip on the control connection: a lock list read or a kill.
    pub const CONTROL_TIMEOUT_MS: u64 = 5_000;
    /// Opening a connection, including the TLS handshake.
    pub const CONNECT_TIMEOUT_MS: u64 = 10_000;
    /// A statement that holds more metadata locks than this is refused rather than judged.
    pub const MAX_LOCK_ROWS: usize = 2_000;
    /// Longest server message that is forwarded after it was cleaned.
    pub const MAX_ENGINE_MESSAGE: usize = 240;
    /// Longest wait for a metadata lock held by another session, in seconds.
    pub const MAX_LOCK_WAIT_SECS: u64 = 5;
    /// Schemas that belong to the server. No connection may use one as its database.
    pub const SYSTEM_SCHEMAS: [&str; 4] =
        ["mysql", "information_schema", "performance_schema", "sys"];
    /// The one system table an account must read, and the only one a statement may touch.
    pub const LOCK_SCHEMA: &str = "performance_schema";
    pub const LOCK_TABLE: &str = "metadata_locks";
    /// `GROUP_CONCAT` cuts its result at this length and says nothing, so the limit is generous.
    pub const GROUP_CONCAT_MAX_LEN: u64 = 16 * 1024 * 1024;
    /// Every list that a decision depends on (views, generated columns, columns, the catalog) is
    /// asked for with this many rows plus one. A list that fills the extra row is cut short, and
    /// the decision is refused: a row that is missing from a cut list proves nothing.
    pub const MAX_CATALOG_ROWS: usize = 500_000;
    /// `sql_select_limit` that means no limit. Every connection sets it, because the server's
    /// own default is whatever an administrator made it, and `DEFAULT` means that value.
    pub const NO_SELECT_LIMIT: u64 = u64::MAX;

    /// The settings that do not depend on a statement, set on every connection the driver opens
    /// and again before every job. All values are explicit: none leaves the choice to the server.
    pub fn fixed_session_settings() -> String {
        format!(
            "SET NAMES utf8mb4 COLLATE utf8mb4_0900_ai_ci; \
             SET SESSION sql_mode = '{SQL_MODE}', time_zone = '+00:00', \
             sql_select_limit = {NO_SELECT_LIMIT}, group_concat_max_len = {GROUP_CONCAT_MAX_LEN}"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::engine;

    #[test]
    fn the_fixed_settings_leave_nothing_to_the_servers_defaults() {
        let sql = engine::fixed_session_settings();
        assert!(!sql.to_uppercase().contains("DEFAULT"), "{sql}");
        assert!(
            sql.contains("sql_select_limit = 18446744073709551615"),
            "{sql}"
        );
        assert!(sql.contains("time_zone = '+00:00'"), "{sql}");
        assert!(sql.contains(engine::SQL_MODE), "{sql}");
    }
}
