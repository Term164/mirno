#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Reviewed changes on PostgreSQL: what a preview says, what the writer does with an account of its
//! own, and what is left after a conflict, a refusal or a connection that went away. What it
//! shares with MySQL is in `change_scenarios`.

mod change_scenarios;
mod common;
mod pg_support;

use change_scenarios::{DEACTIVATE, Engine, cells};
use common::proxy::Proxy;
use mirno_contracts::{Cell, Dialect, ErrorCode, TableRef};
use mirno_drivers::{
    ChangeRequest, CommitOutcome, Credentials, DeniedColumn, Endpoint, NotApplied, Resolved,
    RowState, Session, SessionRole, WriteLimits,
};
use mirno_fixtures::Login;
use pg_support::{TestDb, credentials, endpoint, server};
use std::time::Duration;
use tokio_postgres::Client;

const LIMITS: WriteLimits = WriteLimits {
    lock: Duration::from_millis(300),
    write: Duration::from_secs(5),
    commit: Duration::from_secs(5),
    value_max_bytes: 4_096,
};

const SCHEMA: &str = "
CREATE SCHEMA app;
SET search_path = app;
CREATE TYPE plan AS ENUM ('free', 'paid');
CREATE DOMAIN short AS varchar(5) CHECK (VALUE <> 'never');
CREATE TABLE accounts (
  id int PRIMARY KEY, name text NOT NULL UNIQUE,
  status text NOT NULL CHECK (status IN ('active', 'inactive')),
  seats int, score float8, note text, picture bytea, secret text);
INSERT INTO accounts VALUES
  (104, 'Ana', 'active', 3, 1.5, NULL, '\\x00ff', 'SENTINEL-A'),
  (118, 'Bor', 'active', 5, 2.0, 'it''s', NULL, 'SENTINEL-B'),
  (203, 'Čo', 'active', 8, 0.1, '', NULL, NULL),
  (300, 'Dan', 'inactive', 1, 0.0, 'x', NULL, NULL);
CREATE TABLE members (
  team int NOT NULL, account text NOT NULL REFERENCES accounts (name) ON UPDATE CASCADE, role text,
  boss int REFERENCES accounts (id) DEFERRABLE INITIALLY DEFERRED,
  PRIMARY KEY (team, account));
INSERT INTO members VALUES (1, 'Ana', 'owner', 104), (1, 'Bor', 'user', 104), (2, 'Ana', 'user', NULL);
CREATE TABLE kinds (
  id uuid PRIMARY KEY, b bool, i2 smallint, i8 bigint, n numeric(12,3), n0 numeric, f4 real, f8 float8,
  vc varchar(5), ch char(4), d date, t time(3), tz timetz, ts timestamp(3), tsz timestamptz, iv interval,
  j json, jb jsonb, ip inet, net cidr, mac macaddr, cash money, p plan, dom short, tags text[], extra text);
INSERT INTO kinds VALUES ('00000000-0000-0000-0000-000000000001', true, 1, 9007199254740993, 1.5, 1e-30, 0.1, 0.1,
  'abc', 'ab', '2026-12-23', '09:00:00.123', '09:00:00+02', '2026-12-23 09:00:00.5', '2026-12-23 09:00:00+02', '1 mon 2 days 03:04:05',
  '{ \"a\": 1 }', '{\"b\": [1, 2]}', '10.0.0.1/8', '10.0.0.0/8', '08:00:2b:01:02:03', 12.5, 'free', 'dom', '{a,b}', NULL);
