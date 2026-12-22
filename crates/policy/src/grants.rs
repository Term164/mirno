//! Grant checks for agents and external clients.

use chrono::{DateTime, Utc};
use mirno_contracts::{
    Actor, ErrorCode, Grant, GrantAction, NextAction, ServiceError, TableRef, Target,
};

use crate::names::echo;

fn live(grant: &Grant, now: DateTime<Utc>) -> Liveness {
    if grant.revoked_at.is_some() {
        return Liveness::Revoked;
    }
    match DateTime::parse_from_rfc3339(&grant.expires_at) {
        Ok(expires) if expires.with_timezone(&Utc) > now => Liveness::Live,
        // An expiry that cannot be read counts as expired.
        _ => Liveness::Expired,
    }
}

#[derive(PartialEq, Eq)]
enum Liveness {
    Live,
    Expired,
    Revoked,
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Whether the grant's table can be what `wanted` names, given the connection's default schema.
fn names_match(granted: &TableRef, wanted: &TableRef, default_schema: Option<&str>) -> bool {
    if !same(&granted.name, &wanted.name) {
        return false;
    }
    if wanted.schema.is_empty() {
        return true;
    }
    let schema = if granted.schema.is_empty() {
        default_schema.unwrap_or_default()
    } else {
        granted.schema.as_str()
    };
    same(schema, &wanted.schema)
}

fn effective_schema<'a>(granted: &'a TableRef, default_schema: Option<&'a str>) -> String {
    if granted.schema.is_empty() {
        default_schema.unwrap_or_default().to_lowercase()
    } else {
        granted.schema.to_lowercase()
    }
}

/// An unqualified name matches only when it points at one table: the connection's default schema
/// breaks a tie, and otherwise every match must be in the same schema.
fn covers(grant: &Grant, wanted: &TableRef, default_schema: Option<&str>) -> bool {
    let matches: Vec<&TableRef> = grant
        .tables
        .iter()
        .filter(|granted| names_match(granted, wanted, default_schema))
        .collect();
    if !wanted.schema.is_empty() {
        return !matches.is_empty();
    }
    if let Some(default) = default_schema
        && matches
            .iter()
            .any(|g| effective_schema(g, default_schema) == default.to_lowercase())
    {
        return true;
    }
    let mut schemas: Vec<String> = matches
        .iter()
        .map(|g| effective_schema(g, default_schema))
        .collect();
    schemas.sort();
    schemas.dedup();
    schemas.len() == 1
}

fn denied_name(entry: &str) -> String {
    entry.rsplit('.').next().unwrap_or(entry).to_lowercase()
}

fn table_label(table: &TableRef) -> String {
    if table.schema.is_empty() {
        echo(&table.name)
    } else {
        format!("{}.{}", echo(&table.schema), echo(&table.name))
    }
}

/// Why a live grant does not allow this access, or `None` when it does.
fn shortfall(
    grant: &Grant,
    target: &Target,
    tables: &[TableRef],
    columns: &[String],
) -> Option<ServiceError> {
    if !grant.tables.is_empty() {
        for table in tables {
            if !covers(grant, table, target.schema.as_deref()) {
                return Some(
                    ServiceError::new(
                        ErrorCode::PermissionDenied,
                        format!("The grant does not cover the table {}.", table_label(table)),
                    )
                    .with_action(NextAction::RequestAccess),
                );
            }
        }
    }
    if !grant.denied_columns.is_empty() {
        let denied: Vec<String> = grant
            .denied_columns
            .iter()
            .map(|c| denied_name(c))
            .collect();
        for column in columns {
            if column == "*" {
                return Some(
                    ServiceError::new(
                        ErrorCode::PermissionDenied,
                        "SELECT * would read columns this grant denies. Name the columns you need instead.",
                    )
                    .with_action(NextAction::EditSql),
                );
            }
            if denied.contains(&column.to_lowercase()) {
                return Some(
                    ServiceError::new(
                        ErrorCode::PermissionDenied,
                        format!("The grant denies the column {}.", echo(column)),
                    )
                    .with_action(NextAction::EditSql),
                );
            }
        }
    }
    None
}

/// People reading in the desktop app need no grant. Every other actor needs a live grant that
/// names it exactly, for this project, connection, revision and action.
pub(crate) fn authorize(
    actor: &Actor,
    target: &Target,
    action: GrantAction,
    tables: &[TableRef],
    columns: &[String],
    grants: &[Grant],
    now: DateTime<Utc>,
) -> Result<(), ServiceError> {
    if matches!(actor, Actor::Person) {
        return Ok(());
    }
    let own: Vec<&Grant> = grants
        .iter()
        .filter(|g| {
            &g.actor == actor
                && g.project_id == target.project_id
                && g.connection_id == target.connection_id
        })
        .collect();
    let for_revision: Vec<&Grant> = own
        .iter()
        .copied()
        .filter(|g| g.revision == target.revision)
        .collect();
    let for_action: Vec<&Grant> = for_revision
        .iter()
        .copied()
        .filter(|g| g.actions.contains(&action))
        .collect();

    let required = |message: &str| {
        ServiceError::new(ErrorCode::GrantRequired, message).with_action(NextAction::RequestAccess)
    };
    if for_action.is_empty() {
        return Err(if !own.is_empty() && for_revision.is_empty() {
            required(
                "The grants for this connection were made for a different revision. Ask for access again.",
            )
        } else {
            required("There is no grant that allows this. Ask for access first.")
        });
    }
    let alive: Vec<&Grant> = for_action
        .iter()
        .copied()
        .filter(|g| live(g, now) == Liveness::Live)
        .collect();
    if alive.is_empty() {
        return Err(
            if for_action.iter().any(|g| live(g, now) == Liveness::Expired) {
                ServiceError::new(
                    ErrorCode::GrantExpired,
                    "The grant has expired. Ask for access again.",
                )
                .with_action(NextAction::RequestAccess)
            } else {
                required("The grant was revoked. Ask for access again.")
            },
        );
    }
    let mut first_failure = None;
    for grant in alive {
        match shortfall(grant, target, tables, columns) {
            None => return Ok(()),
            Some(error) => {
                first_failure.get_or_insert(error);
            }
        }
    }
    Err(first_failure
        .unwrap_or_else(|| required("There is no grant that allows this. Ask for access first.")))
}
