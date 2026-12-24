//! Cells that a person edited in a result, written down as one change.
//!
//! The window only says which cell gets which text. Which row that is comes from the key in the
//! rows the service kept, and which column from the statement that gave them. What comes out is an
//! UPDATE like one a person types, so everything after it is the same.

mod source;
mod spell;
mod statement;

use crate::{
    Service,
    query::rows_gone,
    results::ResultMeta,
    runtime::ConnRuntime,
    util::{invalid, plain_name},
};
use mirno_contracts::{
    Actor, CellEdit, ColumnEditing, Dialect, ErrorCode, Proposal, RelationKind, ResultEditing,
    ResultId, ServiceError,
};
use source::{Placed, Source};
use statement::{EditedRow, NewValue};
use std::{collections::BTreeMap, sync::Arc};

/// A result whose rows are rows of one table, or why they are not.
type Traced = Result<Source, String>;

fn count(many: usize, one: &str, more: &str) -> String {
    format!("{many} {}", if many == 1 { one } else { more })
}

impl Service {
    /// Whether the cells of a result can be edited.
    pub(crate) async fn editing_of(
        self: &Arc<Self>,
        result: &ResultId,
    ) -> Result<ResultEditing, ServiceError> {
        let meta = self.authorize_result(&Actor::Person, result).await?;
        let rt = self.runtime(&meta.target.connection_id)?;
        // The definitions are kept for a while, so what does not fit them is looked up once more.
        Ok(match self.trace(&rt, &meta, &[false, true]).await? {
            Err(reason) => ResultEditing::ReadOnly { reason },
            Ok(source) => ResultEditing::Editable {
                columns: meta
                    .columns
                    .iter()
                    .zip(&source.columns)
                    .map(|(shown, placed)| ColumnEditing {
                        column_id: shown.id.clone(),
                        nullable: placed.nullable,
                        read_only: placed.read_only.clone(),
                        choices: placed.choices.clone(),
                    })
                    .collect(),
                table: source.table,
            },
        })
    }

    /// Finds the table behind a result, and what about it can be edited. `looks` says for each
    /// look at the definitions whether they are read from the database again.
    async fn trace(
        self: &Arc<Self>,
        rt: &Arc<ConnRuntime>,
        meta: &ResultMeta,
        looks: &[bool],
    ) -> Result<Traced, ServiceError> {
        if rt.revision() != meta.target.revision {
            return Ok(Err(format!(
                "{} was reconfigured after these rows were read.",
                rt.name()
            )));
        }
        let capabilities = rt.view().capabilities;
        if let Some(reason) = capabilities.transactional_writes.reason() {
            return Ok(Err(reason.to_owned()));
        }
        let origin = match mirno_policy::row_origin(rt.seed.dialect, &meta.sql) {
            Ok(origin) => origin,
            Err(reason) => return Ok(Err(reason.to_owned())),
        };
        let name = plain_name(&origin.table.name);
        if rt.seed.dialect == Dialect::Mysql && rt.restricted.has_table(&origin.table.name) {
            return Ok(Err(format!(
                "{name} has a restricted column. On MySQL, Mirno does not change such a table."
            )));
        }
        let mut reason = format!("Mirno does not find a table {name} in this database.");
        for &refresh in looks {
            let catalog = self.catalog(rt, refresh).await?;
            let schema = if origin.table.schema.is_empty() {
                rt.default_schema()
            } else {
                origin.table.schema.clone()
            };
            let mut found = catalog.tables.iter().filter(|table| {
                rt.same_name(&table.name, &origin.table.name)
                    && rt.same_name(&table.schema, &schema)
            });
            let (Some(table), None) = (found.next(), found.next()) else {
                continue;
            };
            if table.kind != RelationKind::Table {
                return Ok(Err(format!(
                    "{name} is not an ordinary table, so its rows cannot be edited."
                )));
            }
            let same_name = |a: &str, b: &str| rt.same_name(a, b);
            if let Some(places) = source::places(&origin, table, &meta.columns, same_name) {
                return Ok(Source::new(table, &places));
            }
            reason = format!(
                "The columns of these rows do not match the table {name}, so Mirno cannot tell what an edit would change."
            );
        }
        Ok(Err(reason))
    }

