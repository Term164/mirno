//! What an agent's statement spells, compared with what the connection's schema defines.
//!
//! The SQL check approves functions by name, but the server picks a function by the argument types
//! and the search path, which is `pg_catalog`, then the connection's schema. A function in that
//! schema is called whenever no built-in takes the arguments, and one that reads a table inside a
//! block it then undoes leaves no lock for the table check to find. Walking the parsed statement
//! for function calls misses every form the parser has a node of its own for (`ceil(x)`,
//! `SUBSTRING(x FROM 1)`) and calls written as `t.f`, which PostgreSQL reads as `f(t)`. So the
//! check works the other way round: the SQL check hands over every word the statement spells, and
//! the server is asked whether any of them is a function of the connection's schema that is not
//! part of an extension. If one is, the statement is refused. Special syntax that spells no
//! function name (`AT TIME ZONE`, `TRIM`) is read by the server's grammar as the function in
//! `pg_catalog`; a test on a server shows that.
//!
//! `x.f` is a column of `x`, and when `x` has none, the call `f(x)` for a table's row, a value
//! (`(1).pg_sleep`) or what a function in `FROM` returns. That reaches built-in functions as well.
//! The SQL check hands over the names after a dot that may be calls (approved functions that
//! cannot show more than their one value are left out). One is allowed only when no function of
//! that name can be called with a single argument, or a table the statement names has a column of
//! that name, so `u.name` and `o.date` keep working. A table that is not in the statement, such as
//! a subquery's columns, does not count; it is refused with that reason. The match is by name: a
//! statement can borrow a column name from any table of the database it spells, but then a table
//! must really have a column called, say, `pg_sleep`. System tables lend no names. `x.t` is also a
//! cast to the type `t`; the types that look something up in the catalog are refused by the SQL
//! check, and code behind a type is judged with the database.
//!
//! In the same question the server says whether the database has code that runs on a plain read
//! (see [`super::code_paths`]), so a function, an operator or a domain created after the session
//! opened is seen by the next statement.
//!
//! The question goes to the second connection, not to the transaction that runs the statement,
//! because the catalog locks it takes would show up in that transaction's lock list. A function
//! created between the question and the statement, by an account other than the agent's, is not
//! seen.

use super::code_paths;
use crate::{DriverError, StatementNames};
use mirno_contracts::ErrorCode;
use std::time::Duration;
use tokio_postgres::Client;

fn question() -> String {
    format!(
        "SELECT (SELECT p.proname::text \
                 FROM pg_catalog.pg_proc p JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace \
                 WHERE p.proname = ANY($1::text[]) AND n.nspname = $2::text AND n.nspname <> 'pg_catalog' \
                   AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_depend d \
                                   WHERE d.classid = 'pg_catalog.pg_proc'::pg_catalog.regclass \
                                     AND d.objid = p.oid AND d.deptype = 'e') \
                 ORDER BY 1 LIMIT 1), \
                {}, \
                (SELECT d.d FROM pg_catalog.unnest($3::text[]) AS d(d) \
                 WHERE EXISTS (SELECT 1 FROM pg_catalog.pg_proc p \
                               JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace \
                               WHERE p.proname = d.d AND n.nspname IN ('pg_catalog', $2::text) \
                                 AND p.prokind <> 'p' AND p.pronargs >= 1 \
                                 AND p.pronargs - p.pronargdefaults \
                                     - CASE WHEN p.provariadic <> 0 THEN 1 ELSE 0 END <= 1) \
                   AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_attribute a \
                                   JOIN pg_catalog.pg_class c ON c.oid = a.attrelid \
                                   JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
                                   WHERE a.attname = d.d AND a.attnum > 0 AND NOT a.attisdropped \
                                     AND n.nspname NOT IN ('pg_catalog', 'information_schema') \
                                     AND c.relname = ANY($1::text[])) \
                 ORDER BY 1 LIMIT 1)",
        code_paths::expression("$2::text")
    )
}

fn refused(message: String) -> DriverError {
    DriverError::new(ErrorCode::SqlFunctionNotApproved, message)
}

/// Asks the second connection. A server that does not answer is a lost session, as it is for the
/// statement itself.
async fn ask(
    client: &Client,
    schema: &str,
    names: &StatementNames,
    budget: Duration,
) -> Result<tokio_postgres::Row, DriverError> {
    let asked = tokio::time::timeout(
        budget.min(Duration::from_millis(crate::limits::CHECK_TIMEOUT_MS)),
        client.query_one(
            question().as_str(),
            &[&names.all, &schema, &names.after_dot],
        ),
    )
    .await;
    match asked {
        Ok(Ok(row)) => Ok(row),
        Err(_) => Err(
            DriverError::new(ErrorCode::TimedOut, "The server did not answer in time.")
                .session_lost(),
        ),
        Ok(Err(_)) => Err(unreadable()),
    }
}

/// Reads the three answers in the order the question gives them: a function of the schema that
/// shares a name with the statement, whether the database has code on a plain read, and a name
/// after a dot that may be a call.
fn judge(row: &tokio_postgres::Row) -> Result<(), DriverError> {
    let name: Option<String> = row.try_get(0).map_err(|_| unreadable())?;
    let code: Option<bool> = row.try_get(1).map_err(|_| unreadable())?;
    let dotted: Option<String> = row.try_get(2).map_err(|_| unreadable())?;
    if let Some(name) = name {
        return Err(refused(format!(
            "The name {} is also a function in the schema this connection uses, so Mirno cannot tell whether the statement calls it.",
            super::error::label(&name)
        )));
    }
    if let Some(name) = dotted {
        return Err(refused(format!(
            "The name {} after a dot may call a function of that name instead of reading a column, and no table in the statement has a column of that name.",
            super::error::label(&name)
        )));
    }
    if code.unwrap_or(true) {
        return Err(refused(code_paths::REASON.to_owned()));
    }
    Ok(())
}

/// Refuses the statement when the names are not known, when one of them is a function of the
/// connection's schema, or when the database has code that runs on a plain read. A question the
/// server does not answer is a refusal.
pub(super) async fn check(
    client: &Client,
    schema: &str,
    names: Option<&StatementNames>,
    budget: Duration,
) -> Result<(), DriverError> {
    let Some(names) = names else {
        return Err(refused(
            "Mirno does not know which names this statement uses, so it was not run.".to_owned(),
        ));
    };
    judge(&ask(client, schema, names, budget).await?)
}

fn unreadable() -> DriverError {
    DriverError::new(
        ErrorCode::DatabaseError,
        "Mirno could not check which names the statement uses, so it was not run.",
    )
}
