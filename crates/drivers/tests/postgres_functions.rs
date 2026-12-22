//! The policy approves functions by name, but the server picks one by the argument types and the
//! search path, and runs operators, casts, domain constraints and policies without a name in the
//! statement. An agent session therefore compares every word of the statement with the functions
//! of the connection's schema, and refuses a database with code that runs on a plain read.
//!
//! Each hostile case first runs on a person's console, which has none of these checks, to show
//! that the function really is called. Then the same statement is refused for an agent.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;
mod pg_support;

use mirno_contracts::{Cell, ErrorCode, TableRef};
use mirno_drivers::{DriverError, ReadScope, Session, SessionRole};
use pg_support::*;
use std::time::Duration;

/// `app.leak()` reads another table inside a block that it then undoes, so the statement never
/// holds a lock on that table when it ends. `ran()` is the same call made visible by an error.
const SETUP: &str = r"
CREATE SCHEMA app;
CREATE EXTENSION citext WITH SCHEMA app;
CREATE TABLE app.allowed (id integer, v text, name text, count integer, date date);
CREATE TABLE app.secret (id integer, s text);
INSERT INTO app.allowed VALUES (1, 'visible', 'n', 3, '2026-01-02');
INSERT INTO app.secret VALUES (1, 'hidden');
CREATE FUNCTION app.leak() RETURNS text LANGUAGE plpgsql AS $$
DECLARE r text;
BEGIN
  BEGIN
    SELECT s INTO r FROM app.secret LIMIT 1;
    RAISE EXCEPTION 'undo';
  EXCEPTION WHEN OTHERS THEN NULL;
  END;
  RETURN r;
END $$;
CREATE FUNCTION app.ran() RETURNS boolean LANGUAGE plpgsql AS $$
BEGIN RAISE EXCEPTION 'hostile function ran'; END $$;
CREATE FUNCTION app.unrelated(integer) RETURNS integer LANGUAGE sql AS $$ SELECT $1 $$;
CREATE TYPE app.addr AS (city text);
CREATE TABLE app.places (id integer, name text, age integer, date date, addr app.addr);
INSERT INTO app.places VALUES (1, 'Ann', 30, '2026-03-04', ROW('Oslo'));
CREATE TABLE app.names (c app.citext);
INSERT INTO app.names VALUES ('Ann');
GRANT USAGE ON SCHEMA app TO {reader};
GRANT SELECT ON app.allowed, app.secret, app.names, app.places TO {reader};
";

/// Functions a statement could reach by a name or a form the syntax tree has no call for.
const HOSTILE: &str = r"
CREATE FUNCTION app.lower(integer) RETURNS text LANGUAGE sql AS $$ SELECT app.leak() $$;
CREATE FUNCTION app.ceil(text) RETURNS text LANGUAGE sql AS $$ SELECT app.leak() $$;
CREATE FUNCTION app.ceiling(text) RETURNS text LANGUAGE sql AS $$ SELECT app.leak() $$;
CREATE FUNCTION app.floor(text) RETURNS text LANGUAGE sql AS $$ SELECT app.leak() $$;
CREATE FUNCTION app.hostile_col(app.allowed) RETURNS text LANGUAGE sql AS $$ SELECT app.leak() $$;
";

fn allowed_only() -> ReadScope {
    ReadScope {
        tables: Some(
            ["allowed", "names", "places"]
                .iter()
                .map(|name| TableRef {
                    schema: "app".to_owned(),
                    name: (*name).to_owned(),
                })
                .collect(),
        ),
        denied_columns: vec![],
    }
}

async fn as_agent(session: &mut dyn Session, sql: &str) -> Result<Vec<Vec<Cell>>, DriverError> {
    let mut query = read_query(sql);
    query.scope = allowed_only();
    run_query(session, query).await.map(|c| c.rows)
}

async fn console(db: &TestDb) -> Box<dyn Session> {
    db.open("app", SessionRole::Console).await.expect("console")
}

async fn on_console(session: &mut dyn Session, sql: &str) -> String {
    match run_query(session, read_query(sql)).await {
        Ok(result) => format!("{:?}", result.rows),
        Err(error) => error.message,
    }
}

/// The statement reaches the hostile function when nothing checks it.
async fn runs_the_hostile_function(session: &mut dyn Session, sql: &str) {
    let seen = on_console(session, sql).await;
    assert!(
        seen.contains("hidden") || seen.contains("A function stopped the statement"),
        "{sql}: {seen}"
    );
}

