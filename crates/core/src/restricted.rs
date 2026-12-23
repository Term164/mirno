//! Restricted columns. Agents and MCP clients never read them, and a doubt means a refusal.

use crate::{
    Service,
    access::{Authorization, Wanted},
    runtime::ConnRuntime,
    util::{is_unsafe_char, same_ignoring_case},
};
use mirno_contracts::{Actor, ErrorCode, GrantAction, NextAction, ServiceError, TableRef};
use mirno_policy::ReadStatement;
use std::sync::Arc;

/// The names in a refusal come from the statement, so they must not be able to change how it reads.
fn refusal(message: String) -> ServiceError {
    let message: String = message.chars().filter(|c| !is_unsafe_char(*c)).collect();
    ServiceError::new(ErrorCode::PermissionDenied, message).with_action(NextAction::EditSql)
}

/// What the catalog says about one table a statement names.
pub(crate) enum Lookup {
    Found(TableRef),
    Missing(TableRef),
    Ambiguous(TableRef),
}

impl Service {
    /// Looks each named table up in the catalog, after one refresh when it is not found. It
    /// says nothing about why a lookup failed: callers decide what the actor may be told.
    pub(crate) async fn lookup_tables(
        self: &Arc<Self>,
        rt: &Arc<ConnRuntime>,
        named: &[TableRef],
    ) -> Result<Vec<Lookup>, ServiceError> {
        let mut catalog = self.catalog(rt, false).await?;
        let mut refreshed = false;
        let mut out = Vec::with_capacity(named.len());
        for table in named {
            let wanted_schema = if table.schema.is_empty() {
                rt.default_schema()
            } else {
                table.schema.clone()
            };
            let requested = TableRef {
                schema: wanted_schema.clone(),
                name: table.name.clone(),
            };
            loop {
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
                        out.push(Lookup::Found(TableRef {
                            schema: one.schema.clone(),
                            name: one.name.clone(),
                        }));
                        break;
                    }
                    [] if !refreshed => {
                        refreshed = true;
                        catalog = self.catalog(rt, true).await?;
                    }
                    [] => {
                        out.push(Lookup::Missing(requested));
                        break;
                    }
                    _ => {
                        out.push(Lookup::Ambiguous(requested));
                        break;
                    }
                }
            }
        }
        Ok(out)
    }

    /// Authorizes a statement for an agent or external client, in this order: look the names up
    /// silently, authorize the real tables (or the requested names when they do not exist, so a
    /// hidden table and a missing one look alike), and only then say anything specific about
    /// tables or restricted columns.
    pub(crate) async fn authorize_statement(
        self: &Arc<Self>,
        actor: &Actor,
        rt: &Arc<ConnRuntime>,
        statement: &ReadStatement,
        base: &[GrantAction],
        purpose: &str,
    ) -> Result<(Authorization, Vec<TableRef>), ServiceError> {
        let looked = self.lookup_tables(rt, &statement.tables).await?;
        let scope: Vec<TableRef> = looked
            .iter()
            .map(|l| match l {
                Lookup::Found(t) | Lookup::Missing(t) | Lookup::Ambiguous(t) => t.clone(),
            })
            .collect();
        let restricted = if looked.iter().all(|l| matches!(l, Lookup::Found(_))) {
            self.check_restricted(rt, &scope, &statement.columns).await
        } else {
            Ok(())
        };
        let auth = self
            .authorize_actor(
                Wanted {
                    actor,
                    rt,
                    actions: base,
                    tables: &scope,
                    columns: &statement.columns,
                },
                purpose,
            )
            .await?;
        for entry in &looked {
            match entry {
                Lookup::Found(_) => {}
                Lookup::Missing(table) => {
                    return Err(refusal(format!(
                        "This query reads {}, which is not in the table definitions Mirno has for {}. It was not run.",
                        table.name,
                        rt.name()
                    )));
                }
                Lookup::Ambiguous(table) => {
                    return Err(refusal(format!(
                        "The name {} matches more than one table in {}, so Mirno cannot tell which one the query reads. Qualify it with its schema.",
                        table.name,
                        rt.name()
                    )));
                }
            }
        }
        restricted?;
        Ok((auth, scope))
    }

    /// Refuses before execution when a statement mentions a restricted column, selects every
    /// column of a table that has one, or reads a view whose contents cannot be traced.
    pub(crate) async fn check_restricted(
        self: &Arc<Self>,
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
        let mentions = |name: &str| columns.iter().any(|c| same_ignoring_case(c, name));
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
                return Err(refusal(format!(
                    "This query reads {}, a view or virtual table. Mirno cannot tell whether it exposes a restricted column, so it was not run. Query the underlying tables instead.",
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