CREATE TABLE keyless (a text);
INSERT INTO keyless VALUES ('x');
CREATE TABLE floaty (k float8 PRIMARY KEY, v int);
INSERT INTO floaty VALUES (0.1, 1);
CREATE TABLE watched (id int PRIMARY KEY, v text);
INSERT INTO watched VALUES (1, 'x');
CREATE FUNCTION note() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RETURN NEW; END $$;
CREATE TRIGGER watched_changed AFTER UPDATE ON watched FOR EACH ROW EXECUTE FUNCTION note();
CREATE TABLE computed (id int PRIMARY KEY, v int, twice int GENERATED ALWAYS AS (v * 2) STORED);
CREATE VIEW active AS SELECT * FROM accounts WHERE status = 'active';
CREATE TABLE ruled (id int PRIMARY KEY, v int);
CREATE RULE silent AS ON UPDATE TO ruled DO INSTEAD NOTHING;
CREATE TABLE guarded (id int PRIMARY KEY, v int);
ALTER TABLE guarded ENABLE ROW LEVEL SECURITY;
CREATE TABLE parts (id int PRIMARY KEY, v int) PARTITION BY RANGE (id);
CREATE TABLE parts_1 PARTITION OF parts FOR VALUES FROM (1) TO (100);
CREATE TABLE parent (id int PRIMARY KEY, v int);
CREATE TABLE child (PRIMARY KEY (id)) INHERITS (parent);
CREATE UNLOGGED TABLE quick (id int PRIMARY KEY, v int);
CREATE FUNCTION fine(v int) RETURNS bool LANGUAGE sql IMMUTABLE AS 'SELECT v > 0';
CREATE TABLE judged (id int PRIMARY KEY, v int CHECK (fine(v)));
INSERT INTO judged VALUES (1, 1);
CREATE FUNCTION doubled(v int) RETURNS int LANGUAGE sql IMMUTABLE AS 'SELECT v * 2';
CREATE TABLE indexed (id int PRIMARY KEY, v int);
CREATE INDEX ON indexed (doubled(v));
CREATE TABLE \"Odd \"\"name\" (\"the key\" int PRIMARY KEY, \"a \"\"b\" text);
INSERT INTO \"Odd \"\"name\" VALUES (1, 'x');
CREATE TABLE covering (id int, v text, PRIMARY KEY (id) INCLUDE (v));
INSERT INTO covering VALUES (1, 'x');
CREATE TABLE many (id int PRIMARY KEY, v int);
INSERT INTO many SELECT i, i FROM generate_series(1, 101) i;
CREATE TABLE filled (
  id int GENERATED ALWAYS AS IDENTITY PRIMARY KEY, name text, made timestamptz NOT NULL DEFAULT now(),
  token uuid DEFAULT gen_random_uuid(), seats int DEFAULT 3, note text);
CREATE TABLE numbered (id bigserial PRIMARY KEY, v text);
CREATE TABLE staff (id int PRIMARY KEY, boss int REFERENCES staff (id) ON DELETE SET NULL);
INSERT INTO staff VALUES (1, 1), (2, 1), (3, 2), (4, 3);
CREATE TABLE owners (id int PRIMARY KEY);
CREATE TABLE owned (id int PRIMARY KEY, owner int REFERENCES owners (id) ON DELETE CASCADE);
INSERT INTO owners VALUES (1), (2);
INSERT INTO owned VALUES (1, 1);
CREATE TABLE sorts AS SELECT * FROM kinds;
ALTER TABLE sorts DROP tags;
ALTER TABLE sorts ADD PRIMARY KEY (id);
GRANT USAGE ON SCHEMA app TO {reader};
GRANT SELECT ON ALL TABLES IN SCHEMA app TO {reader};
REVOKE SELECT ON accounts FROM {reader};
GRANT SELECT (id, name, status, seats, score, note, picture) ON accounts TO {reader};
";

fn request(text: &str) -> ChangeRequest {
    change_scenarios::request(Dialect::Postgres, text)
}

struct Db {
    base: TestDb,
    writer: Login,
    rows: Login,
}

impl Db {
    async fn admin(&self) -> Client {
        let client = self.base.admin().await;
        client.batch_execute("SET search_path = app").await.unwrap();
        client
    }
}

