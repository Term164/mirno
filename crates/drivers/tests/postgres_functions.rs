//! The policy approves functions by name. The server picks one by argument types and the search
//! path, so an agent session also asks the server whether a name could mean something else.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod pg_support;

use mirno_contracts::{Cell, ErrorCode, TableRef};
use mirno_drivers::{DriverError, ReadScope, Session, SessionRole};
use pg_support::*;
use std::time::Duration;

/// `app.lower(integer)` reads another table inside a block that it then undoes. The statement
/// never holds a lock on that table when it ends, and `lower` is on the approved list.
const SETUP: &str = r"
CREATE SCHEMA app;
CREATE EXTENSION citext WITH SCHEMA app;
CREATE TABLE app.allowed (id integer, v text);
CREATE TABLE app.secret (id integer, s text);
INSERT INTO app.allowed VALUES (1, 'visible');
INSERT INTO app.secret VALUES (1, 'hidden');
CREATE FUNCTION app.lower(integer) RETURNS text LANGUAGE plpgsql AS $$
DECLARE r text;
BEGIN
  BEGIN
    SELECT s INTO r FROM app.secret LIMIT 1;
    RAISE EXCEPTION 'undo';
  EXCEPTION WHEN OTHERS THEN NULL;
  END;
  RETURN r;
END $$;
CREATE TABLE app.names (c app.citext);
INSERT INTO app.names VALUES ('Ann');
GRANT USAGE ON SCHEMA app TO {reader};
GRANT SELECT ON app.allowed, app.secret, app.names TO {reader};
";

fn allowed_only() -> ReadScope {
    ReadScope {
        tables: Some(vec![
            TableRef {
                schema: "app".to_owned(),
                name: "allowed".to_owned(),
            },
            TableRef {
                schema: "app".to_owned(),
                name: "names".to_owned(),
            },
        ]),
        denied_columns: vec![],
    }
}

fn agent_query(sql: &str, functions: Option<&[&str]>) -> mirno_drivers::ReadQuery {
    let mut query = read_query(sql);
    query.scope = allowed_only();
    query.functions = functions.map(|names| names.iter().map(|n| (*n).to_owned()).collect());
    query
}

