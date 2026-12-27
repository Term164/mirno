//! Reads figures out of the views a tool host returned. Nothing here invents a value.

use mirno_contracts::{
    CatalogTable, Cell, ExplainPlan, ResultColumn, ResultId, ResultSummary, ToolOutput, ToolTarget,
    ToolView,
};

/// A result with the rows the host handed back.
pub struct ResultData<'a> {
    pub result_id: &'a ResultId,
    pub summary: &'a ResultSummary,
    pub rows: &'a [Vec<Cell>],
}

impl<'a> ResultData<'a> {
    /// True when every row of the result is in hand.
    #[must_use]
    pub fn complete(&self) -> bool {
        self.summary.truncated.is_none() && self.rows.len() as u64 == u64::from(self.summary.rows)
    }

    #[must_use]
    pub fn column(&self, name: &str) -> Option<(usize, &'a ResultColumn)> {
        self.summary
            .columns
            .iter()
            .enumerate()
            .find(|(_, c)| c.name.eq_ignore_ascii_case(name))
    }

    /// Cell at a named column. Rows shorter than the column list yield nothing.
    #[must_use]
    pub fn cell<'r>(&self, row: &'r [Cell], name: &str) -> Option<&'r Cell> {
        let (index, _) = self.column(name)?;
        row.get(index)
    }
}

#[must_use]
pub fn result(output: &ToolOutput) -> Option<ResultData<'_>> {
    match output.view.as_ref()? {
        ToolView::Result {
            summary,
            first_page,
            ..
        } => Some(ResultData {
            result_id: &summary.result_id,
            summary,
            rows: first_page.as_ref().map_or(&[], |p| p.rows.as_slice()),
        }),
        _ => None,
    }
}

#[must_use]
pub fn tables(output: &ToolOutput) -> Option<&[CatalogTable]> {
    match output.view.as_ref()? {
        ToolView::Tables { tables, .. } => Some(tables),
        _ => None,
    }
}

#[must_use]
pub fn plan(output: &ToolOutput) -> Option<&ExplainPlan> {
    match output.view.as_ref()? {
        ToolView::Plan { plan } => Some(plan),
        _ => None,
    }
}

#[must_use]
pub fn targets(output: &ToolOutput) -> Option<&[ToolTarget]> {
    match output.view.as_ref()? {
        ToolView::Targets { targets } => Some(targets),
        _ => None,
    }
}

#[must_use]
pub fn find_table<'a>(tables: &'a [CatalogTable], name: &str) -> Option<&'a CatalogTable> {
    tables.iter().find(|t| t.name.eq_ignore_ascii_case(name))
}

#[must_use]
pub fn has_columns(table: &CatalogTable, names: &[&str]) -> bool {
    names.iter().all(|n| column_type(table, n).is_some())
}

/// The database type name of a column, lowercased.
#[must_use]
pub fn column_type(table: &CatalogTable, name: &str) -> Option<String> {
    table
        .columns
        .iter()
        .find(|c| c.name.eq_ignore_ascii_case(name))
        .map(|c| c.database_type.to_lowercase())
}

/// Integer from an `Int` cell, or a `Decimal` that holds a whole number.
#[must_use]
pub fn integer(cell: &Cell) -> Option<i64> {
    match cell {
        Cell::Int { v } => v.parse().ok(),
        Cell::Decimal { v } => {
            let whole = match v.split_once('.') {
                Some((whole, frac)) if frac.chars().all(|c| c == '0') => whole,
                Some(_) => return None,
                None => v.as_str(),
            };
            whole.parse().ok()
        }
        _ => None,
    }
}

#[must_use]
pub fn text(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text { v, .. } => Some(v),
        _ => None,
    }
}

/// `YYYY-MM-DD` from a date, timestamp or text cell.
#[must_use]
pub fn date_text(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Date { v } | Cell::Timestamp { v, .. } | Cell::Text { v, .. } => v.get(..10),
        _ => None,
    }
}
