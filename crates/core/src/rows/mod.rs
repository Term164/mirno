//! Rows of a result as rows of a table: which table that is, and the rows it leads to.

mod follow;
mod origin;

pub(crate) use origin::{KeyMissing, Origin, points_at};
