//! The two places the policy leans on how sqlparser behaves, kept together so an upgrade is
//! checked here. `tests/ast_canaries.rs` fails when either stops holding.

/// Identifies a node of the parsed statement by where it lives in memory.
///
/// A key is only good while the statement stays where it is: the walk reads the tree in place,
/// never clones or moves a node between the visit that records a key and the one that looks it
/// up. The tree is owned by the caller of the walk and outlives it.
pub(crate) fn node_key<T>(node: &T) -> usize {
    std::ptr::from_ref(node) as usize
}

/// The `Line: n, Column: m` part of a parser error. sqlparser gives errors as text only, with the
/// place after the last ` at `.
pub(crate) fn error_place(text: &str) -> Option<&str> {
    text.rfind(" at Line: ")
        .map(|at| text[at + " at ".len()..].trim())
}
