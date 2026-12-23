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
    // A grant that starts in the future, or whose start cannot be read, is not in force.
    match DateTime::parse_from_rfc3339(&grant.created_at) {
        Ok(created) if created.with_timezone(&Utc) <= now => {}
        _ => return Liveness::NotYet,
    }
    match DateTime::parse_from_rfc3339(&grant.expires_at) {
        Ok(expires) if expires.with_timezone(&Utc) > now => Liveness::Live,
        // An expiry that cannot be read counts as expired.
        _ => Liveness::Expired,
    }
}

pub(crate) fn in_force(grant: &Grant, now: DateTime<Utc>) -> bool {
    live(grant, now) == Liveness::Live
}

#[derive(PartialEq, Eq)]
enum Liveness {
    Live,
    NotYet,
    Expired,
    Revoked,
}

/// The schema a name resolves to: an empty schema means the connection's default.
fn schema_of<'a>(table: &'a TableRef, default_schema: Option<&'a str>) -> &'a str {
    if table.schema.is_empty() {
        default_schema.unwrap_or_default()
    } else {
        &table.schema
    }
}

/// Table and schema names compare exactly. An unqualified name means the default schema, so with
/// no default schema it matches only grant entries that also have no schema.
fn covers(grant: &Grant, wanted: &TableRef, default_schema: Option<&str>) -> bool {
    let schema = schema_of(wanted, default_schema);
    grant
        .tables
        .iter()
        .any(|granted| granted.name == wanted.name && schema_of(granted, default_schema) == schema)
}

/// Every way a column can be named that a denied entry could mean: the entry itself and each
/// part of it after a dot. A denied `users.user.name` therefore also catches `user.name`
/// and `name`. Names compare without regard to case, which is the stricter direction.
fn denied_names(entry: &str) -> Vec<String> {
    let lower = entry.to_lowercase();
    let mut names = vec![lower.clone()];
    let mut rest = lower.as_str();
    while let Some((_, after)) = rest.split_once('.') {
        names.push(after.to_owned());
        rest = after;
    }
    names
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
                let hint = if table.schema.is_empty() && target.schema.is_none() {
                    " Write the table with its schema, such as schema.table."
                } else {
                    ""
                };
                return Some(
                    ServiceError::new(
                        ErrorCode::PermissionDenied,
                        format!(
                            "The grant does not cover the table {}.{hint}",
                            table_label(table)
                        ),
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
            .flat_map(|c| denied_names(c))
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
            if for_action.iter().any(|g| live(g, now) == Liveness::NotYet) {
                required("The grant is not in force yet. Ask for access again.")
            } else if for_action.iter().any(|g| live(g, now) == Liveness::Expired) {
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
