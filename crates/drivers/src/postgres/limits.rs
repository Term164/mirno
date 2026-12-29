//! Every number that tunes the PostgreSQL driver. Nothing else in this folder repeats them.

use crate::change::only_tested_on;
use std::sync::LazyLock;

/// A cancel request needs its own connection; it gets this long.
pub(super) const CANCEL_TIMEOUT_MS: u64 = 3_000;
/// Rolling back and resetting the session after a statement.
pub(super) const CLEANUP_TIMEOUT_MS: u64 = 5_000;
/// `lock_timeout` for reads. A read never waits long for a lock.
pub(super) const LOCK_TIMEOUT_MS: u64 = 2_000;

/// Largest single row the server may send. A bigger row ends the connection, because the
/// protocol library would otherwise hold all of it in memory.
pub(super) const MAX_ROW_BYTES: u64 = 16 * 1024 * 1024;
/// Largest total of row data for one fetch from a portal.
pub(super) const MAX_FETCH_BYTES: u64 = 64 * 1024 * 1024;
/// Largest message of any other kind (errors, notices, row descriptions).
pub(super) const MAX_MESSAGE_BYTES: u64 = 4 * 1024 * 1024;
/// A fetch asks for as many rows as fit in about this much raw data.
pub(super) const FETCH_TARGET_BYTES: u64 = 4 * 1024 * 1024;
/// Rows in the first fetch when a column has no length bound.
pub(super) const FIRST_FETCH_ROWS_UNBOUNDED: u32 = 4;

/// Values rendered by the server because the driver cannot decode their type, per statement.
pub(super) const MAX_SERVER_TEXT_CELLS: usize = 500;
/// Largest value sent back to the server to be rendered.
pub(super) const MAX_SERVER_TEXT_BYTES: usize = 1024 * 1024;

/// Relations and columns one catalog read may return. PostgreSQL bounds each list on its own,
/// MySQL bounds the sum of its lists (`engine::MAX_CATALOG_ROWS`), so the numbers differ.
pub(super) const MAX_CATALOG_RELATIONS: usize = 20_000;
pub(super) const MAX_CATALOG_ROWS: usize = 400_000;
/// How many databases of a server are listed for a person to pick from.
pub(super) const MAX_DATABASES: usize = 2_000;
/// Locked relations one statement may hold before it is refused as too large to check. The lock
/// list has a row per relation here and a row per object and kind of lock on MySQL
/// (`engine::MAX_LOCK_ROWS`), so the numbers differ.
pub(super) const MAX_LOCKED_RELATIONS: usize = 5_000;

/// Oldest server version, as `server_version_num`.
pub(super) const MIN_SERVER_VERSION: i32 = 140_000;

/// The major versions changes were tested on. No other one is written to. Add one only after the
/// server tests passed on it.
pub(super) const CHANGE_VERSIONS: [i32; 1] = [18];
pub(super) static CHANGE_VERSION_UNTESTED: LazyLock<String> =
    LazyLock::new(|| only_tested_on("PostgreSQL", CHANGE_VERSIONS.map(|major| major.to_string())));
/// Name the driver gives itself on the server. It carries no user or host.
pub(super) const APPLICATION_NAME: &str = "mirno";

/// How deep arrays, records and ranges may nest inside each other. A deeper value is handed to the
/// server to render, which has its own bounds.
pub(super) const MAX_NESTING: usize = 16;

/// How many tables a partition or inheritance hierarchy may have above one relation. A deeper one
/// is refused when denied columns are checked, because one could be missed. When tables are
/// compared with the scope, the walk stops here and the tables it did not reach count as not
/// listed, so a table whose only listed ancestor lies beyond it is refused.
pub(super) const MAX_HIERARCHY: usize = 64;

/// Hops from an index to its table or from a TOAST table to its owner. Two are possible; a walk
/// that has not ended by this many ends on a relation that is neither, and that is refused.
pub(super) const MAX_BASE_HOPS: usize = 8;

/// How many columns of the tables a statement uses are read to find a denied one. More is refused.
pub(super) const MAX_ATTRIBUTES: usize = 20_000;
