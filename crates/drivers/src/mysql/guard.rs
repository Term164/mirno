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
    /// How long the check before a statement may plan it. The server builds some derived tables
    /// while it plans, and that reads their tables before the statement is judged.
    pub const PRECHECK_MS: u64 = 2_000;
    /// What the check is given on top of its limit to stop the statement. A check that ends in a
    /// refusal takes at least `PRECHECK_MS` plus this, whatever it did, so its time says nothing.
    pub const PRECHECK_KILL_MS: u64 = 500;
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
    /// Rows from the catalog queries above this count are refused as unreasonable.
    pub const MAX_CATALOG_ROWS: usize = 500_000;
}
