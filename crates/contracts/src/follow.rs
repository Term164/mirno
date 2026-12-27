//! Walking from one row to the rows it is connected to.

use crate::{Cell, ResultColumn, ResultId, TableRef, contract};

contract! {
    /// Which rows of a foreign key are asked for.
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum LinkSide {
        /// The one that the row points at.
        BelongsTo,
        /// Those that point at the row.
        PointsHere,
    }
}

contract! {
    /// A foreign key as seen from one row. `table` has the key in these `columns`, on either side.
    #[derive(Eq)]
    pub struct RowLink { pub side: LinkSide, pub table: TableRef, pub columns: Vec<String>, pub points_at: TableRef }
}

contract! {
    /// Rows of one table. The first row of `result_id` is the first one here, so each of them can
    /// be followed in turn.
    #[derive(Eq)]
    pub struct FoundRows {
        pub result_id: ResultId,
        pub table: TableRef,
        pub columns: Vec<ResultColumn>,
        pub rows: Vec<Vec<Cell>>,
        /// There are others that are not here.
        pub more: bool,
        /// The statement that gives all of them, for a tab.
        pub sql: String,
    }
}
