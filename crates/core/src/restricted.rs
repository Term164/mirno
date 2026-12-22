//! Restricted columns. Agents and MCP clients never read them, and a doubt means a refusal.

use crate::{Service, runtime::ConnRuntime};
use mirno_contracts::{ErrorCode, NextAction, ServiceError, TableRef};
use std::sync::Arc;

fn refusal(message: String) -> ServiceError {
    ServiceError::new(ErrorCode::PermissionDenied, message).with_action(NextAction::EditSql)
}

impl Service {
    /// Maps each table the statement names to its real schema and spelling in the catalog.
    /// A relation that is missing or ambiguous is refused, after one catalog refresh.
    pub(crate) async fn resolve_tables(
        &self,
        rt: &Arc<ConnRuntime>,
        named: &[TableRef],
    ) -> Result<Vec<TableRef>, ServiceError> {
        let mut catalog = self.catalog(rt, false).await?;
        let mut refreshed = false;
        let mut out = Vec::with_capacity(named.len());
        for table in named {
            loop {
                let wanted_schema = if table.schema.is_empty() {
                    rt.default_schema()
                } else {
                    table.schema.clone()
                };
                let found: Vec<&mirno_contracts::CatalogTable> = catalog
                    .tables
                    .iter()
                    .filter(|t| {
                        rt.same_name(&t.name, &table.name)
                            && rt.same_name(&t.schema, &wanted_schema)
                    })
                    .collect();
                match found.as_slice() {
                    [one] => {
                        out.push(TableRef {
                            schema: one.schema.clone(),
                            name: one.name.clone(),
                        });
                        break;
                    }
                    [] if !refreshed => {
                        refreshed = true;
                        catalog = self.catalog(rt, true).await?;
                    }
                    [] => {
                        return Err(refusal(format!(
                            "This query reads {}, which is not in the table definitions Mirno has for {}. It was not run.",
                            table.name, rt.seed.name
                        )));
                    }
                    _ => {
                        return Err(refusal(format!(
                            "The name {} matches more than one table in {}, so Mirno cannot tell which one the query reads. Qualify it with its schema.",
                            table.name, rt.seed.name
                        )));
                    }
                }
            }
        }
        Ok(out)
    }

    /// Refuses before execution when a statement mentions a restricted column, selects every
    /// column of a table that has one, or reads a view whose contents cannot be traced.
    pub(crate) async fn check_restricted(
        &self,
        rt: &Arc<ConnRuntime>,
        tables: &[TableRef],
        columns: &[String],
    ) -> Result<(), ServiceError> {
        if rt.restricted.is_empty() {
            return Ok(());
        }
        let catalog = self.catalog(rt, false).await.map_err(|_| {
            refusal(
                "Mirno could not read the table definitions, so it cannot tell whether this query touches a restricted column. It was not run."
                    .to_owned(),
            )
        })?;
        let mentions = |name: &str| columns.iter().any(|c| c.eq_ignore_ascii_case(name));
        let wildcard = mentions("*");
        for table in tables {
            let name = table.name.to_lowercase();
            let mut restricted_here: Vec<&String> = rt
                .restricted
                .iter()
                .filter(|(t, _)| *t == name)
                .map(|(_, c)| c)
                .collect();
            restricted_here.sort();
            if Service::is_view(&catalog, &table.name) {
                let named = rt
                    .restricted
                    .iter()
                    .map(|(t, c)| format!("{t}.{c}"))
                    .min()
                    .unwrap_or_default();
                return Err(refusal(format!(
                    "This query reads {}, a view or virtual table. Mirno cannot tell whether it exposes a restricted column such as {named}, so it was not run. Query the underlying tables without the restricted columns instead.",
                    table.name
                )));
            }
            let Some(first) = restricted_here.first() else {
                continue;
            };
            if wildcard {
                return Err(refusal(format!(
                    "This query selects every column of {}, which includes the restricted column {}.{first}. Name the columns you need instead.",
                    table.name, table.name
                )));
            }
            if let Some(hit) = restricted_here.iter().find(|c| mentions(c)) {
                return Err(refusal(format!(
                    "This query mentions the restricted column {}.{hit}. Agents cannot read restricted columns. Remove it from the query.",
                    table.name
                )));
            }
        }
        Ok(())
    }
}
