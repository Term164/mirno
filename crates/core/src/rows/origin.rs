//! The table behind a result: where each column of the result stands in it, and its key.

use crate::{Service, results::ResultMeta, runtime::ConnRuntime, util::plain_name};
use mirno_contracts::{
    Actor, CatalogForeignKey, CatalogTable, RelationKind, ResultColumn, ResultId, ServiceError,
    TableRef,
};
use mirno_policy::{RowOrigin, ShownColumn};
use std::sync::Arc;

/// Each row of a result is one row of this table.
pub(crate) struct Origin {
    pub table: CatalogTable,
    /// For each column of the result its place in the table, when it shows a column of it.
    pub places: Vec<Option<usize>>,
}

/// Why the rows of a table cannot be told apart in a result.
pub(crate) enum KeyMissing {
    /// The table has no primary key.
    None,
    Restricted,
    /// The result leaves these columns out.
    NotShown(Vec<String>),
}

impl Origin {
    /// Where the result shows a column of the table.
    pub(crate) fn shown_at(&self, at: usize) -> Option<usize> {
        self.places.iter().position(|place| *place == Some(at))
    }

    /// Where the result shows the columns of the primary key, in the order of the key.
    pub(crate) fn key(&self) -> Result<Vec<usize>, KeyMissing> {
        let key = primary_key(&self.table);
        if key.is_empty() {
            return Err(KeyMissing::None);
        }
        if key.iter().any(|&at| self.table.columns[at].restricted) {
            return Err(KeyMissing::Restricted);
        }
        let missing: Vec<String> = key
            .iter()
            .filter(|&&at| self.shown_at(at).is_none())
            .map(|&at| self.table.columns[at].name.clone())
            .collect();
        if missing.is_empty() {
            Ok(key.iter().filter_map(|&at| self.shown_at(at)).collect())
        } else {
            Err(KeyMissing::NotShown(missing))
        }
    }
}

/// The places of the columns of the primary key, in its order.
pub(super) fn primary_key(table: &CatalogTable) -> Vec<usize> {
    let mut key: Vec<(u32, usize)> = table
        .columns
        .iter()
        .enumerate()
        .filter_map(|(at, column)| Some((column.primary_key_position?, at)))
        .collect();
    key.sort_unstable();
    key.into_iter().map(|(_, at)| at).collect()
}

/// Whether a foreign key of `from` refers to this table. Definitions name a table in another schema
/// as `schema.table`.
pub(crate) fn points_at(
    rt: &ConnRuntime,
    from: &CatalogTable,
    key: &CatalogForeignKey,
    to: &TableRef,
) -> bool {
    if rt.same_name(&to.schema, &from.schema) {
        rt.same_name(&to.name, &key.referenced_table)
    } else {
        rt.same_name(&format!("{}.{}", to.schema, to.name), &key.referenced_table)
    }
}

/// Matches the columns of the result with those of the table. `None` when the definition that is
/// known does not fit the result, so that nothing about it is certain.
fn places(
    origin: &RowOrigin,
    table: &CatalogTable,
    shown: &[ResultColumn],
    same_name: impl Fn(&str, &str) -> bool,
) -> Option<Vec<Option<usize>>> {
    let mut ats: Vec<Option<usize>> = Vec::with_capacity(shown.len());
    for column in &origin.columns {
        match column {
            ShownColumn::Computed => ats.push(None),
            ShownColumn::Named(name) => ats.push(
                table
                    .columns
                    .iter()
                    .position(|column| same_name(&column.name, name)),
            ),
            ShownColumn::Every => {
                for (at, column) in table.columns.iter().enumerate() {
                    // The result says itself which columns it holds. They have to be these.
                    if shown.get(ats.len())?.name != column.name {
                        return None;
                    }
                    ats.push(Some(at));
                }
            }
        }
    }
    (ats.len() == shown.len()).then_some(ats)
}

impl Service {
    /// Finds the table behind a result, or says why there is none. `looks` says for each look at
    /// the definitions whether they are read from the database again.
    pub(crate) async fn origin_of(
        self: &Arc<Self>,
        rt: &Arc<ConnRuntime>,
        meta: &ResultMeta,
        looks: &[bool],
    ) -> Result<Result<Origin, String>, ServiceError> {
        if rt.revision() != meta.target.revision {
            return Ok(Err(format!(
                "{} was reconfigured after these rows were read.",
                rt.name()
            )));
        }
        let origin = match mirno_policy::row_origin(rt.seed.dialect, &meta.sql) {
            Ok(origin) => origin,
            Err(reason) => return Ok(Err(reason.to_owned())),
        };
        let name = plain_name(&origin.table.name);
        let schema = if origin.table.schema.is_empty() {
            rt.default_schema()
        } else {
            origin.table.schema.clone()
        };
        let mut reason = format!("Mirno does not find a table {name} in this database.");
        for &refresh in looks {
            let catalog = self.catalog(rt, refresh).await?;
            let mut found = catalog.tables.into_iter().filter(|table| {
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
            if let Some(places) = places(&origin, &table, &meta.columns, same_name) {
                return Ok(Ok(Origin { table, places }));
            }
            reason = format!(
                "The columns of these rows do not match the table {name}, so Mirno cannot tell what an edit would change."
            );
        }
        Ok(Err(reason))
    }

    /// The table whose rows a result shows, when each of them can be found again.
    pub(crate) async fn rows_of(
        self: &Arc<Self>,
        result: &ResultId,
    ) -> Result<Option<TableRef>, ServiceError> {
        let meta = self.authorize_result(&Actor::Person, result).await?;
        let rt = self.runtime(&meta.target.connection_id)?;
        let origin = self.origin_of(&rt, &meta, &[false]).await?;
        Ok(origin
            .ok()
            .filter(|origin| origin.key().is_ok())
            .map(|origin| origin.table.reference()))
    }
}
