//! Cells that a person edited in a result, a row they added to its table or rows they deleted,
//! written down as one change.
//!
//! The window only says which cell gets which text. Which row that is comes from the key in the
//! rows the service kept, and which column from the statement that gave them. What comes out is a
//! statement like one a person types, so everything after it is the same.

mod source;
mod spell;
mod statement;

use super::preview::rows_stay;
use crate::{
    Service,
    query::rows_gone,
    results::ResultMeta,
    runtime::ConnRuntime,
    util::{invalid, plain_name},
};
use mirno_contracts::{
    Actor, Cell, CellEdit, ColumnEditing, ColumnType, Dialect, ErrorCode, NewValue, Proposal,
    RelationKind, ResultEditing, ResultId, RowEditing, ServiceError,
};
use source::{Placed, Source};
use statement::{EditedRow, Spelled, Writing};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// A result whose rows are rows of one table, or why they are not.
type Traced = Result<Source, String>;

fn count(many: usize, one: &str, more: &str) -> String {
    format!("{many} {}", if many == 1 { one } else { more })
}

fn refused(reason: String) -> ServiceError {
    ServiceError::new(ErrorCode::CapabilityDisabled, reason)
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
                table: source.table.clone(),
                rows: match rows_stay(&rt, &source.table.name) {
                    Some(reason) => RowEditing::Refused { reason },
                    None => RowEditing::Allowed {
                        columns: source.new_row,
                    },
                },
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
        let engine = rt.engine();
        if !engine.changes_restricted_tables && rt.restricted.has_table(&origin.table.name) {
            return Ok(Err(format!(
                "{name} has a restricted column. On {}, Mirno does not change such a table.",
                engine.name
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

    /// The table behind a result, read again. The key may have changed since the rows were read,
    /// and it decides which row is meant.
    async fn traced_for_change(
        self: &Arc<Self>,
        result: &ResultId,
    ) -> Result<(Arc<ConnRuntime>, ResultMeta, Source), ServiceError> {
        let meta = self.authorize_result(&Actor::Person, result).await?;
        let rt = self.runtime(&meta.target.connection_id)?;
        let source = self.trace(&rt, &meta, &[true]).await?.map_err(refused)?;
        Ok((rt, meta, source))
    }

    /// Keeps a new row for the table behind a result as a draft. Nothing runs.
    pub(crate) async fn draft_new_row(
        self: &Arc<Self>,
        result: &ResultId,
        values: &[NewValue],
    ) -> Result<Proposal, ServiceError> {
        let (rt, _, source) = self.traced_for_change(result).await?;
        if let Some(reason) = rows_stay(&rt, &source.table.name) {
            return Err(refused(reason));
        }
        if values.is_empty() {
            return Err(invalid("Give at least one column a value."));
        }
        let mut spelled: Vec<(String, String)> = Vec::with_capacity(values.len());
        for NewValue { column, value } in values {
            let known = source
                .new_row
                .iter()
                .find(|known| known.name == *column)
                .ok_or_else(|| invalid("The table has no such column any more."))?;
            if spelled.iter().any(|(name, _)| name == column) {
                return Err(invalid("A column can have only one value."));
            }
            let sql = self
                .spelled(
                    rt.seed.dialect,
                    known.column_type,
                    known.nullable,
                    &Cell::Null,
                    value.as_deref(),
                )
                .map_err(|what| invalid(format!("{}: {what}", plain_name(column))))?;
            spelled.push((column.clone(), sql));
        }
        let missing: Vec<String> = source
            .new_row
            .iter()
            .filter(|known| !known.nullable && !known.has_default)
            .filter(|known| spelled.iter().all(|(name, _)| *name != known.name))
            .map(|known| plain_name(&known.name))
            .collect();
        if !missing.is_empty() {
            let (needs, them) = if missing.len() == 1 {
                ("needs", "it")
            } else {
                ("need", "them")
            };
            return Err(invalid(format!(
                "{} {needs} a value. The table has no default for {them}.",
                missing.join(", ")
            )));
        }
        let sql = Writing {
            dialect: rt.seed.dialect,
            default_schema: &rt.default_schema(),
            source: &source,
        }
        .insert(&spelled);
        mirno_policy::read_change(rt.seed.dialect, &sql)?;
        let title = format!("Add a row to {}", plain_name(&source.table.name));
        self.keep_draft(&rt, title, "Written by hand.".to_owned(), sql)
            .await
    }

    /// Keeps the deletion of rows of a result as a draft. Nothing runs.
    pub(crate) async fn draft_deletion(
        self: &Arc<Self>,
        result: &ResultId,
        rows: &[u32],
    ) -> Result<Proposal, ServiceError> {
        let (rt, meta, source) = self.traced_for_change(result).await?;
        if let Some(reason) = rows_stay(&rt, &source.table.name) {
            return Err(refused(reason));
        }
        let rows: BTreeSet<u32> = rows.iter().copied().collect();
        if rows.is_empty() {
            return Err(invalid("Select the rows to delete."));
        }
        let most = self.changes.limits.rows_max;
        if rows.len() > most as usize {
            return Err(invalid(format!(
                "One change can have at most {most} rows. Select fewer."
            )));
        }
        let mut keys = Vec::with_capacity(rows.len());
        for &index in &rows {
            let key = self.key_of(rt.seed.dialect, &meta, &source, index)?;
            // A row that a join shows twice is one row.
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        let sql = Writing {
            dialect: rt.seed.dialect,
            default_schema: &rt.default_schema(),
            source: &source,
        }
        .delete(&keys);
        mirno_policy::read_change(rt.seed.dialect, &sql)?;
        let title = format!(
            "Delete {} from {}",
            count(keys.len(), "row", "rows"),
            plain_name(&source.table.name)
        );
        self.keep_draft(&rt, title, "Selected by hand in a result.".to_owned(), sql)
            .await
    }

    /// The key of one row of a result, as SQL.
    fn key_of(
        &self,
        dialect: Dialect,
        meta: &ResultMeta,
        source: &Source,
        index: u32,
    ) -> Result<Vec<String>, ServiceError> {
        let cells = self
            .results
            .row(&meta.result_id, index)
            .ok_or_else(rows_gone)?;
        let key = source.key.iter().map(|&at| spell::key(dialect, &cells[at]));
        key.collect::<Option<_>>().ok_or_else(|| {
            invalid(format!(
                "Row {} has a key that cannot be written for certain, so it cannot be changed here.",
                u64::from(index) + 1
            ))
        })
    }

    /// The text a person typed for a column, in place of `now`, as SQL.
    fn spelled(
        &self,
        dialect: Dialect,
        kind: ColumnType,
        nullable: bool,
        now: &Cell,
        text: Option<&str>,
    ) -> Result<String, &'static str> {
        match text {
            None if nullable => Ok("NULL".to_owned()),
            None => Err("This column does not take NULL."),
            Some(text) if text.len() > self.changes.limits.value_max_bytes => {
                Err("The value is too long to be reviewed in full.")
            }
            Some(text) => spell::value(dialect, kind, now, text),
        }
    }

    /// Keeps edited cells as a draft of one change. Nothing runs.
    pub(crate) async fn draft_edits(
        self: &Arc<Self>,
        result: &ResultId,
        edits: &[CellEdit],
    ) -> Result<Proposal, ServiceError> {
        let (rt, meta, source) = self.traced_for_change(result).await?;
        let rows = self.edited_rows(&rt, &meta, &source, edits)?;
        let sql = Writing {
            dialect: rt.seed.dialect,
            default_schema: &rt.default_schema(),
            source: &source,
        }
        .update(&rows);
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
            let key = self.key_of(dialect, meta, source, index)?;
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
                let kind = meta.columns[column].column_type;
                let sql = self
                    .spelled(dialect, kind, *nullable, &cells[column], text)
                    .map_err(wrong)?;
                spelled.push(Spelled { column, sql });
            }
            rows.push(EditedRow {
                key,
                values: spelled,
            });
        }
        Ok(rows)
    }
}
