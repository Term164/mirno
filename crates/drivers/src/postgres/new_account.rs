//! Makes an account for a connection, or takes it away, in one transaction.

use super::{
    error::{self, Cause},
    session::{SignedIn, sign_in},
};
use crate::{
    AccountGoal, AccountStatements, Credentials, DriverError, ServerEndpoint, ServerIdentity,
    messages::account as say,
};
use mirno_contracts::ErrorCode;
use tokio_postgres::{Client, Error, error::SqlState};

/// Whether this account may create roles here. A standby cannot be written.
const MAY_CREATE: &str = "SELECT (r.rolsuper OR r.rolcreaterole) AND NOT pg_catalog.pg_is_in_recovery() \
     FROM pg_catalog.pg_roles r WHERE r.rolname = current_user";

const EXISTS: &str = "SELECT EXISTS (SELECT 1 FROM pg_catalog.pg_roles WHERE rolname = $1::text)";

/// Whether the new role reaches the schema and can read something of each table.
const READS: &str = "SELECT pg_catalog.has_database_privilege(r.oid, pg_catalog.current_database(), 'CONNECT') \
       AND pg_catalog.has_schema_privilege(r.oid, n.oid, 'USAGE') \
       AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_class c \
         WHERE c.relnamespace = n.oid AND c.relname = ANY ($3::text[]) \
           AND NOT pg_catalog.has_any_column_privilege(r.oid, c.oid, 'SELECT')) \
     FROM pg_catalog.pg_roles r, pg_catalog.pg_namespace n \
     WHERE r.rolname = $1::text AND n.nspname = $2::text";

pub(super) async fn may_create(client: &Client) -> bool {
    client
        .query_one(MAY_CREATE, &[])
        .await
        .and_then(|row| row.try_get(0))
        .unwrap_or(false)
}

fn told(failure: &Error) -> DriverError {
    let Some(db) = failure.as_db_error() else {
        return error::query_error(failure, Cause::NONE);
    };
    if *db.code() == SqlState::INSUFFICIENT_PRIVILEGE {
        say::not_allowed()
    } else {
        say::failed(db.code().code())
    }
}

/// Runs the statements signed in on the database `expected` and no other. After an error the
/// transaction ends with the connection, and nothing has happened.
pub(crate) async fn run(
    server: &ServerEndpoint,
    credentials: &Credentials,
    expected: &ServerIdentity,
    statements: &AccountStatements,
) -> Result<(), DriverError> {
    let SignedIn {
        link,
        identity,
        schema,
        ..
    } = sign_in(server, credentials).await?;
    if identity.fingerprint != expected.fingerprint {
        return Err(say::wrong_database());
    }
    let client = &link.client;
    client
        .batch_execute("BEGIN ISOLATION LEVEL READ COMMITTED READ WRITE")
        .await
        .map_err(|e| told(&e))?;
    let ask = async |sql: &str, params: &[&(dyn tokio_postgres::types::ToSql + Sync)]| {
        client
            .query_opt(sql, params)
            .await
            .and_then(|row| row.map_or(Ok(false), |row| row.try_get::<_, bool>(0)))
            .map_err(|e| told(&e))
    };
    let account = &statements.account;
    if statements.goal == AccountGoal::Gone && !ask(EXISTS, &[account]).await? {
        return Ok(());
    }
    for sql in &statements.sql {
        client
            .batch_execute(sql.expose())
            .await
            .map_err(|e| told(&e))?;
    }
    if let AccountGoal::Reads(tables) = &statements.goal
        && !ask(READS, &[account, &schema, tables]).await?
    {
        return Err(say::not_allowed());
    }
    client.batch_execute("COMMIT").await.map_err(|e| {
        let error = told(&e);
        if error.session_lost {
            DriverError::new(
                ErrorCode::OutcomeUnknown,
                "The connection was lost while the account was created.",
            )
        } else {
            error
        }
    })
}
