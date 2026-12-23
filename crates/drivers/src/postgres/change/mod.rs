//! Changes on PostgreSQL: finding out what one means, and writing it.
//!
//! `resolve` reads on the ordinary read-only session. `writer` signs in with the account for
//! changes, for one approved change set. Both look at the table through `shape` and at its rows
//! through `rows`, so what is compared at the end is what was read at the start.
//!
//! Every value travels as the text its type writes for it, under the fixed settings of
//! [`super::run::setup_sql`]. The same type reads that text back as the same value.

mod resolve;
mod rows;
mod shape;
mod writer;

pub(super) use resolve::{compare, names_in, resolve};
pub(crate) use writer::{check as check_writer, open as open_writer};
