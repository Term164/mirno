//! Bounds that keep the parser and the tree walk safe on hostile input.
//!
//! These are safety bounds, not product choices, so they do not belong in `config/defaults.json`.

/// Longest single statement that is parsed. Longer text is refused.
pub(crate) const MAX_STATEMENT_BYTES: usize = 1 << 20;
/// Longest script `analyze` splits. Offsets are `u32`, so this stays far below `u32::MAX`.
pub(crate) const MAX_SCRIPT_BYTES: usize = 32 << 20;
/// Most tokens in one statement. Bounds the depth of left-leaning chains such as `1+1+1+...`.
pub(crate) const MAX_TOKENS: usize = 60_000;
/// Deepest parenthesis, subquery or prefix-operator nesting the parser follows.
pub(crate) const MAX_NESTING: usize = 64;
/// Stack for the thread that parses and walks a statement.
pub(crate) const WORKER_STACK_BYTES: usize = 96 << 20;
/// Highest placeholder index accepted.
pub(crate) const MAX_PARAMETERS: u32 = 65_535;
/// Longest identifier echoed back in a message.
pub(crate) const MAX_ECHOED_NAME: usize = 64;
/// Most characters that `lpad`, `rpad` or the widths in a PostgreSQL `format` template may ask for.
pub(crate) const MAX_PADDED_CHARACTERS: usize = 10_000;
/// Most values one PostgreSQL `format` template may insert, counting repeats.
pub(crate) const MAX_TEMPLATE_VALUES: usize = 32;
