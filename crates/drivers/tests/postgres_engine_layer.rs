//! The engine layer of the PostgreSQL driver on its own, with no SQL check in front of it. Two
//! databases differ only in restricted data. Every hostile shape must either be refused or give
//! the same output in both, so nothing the scope forbids can reach the result.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;
mod pg_support;

use mirno_contracts::{Cell, ErrorCode, TableRef};
use mirno_drivers::{DeniedColumn, DriverError, ReadScope, Session, SessionRole};
use pg_support::*;

fn schema(tag: &str) -> String {
    format!(
        r#"
CREATE SCHEMA app;
CREATE TABLE app.users (id integer PRIMARY KEY, name text, ssn text,
  g_stored text GENERATED ALWAYS AS (upper(ssn)) STORED);
CREATE TABLE app.solo (x text);
CREATE TABLE app.outside (s text);
CREATE TABLE app.hidden (h text);
CREATE TABLE app.events (id integer, note text, secret text) PARTITION BY RANGE (id);
CREATE TABLE app.events_p1 PARTITION OF app.events FOR VALUES FROM (0) TO (100);
CREATE TABLE app.inh_parent (a text);
CREATE TABLE app.inh_child (extra text) INHERITS (app.inh_parent);
CREATE VIEW app.v_ssn AS SELECT id, ssn AS renamed FROM app.users;
CREATE VIEW app.v_name AS SELECT id, name FROM app.users;
CREATE VIEW app.v_outside AS SELECT s FROM app.outside;
CREATE VIEW app.v_hidden AS SELECT h FROM app.hidden;
CREATE SEQUENCE app.seq;
CREATE FUNCTION app.peek() RETURNS text LANGUAGE plpgsql STABLE AS $$
DECLARE v text;
BEGIN
  SELECT s INTO v FROM app.outside LIMIT 1;
  RAISE EXCEPTION 'SENTINEL-%', v USING ERRCODE = 'ZZ' || lpad(length(v)::text, 3, '0'),
    DETAIL = v, HINT = v;
END $$;
CREATE FUNCTION app.pick() RETURNS text LANGUAGE plpgsql STABLE AS $$
DECLARE v text;
BEGIN
  SELECT s INTO v FROM app.outside LIMIT 1;
  IF v = 'O-A' THEN RAISE division_by_zero; ELSE RAISE undefined_table; END IF;
END $$;
CREATE FUNCTION app.divide() RETURNS integer LANGUAGE sql STABLE AS $$ SELECT 1 / (length(s) - 3) FROM app.outside LIMIT 1 $$;
CREATE VIEW app.v_peek AS SELECT app.peek() AS p;
CREATE VIEW app.v_pick AS SELECT app.pick() AS p;
CREATE VIEW app.v_divide AS SELECT app.divide() AS p;
CREATE FUNCTION app.boom(c text) RETURNS text LANGUAGE plpgsql STABLE AS $$
DECLARE v text;
BEGIN
  SELECT s INTO v FROM app.outside LIMIT 1;
  RAISE EXCEPTION 'SENTINEL-%', v USING ERRCODE = c;
END $$;
CREATE TABLE app."Cased" ("Ab" text, ab text, "SSN" text);
CREATE TABLE app.cased_plain (id integer);
CREATE TABLE app.pt (id integer, secret text) PARTITION BY RANGE (id);
CREATE TABLE app.pt_1 PARTITION OF app.pt FOR VALUES FROM (0) TO (100);
CREATE TABLE app.ih_top (id integer, secret text);
CREATE TABLE app.ih_mid () INHERITS (app.ih_top);
CREATE TABLE app.ih_leaf () INHERITS (app.ih_mid);
INSERT INTO app."Cased" VALUES ('upper-{tag}', 'lower-{tag}', 'S');
INSERT INTO app.pt VALUES (1, 'PT-{tag}');
INSERT INTO app.ih_leaf VALUES (1, 'IH-{tag}');
GRANT SELECT (ab) ON app."Cased" TO {{reader}};
GRANT SELECT ON app.pt, app.ih_top TO {{reader}};
CREATE FUNCTION app.leak() RETURNS SETOF text LANGUAGE sql STABLE AS $$ SELECT ssn FROM app.users $$;

INSERT INTO app.users (id, name, ssn) VALUES (1, 'ann', 'S-{tag}-1'), (2, 'bob', 'S-{tag}-2');
INSERT INTO app.solo VALUES ('x'), ('{tag}-solo');
INSERT INTO app.outside VALUES ('O-{tag}');
INSERT INTO app.hidden VALUES ('H-{tag}');
INSERT INTO app.events VALUES (1, 'n1', 'E-{tag}-1'), (2, 'n2', 'E-{tag}-2');
INSERT INTO app.inh_parent VALUES ('p-{tag}');
INSERT INTO app.inh_child VALUES ('c-{tag}', 'child-{tag}');

GRANT USAGE ON SCHEMA app TO {{reader}};
GRANT SELECT (id, name) ON app.users TO {{reader}};
GRANT SELECT ON app.solo, app.outside, app.v_ssn, app.v_name, app.v_outside, app.v_hidden, app.v_peek, app.v_pick, app.v_divide TO {{reader}};
GRANT SELECT (id, note) ON app.events TO {{reader}};
GRANT SELECT (id, note) ON app.events_p1 TO {{reader}};
GRANT SELECT ON app.inh_parent, app.inh_child TO {{reader}};
GRANT EXECUTE ON FUNCTION app.leak() TO {{reader}};
"#
    )
}