    /// Keeps edited cells as a draft of one change. Nothing runs.
    pub(crate) async fn draft_edits(
        self: &Arc<Self>,
        result: &ResultId,
        edits: &[CellEdit],
    ) -> Result<Proposal, ServiceError> {
        let meta = self.authorize_result(&Actor::Person, result).await?;
        let rt = self.runtime(&meta.target.connection_id)?;
        // The key may have changed since the rows were read, and it decides which row is meant.
        let source = self
            .trace(&rt, &meta, &[true])
            .await?
            .map_err(|reason| ServiceError::new(ErrorCode::CapabilityDisabled, reason))?;
        let rows = self.edited_rows(&rt, &meta, &source, edits)?;
        let sql = statement::update(rt.seed.dialect, &rt.default_schema(), &source, &rows);
        // What the review would refuse for its text is said while the edits are still there.
        mirno_policy::read_change(rt.seed.dialect, &sql)?;

        let columns = statement::edited_columns(&rows);
        let table = plain_name(&source.table.name);
        let title = match columns.first() {
            Some(&only) if columns.len() == 1 => {
                format!(
                    "Change {} in {table}",
                    plain_name(&source.columns[only].name)
                )
            }
            _ => format!("Change {} columns in {table}", columns.len()),
        };
        let intent = format!(
            "Edited by hand in a result: {} in {}.",
            count(edits.len(), "cell", "cells"),
            count(rows.len(), "row", "rows")
        );
        self.keep_draft(&rt, title, intent, sql).await
    }

    /// The edits by row, each with the key of its row and its new values as SQL.
    fn edited_rows(
        &self,
        rt: &ConnRuntime,
        meta: &ResultMeta,
        source: &Source,
        edits: &[CellEdit],
    ) -> Result<Vec<EditedRow>, ServiceError> {
        let dialect = rt.seed.dialect;
        let mut by_row: BTreeMap<u32, BTreeMap<usize, Option<&str>>> = BTreeMap::new();
        for edit in edits {
            let column = meta
                .columns
                .iter()
                .position(|column| column.id == edit.column_id)
                .ok_or_else(|| invalid("That column is not part of the result."))?;
            let row = by_row.entry(edit.row).or_default();
            if row.insert(column, edit.value.as_deref()).is_some() {
                return Err(invalid("A cell can have only one new value."));
            }
        }
        if by_row.is_empty() {
            return Err(invalid("There is no edited cell to propose."));
        }
        let most = self.changes.limits.rows_max;
        if by_row.len() > most as usize {
            return Err(invalid(format!(
                "One change can have at most {most} rows. Discard some of the edits."
            )));
        }
        let mut rows = Vec::with_capacity(by_row.len());
        for (index, values) in by_row {
            let cells = self
                .results
                .row(&meta.result_id, index)
                .ok_or_else(rows_gone)?;
            let place = u64::from(index) + 1;
            let mut key = Vec::with_capacity(source.key.len());
            for &at in &source.key {
                key.push(spell::key(dialect, &cells[at]).ok_or_else(|| {
                    invalid(format!(
                        "Row {place} has a key that cannot be written for certain, so it cannot be edited here."
                    ))
                })?);
            }
            let mut spelled = Vec::with_capacity(values.len());
            for (column, text) in values {
                let Placed {
                    name,
                    read_only,
                    nullable,
                    choices: _,
                } = &source.columns[column];
                let wrong =
                    |what: &str| invalid(format!("Row {place}, {}: {what}", plain_name(name)));
                if let Some(reason) = read_only {
                    return Err(wrong(reason));
                }
                let sql = match text {
                    None if *nullable => "NULL".to_owned(),
                    None => return Err(wrong("This column does not take NULL.")),
                    Some(text) if text.len() > self.changes.limits.value_max_bytes => {
                        return Err(wrong("The value is too long to be reviewed in full."));
                    }
                    Some(text) => {
                        let kind = meta.columns[column].column_type;
                        spell::value(dialect, kind, &cells[column], text).map_err(wrong)?
                    }
                };
                spelled.push(NewValue { column, sql });
            }
            rows.push(EditedRow {
                key,
                values: spelled,
            });
        }
        Ok(rows)
    }
}
