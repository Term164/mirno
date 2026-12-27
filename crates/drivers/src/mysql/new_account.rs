//! Makes an account for a connection, or takes it away.
//!
//! MySQL ends a statement about accounts with a commit of its own, so a failure in the middle leaves
//! what came before. The caller takes the account away then.

use super::{
    account, check_database,
    errors::{Phase, is_refused_right, map},
    open,
};
use crate::{
    AccountStatements, Credentials, DriverError, ServerEndpoint, ServerIdentity, limits,
    messages::account as say,
};
use mysql_async::{Conn, Error, prelude::Queryable};
use std::time::Duration;

/// `ER_NOT_VALID_PASSWORD`: a rule of the server's password component.
const PASSWORD_RULES: u16 = 1819;

fn told(error: &Error) -> DriverError {
    match error {
        Error::Server(failure) if failure.code == PASSWORD_RULES => say::password_rules(),
        Error::Server(_) if is_refused_right(error) => say::not_allowed(),
        Error::Server(failure) => say::failed(&failure.code.to_string()),
        other => map(other, Phase::Run),
    }
}

/// Runs the statements signed in on the database `expected` and no other.
pub(crate) async fn run(
    server: &ServerEndpoint,
    credentials: &Credentials,
    expected: &ServerIdentity,
    statements: &AccountStatements,
) -> Result<(), DriverError> {
    crate::net::check(server)?;
    check_database(&server.database)?;
    let (mut conn, _route) = open(server, credentials).await?;
    let done = run_on(&mut conn, server, expected, statements).await;
    let grace = Duration::from_millis(limits::SERVER_STOP_GRACE_MS);
    let _ = tokio::time::timeout(grace, conn.disconnect()).await;
    done
}

async fn run_on(
    conn: &mut Conn,
    server: &ServerEndpoint,
    expected: &ServerIdentity,
    statements: &AccountStatements,
) -> Result<(), DriverError> {
    let facts = account::inspect(conn, &server.database).await?;
    if facts.fingerprint() != expected.fingerprint {
        return Err(say::wrong_database());
    }
    for sql in &statements.sql {
        conn.query_drop(sql.expose()).await.map_err(|e| told(&e))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_repeats_nothing_the_server_said() {
        let error = |code: u16| {
            told(&Error::Server(mysql_async::ServerError {
                code,
                message: "near 'SENTINEL'".into(),
                state: "HY000".into(),
            }))
            .message
        };
        assert!(error(PASSWORD_RULES).contains("rules for passwords"));
        assert!(error(1227).contains("may not create"));
        assert!(error(1410).contains("may not create"));
        assert!(error(1064).ends_with("Code 1064."));
        for code in [PASSWORD_RULES, 1227, 1410, 1064] {
            assert!(!error(code).contains("SENTINEL"));
        }
    }
}