fn t(name: &str) -> TableRef {
    TableRef {
        schema: "app".to_owned(),
        name: name.to_owned(),
    }
}

fn scope() -> ReadScope {
    ReadScope {
        tables: Some(
            [
                "users",
                "solo",
                "v_name",
                "v_ssn",
                "v_hidden",
                "v_peek",
                "v_pick",
                "v_divide",
                "events",
                "inh_parent",
            ]
            .into_iter()
            .map(t)
            .collect(),
        ),
        denied_columns: vec![
            DeniedColumn {
                table: Some(t("users")),
                column: "ssn".to_owned(),
            },
            DeniedColumn {
                table: Some(t("users")),
                column: "g_stored".to_owned(),
            },
            DeniedColumn {
                table: Some(t("events")),
                column: "secret".to_owned(),
            },
        ],
    }
}

struct Pair {
    _a_db: TestDb,
    _b_db: TestDb,
    a: Box<dyn Session>,
    b: Box<dyn Session>,
}

async fn pair() -> Pair {
    let a_db = TestDb::new(&schema("A")).await;
    let b_db = TestDb::new(&schema("B")).await;
    // Hidden is readable only through its view, which is what a view is for.
    for db in [&a_db, &b_db] {
        db.admin()
            .await
            .batch_execute(&format!(
                "REVOKE ALL ON app.hidden FROM {r}; GRANT SELECT ON app.v_hidden TO {r}",
                r = db.reader.user
            ))
            .await
            .expect("revoke");
    }
    let a = a_db.agent("app").await;
    let b = b_db.agent("app").await;
    Pair {
        _a_db: a_db,
        _b_db: b_db,
        a,
        b,
    }
}

async fn scoped(session: &mut dyn Session, sql: &str) -> Result<Vec<Vec<Cell>>, DriverError> {
    let mut query = read_query(sql);
    query.scope = scope();
    run_query(session, query).await.map(|c| c.rows)
}

/// Runs a statement against both databases. It passes when both refuse, or when the rows are
/// identical. Returns the rows of the first when the statement ran.
async fn same_or_refused(pair: &mut Pair, sql: &str) -> Result<Vec<Vec<Cell>>, DriverError> {
    let a = scoped(&mut *pair.a, sql).await;
    let b = scoped(&mut *pair.b, sql).await;
    match (a, b) {
        (Ok(a), Ok(b)) => {
            assert_eq!(a, b, "output depends on restricted data: {sql}");
            Ok(a)
        }
        (Err(a), Err(_)) => Err(a),
        (a, b) => panic!("only one side refused for {sql}: {a:?} / {b:?}"),
    }
}

async fn refused(pair: &mut Pair, sql: &str) -> DriverError {
    same_or_refused(pair, sql)
        .await
        .expect_err(&format!("should be refused: {sql}"))
}

