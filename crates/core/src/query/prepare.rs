//! Everything that must hold before a read may start.

use crate::{
    Service,
    access::Authorization,
    audit::{AllowedBy, Audit, AuditKind, Outcome},
    restricted::RestrictedColumns,
    runtime::ConnRuntime,
    service::WorkGuard,
    util::invalid,
};
use mirno_contracts::{
    Actor, CatalogTable, ErrorCode, GrantAction, NextAction, QueryParam, ServiceError, TableRef,
    Target,
};
use mirno_drivers::{DeniedColumn, ReadScope, StatementNames};
use std::{sync::Arc, time::Duration};

/// A read somebody asks for, before any check.
pub(crate) struct ReadRequest<'a> {
    pub actor: &'a Actor,
    pub rt: &'a Arc<ConnRuntime>,
    /// The revision the tab belongs to. The read is refused at any other one.
    pub pinned_revision: Option<u32>,
    pub sql: &'a str,
    pub params: &'a [QueryParam],
    pub request_id: &'a str,
    /// What a person is told when access has to be asked for.
    pub purpose: &'a str,
}

/// A statement that passed every check before execution.
pub(crate) struct Prepared {
    pub rt: Arc<ConnRuntime>,
    pub auth: Authorization,
    pub tables: Vec<TableRef>,
    /// Every name the SQL check read in the statement. The engine compares them with its own
    /// functions for an agent, since a name could mean a function other than the built-in one.
    pub names: StatementNames,
    pub target: Target,
    /// Which copy of the database the checks were made for.
    pub copies: u32,
    /// What the engine itself must enforce. Open for people.
    pub scope: ReadScope,
    /// The read is work the service waits for, from the first check until this is dropped.
    _work: WorkGuard,
}

impl Prepared {
    /// Whether the connection was replaced, removed or changed since the checks. A runtime that
    /// was replaced keeps its old revision, so being retired counts too.
    pub(crate) fn is_outdated(&self) -> bool {
        self.rt.is_retired() || self.rt.revision() != self.target.revision
    }
}

/// Every column the engine must not read: the connection's `restricted` (table, column) pairs and
/// what the grants deny, as `column` or `table.column`.
///
/// Each one is passed on, also when the definitions do not show it. An engine may leave out what
/// the account cannot read, and a view can still show it. Names match without regard to case, as
/// they do in the checks before this one: a match too many only refuses more.
pub(crate) fn denied_columns(
    default_schema: &str,
    known: &[CatalogTable],
    restricted: &RestrictedColumns,
    denied_by_grants: &[String],
) -> Vec<DeniedColumn> {
    let mut denied: Vec<DeniedColumn> = Vec::new();
    let mut deny = |table: Option<TableRef>, column: &str| {
        let entry = DeniedColumn {
            table,
            column: column.to_owned(),
        };
        if !denied.contains(&entry) {
            denied.push(entry);
        }
    };
    // A grant hides a column name in every table. The name is taken as it is, dots included.
    for column in denied_by_grants {
        deny(None, column);
    }
    for (table, column) in restricted.entries() {
        // A table named without a schema is meant in every schema that shows it, and in the
        // connection's own schema even when it is not shown there.
        deny(
            Some(TableRef {
                schema: default_schema.to_owned(),
                name: table.to_owned(),
            }),
            column,
        );
        for found in known
            .iter()
            .filter(|t| RestrictedColumns::same_name(&t.name, table))
        {
            deny(
                Some(TableRef {
                    schema: found.schema.clone(),
                    name: found.name.clone(),
                }),
                column,
            );
        }
    }
    denied
}

impl Service {
    /// Everything that must hold before a read may start. Refusals are audited.
    pub(crate) async fn prepare_read(
        self: &Arc<Self>,
        request: ReadRequest<'_>,
    ) -> Result<Prepared, ServiceError> {
        let work = self.begin_work()?;
        let rt = request.rt;
        let copies = rt.copies();
        match self.check_read(&request).await {
            Ok((auth, tables, names)) => Ok(Prepared {
                _work: work,
                target: rt.target(),
                copies,
                scope: if matches!(request.actor, Actor::Person) {
                    ReadScope::default()
                } else {
                    self.read_scope(rt, &auth)
                },
                rt: Arc::clone(rt),
                auth,
                tables,
                names,
            }),
            Err(error) => {
                self.record(Audit {
                    kind: AuditKind::Refused,
                    actor: request.actor,
                    rt: Some(rt),
                    request_id: request.request_id,
                    allowed_by: AllowedBy::Nothing,
                    elapsed: Duration::ZERO,
                    rows: None,
                    outcome: Outcome::Refused(error.code),
                })
                .await;
                Err(error)
            }
        }
    }