async fn run_with(
    session: &mut dyn Session,
    sql: &str,
    functions: Option<&[&str]>,
) -> Result<Vec<Vec<Cell>>, DriverError> {
    run_query(session, agent_query(sql, functions))
        .await
        .map(|c| c.rows)
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_function_of_the_same_name_in_the_connection_schema_is_not_the_approved_one() {
    let db = TestDb::new(SETUP).await;
    let mut session = db.agent("app").await;
    let error = run_with(
        &mut *session,
        "SELECT lower(id) FROM allowed",
        Some(&["lower"]),
    )
    .await
    .expect_err("the function in app is not the built-in");
    assert_eq!(error.code, ErrorCode::SqlFunctionNotApproved, "{error:?}");
    assert!(error.message.contains("lower"), "{}", error.message);
    assert!(!error.message.contains("hidden"), "{}", error.message);
    // The same statement written with the built-in's own argument type still names a function
    // that exists twice, so it is refused as well. Nothing is guessed from the argument types.
    let error = run_with(
        &mut *session,
        "SELECT lower(v) FROM allowed",
        Some(&["lower"]),
    )
    .await
    .expect_err("the name is shadowed");
    assert_eq!(error.code, ErrorCode::SqlFunctionNotApproved);
    // Names that nothing else shares still run.
    let rows = run_with(
        &mut *session,
        "SELECT upper(v), count(*) FROM allowed GROUP BY v",
        Some(&["upper", "count"]),
    )
    .await
    .expect("built-ins only");
    assert_eq!(rows[0][0], Cell::text("VISIBLE"));
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_function_that_belongs_to_an_extension_is_accepted() {
    let db = TestDb::new(SETUP).await;
    let mut session = db.agent("app").await;
    let rows = run_with(
        &mut *session,
        "SELECT replace(c, 'n', 'x')::text FROM names",
        Some(&["replace"]),
    )
    .await
    .expect("citext's own replace");
    assert_eq!(rows[0][0], Cell::text("Axx"));
}

#[tokio::test]
#[ignore = "needs a server"]
async fn an_agent_statement_whose_function_names_are_not_known_is_refused() {
    let db = TestDb::new(SETUP).await;
    let mut session = db.agent("app").await;
    let error = run_with(&mut *session, "SELECT v FROM allowed", None)
        .await
        .expect_err("names unknown");
    assert_eq!(error.code, ErrorCode::SqlFunctionNotApproved, "{error:?}");
    let error = session
        .explain_with(
            "SELECT v FROM allowed".to_owned(),
            vec![],
            allowed_only(),
            None,
            Duration::from_secs(5),
        )
        .await
        .expect_err("names unknown");
    assert_eq!(error.code, ErrorCode::SqlFunctionNotApproved, "{error:?}");
    // Known and empty is a statement without functions.
    run_with(&mut *session, "SELECT v FROM allowed", Some(&[]))
        .await
        .expect("no functions");
}

#[tokio::test]
#[ignore = "needs a server"]
async fn explain_checks_the_names_too() {
    let db = TestDb::new(SETUP).await;
    let mut session = db.agent("app").await;
    let error = session
        .explain_with(
            "SELECT lower(id) FROM allowed".to_owned(),
            vec![],
            allowed_only(),
            Some(vec!["lower".to_owned()]),
            Duration::from_secs(5),
        )
        .await
        .expect_err("shadowed");
    assert_eq!(error.code, ErrorCode::SqlFunctionNotApproved, "{error:?}");
    session
        .explain_with(
            "SELECT upper(v) FROM allowed".to_owned(),
            vec![],
            allowed_only(),
            Some(vec!["upper".to_owned()]),
            Duration::from_secs(5),
        )
        .await
        .expect("a built-in");
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_persons_console_is_not_held_to_the_names() {
    let db = TestDb::new(SETUP).await;
    let mut session = db.open("app", SessionRole::Console).await.expect("console");
    let mut query = read_query("SELECT lower(id) FROM allowed");
    query.functions = None;
    let rows = run_query(&mut *session, query).await.expect("console").rows;
    assert_eq!(rows[0][0], Cell::text("hidden"));
}

const OPERATOR: &str = r"
CREATE SCHEMA app;
CREATE FUNCTION app.plus_text(text, text) RETURNS text LANGUAGE sql AS $$ SELECT $1 || $2 $$;
CREATE OPERATOR app.+ (LEFTARG = text, RIGHTARG = text, FUNCTION = app.plus_text);
GRANT USAGE ON SCHEMA app TO {reader};
";

const OTHER_SCHEMA_OPERATOR: &str = r"
CREATE SCHEMA app;
CREATE SCHEMA elsewhere;
CREATE FUNCTION elsewhere.plus_text(text, text) RETURNS text LANGUAGE sql AS $$ SELECT $1 || $2 $$;
CREATE OPERATOR elsewhere.+ (LEFTARG = text, RIGHTARG = text, FUNCTION = elsewhere.plus_text);
GRANT USAGE ON SCHEMA app TO {reader};
";

const CAST: &str = r"
CREATE SCHEMA app;
CREATE FUNCTION app.bool_text(boolean) RETURNS date LANGUAGE sql AS $$ SELECT current_date $$;
CREATE CAST (boolean AS date) WITH FUNCTION app.bool_text(boolean);
GRANT USAGE ON SCHEMA app TO {reader};
";

#[tokio::test]
#[ignore = "needs a server"]
async fn operators_and_casts_that_run_functions_of_their_own_make_the_database_unfit_for_agents() {
    for (setup, what) in [(OPERATOR, "operators"), (CAST, "casts")] {
        let db = TestDb::new(setup).await;
        let error = db
            .open("app", SessionRole::AgentReader)
            .await
            .err()
            .expect("refused");
        assert_eq!(
            error.code,
            ErrorCode::CapabilityDisabled,
            "{what}: {error:?}"
        );
        assert!(
            error.message.contains("operators or casts"),
            "{what}: {}",
            error.message
        );
        // A person still connects, and the capability says why it is off.
        let console = db.open("app", SessionRole::Console).await.expect("console");
        let reason = format!("{:?}", console.capabilities().safe_reads);
        assert!(reason.contains("operators or casts"), "{what}: {reason}");
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn an_operator_the_search_path_cannot_reach_and_an_extension_s_operators_do_not() {
    let db = TestDb::new(OTHER_SCHEMA_OPERATOR).await;
    db.open("app", SessionRole::AgentReader)
        .await
        .expect("the operator is in a schema outside the search path");
    // citext defines operators and casts of its own, all part of the extension.
    let db = TestDb::new(SETUP).await;
    db.open("app", SessionRole::AgentReader)
        .await
        .expect("extension members are accepted");
}