impl Engine for Db {
    type Dump = Vec<String>;
    /// A connection with a transaction that holds the row.
    type Held = Client;

    const DIALECT: Dialect = Dialect::Postgres;
    const LIMITS: WriteLimits = LIMITS;
    const STOPPED_ANSWERING_WITHIN: Duration = Duration::from_secs(8);
    const LIST_INACTIVE: &'static str =
        "SELECT string_agg(id::text, ',' ORDER BY id) FROM accounts WHERE status = 'inactive'";
    const RESTORE_ROW_118: &'static str =
        "UPDATE accounts SET status = 'active', picture = NULL WHERE id = 118";

    async fn new() -> Self {
        let mut base = TestDb::new(SCHEMA).await;
        let writer = base.login_role("").await;
        let rows = base.login_role("").await;
        let this = Self { base, writer, rows };
        this.sql(&format!(
            "GRANT USAGE ON SCHEMA app TO {0}, {1}; \
             GRANT SELECT, UPDATE ON ALL TABLES IN SCHEMA app TO {0}; \
             GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA app TO {1}; \
             GRANT USAGE ON ALL SEQUENCES IN SCHEMA app TO {1}",
            this.writer.user, this.rows.user
        ))
        .await;
        this
    }

    fn writer_login(&self) -> &Login {
        &self.writer
    }

    fn row_login(&self) -> &Login {
        &self.rows
    }

    async fn reader(&self) -> Box<dyn Session> {
        self.base.open("app", SessionRole::Console).await.unwrap()
    }

    fn endpoint(&self, login: &Login, port: Option<u16>) -> Endpoint {
        let mut server = endpoint(&self.base.name, Some("app"), login);
        if let Some(port) = port {
            server.port = port;
        }
        Endpoint::Postgres(server)
    }

    fn credentials(&self, login: &Login) -> Credentials {
        credentials(login)
    }

    async fn sql(&self, text: &str) {
        self.admin().await.batch_execute(text).await.unwrap();
    }

    async fn value(&self, text: &str) -> Option<String> {
        self.admin()
            .await
            .query_one(text, &[])
            .await
            .unwrap()
            .get(0)
    }

    /// Every row of a table as the server writes it.
    async fn dump(&self, table: &str) -> Vec<String> {
        self.admin()
            .await
            .query(&format!("SELECT t::text FROM {table} t ORDER BY 1"), &[])
            .await
            .unwrap()
            .iter()
            .map(|row| row.get(0))
            .collect()
    }

    fn deactivate_sql(&self) -> String {
        r#"UPDATE "app"."accounts" SET "status" = $1 WHERE "id" = $2"#.to_owned()
    }

    async fn proxy(&self) -> Proxy {
        Proxy::start(&server().host, server().port).await
    }

