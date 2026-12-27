//! Walking from one row to the rows it is connected to. The window names a row of a result and a
//! foreign key. Which values that means comes from the rows the service kept, and each step is a
//! read of the person like any other.

use super::origin::{Origin, points_at, primary_key};
use crate::{
    Service,
    engine::EngineRules,
    query::{Launch, ReadRequest, StopWhenDropped, rows_gone},
    runtime::ConnRuntime,
    spell,
    util::{invalid, plain_name},
};
use mirno_contracts::{
    Actor, CatalogTable, Cell, Dialect, ErrorCode, FoundRows, LinkSide, ResultId, RowLink,
    ServiceError, TableRef, defaults::QueryBudget,
};
use mirno_policy::quoted_name;
use std::sync::Arc;

/// Rows of one table, by the values that some of its columns have.
struct Wanted {
    table: CatalogTable,
    /// Names of columns and the value of each, as SQL.
    values: Vec<(String, String)>,
    /// There can be more than one, so they need an order.
    several: bool,
}

fn refused(message: impl Into<String>) -> ServiceError {
    ServiceError::new(ErrorCode::CapabilityDisabled, message)
}

fn no_such_link() -> ServiceError {
    ServiceError::new(
        ErrorCode::NotFound,
        "The database has no such foreign key any more. Refresh the schema in the Explorer.",
    )
}

/// One row of a result, with the table it is from.
struct Row<'a> {
    dialect: Dialect,
    origin: &'a Origin,
    cells: &'a [Cell],
}

impl Row<'_> {
    /// The value of one column as SQL that names it for certain.
    fn value(&self, at: usize) -> Result<String, ServiceError> {
        let column = &self.origin.table.columns[at];
        let name = plain_name(&column.name);
        if column.restricted {
            return Err(refused(format!(
                "{name} is a restricted column, so Mirno does not look for its value."
            )));
        }
        let cell = self
            .origin
            .shown_at(at)
            .and_then(|shown| self.cells.get(shown))
            .ok_or_else(|| invalid(format!("The row was read without {name}.")))?;
        if *cell == Cell::Null {
            return Err(invalid(format!("This row has no value in {name}.")));
        }
        spell::key(self.dialect, cell).ok_or_else(|| {
            refused(format!(
                "The value in {name} cannot be written for certain, so Mirno does not look for it."
            ))
        })
    }

    /// The row itself, by its key.
    fn itself(&self) -> Result<Wanted, ServiceError> {
        let table = &self.origin.table;
        let values = primary_key(table)
            .into_iter()
            .map(|at| Ok((table.columns[at].name.clone(), self.value(at)?)));
        Ok(Wanted {
            values: values.collect::<Result<_, ServiceError>>()?,
            table: table.clone(),
            several: false,
        })
    }

    /// The rows at the other end of a foreign key.
    fn linked(
        &self,
        rt: &ConnRuntime,
        tables: &[CatalogTable],
        link: &RowLink,
    ) -> Result<Wanted, ServiceError> {
        let own = self.origin.table.reference();
        let (here, there) = match link.side {
            LinkSide::BelongsTo => (&link.table, &link.points_at),
            LinkSide::PointsHere => (&link.points_at, &link.table),
        };
        let find = |named: &TableRef| tables.iter().find(|table| table.reference() == *named);
        let (Some(holder), Some(other)) = (find(&link.table), find(there)) else {
            return Err(no_such_link());
        };
        let key = holder
            .foreign_keys
            .iter()
            .find(|key| key.columns == link.columns && points_at(rt, holder, key, &link.points_at))
            .filter(|key| *here == own && key.columns.len() == key.referenced_columns.len())
            .ok_or_else(no_such_link)?;
        let (from, to) = match link.side {
            LinkSide::BelongsTo => (&key.columns, &key.referenced_columns),
            LinkSide::PointsHere => (&key.referenced_columns, &key.columns),
        };
        let values = from.iter().zip(to).map(|(from, to)| {
            let mut columns = self.origin.table.columns.iter();
            let at = columns
                .position(|column| rt.same_name(&column.name, from))
                .ok_or_else(no_such_link)?;
            Ok((to.clone(), self.value(at)?))
        });
        Ok(Wanted {
            values: values.collect::<Result<_, ServiceError>>()?,
            table: other.clone(),
            several: link.side == LinkSide::PointsHere,
        })
    }
}

