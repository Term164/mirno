//! Changes on MySQL: finding out what one means, and writing it.
//!
//! The preview runs on the ordinary read-only session, as a job of its worker
//! (`worker/changes.rs`). `writer` signs in with the account for changes, for one approved change
//! set. Both look at the table through `shape`, at its values through `column` and at its rows
//! through `rows`, so what is compared at the end is what was read at the start.
//!
//! MySQL shows a trigger only to accounts that may also create one. The preview can therefore not
//! see triggers. The writer finds them by what they do: before anything is written by the locks
//! that the server takes for them, and after it by the rows that the server counted.

mod column;
mod rows;
mod shape;
mod writer;

pub(super) use rows::{RowReader, read_matched, refers};
pub(super) use shape::{Adding, Chosen, Leading, Shape};
pub(crate) use writer::{check as check_writer, open as open_writer};