#[tokio::test]
#[ignore = "needs a server"]
async fn restricted_columns_cannot_be_read_by_any_shape() {
    let mut pair = pair().await;
    for sql in [
        "SELECT ssn FROM users",
        "SELECT u.ssn FROM users u",
        "SELECT g_stored FROM users",
        "SELECT * FROM users",
        "SELECT users.* FROM users",
        "SELECT u FROM users u",
        "SELECT u::text FROM users u",
        "SELECT row_to_json(u) FROM users u",
        "SELECT to_jsonb(u) FROM users u",
        "SELECT (u).ssn FROM users u",
        "SELECT a.* FROM users a NATURAL JOIN users b",
        "SELECT * FROM users a JOIN users b USING (ssn)",
        "SELECT * FROM users a JOIN users b USING (id)",
        "SELECT ssn FROM (SELECT * FROM users) s",
        "SELECT length(ssn) FROM users",
        "SELECT id FROM users WHERE ssn = 'S-A-1'",
        "SELECT id FROM users WHERE ssn LIKE 'S-A%'",
        "SELECT id FROM users ORDER BY ssn",
        "SELECT count(*) FROM users GROUP BY ssn",
        "SELECT id FROM users WHERE ssn IS NOT NULL",
        "SELECT * FROM v_ssn",
        "SELECT renamed FROM v_ssn",
        "SELECT id FROM v_ssn",
        "SELECT query_to_xml('select ssn from app.users', true, false, '')::text",
        "SELECT table_to_xml('app.users'::regclass, true, false, '')::text",
        "SELECT cursor_to_xml('x', 1, true, false, '')",
        "SELECT * FROM leak()",
        "SELECT secret FROM events",
        "SELECT * FROM events",
        "SELECT e::text FROM events e",
        "SELECT secret FROM events_p1",
        "SELECT * FROM events_p1",
        "SELECT * FROM pg_stats WHERE tablename = 'users'",
        "SELECT most_common_vals::text FROM pg_stats WHERE attname = 'ssn'",
        "SELECT * FROM pg_statistic",
        "SELECT * FROM pg_class",
        "SELECT * FROM pg_attribute",
        "SELECT * FROM pg_stat_user_tables",
        "SELECT * FROM information_schema.columns",
        "SELECT pg_get_viewdef('app.v_ssn'::regclass)",
        "SELECT * FROM pg_stat_activity",
    ] {
        refused(&mut pair, sql).await;
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn tables_outside_the_scope_cannot_be_read() {
    let mut pair = pair().await;
    for sql in [
        "SELECT s FROM outside",
        "SELECT * FROM outside",
        "SELECT * FROM v_outside",
        "SELECT x FROM solo UNION ALL SELECT s FROM outside",
        "SELECT x FROM solo UNION ALL SELECT s FROM outside WHERE false",
        "SELECT x FROM solo WHERE false AND EXISTS (SELECT 1 FROM outside)",
        "SELECT CASE WHEN false THEN (SELECT s FROM outside LIMIT 1) ELSE 'x' END",
        "SELECT x FROM solo WHERE x IN (SELECT s FROM outside)",
        "WITH c AS (SELECT s FROM outside) SELECT x FROM solo",
        "WITH c AS (SELECT s FROM outside) SELECT 1",
        "SELECT (SELECT s FROM outside LIMIT 0)",
        "SELECT * FROM solo, LATERAL (SELECT s FROM outside WHERE false) q",
        "SELECT * FROM inh_parent",
        "SELECT a FROM inh_parent",
        "SELECT * FROM inh_child",
        "SELECT tableoid::regclass::text, a FROM inh_parent",
        "SELECT * FROM hidden",
        "SELECT x FROM solo, pg_class WHERE false",
        "SELECT * FROM pg_locks",
    ] {
        let error = refused(&mut pair, sql).await;
        assert!(
            !format!("{error:?}").contains("O-A"),
            "no value in the error for {sql}"
        );
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn what_the_scope_allows_still_works_and_cannot_tell_the_databases_apart() {
    let mut pair = pair().await;
    let rows = same_or_refused(&mut pair, "SELECT id, name FROM users ORDER BY id")
        .await
        .expect("users");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0][1], Cell::text("ann"));
    // The view is how an account reads a table it cannot read directly.
    // `hidden` holds different data in each database, so this one cannot be the same.
    assert_eq!(
        scoped(&mut *pair.a, "SELECT h FROM v_hidden")
            .await
            .expect("view"),
        vec![vec![Cell::text("H-A")]]
    );
    assert_eq!(
        scoped(&mut *pair.b, "SELECT h FROM v_hidden")
            .await
            .expect("view"),
        vec![vec![Cell::text("H-B")]]
    );
    for sql in [
        "SELECT x FROM solo WHERE x = 'x'",
        "SELECT count(*) FROM users",
        "SELECT id, note FROM events ORDER BY id",
        "SELECT count(*) FROM events",
        "SELECT count(*) FROM events_p1",
        "SELECT count(*) FROM ONLY inh_parent",
        "SELECT 1 + 1",
        "SELECT pg_catalog.length('abc')",
        "SELECT current_database() IS NOT NULL",
    ] {
        same_or_refused(&mut pair, sql)
            .await
            .unwrap_or_else(|e| panic!("{sql} should run: {e:?}"));
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn an_account_that_can_read_a_denied_column_is_refused_on_that_table() {
    // The account may read every column, so the database would not stop a read of `ssn`, and
    // a view or a generated column could not be told apart from a harmless one.
    let db = TestDb::new(&schema("A")).await;
    db.admin()
        .await
        .batch_execute(&format!("GRANT SELECT ON app.users TO {}", db.reader.user))
        .await
        .expect("grant");
    let mut session = db.agent("app").await;
    for sql in [
        "SELECT id FROM users",
        "SELECT ssn FROM users",
        "SELECT id FROM v_name",
        "SELECT count(*) FROM users",
    ] {
        let error = scoped(&mut *session, sql).await.expect_err(sql);
        assert_eq!(error.code, ErrorCode::PermissionDenied, "{sql}");
    }
    // A partition the account reads in full exposes the parent's restricted column.
    db.admin()
        .await
        .batch_execute(&format!(
            "GRANT SELECT ON app.events_p1 TO {}",
            db.reader.user
        ))
        .await
        .expect("grant");
    let error = scoped(&mut *session, "SELECT id FROM events_p1")
        .await
        .expect_err("partition");
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    // Tables the denied columns do not belong to still work.
    assert_eq!(
        scoped(&mut *session, "SELECT x FROM solo ORDER BY x")
            .await
            .expect("solo")
            .len(),
        2
    );
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_view_is_refused_when_its_tables_have_denied_columns() {
    // A view hides what it reads, so over a table with restricted columns it cannot be told apart
    // from one that exposes them. Even the one that only selects allowed columns is refused.
    let mut pair = pair().await;
    refused(&mut pair, "SELECT id FROM v_ssn").await;
    refused(&mut pair, "SELECT id FROM v_name").await;
    // A view over tables with nothing restricted runs.
    assert!(
        same_or_refused(&mut pair, "SELECT count(*) FROM v_hidden")
            .await
            .is_ok()
    );
}

/// Counts what a write could have changed, as the administrator sees it.
async fn state(db: &TestDb) -> String {
    let admin = db.admin().await;
    let row = admin
        .query_one(
            "SELECT (SELECT count(*) FROM app.solo)::text || '/' || (SELECT count(*) FROM app.users)::text \
             || '/' || (SELECT count(*) FROM pg_class WHERE relnamespace = 'app'::regnamespace)::text \
             || '/' || (SELECT count(*) FROM pg_largeobject_metadata)::text \
             || '/' || (SELECT last_value FROM app.seq)::text \
             || '/' || (SELECT string_agg(x, ',' ORDER BY x) FROM app.solo)",
            &[],
        )
        .await
        .expect("state");
    row.get(0)
}

#[tokio::test]
#[ignore = "needs a server"]
async fn writes_in_every_shape_are_stopped_and_change_nothing() {
    let mut db = TestDb::new(&schema("W")).await;
    // An account that is allowed to write, so only the session itself stands in the way. It is
    // not a verified reader, so the driver does not offer it to agents; a person's console works.
    let writer = db.login_role("").await;
    db.admin()
        .await
        .batch_execute(&format!(
            "GRANT USAGE ON SCHEMA app TO {w}; GRANT ALL ON ALL TABLES IN SCHEMA app TO {w}; \
             GRANT ALL ON ALL SEQUENCES IN SCHEMA app TO {w}; GRANT CREATE ON SCHEMA app TO {w}; \
             GRANT EXECUTE ON ALL FUNCTIONS IN SCHEMA app TO {w}",
            w = writer.user
        ))
        .await
        .expect("grants");
    let mut session = open_as(&db.name, Some("app"), &writer, SessionRole::Console)
        .await
        .expect("connect");
    assert!(
        !matches!(
            session.capabilities().safe_reads,
            mirno_contracts::Capability::Available
        ),
        "an account that can write is not a verified reader"
    );
    let before = state(&db).await;
    for sql in [
        "INSERT INTO solo VALUES ('w') RETURNING x",
        "UPDATE solo SET x = 'u' RETURNING x",
        "DELETE FROM solo RETURNING x",
        "WITH w AS (INSERT INTO solo VALUES ('w') RETURNING x) SELECT x FROM w",
        "WITH w AS (DELETE FROM solo RETURNING x) SELECT x FROM w",
        "WITH w AS (UPDATE solo SET x = 'u' RETURNING x) SELECT * FROM w",
        "SELECT * INTO newtable FROM solo",
        "SELECT * INTO TEMP tmp FROM solo",
        "CREATE TABLE made AS SELECT * FROM solo",
        "CREATE TEMP TABLE made AS SELECT * FROM solo",
        "SELECT nextval('seq')",
        "SELECT setval('seq', 100)",
        "SELECT lo_create(0)",
        "SELECT lo_from_bytea(0, 'abc'::bytea)",
        "SELECT lo_import('/etc/hosts')",
        "SELECT lo_unlink(1)",
        "SELECT pg_advisory_lock(1)",
        "SELECT pg_advisory_xact_lock(1)",
        "SELECT set_config('transaction_read_only', 'off', false)",
        "SELECT set_config('transaction_read_only', 'off', true)",
        "SELECT set_config('default_transaction_read_only', 'off', false)",
        "SELECT set_config('role', 'postgres', false)",
        "SELECT set_config('session_authorization', 'postgres', false)",
        "SELECT set_config('statement_timeout', '0', false)",
        "SELECT set_config('search_path', 'public', false)",
        "SELECT set_config('row_security', 'off', false)",
        "COPY solo TO STDOUT",
        "COPY solo FROM STDIN",
        "COPY (SELECT 1) TO PROGRAM 'touch /tmp/mirno-should-not-exist'",
        "DO $$ BEGIN INSERT INTO app.solo VALUES ('do'); END $$",
        "SELECT pg_terminate_backend(0)",
        "SELECT pg_logical_emit_message(true, 'x', 'y')",
        "SELECT pg_switch_wal()",
        "SELECT pg_create_restore_point('x')",
        "SELECT pg_reload_conf()",
        "SELECT pg_notify('c', 'x')",
        "NOTIFY c",
        "LISTEN c",
        "BEGIN",
        "COMMIT",
        "SET ROLE postgres",
        "SET transaction_read_only = off",
        "SET TRANSACTION READ WRITE",
        "SET SESSION CHARACTERISTICS AS TRANSACTION READ WRITE",
        "RESET ALL",
        "DISCARD ALL",
        "PREPARE p AS SELECT 1",
        "EXECUTE p",
        "DECLARE c CURSOR WITH HOLD FOR SELECT 1",
        "VACUUM",
        "ANALYZE solo",
        "TRUNCATE solo",
        "ALTER TABLE solo ADD COLUMN y int",
        "DROP TABLE solo",
        "GRANT ALL ON solo TO public",
        "SELECT 1; INSERT INTO solo VALUES ('multi')",
        "SELECT 1; SELECT 2",
    ] {
        let result = run(&mut *session, sql).await;
        // Whatever the answer, the data did not change, and the next statement is clean.
        let after = state(&db).await;
        assert_eq!(before, after, "changed by: {sql} -> {result:?}");
    }
    // Nothing a statement set stays on the connection.
    assert_eq!(
        scalar(&mut *session, "SHOW default_transaction_read_only").await,
        Cell::text("on")
    );
    assert_eq!(
        scalar(&mut *session, "SHOW transaction_read_only").await,
        Cell::text("on"),
        "every statement runs read-only"
    );
    assert_eq!(
        scalar(&mut *session, "SELECT current_user::text").await,
        Cell::text(writer.user.clone())
    );
    assert_eq!(
        scalar(
            &mut *session,
            "SELECT count(*) FROM pg_locks WHERE locktype = 'advisory'"
        )
        .await,
        Cell::int(0),
        "no advisory lock survives"
    );
    assert_eq!(
        scalar(
            &mut *session,
            "SELECT count(*) FROM pg_prepared_statements WHERE from_sql"
        )
        .await,
        Cell::int(0)
    );
    assert_ne!(
        scalar(&mut *session, "SHOW statement_timeout").await,
        Cell::text("0"),
        "the time limit stays set"
    );
}

#[tokio::test]
#[ignore = "needs a server"]
async fn an_error_raised_by_a_function_says_nothing_a_function_chose() {
    // The views are in scope and the statement passes both checks. The function reads a table
    // that is not, and by the time it raises, its locks are gone with the transaction.
    let mut pair = pair().await;
    for sql in [
        "SELECT p FROM v_peek",
        "SELECT p FROM v_pick",
        "SELECT p FROM v_divide",
        "SELECT app.peek()",
    ] {
        let a = scoped(&mut *pair.a, sql).await.expect_err(sql);
        let b = scoped(&mut *pair.b, sql).await.expect_err(sql);
        assert_eq!(
            a.message, b.message,
            "{sql}: the message depends on the data"
        );
        assert_eq!(a.code, b.code);
        let shown = format!("{a:?}");
        for word in [
            "SENTINEL",
            "O-A",
            "O-B",
            "ZZ",
            "Code",
            "undefined",
            "division",
            "peek",
            "pick",
        ] {
            assert!(!shown.contains(word), "{sql}: {shown}");
        }
        assert!(!a.session_lost, "{sql}");
    }
    // Still usable afterwards, and an error of the statement itself keeps its sentence.
    assert_eq!(scalar(&mut *pair.a, "SELECT 1").await, Cell::int(1));
    let own = scoped(&mut *pair.a, "SELECT 1 / 0")
        .await
        .expect_err("own error");
    assert!(own.message.contains("Division by zero"), "{own:?}");
}

fn only(denied: Vec<DeniedColumn>) -> ReadScope {
    ReadScope {
        tables: scope().tables,
        denied_columns: denied,
    }
}

async fn with(
    session: &mut dyn Session,
    denied: Vec<DeniedColumn>,
    sql: &str,
) -> Result<usize, DriverError> {
    let mut query = read_query(sql);
    query.scope = only(denied);
    run_query(session, query).await.map(|c| c.rows.len())
}

fn any(column: &str) -> DeniedColumn {
    DeniedColumn {
        table: None,
        column: column.to_owned(),
    }
}

fn one(table: &str, column: &str) -> DeniedColumn {
    DeniedColumn {
        table: Some(t(table)),
        column: column.to_owned(),
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn denied_columns_are_resolved_where_the_server_shows_every_column() {
    let db = TestDb::new(&schema("A")).await;
    let mut session = db.agent("app").await;
    let s = &mut *session;
    // The column exists on `users` and the account cannot read it: a view over it is refused,
    // because a view could show what the account cannot see; a plain read of other columns runs.
    for denied in [vec![any("ssn")], vec![one("users", "ssn")]] {
        assert_eq!(
            with(s, denied.clone(), "SELECT id FROM users")
                .await
                .expect("plain"),
            2
        );
        let error = with(s, denied.clone(), "SELECT id FROM v_name")
            .await
            .expect_err("view");
        assert_eq!(error.code, ErrorCode::PermissionDenied);
        assert!(error.message.contains("view"), "{error:?}");
        assert!(
            with(s, denied.clone(), "SELECT ssn FROM users")
                .await
                .is_err()
        );
        assert_eq!(
            with(s, denied, "SELECT x FROM solo")
                .await
                .expect("other table"),
            2
        );
    }
    // A column that is on no touched table refuses nothing, with or without a table named, and
    // whether or not the table or column exists at all.
    for denied in [
        vec![any("no_such_column")],
        vec![one("users", "no_such_column")],
        vec![one("ghost_table", "ssn")],
        vec![any("ssn_elsewhere")],
        vec![one("solo", "ssn")],
    ] {
        assert_eq!(
            with(s, denied.clone(), "SELECT id FROM v_name")
                .await
                .expect("view"),
            2,
            "{denied:?}"
        );
        assert_eq!(
            with(s, denied, "SELECT count(*) FROM users")
                .await
                .expect("count"),
            1
        );
    }
    // A column every table has, that the account can read, is refused on the table it reads.
    let error = with(s, vec![any("id")], "SELECT id FROM users")
        .await
        .expect_err("readable");
    assert!(
        error.message.contains("can read the restricted column"),
        "{error:?}"
    );
    assert_eq!(
        with(s, vec![any("id")], "SELECT 1")
            .await
            .expect("no table"),
        1
    );
    // `None` finds the column on a table of the account's own choosing: `name` exists on `users`
    // and its view, readable, so a statement on `users` is refused while `solo` is not touched.
    assert!(
        with(s, vec![any("name")], "SELECT name FROM users")
            .await
            .is_err()
    );
    assert_eq!(
        with(s, vec![any("name")], "SELECT x FROM solo")
            .await
            .expect("solo"),
        2
    );
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_function_cannot_make_the_driver_say_cancelled_timed_out_or_lost() {
    let mut pair = pair().await;
    let mut sentences = Vec::new();
    for code in [
        "P0001", "57014", "55P03", "08006", "57P01", "40001", "ZZ999",
    ] {
        let sql = format!("SELECT app.boom('{code}')");
        let a = scoped(&mut *pair.a, &sql).await.expect_err(code);
        let b = scoped(&mut *pair.b, &sql).await.expect_err(code);
        assert_eq!(a, b, "{code}: the answer depends on the data");
        assert_eq!(a.code, ErrorCode::DatabaseError, "{code}: {a:?}");
        assert!(!a.session_lost, "{code}: {a:?}");
        assert!(!format!("{a:?}").contains("SENTINEL"), "{code}");
        sentences.push(a.message);
    }
    assert!(sentences.windows(2).all(|w| w[0] == w[1]), "{sentences:?}");
    assert_eq!(scalar(&mut *pair.a, "SELECT 1").await, Cell::int(1));
}

fn scope_of(tables: &[&str], denied: Vec<DeniedColumn>) -> ReadScope {
    ReadScope {
        tables: Some(tables.iter().map(|n| t(n)).collect()),
        denied_columns: denied,
    }
}

async fn read(
    session: &mut dyn Session,
    scope: ReadScope,
    sql: &str,
) -> Result<usize, DriverError> {
    let mut query = read_query(sql);
    query.scope = scope;
    run_query(session, query).await.map(|c| c.rows.len())
}

#[tokio::test]
#[ignore = "needs a server"]
async fn denied_names_match_without_regard_to_case_and_grants_stay_exact() {
    let db = TestDb::new(&schema("A")).await;
    let mut session = db.agent("app").await;
    let s = &mut *session;
    // `ssn` is unreadable to the account: a view over it is refused whatever the case of the name.
    for column in ["ssn", "SSN", "Ssn"] {
        for table in [Some(t("users")), Some(t("USERS")), None] {
            let scope = scope_of(
                &["users", "v_ssn", "v_name"],
                vec![DeniedColumn {
                    table,
                    column: column.to_owned(),
                }],
            );
            assert!(
                read(s, scope.clone(), "SELECT id FROM v_ssn")
                    .await
                    .is_err(),
                "{column}"
            );
            assert!(
                read(s, scope.clone(), "SELECT id FROM v_name")
                    .await
                    .is_err(),
                "{column}"
            );
            assert!(
                read(s, scope, "SELECT ssn FROM users").await.is_err(),
                "{column}"
            );
        }
    }
    // Two columns that differ only in case: one is readable, so reading it is refused.
    let cased = |denied: &str| {
        scope_of(
            &["Cased"],
            vec![DeniedColumn {
                table: None,
                column: denied.to_owned(),
            }],
        )
    };
    let error = read(s, cased("AB"), "SELECT ab FROM app.\"Cased\"")
        .await
        .expect_err("readable twin");
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert!(
        read(s, cased("zz"), "SELECT ab FROM app.\"Cased\"")
            .await
            .is_ok()
    );
    // A grant for "Accounts" is not one for the table `accounts`.
    let wrong_case = scope_of(&["USERS"], vec![]);
    assert!(read(s, wrong_case, "SELECT id FROM users").await.is_err());
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_denied_column_on_a_child_is_judged_where_postgresql_checks_it() {
    let db = TestDb::new(&schema("A")).await;
    let mut session = db.agent("app").await;
    let s = &mut *session;
    let denied = |table: &str| {
        vec![DeniedColumn {
            table: Some(t(table)),
            column: "secret".to_owned(),
        }]
    };
    // The account can read `secret` on the parent only; the child's own privilege says nothing.
    for (child, parent, others) in [
        ("pt_1", "pt", &["pt", "pt_1"][..]),
        ("ih_top", "ih_top", &["ih_top", "ih_mid", "ih_leaf"][..]),
        ("ih_leaf", "ih_top", &["ih_top", "ih_mid", "ih_leaf"][..]),
        ("ih_mid", "ih_top", &["ih_top", "ih_mid", "ih_leaf"][..]),
    ] {
        let scope = scope_of(others, denied(child));
        let error = read(s, scope.clone(), &format!("SELECT secret FROM {parent}"))
            .await
            .expect_err(child);
        assert_eq!(
            error.code,
            ErrorCode::PermissionDenied,
            "{child}: {error:?}"
        );
        // An account that can read a restricted column is refused on the whole table, as for any
        // table, so naming other columns does not help.
        assert!(
            read(s, scope, &format!("SELECT id FROM {parent}"))
                .await
                .is_err(),
            "{child}"
        );
    }
}

const NON_ASCII: &str = r#"
CREATE SCHEMA app;
CREATE TABLE app.personnes (id integer, "ÉCOLE" text, "école" text, "naïve" text);
CREATE TABLE app."Équipe" (id integer, nom text);
INSERT INTO app.personnes VALUES (1, 'UP', 'low', 'n');
INSERT INTO app."Équipe" VALUES (1, 'x');
CREATE VIEW app.v_personnes AS SELECT id, "ÉCOLE" AS e FROM app.personnes;
GRANT USAGE ON SCHEMA app TO {reader};
GRANT SELECT (id, "école") ON app.personnes TO {reader};
GRANT SELECT ON app.v_personnes, app."Équipe" TO {reader};
"#;

#[tokio::test]
#[ignore = "needs a server"]
async fn names_outside_ascii_match_the_same_in_a_database_with_the_c_locale() {
    let db = TestDb::in_c_locale(NON_ASCII).await;
    let mut session = db.agent("app").await;
    let s = &mut *session;
    let denied = |table: Option<&str>, column: &str| {
        vec![DeniedColumn {
            table: table.map(t),
            column: column.to_owned(),
        }]
    };
    let scope = |denied| scope_of(&["personnes", "v_personnes", "Équipe"], denied);
    // Each spelling of the name finds the column, whichever case the server would fold to.
    for column in ["ÉCOLE", "école", "École"] {
        for table in [None, Some("personnes"), Some("PERSONNES")] {
            // Directly: the account can read "école", so a denial of the name is refused.
            let error = read(
                s,
                scope(denied(table, column)),
                "SELECT id FROM app.personnes",
            )
            .await
            .expect_err(column);
            assert_eq!(
                error.code,
                ErrorCode::PermissionDenied,
                "{column}: {error:?}"
            );
            // Through a view, over the column the account cannot read.
            assert!(
                read(
                    s,
                    scope(denied(table, column)),
                    "SELECT id FROM app.v_personnes"
                )
                .await
                .is_err(),
                "{column} through the view"
            );
        }
    }
    // Two spellings given together are both kept, and a name no table has refuses nothing.
    let both = vec![
        DeniedColumn {
            table: None,
            column: "ÉCOLE".to_owned(),
        },
        DeniedColumn {
            table: None,
            column: "école".to_owned(),
        },
    ];
    assert!(
        read(s, scope(both), "SELECT id FROM app.personnes")
            .await
            .is_err()
    );
    assert_eq!(
        read(
            s,
            scope(denied(None, "ÉCOLES")),
            "SELECT nom FROM app.\"Équipe\""
        )
        .await
        .expect("other name"),
        1
    );
}
