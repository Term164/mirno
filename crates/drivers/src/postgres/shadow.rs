//! Does a function name in an agent's statement mean the built-in function?
//!
//! The SQL check approves functions by name. The server picks a function by the argument types and
//! the search path, which is `pg_catalog`, then the connection's schema. A function of the same
//! name in that schema is chosen whenever no built-in takes the arguments, and one that reads a
//! table inside a block it then undoes leaves no lock for the table check to find. So before an
//! agent's statement runs, the server is asked whether any name in it also exists outside
//! `pg_catalog` where the search path finds it. Functions that belong to an extension are accepted:
//! installing one needs rights the agent's account does not have.
//!
//! The question goes to the second connection, not to the transaction that runs the statement,
//! because the catalog locks it takes would show up in that transaction's lock list.

use super::limits;
use crate::DriverError;
use mirno_contracts::ErrorCode;
use std::time::Duration;
use tokio_postgres::Client;

const SHADOWED: &str = "SELECT p.proname::text \
     FROM pg_catalog.pg_proc p JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace \
     WHERE p.proname = ANY($1::text[]) AND n.nspname = $2::text AND n.nspname <> 'pg_catalog' \
       AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_depend d \
                       WHERE d.classid = 'pg_catalog.pg_proc'::pg_catalog.regclass \
                         AND d.objid = p.oid AND d.deptype = 'e') \
     ORDER BY 1 LIMIT 1";

fn refused(message: String) -> DriverError {
    DriverError::new(ErrorCode::SqlFunctionNotApproved, message)
}

/// Refuses the statement when the names are not known or one of them could mean another function.
pub(super) async fn check(
    client: &Client,
    schema: &str,
    functions: Option<&[String]>,
) -> Result<(), DriverError> {
    let Some(names) = functions else {
        return Err(refused(
            "Mirno does not know which functions this statement calls, so it was not run."
                .to_owned(),
        ));
    };
    if names.is_empty() {
        return Ok(());
    }
    let asked = tokio::time::timeout(
        Duration::from_millis(limits::CHECK_TIMEOUT_MS),
        client.query_opt(SHADOWED, &[&names, &schema]),
    )
    .await;
    match asked {
        Ok(Ok(None)) => Ok(()),
        Ok(Ok(Some(row))) => {
            let name: String = row.try_get(0).map_err(|_| unreadable())?;
            Err(refused(format!(
                "The function {} also exists in the schema this connection uses, so Mirno cannot tell which one the statement would call.",
                super::error::label(&name)
            )))
        }
        _ => Err(unreadable()),
    }
}

fn unreadable() -> DriverError {
    DriverError::new(
        ErrorCode::DatabaseError,
        "Mirno could not check which functions the statement calls, so it was not run.",
    )
}