    fn conflicting_edits() -> &'static [(&'static str, RowState, &'static [&'static str])] {
        &[
            // Someone else already gave the row the new value.
            (
                "UPDATE accounts SET status = 'inactive' WHERE id = 118",
                RowState::After,
                &["status"],
            ),
            // Another column of the row, and one that is only ever compared.
            (
                "UPDATE accounts SET picture = '\\x01' WHERE id = 118",
                RowState::Other,
                &["picture"],
            ),
            (
                "DELETE FROM members; DELETE FROM accounts WHERE id = 118",
                RowState::Other,
                &[],
            ),
        ]
    }

    fn alterations() -> &'static [(&'static str, &'static str)] {
        &[
            (
                "ALTER TABLE accounts ADD extra int",
                "ALTER TABLE accounts DROP extra",
            ),
            (
                "ALTER TABLE accounts ADD CONSTRAINT few CHECK (seats < 100)",
                "ALTER TABLE accounts DROP CONSTRAINT few",
            ),
            (
                "CREATE TRIGGER t BEFORE UPDATE ON accounts FOR EACH ROW EXECUTE FUNCTION note()",
                "DROP TRIGGER t ON accounts",
            ),
            (
                "ALTER TABLE accounts RENAME status TO state",
                "ALTER TABLE accounts RENAME state TO status",
            ),
            (
                "ALTER TABLE accounts RENAME TO people",
                "ALTER TABLE people RENAME TO accounts",
            ),
        ]
    }

    fn refused_changes() -> &'static [(&'static str, &'static str)] {
        &[
            ("UPDATE keyless SET a = 'y'", "no primary key"),
            ("UPDATE floaty SET v = 2", "does not name a row for certain"),
            ("UPDATE watched SET v = 'y'", "has a trigger"),
            ("UPDATE computed SET v = 1", "generated column"),
            ("UPDATE active SET note = 'y'", "is a view"),
            ("UPDATE ruled SET v = 1", "has a rule"),
            ("UPDATE guarded SET v = 1", "row security"),
            ("UPDATE parts SET v = 1", "partitioned"),
            ("UPDATE parts_1 SET v = 1", "partitioned"),
            ("UPDATE parent SET v = 1", "inherited"),
            ("UPDATE child SET v = 1", "inherited"),
            ("UPDATE quick SET v = 1", "not kept after a crash"),
            (
                "UPDATE judged SET v = 2",
                "functions written for this database",
            ),
            (
                "UPDATE indexed SET v = 2",
                "functions written for this database",
            ),
            ("UPDATE accounts SET id = 1", "part of the primary key"),
            (
                "UPDATE accounts SET name = 'x' WHERE id = 104",
                "members refers to name",
            ),
            ("UPDATE accounts SET picture = NULL", "cannot show in full"),
            ("UPDATE accounts SET secret = 'x'", "may not see secret"),
            ("UPDATE accounts SET missing = 1", "does not have"),
            ("UPDATE nowhere SET v = 1", "was not found"),
            ("UPDATE pg_class SET relname = 'x'", "system relation"),
            ("UPDATE pg_catalog.pg_class SET relname = 'x'", "system"),
            (
                "UPDATE accounts SET status = 'active' WHERE id = 1",
                "No row matches",
            ),
            (
                "UPDATE accounts SET status = 'inactive' WHERE id = 300",
                "already",
            ),
            ("UPDATE many SET v = 0", "more than 100 rows"),
        ]
    }

    fn refused_values() -> &'static [(&'static str, &'static str)] {
        &[
            ("UPDATE kinds SET vc = 'abcdef'", "longer than vc allows"),
            ("UPDATE kinds SET ch = 'abcde'", "longer than ch allows"),
            ("UPDATE kinds SET dom = 'toolong'", "longer than dom allows"),
            (
                "UPDATE kinds SET dom = 'never'",
                "could not run that statement",
            ),
            ("UPDATE kinds SET n = 12345678901", "out of range"),
            ("UPDATE kinds SET i2 = 40000", "out of range"),
            ("UPDATE kinds SET p = 'gold'", "wrong format"),
            ("UPDATE kinds SET jb = '{'", "stopped the statement"),
            ("UPDATE kinds SET tags = '{c}'", "cannot show in full"),
            ("UPDATE kinds SET b = 1", "type that does not fit"),
            ("UPDATE kinds SET i2 = 'a' || 'b'", "type that does not fit"),
        ]
    }

    fn refused_rows() -> &'static [(&'static str, &'static str)] {
        &[
            ("DELETE FROM accounts WHERE id = 300", "cannot show in full"),
            ("DELETE FROM owners", "Rows of owned refer"),
            (
                "INSERT INTO accounts (id, name, status) VALUES (1, 'x', 'active')",
                "cannot show in full",
            ),
            ("DELETE FROM kinds", "cannot show in full"),
            ("DELETE FROM keyless", "no primary key"),
            ("DELETE FROM watched", "has a trigger"),
            (
                "INSERT INTO computed (id, v) VALUES (1, 1)",
                "generated column",
            ),
            (
                "INSERT INTO judged (id, v) VALUES (2, 2)",
                "functions written for this database",
            ),
            ("INSERT INTO staff (boss) VALUES (1)", "id needs a value"),
            ("INSERT INTO staff (id) VALUES (1)", "exists already"),
            (
                "INSERT INTO staff (id, nothing) VALUES (9, 1)",
                "does not have",
            ),
            (
                "INSERT INTO filled (seats) VALUES (99999999999)",
                "out of range",
            ),
            ("DELETE FROM many", "more than 100 rows"),
            ("DELETE FROM staff WHERE id = 99", "No row matches"),
        ]
    }

    async fn prepare_rules(&self) {}

    fn rule_breaks() -> &'static [(&'static str, &'static str, Option<&'static str>)] {
        &[
            (
                "UPDATE accounts SET status = 'gone' WHERE id = 104",
                "CHECK",
                None,
            ),
            (
                "UPDATE accounts SET status = NULL WHERE id = 104",
                "NOT NULL",
                None,
            ),
        ]
    }

    async fn hold_a_row(&self) -> Client {
        let other = self.admin().await;
        other
            .batch_execute("BEGIN; UPDATE accounts SET note = 'z' WHERE id = 104")
            .await
            .unwrap();
        other
    }

    async fn let_go(held: Client) {
        held.batch_execute("COMMIT").await.unwrap();
    }

    async fn others_are_kept_out(&self) {
        let other = self.admin().await;
        other
            .batch_execute("SET lock_timeout = '200ms'")
            .await
            .unwrap();
        for blocked in [
            "UPDATE accounts SET note = 'z' WHERE id = 104",
            "ALTER TABLE accounts ADD late int",
            "CREATE TRIGGER late BEFORE UPDATE ON accounts FOR EACH ROW EXECUTE FUNCTION note()",
            "CREATE TABLE late (a text REFERENCES accounts (name))",
        ] {
            let error = other.batch_execute(blocked).await.unwrap_err();
            assert_eq!(error.code().unwrap().code(), "55P03", "{blocked}");
        }
        // Other rows of the same table are free.
        other
            .batch_execute("UPDATE accounts SET note = 'z' WHERE id = 203")
            .await
            .unwrap();
    }

    async fn end_writers(&self) {
        let admin = self.admin().await;
        admin
            .execute(
                "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE usename = $1",
                &[&self.writer.user],
            )
            .await
            .unwrap();
    }

    fn after_lost_connection(outcome: &CommitOutcome) {
        assert!(matches!(outcome, CommitOutcome::NotCommitted(_)));
    }

    async fn rows_are_free(&self) {
        self.sql("SET lock_timeout = '2s'; UPDATE accounts SET note = NULL WHERE id = 104")
            .await;
    }
}