impl Wanted {
    /// The statement that gives all of them, for a person to read too.
    fn statement(&self, dialect: Dialect, default_schema: &str) -> String {
        let name = |text: &str| quoted_name(dialect, text);
        let listed = |names: Vec<&str>| names.into_iter().map(name).collect::<Vec<_>>().join(", ");
        let Self { table, values, .. } = self;
        let open: Vec<&str> = table
            .columns
            .iter()
            .filter(|column| !column.restricted)
            .map(|column| column.name.as_str())
            .collect();
        let every = !table.has_restricted_columns || open.is_empty();
        let columns = if every || EngineRules::of(dialect).masks_restricted_columns {
            "*".to_owned()
        } else {
            listed(open)
        };
        let values: Vec<(String, &String)> = values
            .iter()
            .map(|(column, value)| (name(column), value))
            .collect();
        let condition = spell::is_row(values.iter().map(|(column, value)| (column, *value)));
        let key: Vec<&str> = primary_key(table)
            .into_iter()
            .map(|at| table.columns[at].name.as_str())
            .collect();
        let order = if self.several && !key.is_empty() {
            format!("\nORDER BY {}", listed(key))
        } else {
            String::new()
        };
        let from = spell::table_name(dialect, default_schema, &table.reference());
        format!("SELECT {columns}\nFROM {from}\nWHERE {condition}{order}")
    }
}

impl Service {
    /// Reads one row of a result as a whole, or the first rows at the other end of a foreign key.
    pub(crate) async fn follow_row(
        self: &Arc<Self>,
        request_id: &str,
        result: &ResultId,
        row: u32,
        link: Option<&RowLink>,
    ) -> Result<FoundRows, ServiceError> {
        let meta = self.authorize_result(&Actor::Person, result).await?;
        let rt = self.runtime(&meta.target.connection_id)?;
        let origin = self
            .origin_of(&rt, &meta, &[false, true])
            .await?
            .ok()
            .filter(|origin| origin.key().is_ok())
            .ok_or_else(|| refused("Mirno cannot tell which row of a table this is."))?;
        let cells = self
            .results
            .row(&meta.result_id, row)
            .ok_or_else(rows_gone)?;
        let from = Row {
            dialect: rt.seed.dialect,
            origin: &origin,
            cells: &cells,
        };
        let wanted = match link {
            None => from.itself()?,
            Some(link) => {
                let catalog = self.catalog(&rt, false).await?;
                from.linked(&rt, &catalog.tables, link)?
            }
        };
        let sql = wanted.statement(rt.seed.dialect, &rt.default_schema());
        let QueryBudget { max_rows, .. } = self.limits.follow;
        // One more than is shown says whether there are others.
        let read = format!("{sql}\nLIMIT {}", max_rows + 1);
        let prepared = self
            .prepare_read(ReadRequest {
                actor: &Actor::Person,
                rt: &rt,
                pinned_revision: Some(meta.target.revision),
                sql: &read,
                params: &[],
                request_id,
                purpose: "follow a row",
            })
            .await?;
        let handle = self.launch(Launch {
            actor: Actor::Person,
            request_id: request_id.to_owned(),
            prepared,
            sql: read,
            params: Vec::new(),
            artifact: None,
            thread: None,
            budget: QueryBudget {
                max_rows: max_rows + 1,
                ..self.limits.follow
            },
        });
        let _given_up = StopWhenDropped::new(self, handle.query_id.clone());
        let summary = handle.finished().await?;
        let pages = self
            .results
            .pages(&summary.result_id)
            .ok_or_else(rows_gone)?;
        let most = max_rows as usize;
        Ok(FoundRows {
            more: summary.rows > max_rows || summary.truncated.is_some(),
            rows: pages
                .iter()
                .flat_map(|page| page.rows.iter().cloned())
                .take(most)
                .collect(),
            result_id: summary.result_id,
            table: wanted.table.reference(),
            columns: summary.columns,
            sql,
        })
    }
}