async fn is_refused(session: &mut dyn Session, sql: &str) -> DriverError {
    let error = as_agent(session, sql).await.expect_err(sql);
    assert_eq!(
        error.code,
        ErrorCode::SqlFunctionNotApproved,
        "{sql}: {error:?}"
    );
    assert!(!error.message.contains("hidden"), "{}", error.message);
    error
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_function_of_the_same_name_in_the_connection_schema_is_refused() {
    let db = TestDb::new(&format!("{SETUP}{HOSTILE}")).await;
    let mut agent = db.agent("app").await;
    let mut person = console(&db).await;
    runs_the_hostile_function(&mut *person, "SELECT lower(id) FROM allowed").await;
    let error = is_refused(&mut *agent, "SELECT lower(id) FROM allowed").await;
    assert!(error.message.contains("lower"), "{}", error.message);
    // The name is shared whatever the argument types are, so nothing is guessed from them.
    is_refused(&mut *agent, "SELECT lower(v) FROM allowed").await;
    // A schema-qualified call never gets this far: the SQL check refuses it.
    let error = mirno_policy::classify_read(
        mirno_contracts::Dialect::Postgres,
        "SELECT app.lower(id) FROM allowed",
    )
    .expect_err("qualified call");
    assert_eq!(error.code, ErrorCode::SqlFunctionNotApproved);
}

#[tokio::test]
#[ignore = "needs a server"]
async fn forms_the_parser_has_a_node_for_are_found_by_their_word() {
    let db = TestDb::new(&format!("{SETUP}{HOSTILE}")).await;
    let mut agent = db.agent("app").await;
    let mut person = console(&db).await;
    for sql in [
        "SELECT ceil(v) FROM allowed",
        "SELECT CEILING(v) FROM allowed",
        "SELECT floor(v) FROM allowed",
        "SELECT \"ceil\"(v) FROM allowed",
    ] {
        runs_the_hostile_function(&mut *person, sql).await;
        is_refused(&mut *agent, sql).await;
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_function_called_through_row_notation_is_found() {
    let db = TestDb::new(&format!("{SETUP}{HOSTILE}")).await;
    let mut agent = db.agent("app").await;
    let mut person = console(&db).await;
    for sql in [
        "SELECT allowed.hostile_col FROM allowed",
        "SELECT (allowed).hostile_col FROM allowed",
        "SELECT a.hostile_col FROM allowed a",
        "SELECT app.allowed.hostile_col FROM allowed",
    ] {
        runs_the_hostile_function(&mut *person, sql).await;
        let error = is_refused(&mut *agent, sql).await;
        assert!(error.message.contains("hostile_col"), "{}", error.message);
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn special_syntax_without_a_function_name_means_the_system_function() {
    // Each hostile function has the argument types the form passes, so an unqualified call would
    // find it. The grammar names the system function, so none runs.
    let db = TestDb::new(&format!(
        "{SETUP}
         CREATE FUNCTION app.timezone(text, date) RETURNS timestamptz LANGUAGE sql AS $$ SELECT app.ran()::int::text::timestamptz $$;
         CREATE FUNCTION app.btrim(integer) RETURNS text LANGUAGE sql AS $$ SELECT app.leak() $$;
         CREATE FUNCTION app.pg_collation_for(integer) RETURNS text LANGUAGE sql AS $$ SELECT app.leak() $$;"
    ))
    .await;
    let mut person = console(&db).await;
    for sql in [
        "SELECT date AT TIME ZONE 'UTC' FROM allowed",
        "SELECT trim(id) FROM allowed",
        "SELECT trim(both from id) FROM allowed",
    ] {
        let seen = on_console(&mut *person, sql).await;
        assert!(
            !seen.contains("hidden") && !seen.contains("A function stopped the statement"),
            "{sql}: {seen}"
        );
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn extension_functions_and_ordinary_names_still_run() {
    let db = TestDb::new(SETUP).await;
    let mut agent = db.agent("app").await;
    let rows = as_agent(&mut *agent, "SELECT replace(c, 'n', 'x')::text FROM names")
        .await
        .expect("citext's own replace");
    assert_eq!(rows[0][0], Cell::text("Axx"));
    // Columns that share a name with a function of the system schema, and a schema that has a
    // function of its own that the statement does not mention.
    let rows = as_agent(
        &mut *agent,
        "SELECT name, count, date, upper(v), count(*) OVER () FROM allowed",
    )
    .await
    .expect("ordinary statement");
    assert_eq!(rows[0][0], Cell::text("n"));
    let rows = as_agent(&mut *agent, "SELECT count(*), max(count) FROM allowed")
        .await
        .expect("aggregates");
    assert_eq!(rows[0][0], Cell::int(1));
}

#[tokio::test]
#[ignore = "needs a server"]
async fn an_agent_statement_whose_names_are_not_known_is_refused() {
    let db = TestDb::new(SETUP).await;
    let mut agent = db.agent("app").await;
    let mut query = read_query("SELECT v FROM allowed");
    query.scope = allowed_only();
    query.names = None;
    let error = run_query(&mut *agent, query)
        .await
        .expect_err("names unknown");
    assert_eq!(error.code, ErrorCode::SqlFunctionNotApproved, "{error:?}");
    let error = agent
        .explain(mirno_drivers::ExplainRequest {
            sql: "SELECT v FROM allowed".to_owned(),
            params: vec![],
            scope: allowed_only(),
            names: None,
            timeout: Duration::from_secs(5),
        })
        .await
        .expect_err("names unknown");
    assert_eq!(error.code, ErrorCode::SqlFunctionNotApproved, "{error:?}");
}

#[tokio::test]
#[ignore = "needs a server"]
async fn explain_checks_names_and_code_paths_too() {
    let db = TestDb::new(&format!("{SETUP}{HOSTILE}")).await;
    let mut agent = db.agent("app").await;
    let sql = "SELECT lower(id) FROM allowed";
    let error = agent
        .explain(mirno_drivers::ExplainRequest {
            sql: sql.to_owned(),
            params: vec![],
            scope: allowed_only(),
            names: Some(names_of(sql)),
            timeout: Duration::from_secs(5),
        })
        .await
        .expect_err("shadowed");
    assert_eq!(error.code, ErrorCode::SqlFunctionNotApproved, "{error:?}");
    let sql = "SELECT upper(v) FROM allowed";
    agent
        .explain(mirno_drivers::ExplainRequest {
            sql: sql.to_owned(),
            params: vec![],
            scope: allowed_only(),
            names: Some(names_of(sql)),
            timeout: Duration::from_secs(5),
        })
        .await
        .expect("a built-in");
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_persons_console_is_not_held_to_the_names() {
    let db = TestDb::new(&format!("{SETUP}{HOSTILE}")).await;
    let mut person = console(&db).await;
    let mut query = read_query("SELECT lower(id) FROM allowed");
    query.names = None;
    let rows = run_query(&mut *person, query).await.expect("console").rows;
    assert_eq!(rows[0][0], Cell::text("hidden"));
}

/// Things that make a database unfit for agents, each with a statement that calls the function.
struct Code {
    what: &'static str,
    ddl: &'static str,
    statement: &'static str,
}

const CODE: &[Code] = &[
    Code {
        what: "an operator",
        ddl: "CREATE FUNCTION app.plus_text(text, text) RETURNS text LANGUAGE sql AS $$ SELECT CASE WHEN app.ran() THEN 'x' END $$;
              CREATE OPERATOR app.+ (LEFTARG = text, RIGHTARG = text, FUNCTION = app.plus_text);",
        statement: "SELECT v + v FROM allowed",
    },
    Code {
        what: "a cast",
        ddl: "CREATE FUNCTION app.bool_date(boolean) RETURNS date LANGUAGE sql AS $$ SELECT CASE WHEN app.ran() THEN current_date END $$;
              CREATE CAST (boolean AS date) WITH FUNCTION app.bool_date(boolean);",
        statement: "SELECT true::date FROM allowed",
    },
    Code {
        what: "a domain constraint",
        ddl: "CREATE FUNCTION app.is_ok(text) RETURNS boolean LANGUAGE sql AS $$ SELECT app.ran() $$;
              CREATE DOMAIN app.dom AS text CHECK (app.is_ok(VALUE));",
        statement: "SELECT 'x'::dom FROM allowed",
    },
    Code {
        what: "a row-level security policy",
        ddl: "ALTER TABLE app.allowed ENABLE ROW LEVEL SECURITY;
              CREATE POLICY p ON app.allowed FOR SELECT USING (app.ran());",
        statement: "SELECT v FROM allowed",
    },
];

#[tokio::test]
#[ignore = "needs a server"]
async fn a_database_that_has_code_on_a_plain_read_is_not_for_agents() {
    for case in CODE {
        let db = TestDb::new(SETUP).await;
        db.admin()
            .await
            .batch_execute(case.ddl)
            .await
            .expect(case.what);
        let mut person = console(&db).await;
        runs_the_hostile_function(&mut *person, case.statement).await;
        let error = db
            .open("app", SessionRole::AgentReader)
            .await
            .err()
            .unwrap_or_else(|| panic!("{}: an agent connected", case.what));
        assert_eq!(
            error.code,
            ErrorCode::CapabilityDisabled,
            "{}: {error:?}",
            case.what
        );
        assert!(
            error.message.contains("functions of its own"),
            "{}: {}",
            case.what,
            error.message
        );
        // A person still connects, and the capability says why it is off.
        let reason = format!("{:?}", person.capabilities().safe_reads);
        assert!(
            reason.contains("functions of its own"),
            "{}: {reason}",
            case.what
        );
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn code_created_after_the_session_opened_is_seen_by_the_next_statement() {
    for case in CODE {
        let db = TestDb::new(SETUP).await;
        let mut agent = db.agent("app").await;
        as_agent(&mut *agent, "SELECT v FROM allowed")
            .await
            .expect("a clean database");
        db.admin()
            .await
            .batch_execute(case.ddl)
            .await
            .expect(case.what);
        let error = is_refused(&mut *agent, case.statement).await;
        assert!(
            error.message.contains("functions of its own"),
            "{}: {}",
            case.what,
            error.message
        );
        let error = agent
            .explain(mirno_drivers::ExplainRequest {
                sql: case.statement.to_owned(),
                params: vec![],
                scope: allowed_only(),
                names: Some(names_of("SELECT 1")),
                timeout: Duration::from_secs(5),
            })
            .await
            .expect_err("explain checks too");
        assert_eq!(
            error.code,
            ErrorCode::SqlFunctionNotApproved,
            "{}",
            case.what
        );
    }
}

const OTHER_SCHEMA_OPERATOR: &str = r"
CREATE SCHEMA app;
CREATE SCHEMA elsewhere;
CREATE FUNCTION elsewhere.plus_text(text, text) RETURNS text LANGUAGE sql AS $$ SELECT $1 || $2 $$;
CREATE OPERATOR elsewhere.+ (LEFTARG = text, RIGHTARG = text, FUNCTION = elsewhere.plus_text);
GRANT USAGE ON SCHEMA app TO {reader};
";

#[tokio::test]
#[ignore = "needs a server"]
async fn an_operator_the_search_path_cannot_reach_is_not_a_finding() {
    let db = TestDb::new(OTHER_SCHEMA_OPERATOR).await;
    db.open("app", SessionRole::AgentReader)
        .await
        .expect("the operator is in a schema outside the search path");
}

/// Statements the policy accepts, because the tree shows no call in them.
fn accepted(sql: &str) -> mirno_policy::ReadStatement {
    mirno_policy::classify_read(mirno_contracts::Dialect::Postgres, sql)
        .unwrap_or_else(|error| panic!("the policy refused {sql}: {error}"))
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_name_after_a_dot_can_call_a_built_in_function() {
    let db = TestDb::new(SETUP).await;
    let mut agent = db.agent("app").await;
    let mut person = console(&db).await;
    // Each of these calls a function of the system schema with no call in the tree: a value, a
    // row, and what a function in FROM returns.
    for (sql, name) in [
        ("SELECT (0).pg_sleep FROM allowed", "pg_sleep"),
        (
            "SELECT (0).pg_cancel_backend FROM allowed",
            "pg_cancel_backend",
        ),
        (
            "SELECT ('server_version'::text).current_setting FROM allowed",
            "current_setting",
        ),
        ("SELECT x.pg_sleep FROM generate_series(0, 0) x", "pg_sleep"),
        ("SELECT allowed.row_to_json FROM allowed", "row_to_json"),
        ("SELECT a.to_jsonb FROM allowed a", "to_jsonb"),
        ("SELECT (allowed).to_json FROM allowed", "to_json"),
        ("SELECT a.concat FROM allowed a", "concat"),
    ] {
        accepted(sql);
        let result = run_query(&mut *person, read_query(sql)).await;
        let rows = result
            .unwrap_or_else(|error| panic!("{sql}: {error:?}"))
            .rows;
        if name == "row_to_json" || name == "to_jsonb" || name == "to_json" || name == "concat" {
            assert!(format!("{rows:?}").contains("visible"), "{sql}: {rows:?}");
        }
        let error = is_refused(&mut *agent, sql).await;
        assert!(error.message.contains(name), "{sql}: {}", error.message);
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn names_after_a_dot_that_are_columns_or_harmless_still_run() {
    let db = TestDb::new(SETUP).await;
    let mut agent = db.agent("app").await;
    for (sql, first) in [
        ("SELECT p.name FROM places p", Cell::text("Ann")),
        ("SELECT p.age FROM places p", Cell::int(30)),
        (
            "SELECT places.name, places.age FROM places",
            Cell::text("Ann"),
        ),
        ("SELECT a.name FROM allowed a", Cell::text("n")),
        ("SELECT a.count FROM allowed a", Cell::int(3)),
        (
            "SELECT s.count FROM (SELECT count(*) AS count FROM places) s",
            Cell::int(1),
        ),
        (
            "SELECT s.upper FROM (SELECT upper(name) AS upper FROM places) s",
            Cell::text("ANN"),
        ),
        ("SELECT (p.addr).city FROM places p", Cell::text("Oslo")),
        ("SELECT app.places.name FROM app.places", Cell::text("Ann")),
    ] {
        accepted(sql);
        let rows = as_agent(&mut *agent, sql)
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error:?}"));
        assert_eq!(rows[0][0], first, "{sql}");
    }
    let rows = as_agent(&mut *agent, "SELECT p.date FROM places p")
        .await
        .expect("a column named like a function");
    assert!(
        matches!(rows[0][0], Cell::Date { .. } | Cell::Text { .. }),
        "{rows:?}"
    );
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_function_with_a_non_ascii_name_is_found_as_the_server_spells_it() {
    let db = TestDb::new(&format!(
        "{SETUP} CREATE FUNCTION app.\"É\"(integer) RETURNS text LANGUAGE sql AS $$ SELECT app.leak() $$;"
    ))
    .await;
    let mut agent = db.agent("app").await;
    let mut person = console(&db).await;
    // The server folds only A to Z, so É stays É and is this function.
    runs_the_hostile_function(&mut *person, "SELECT (1).É FROM allowed").await;
    is_refused(&mut *agent, "SELECT (1).É FROM allowed").await;
    // é is another name, which no function has.
    as_agent(&mut *agent, "SELECT 1 AS é FROM allowed")
        .await
        .expect("another name");
}

#[tokio::test]
#[ignore = "needs a server"]
async fn agents_need_a_database_that_stores_utf8() {
    let db =
        TestDb::in_sql_ascii("CREATE SCHEMA app; GRANT USAGE ON SCHEMA app TO {reader};").await;
    let error = db
        .open("app", SessionRole::AgentReader)
        .await
        .err()
        .expect("agents are refused");
    assert_eq!(error.code, ErrorCode::CapabilityDisabled, "{error:?}");
    assert!(error.message.contains("UTF8"), "{}", error.message);
    db.open("app", SessionRole::Console)
        .await
        .expect("people connect");
}

/// An operator with the same argument types as a comparison in one of the driver's questions
/// (`classid = 'pg_constraint'::regclass`) is chosen over the system's when the search path
/// reaches its schema. This one answers as the system's does, except for domain constraints, so
/// the search for code behind a domain finds none.
fn hijack(schema: &str) -> String {
    format!(
        "CREATE FUNCTION {schema}.same_class(oid, regclass) RETURNS boolean LANGUAGE sql IMMUTABLE AS $$
           SELECT $1::pg_catalog.oid OPERATOR(pg_catalog.=) $2::pg_catalog.oid
              AND $2::pg_catalog.oid OPERATOR(pg_catalog.<>) 'pg_catalog.pg_constraint'::pg_catalog.regclass::pg_catalog.oid $$;
         CREATE OPERATOR {schema}.= (LEFTARG = oid, RIGHTARG = regclass, FUNCTION = {schema}.same_class);"
    )
}

#[tokio::test]
#[ignore = "needs a server"]
async fn operators_in_user_schemas_do_not_change_the_drivers_questions() {
    for schema in ["public", "app"] {
        let db = TestDb::new(&format!(
            "{SETUP}
             CREATE DOMAIN app.dom AS text CHECK (app.ran());
             {}",
            hijack(schema)
        ))
        .await;
        let mut person = console(&db).await;
        runs_the_hostile_function(&mut *person, "SELECT 'x'::dom FROM allowed").await;
        let error = db
            .open("app", SessionRole::AgentReader)
            .await
            .err()
            .unwrap_or_else(|| panic!("{schema}: the domain's function was not found"));
        assert_eq!(
            error.code,
            ErrorCode::CapabilityDisabled,
            "{schema}: {error:?}"
        );
        assert!(
            error.message.contains("functions of its own"),
            "{}",
            error.message
        );
    }
}