scenarios!(Db:
    a_change_is_fixed_written_and_taken_back,
    values_a_column_would_not_take_are_refused_before_a_review,
    tables_whose_changes_reach_further_are_refused,
    a_row_that_changed_since_the_review_stops_everything,
    a_table_that_was_altered_since_the_review_is_left_alone,
    nobody_can_write_the_rows_or_alter_the_table_between_the_check_and_the_commit,
    a_writer_waits_for_another_one_and_then_sees_what_it_left,
    of_two_approvals_of_the_same_rows_one_wins,
    a_change_is_undone_when_nobody_commits_it,
    a_connection_that_ends_before_the_commit_leaves_nothing,
    values_that_break_a_rule_are_undone_with_the_reason,
    a_writer_of_another_database_is_refused,
    a_commit_whose_answer_is_lost_is_not_known_to_have_happened,
    an_answer_that_comes_late_is_still_heard,
    a_server_that_stops_answering_does_not_hold_the_caller,
    a_statement_that_was_changed_after_the_review_is_not_run,
    deleted_rows_come_back_exactly_as_they_were,
    an_added_row_is_known_with_everything_the_server_filled_in,
    a_row_whose_key_is_the_next_number_can_be_added,
    rows_that_cannot_be_added_or_put_back_are_refused_before_a_review,
    a_row_that_changed_since_is_neither_deleted_nor_taken_back,
    a_rule_about_other_rows_undoes_the_change,
    an_account_for_updates_alone_adds_and_deletes_nothing,
    added_rows_are_found_after_a_commit_whose_answer_is_lost,
);