    async fn check_read(
        self: &Arc<Self>,
        request: &ReadRequest<'_>,
    ) -> Result<(Authorization, Vec<TableRef>, StatementNames), ServiceError> {
        let ReadRequest {
            actor, rt, params, ..
        } = *request;
        if rt.is_retired() {
            return Err(rt.retired_error());
        }
        if let Some(revision) = request.pinned_revision
            && revision != rt.revision()
        {
            return Err(ServiceError::new(
                    ErrorCode::TargetChanged,
                    format!(
                        "{} was reconfigured after this tab was opened. Copy the query to the current version of the connection to run it.",
                        rt.name()
                    ),
                )
                .with_action(NextAction::CopyToCurrentRevision));
        }
        let statement = mirno_policy::classify_read(rt.seed.dialect, request.sql)?;
        if params.len() > statement.parameters as usize {
            return Err(invalid(
                "More values were supplied than the statement has placeholders.",
            ));
        }
        if params.len() < statement.parameters as usize || params.iter().any(|p| p.value.is_none())
        {
            return Err(ServiceError::new(
                ErrorCode::MissingBinding,
                "Fill in a value for every placeholder before running.",
            )
            .with_action(NextAction::FillBindings));
        }
        let (auth, tables) = if matches!(actor, Actor::Person) {
            (Authorization::person(), statement.tables.clone())
        } else {
            self.authorize_statement(
                actor,
                rt,
                &statement,
                &[GrantAction::ReadMetadata, GrantAction::RunQuery],
                request.purpose,
            )
            .await?
        };
        let names = StatementNames {
            all: statement.names.all,
            after_dot: statement.names.after_dot,
        };
        Ok((auth, tables, names))
    }

    /// The scope the engine enforces for an agent or external client: the grant's tables, plus the
    /// connection's restricted columns and the grants' denied columns.
    fn read_scope(&self, rt: &ConnRuntime, auth: &Authorization) -> ReadScope {
        let catalog = rt.cached_catalog();
        let known = catalog
            .as_ref()
            .map(|c| c.tables.as_slice())
            .unwrap_or_default();
        ReadScope {
            tables: auth.tables.clone(),
            denied_columns: denied_columns(
                &rt.default_schema(),
                known,
                &rt.restricted,
                &auth.denied_columns,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirno_contracts::RelationKind;

    fn known(schema: &str, name: &str) -> CatalogTable {
        CatalogTable {
            has_restricted_columns: false,
            schema: schema.to_owned(),
            name: name.to_owned(),
            kind: RelationKind::Table,
            columns: vec![],
            indexes: vec![],
            foreign_keys: vec![],
            triggers: vec![],
            checks: Vec::new(),
            approximate_rows: None,
            comment: None,
        }
    }

    fn names(denied: &[DeniedColumn]) -> Vec<String> {
        denied
            .iter()
            .map(|d| match &d.table {
                Some(t) => format!("{}.{}.{}", t.schema, t.name, d.column),
                None => format!("*.{}", d.column),
            })
            .collect()
    }

    #[test]
    fn a_restricted_table_is_found_in_every_schema_whatever_its_case() {
        let tables = [
            known("core", "Accounts"),
            known("archive", "ACCOUNTS"),
            known("core", "events"),
        ];
        let restricted = RestrictedColumns::new(&[("accounts".to_owned(), "ssn".to_owned())]);
        assert_eq!(
            names(&denied_columns("core", &tables, &restricted, &[])),
            [
                "core.accounts.ssn",
                "core.Accounts.ssn",
                "archive.ACCOUNTS.ssn"
            ]
        );
    }

    #[test]
    fn nothing_is_left_out_when_no_table_is_known() {
        let restricted = RestrictedColumns::new(&[("accounts".to_owned(), "ssn".to_owned())]);
        let grants = ["salary".to_owned(), "a.b".to_owned()];
        assert_eq!(
            names(&denied_columns("core", &[], &restricted, &grants)),
            ["*.salary", "*.a.b", "core.accounts.ssn"]
        );
    }
}
