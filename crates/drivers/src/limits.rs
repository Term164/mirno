//! Numbers that mean the same in every engine.
//!
//! A number that differs between engines on purpose stays with its engine, with the reason next
//! to it: `postgres/limits.rs`, `mysql/engine.rs` and `sqlite/guard.rs`. The network layer keeps
//! its own in `net/limits.rs`.

/// Signing in to a server that was reached: TLS and login. Reaching it has limits of its own, in
/// `net/limits.rs`.
pub(crate) const CONNECT_TIMEOUT_MS: u64 = 10_000;

/// One question the driver asks a server about itself or about the account: identity, locks,
/// rights, a kill. Longer than that and the answer is treated as missing.
pub(crate) const CHECK_TIMEOUT_MS: u64 = 5_000;

/// How long after a deadline, a cancel or a kill a caller waits for a server before it gives the
/// session up. SQLite has its own, shorter one, because its engine runs on this machine.
pub(crate) const SERVER_STOP_GRACE_MS: u64 = 2_000;

/// Signing in and running every statement that makes one account. A schema has a grant for each table
/// with a hidden column.
pub(crate) const ACCOUNT_TIMEOUT_MS: u64 = 30_000;

/// Longest engine message that is forwarded after it was cleaned.
pub(crate) const MAX_ENGINE_MESSAGE_CHARS: usize = 240;

/// Longest name copied into a message.
pub(crate) const MAX_LABEL_CHARS: usize = 64;

/// Objects a refusal names before it only counts the rest. Enough to recognise where they are from.
pub(crate) const MAX_NAMED_OBJECTS: usize = 3;

/// How long a server lets a transaction of this driver stay open without a statement, on top of
/// the time its statements have. A slow reader does not lose its transaction, and a stuck driver
/// cannot hold one open for long.
pub(crate) const IDLE_TRANSACTION_GRACE_MS: u64 = 15_000;

/// How long a commit that a server did not answer in time is waited for after that. Its outcome
/// counts as unknown then, and a person can settle it.
pub(crate) const LAST_ANSWER_MS: u64 = 300_000;

/// Values that a column can be picked from. One with more is typed, like any other.
pub(crate) const MAX_COLUMN_CHOICES: usize = 500;

/// Levels of a query plan kept from an `EXPLAIN`. Below that the plan says it was cut off.
pub(crate) const MAX_PLAN_DEPTH: usize = 64;
