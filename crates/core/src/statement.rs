//! What an agent or external client may do with a statement: the tables it reads, the restricted
//! columns it mentions, and the grants that cover it. A doubt means a refusal.

use crate::{
    Service,
    access::{Authorization, Coverage, Wanted},
    runtime::{ConnRuntime, Lookup},
    util::is_unsafe_char,
};
use mirno_contracts::{Actor, ErrorCode, GrantAction, NextAction, ServiceError, TableRef};
use mirno_policy::ReadStatement;
use std::sync::Arc;

/// The names in a refusal come from the statement, so they must not be able to change how it reads.
fn refusal(message: String) -> ServiceError {
    let message: String = message.chars().filter(|c| !is_unsafe_char(*c)).collect();
    ServiceError::new(ErrorCode::PermissionDenied, message).with_action(NextAction::EditSql)
}

/// What a statement reads, as far as the catalog and the restricted columns show.
pub(crate) struct Reading {
    looked: Vec<Lookup>,
    /// The tables named, or the names that were asked for when a table does not exist.
    scope: Vec<TableRef>,
    restricted: Result<(), ServiceError>,
}

impl Reading {
    /// Every table exists once, and there is at least one. Anything else cannot be traced.
    fn is_traced(&self) -> bool {
        !self.scope.is_empty() && self.looked.iter().all(|l| matches!(l, Lookup::Found(_)))
    }

    /// The tables the statement reads, or the refusal that says what is wrong with it.
    fn into_tables(self, rt: &ConnRuntime) -> Result<Vec<TableRef>, ServiceError> {
        for entry in &self.looked {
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
        self.restricted?;
        Ok(self.scope)
    }
}

impl Service {
    /// What a statement reads and whether the actor's grants already cover it. This is the one
    /// answer to "may this actor have this statement". It asks nobody and says nothing specific
    /// about a table that is missing or hidden.
    pub(crate) async fn statement_access(
        self: &Arc<Self>,
        actor: &Actor,
        rt: &Arc<ConnRuntime>,
        statement: &ReadStatement,
        base: &[GrantAction],
    ) -> Result<(Reading, Coverage), ServiceError> {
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
        // The requested names stand in for tables that do not exist, so a hidden table and a
        // missing one look alike.
        let coverage = self
            .coverage(Wanted {
                actor,
                rt,
                actions: base,
                tables: &scope,
                columns: &statement.columns,
            })
            .await?;
        Ok((
            Reading {
                looked,
                scope,
                restricted,
            },
            coverage,
        ))
    }

    /// Authorizes a statement for an agent or external client. A missing grant is asked of a
    /// person once, and only after that does the actor hear anything specific about its tables or
    /// restricted columns.
    pub(crate) async fn authorize_statement(
        self: &Arc<Self>,
        actor: &Actor,
        rt: &Arc<ConnRuntime>,
        statement: &ReadStatement,
        base: &[GrantAction],
        purpose: &str,
    ) -> Result<(Authorization, Vec<TableRef>), ServiceError> {
        let (reading, coverage) = self.statement_access(actor, rt, statement, base).await?;
        let auth = match coverage {
            Coverage::Covered(auth) => auth,
            Coverage::Missing => {
                let wanted = Wanted {
                    actor,
                    rt,
                    actions: base,
                    tables: &reading.scope,
                    columns: &statement.columns,
                };
                self.ask_until_covered(wanted, purpose).await?
            }
        };
        Ok((auth, reading.into_tables(rt)?))
    }

    /// Whether a provider that leaves the device may be told about what `sql` reads: the column
    /// names with `ReadMetadata`, and the statement itself, which can hold values, only with what
    /// it takes to have its rows. Its grants must already cover every table and column the
    /// statement reads. Anything Mirno cannot trace is withheld, and nobody is asked: attaching a
    /// tab never widens a grant.
    pub(crate) async fn may_be_told(
        self: &Arc<Self>,
        actor: &Actor,
        rt: &Arc<ConnRuntime>,
        sql: &str,
        actions: &[GrantAction],
    ) -> Result<bool, ServiceError> {
        let Ok(statement) = mirno_policy::classify_read(rt.seed.dialect, sql) else {
            return Ok(false);
        };
        let (reading, coverage) = match self.statement_access(actor, rt, &statement, actions).await
        {
            Ok(access) => access,
            Err(error) if error.code == ErrorCode::PermissionDenied => return Ok(false),
            Err(error) => return Err(error),
        };
        Ok(reading.is_traced()
            && reading.restricted.is_ok()
            && matches!(coverage, Coverage::Covered(_)))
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
        let wildcard = columns.iter().any(|c| c == "*");
        for table in tables {
            if Service::is_view(&catalog, &table.name) {
                return Err(refusal(format!(
                    "This query reads {}, a view or virtual table. Mirno cannot tell whether it exposes a restricted column, so it was not run. Query the underlying tables instead.",
                    table.name
                )));
            }
            let Some(first) = rt.restricted.columns_of(&table.name).first().copied() else {
                continue;
            };
            if wildcard {
                return Err(refusal(format!(
                    "This query selects every column of {}, which includes the restricted column {}.{first}. Name the columns you need instead.",
                    table.name, table.name
                )));
            }
            if let Some(hit) = rt.restricted.mentioned(&table.name, columns) {
                return Err(refusal(format!(
                    "This query mentions the restricted column {}.{hit}. Agents cannot read restricted columns. Remove it from the query.",
                    table.name
                )));
            }
        }
        Ok(())
    }
}
