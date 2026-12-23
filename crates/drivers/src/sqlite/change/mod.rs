//! Changes on SQLite: finding out what one means, and writing it.
//!
//! `resolve` reads on the ordinary read-only session. `writer` is the
//! only code that opens a file for writing, for one approved change set.

mod resolve;
mod rows;
mod shape;
mod writer;

pub(super) use writer::{finish_interrupted_write, open as open_writer};

/// A name as SQLite reads it whatever it contains.
fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}