#[tokio::test]
#[ignore = "needs a server"]
async fn every_scalar_type_goes_there_and_back_unchanged() {
    let db = Db::new().await;
    let before = db.dump("kinds").await;
    for (assignment, stored) in [
        ("b = false", "f"),
        ("i2 = -32768", "-32768"),
        ("i8 = i8 + 2", "9007199254740995"),
        ("n = 2.71828", "2.718"),
        (
            "n0 = 12345678901234567890.123456789",
            "12345678901234567890.123456789",
        ),
        ("f4 = 0.3", "0.3"),
        ("f8 = 'NaN'", "NaN"),
        ("f8 = 1e300", "1e+300"),
        ("vc = 'abcde'", "abcde"),
        ("vc = 'abc     '", "abc  "),
        ("ch = 'z'", "z   "),
        ("d = '0044-03-15 BC'", "0044-03-15 BC"),
        ("d = d + 1", "2026-12-24"),
        ("t = '23:59:59.9996'", "24:00:00"),
        ("tz = '10:00:00-03:30'", "10:00:00-03:30"),
        ("ts = '2026-12-31 23:59:59.4567'", "2026-12-31 23:59:59.457"),
        ("ts = 'infinity'", "infinity"),
        ("tsz = '2026-06-01 12:00:00+02'", "2026-06-01 10:00:00+00"),
        ("iv = '-1 year 3 days'", "P-1Y3D"),
        ("j = '{ \"z\":  2 }'", "{ \"z\":  2 }"),
        ("jb = '{ \"z\":  2 }'", "{\"z\": 2}"),
        ("ip = '192.168.0.1'", "192.168.0.1"),
        ("net = '192.168.0.0/16'", "192.168.0.0/16"),
        ("mac = '08:00:2b:01:02:04'", "08:00:2b:01:02:04"),
        ("cash = 99.99", "$99.99"),
        ("p = 'paid'", "paid"),
        ("dom = 'new'", "new"),
        ("extra = ''", ""),
        ("n0 = n * 2", "3.000"),
    ] {
        let set = db.ready(&format!("UPDATE kinds SET {assignment}")).await;
        let column = &set.changed_columns[0];
        assert_eq!(
            db.write(&set).await,
            CommitOutcome::Committed,
            "{assignment}"
        );
        let sql = format!(
            "SET TimeZone = 'UTC'; SET IntervalStyle = 'iso_8601'; SELECT format('%s', {column}) FROM kinds"
        );
        let answers = db.admin().await.simple_query(&sql).await.unwrap();
        let now = answers.iter().find_map(|message| match message {
            tokio_postgres::SimpleQueryMessage::Row(row) => row.get(0).map(str::to_owned),
            _ => None,
        });
        assert_eq!(now.as_deref(), Some(stored), "{assignment}");
        assert_eq!(db.states(&set).await, [RowState::After], "{assignment}");
        assert_eq!(db.write(&set.inverse()).await, CommitOutcome::Committed);
        assert_eq!(db.dump("kinds").await, before, "{assignment}");
        // Every kind can be emptied and filled again.
        if cells(&set.rows[0].before) != [Cell::Null] {
            let set = db.ready(&format!("UPDATE kinds SET {column} = NULL")).await;
            assert_eq!(db.write(&set).await, CommitOutcome::Committed);
            assert_eq!(db.write(&set.inverse()).await, CommitOutcome::Committed);
            assert_eq!(db.dump("kinds").await, before, "{column}");
        }
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn names_with_quotes_and_included_key_columns_are_handled() {
    let db = Db::new().await;
    let set = db
        .ready(r#"UPDATE "Odd ""name" SET "a ""b" = 'y' WHERE "the key" = 1"#)
        .await;
    assert_eq!(db.write(&set).await, CommitOutcome::Committed);
    assert_eq!(db.dump(r#""Odd ""name""#).await, ["(1,y)"]);
    let set = db.ready("UPDATE covering SET v = 'y'").await;
    assert_eq!(set.key_columns, ["id"]);
    assert_eq!(db.write(&set).await, CommitOutcome::Committed);
    let set = db
        .ready("UPDATE members m SET role = m.account || '!' WHERE m.team = 1")
        .await;
    assert_eq!(set.key_columns, ["team", "account"]);
    assert_eq!(db.write(&set).await, CommitOutcome::Committed);
}

#[tokio::test]
#[ignore = "needs a server"]
async fn conditions_of_a_change_are_held_to_the_scope_and_to_built_in_functions() {
    let db = Db::new().await;
    let mut session = db.reader().await;
    let mut asked = request("UPDATE accounts SET note = 'y' WHERE secret = 'x'");
    asked.scope.denied_columns = vec![DeniedColumn {
        table: Some(TableRef {
            schema: "app".to_owned(),
            name: "accounts".to_owned(),
        }),
        column: "secret".to_owned(),
    }];
    let error = session.resolve_change(asked.clone()).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    // The same change without that column in its text is fine, whatever Mirno compares itself.
    asked.statement = mirno_policy::read_change(
        Dialect::Postgres,
        "UPDATE accounts SET note = 'y' WHERE id = 104",
    )
    .unwrap();
    assert!(matches!(
        session.resolve_change(asked).await.unwrap(),
        Resolved::Ready { .. }
    ));

    db.sql("CREATE FUNCTION app.lower(int) RETURNS text LANGUAGE sql AS 'SELECT ''x''::text'")
        .await;
    let error = session
        .resolve_change(request("UPDATE accounts SET note = lower(name)"))
        .await
        .unwrap_err();
    assert!(error.message.contains("function"), "{}", error.message);
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_deferred_rule_is_checked_before_the_commit() {
    let db = Db::new().await;
    let set = db
        .ready("UPDATE members SET boss = 999 WHERE team = 2")
        .await;
    let outcome = db.writer(&set).await.apply().await;
    let Err(NotApplied::Failed(error)) = outcome else {
        panic!("{outcome:?}");
    };
    assert!(error.message.contains("FOREIGN KEY"), "{}", error.message);
}

#[tokio::test]
#[ignore = "needs a server"]
async fn an_account_that_can_do_more_than_change_rows_is_refused() {
    let mut db = Db::new().await;
    db.check(&db.writer).await.unwrap();
    let name = db.writer.user.clone();
    for (give, take, part) in [
        (
            "ALTER ROLE {w} CREATEROLE",
            "ALTER ROLE {w} NOCREATEROLE",
            "administrative",
        ),
        (
            "ALTER ROLE {w} BYPASSRLS",
            "ALTER ROLE {w} NOBYPASSRLS",
            "administrative",
        ),
        (
            "GRANT pg_monitor TO {w}",
            "REVOKE pg_monitor FROM {w}",
            "built-in role",
        ),
        (
            "GRANT CREATE ON SCHEMA app TO {w}",
            "REVOKE CREATE ON SCHEMA app FROM {w}",
            "more than read and update",
        ),
        (
            "GRANT TRIGGER ON accounts TO {w}",
            "REVOKE TRIGGER ON accounts FROM {w}",
            "more than read and update",
        ),
        (
            "GRANT INSERT ON many TO {w}",
            "REVOKE INSERT ON many FROM {w}",
            "more than read and update",
        ),
        (
            "GRANT DELETE ON many TO {w}",
            "REVOKE DELETE ON many FROM {w}",
            "more than read and update",
        ),
        (
            "GRANT pg_write_all_data TO {w}",
            "REVOKE pg_write_all_data FROM {w}",
            "built-in role",
        ),
        (
            "GRANT TRUNCATE ON many TO {w}",
            "REVOKE TRUNCATE ON many FROM {w}",
            "more than read and update",
        ),
        (
            "GRANT UPDATE ON pg_catalog.pg_class TO {w}",
            "REVOKE UPDATE ON pg_catalog.pg_class FROM {w}",
            "more than read and update",
        ),
        (
            "ALTER TABLE many OWNER TO {w}",
            "ALTER TABLE many OWNER TO postgres",
            "more than read and update",
        ),
    ] {
        db.sql(&give.replace("{w}", &name)).await;
        let error = db.check(&db.writer).await.unwrap_err();
        assert!(error.message.contains(part), "{give}: {}", error.message);
        assert_eq!(error.code, ErrorCode::CapabilityDisabled);
        db.sql(&take.replace("{w}", &name)).await;
    }
    db.sql(&format!("GRANT pg_read_all_data TO {name}")).await;
    db.check(&db.writer).await.unwrap();

    // An account that only reads can sign in, and the server stops it.
    let set = db.ready(DEACTIVATE).await;
    let reader = db.base.reader.clone();
    let mut writer = db.open_as(&reader, &set, LIMITS).await.unwrap();
    let Err(NotApplied::Failed(error)) = writer.apply().await else {
        panic!("a reader wrote");
    };
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    // Nor is a missing right on the schema taken for a change of the table.
    let outsider = db.base.login_role("").await;
    let mut writer = db.open_as(&outsider, &set, LIMITS).await.unwrap();
    let Err(NotApplied::Failed(error)) = writer.apply().await else {
        panic!("an account without rights wrote, or the table was blamed");
    };
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    let stranger = db.base.login_role("SUPERUSER").await;
    assert!(db.open_as(&stranger, &set, LIMITS).await.is_err());
}

#[tokio::test]
#[ignore = "needs a server"]
async fn column_rights_are_enough_and_the_settings_of_the_account_do_not_matter() {
    let mut db = Db::new().await;
    let narrow = db.base.login_role("").await;
    db.sql(&format!(
        "GRANT USAGE ON SCHEMA app TO {0};
         GRANT SELECT (id, name, status, seats, score, note, picture), UPDATE (status) ON accounts TO {0};
         ALTER ROLE {0} SET synchronous_commit = off;
         ALTER ROLE {0} SET DateStyle = 'SQL, DMY';
         ALTER ROLE {0} SET extra_float_digits = 0;
         ALTER ROLE {0} SET search_path = public",
        narrow.user
    ))
    .await;
    let set = db.ready(DEACTIVATE).await;
    let mut writer = db.open_as(&narrow, &set, LIMITS).await.unwrap();
    writer.apply().await.unwrap();
    assert_eq!(writer.commit().await, CommitOutcome::Committed);

    db.sql(&format!(
        "ALTER ROLE {} SET session_replication_role = replica",
        narrow.user
    ))
    .await;
    let mut writer = db.open_as(&narrow, &set.inverse(), LIMITS).await.unwrap();
    assert!(matches!(writer.apply().await, Err(NotApplied::Failed(_))));
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_database_that_is_not_utf8_offers_no_changes() {
    let base =
        TestDb::in_sql_ascii("CREATE SCHEMA app; GRANT USAGE ON SCHEMA app TO {reader}").await;
    let session = base.open("app", SessionRole::Console).await.unwrap();
    let capabilities = session.capabilities();
    assert!(
        capabilities
            .transactional_writes
            .reason()
            .unwrap()
            .contains("UTF8")
    );
}
