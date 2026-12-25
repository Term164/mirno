#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Reviewed changes on MySQL: what a preview says, what the writer does with an account of its
//! own, and what is left after a conflict, a refusal or a connection that went away. What it
//! shares with PostgreSQL is in `change_scenarios`.

mod change_scenarios;
mod common;
mod my_support;

use change_scenarios::{DEACTIVATE, Engine, cells};
use common::proxy::Proxy;
use mirno_contracts::{Cell, Dialect, ErrorCode, TableRef};
use mirno_drivers::{
    ChangeRequest, CommitOutcome, Credentials, DeniedColumn, Endpoint, NotApplied, Resolved,
    RowState, Session, SessionRole, WriteLimits,
};
use mirno_fixtures::Login;
use my_support::{Scratch, credentials, endpoint_for, servers};
use mysql_async::{Conn, prelude::Queryable};
use std::time::Duration;

const LIMITS: WriteLimits = WriteLimits {
    lock: Duration::from_secs(1),
    write: Duration::from_secs(5),
    commit: Duration::from_secs(5),
    value_max_bytes: 4_096,
};

const SCHEMA: &str = "
CREATE TABLE accounts (
  id int PRIMARY KEY, name varchar(40) NOT NULL UNIQUE,
  status varchar(10) NOT NULL, seats int, score double, note text, picture blob, secret text,
  CONSTRAINT known CHECK (status IN ('active', 'inactive')));;
INSERT INTO accounts VALUES
  (104, 'Ana', 'active', 3, 1.5, NULL, x'00ff', 'SENTINEL-A'),
  (118, 'Bor', 'active', 5, 2.0, 'it''s', NULL, 'SENTINEL-B'),
  (203, 'Čo', 'active', 8, 0.1, '', NULL, NULL),
  (300, 'Dan', 'inactive', 1, 0.0, 'x', NULL, NULL);;
CREATE TABLE members (
  team int NOT NULL, account varchar(40) NOT NULL, role text, boss int,
  PRIMARY KEY (team, account),
  FOREIGN KEY (account) REFERENCES accounts (name) ON UPDATE CASCADE,
  FOREIGN KEY (boss) REFERENCES accounts (id));;
INSERT INTO members VALUES (1, 'Ana', 'owner', 104), (1, 'Bor', 'user', 104), (2, 'Ana', 'user', NULL);;
CREATE TABLE kinds (
  id bigint unsigned PRIMARY KEY, b bool, bt bit(1), bits bit(12), i1 tinyint, i2 smallint unsigned,
  i3 mediumint, i8 bigint, u8 bigint unsigned, n decimal(12,3), nu decimal(6,2) unsigned, f4 float,
  f8 double, y year, vc varchar(5), ch char(4), l1 varchar(20) CHARACTER SET latin1,
  u3 varchar(20) CHARACTER SET utf8mb3, tt tinytext, e enum('free','it''s','Čo'), st set('a','b'),
  d date, t time(3), dt datetime(3), ts timestamp(3) NULL, j json, bin varbinary(5), extra text);;
INSERT INTO kinds VALUES (18446744073709551615, true, b'1', b'101', 1, 1, 1, 9007199254740993,
  18446744073709551615, 1.5, 2.25, 0.1, 0.1, 2026, 'abc', 'ab', 'é', 'č', 'a\\\\b''\"', 'free', 'a',
  '2026-12-23', '09:00:00.123', '2026-12-23 09:00:00.5', '2026-12-23 09:00:00', '{\"b\": [1, 2]}', x'00', NULL);;
CREATE TABLE keyless (a int);;
INSERT INTO keyless VALUES (1);;
CREATE TABLE floaty (k double PRIMARY KEY, v int);;
CREATE TABLE binary_key (k binary(4) PRIMARY KEY, v int);;
CREATE TABLE computed (id int PRIMARY KEY, v int, twice int GENERATED ALWAYS AS (v * 2) STORED);;
CREATE VIEW active AS SELECT * FROM accounts WHERE status = 'active';;
CREATE TABLE loose (id int PRIMARY KEY, v int) ENGINE = MyISAM;;
INSERT INTO loose VALUES (1, 1);;
CREATE TABLE audit (id int AUTO_INCREMENT PRIMARY KEY, what text);;
CREATE TABLE watched (id int PRIMARY KEY, v text);;
INSERT INTO watched VALUES (1, 'x'), (2, 'x');;
CREATE TRIGGER watched_changed AFTER UPDATE ON watched FOR EACH ROW INSERT INTO audit (what) VALUES (NEW.v);;
CREATE TABLE bent (id int PRIMARY KEY, v text, w int);;
INSERT INTO bent VALUES (1, 'x', 1);;
CREATE TRIGGER bent_changed BEFORE UPDATE ON bent FOR EACH ROW SET NEW.w = OLD.w + 1;;
CREATE TABLE harmless (id int PRIMARY KEY, v text);;
INSERT INTO harmless VALUES (1, 'x');;
CREATE TRIGGER harmless_changed BEFORE UPDATE ON harmless FOR EACH ROW SET NEW.v = TRIM(NEW.v);;
CREATE TABLE refusing (id int PRIMARY KEY, v text);;
INSERT INTO refusing VALUES (1, 'x');;
CREATE TRIGGER refusing_changed BEFORE UPDATE ON refusing FOR EACH ROW
  SIGNAL SQLSTATE '45000' SET MESSAGE_TEXT = 'SENTINEL-T';;
CREATE TABLE stamped (id int PRIMARY KEY, v int,
  seen timestamp(3) NULL ON UPDATE CURRENT_TIMESTAMP(3),
  noted datetime NULL ON UPDATE CURRENT_TIMESTAMP);;
INSERT INTO stamped VALUES (1, 1, NULL, '2020-01-01 00:00:00'), (2, 5, NULL, NULL);;
CREATE TABLE parts (id int PRIMARY KEY, v int) PARTITION BY RANGE (id) (
  PARTITION low VALUES LESS THAN (10), PARTITION high VALUES LESS THAN MAXVALUE);;
INSERT INTO parts VALUES (1, 1), (11, 1);;
CREATE TABLE `Odd ``name` (`the key` int PRIMARY KEY, `a ``b` text);;
INSERT INTO `Odd ``name` VALUES (1, 'x');;
CREATE TABLE partly (id int PRIMARY KEY, v int, secret int NOT NULL DEFAULT 0);;
INSERT INTO partly VALUES (1, 1, 0);;
CREATE TRIGGER partly_changed BEFORE UPDATE ON partly FOR EACH ROW SET NEW.secret = OLD.secret + 1;;
CREATE TABLE cased (k varchar(10) PRIMARY KEY, v int);;
INSERT INTO cased VALUES ('Ana', 1), ('ber', 1);;
CREATE TABLE hidden_key (id int PRIMARY KEY, v int);;
INSERT INTO hidden_key VALUES (1, 1);;
CREATE TABLE filled (
  id int AUTO_INCREMENT PRIMARY KEY, name varchar(40),
  made timestamp(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3), token varchar(40) DEFAULT (UUID()),
  seats int DEFAULT 3, note text);;
CREATE TABLE numbered (id bigint AUTO_INCREMENT PRIMARY KEY, v text);;
CREATE TABLE staff (id int PRIMARY KEY, boss int, FOREIGN KEY (boss) REFERENCES staff (id) ON DELETE SET NULL);;
INSERT INTO staff VALUES (1, 1), (2, 1), (3, 2), (4, 3);;
CREATE TABLE owners (id int PRIMARY KEY);;
CREATE TABLE owned (id int PRIMARY KEY, owner int, FOREIGN KEY (owner) REFERENCES owners (id) ON DELETE CASCADE);;
INSERT INTO owners VALUES (1), (2);;
INSERT INTO owned VALUES (1, 1);;
CREATE TABLE sorts (PRIMARY KEY (id)) AS SELECT * FROM kinds;;
ALTER TABLE sorts DROP COLUMN bin, DROP COLUMN st;;
CREATE TABLE many (id int PRIMARY KEY, v int);;
INSERT INTO many WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 101) SELECT i, i FROM n
";

const TABLES: [&str; 22] = [
    "owners",
    "owned",
    "filled",
    "numbered",
    "staff",
    "sorts",
    "accounts",
    "members",
    "kinds",
    "keyless",
    "floaty",
    "binary_key",
    "computed",
    "active",
    "loose",
    "watched",
    "bent",
    "harmless",
    "refusing",
    "stamped",
    "parts",
    "many",
];

fn request(text: &str) -> ChangeRequest {
    change_scenarios::request(Dialect::Mysql, text)
}

struct Db {
    base: Scratch,
    writer: Login,
    rows: Login,
}

impl Db {
    async fn give(&self, login: &Login, right: &str) {
        self.base
            .grant(&format!("GRANT {right} TO '{}'@'%'", login.user))
            .await;
    }

    async fn take(&self, login: &Login, right: &str) {
        self.base
            .grant(&format!("REVOKE {right} FROM '{}'@'%'", login.user))
            .await;
    }
}

impl Engine for Db {
    type Dump = Vec<Vec<Option<String>>>;
    /// A connection with a transaction that holds the row.
    type Held = Conn;

    const DIALECT: Dialect = Dialect::Mysql;
    const LIMITS: WriteLimits = LIMITS;
    const STOPPED_ANSWERING_WITHIN: Duration = Duration::from_secs(12);
    const LIST_INACTIVE: &'static str =
        "SELECT GROUP_CONCAT(id ORDER BY id) FROM accounts WHERE status = 'inactive'";
    const RESTORE_ROW_118: &'static str =
        "UPDATE accounts SET status = 'active', picture = NULL, note = 'it''s' WHERE id = 118";

    async fn new() -> Self {
        let mut base = Scratch::bare().await;
        base.admin_script(SCHEMA).await;
        for table in TABLES.iter().chain(&["`Odd ``name`", "cased"]) {
            base.grant(&format!(
                "GRANT SELECT ON `{{db}}`.{table} TO '{{user}}'@'%'"
            ))
            .await;
        }
        for right in [
            "GRANT SELECT (id, v) ON `{db}`.partly TO '{user}'@'%'",
            "GRANT SELECT (v) ON `{db}`.hidden_key TO '{user}'@'%'",
            "GRANT SELECT ON performance_schema.metadata_locks TO '{user}'@'%'",
        ] {
            base.grant(right).await;
        }
        let writer = base.another_login().await;
        let rows = base.another_login().await;
        let this = Self { base, writer, rows };
        this.give(&this.rows, "SELECT, INSERT, UPDATE, DELETE ON `{db}`.*")
            .await;
        this.give(&this.rows, "SELECT ON performance_schema.metadata_locks")
            .await;
        this.give(&this.writer, "SELECT, UPDATE ON `{db}`.*").await;
        this.give(&this.writer, "SELECT ON performance_schema.metadata_locks")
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
        self.base.open(SessionRole::Console).await.unwrap()
    }

    fn endpoint(&self, login: &Login, port: Option<u16>) -> Endpoint {
        let mut server = endpoint_for(&servers(), &self.base.database, &login.user);
        if let Some(port) = port {
            server.port = port;
        }
        Endpoint::Mysql(server)
    }

    fn credentials(&self, login: &Login) -> Credentials {
        credentials(login)
    }

    async fn sql(&self, text: &str) {
        self.base.admin_script(text).await;
    }

    async fn value(&self, text: &str) -> Option<String> {
        self.base.admin_text(text).await[0][0].clone()
    }

    async fn dump(&self, table: &str) -> Vec<Vec<Option<String>>> {
        self.base
            .admin_text(&format!("SELECT * FROM {table} ORDER BY 1, 2"))
            .await
    }

    fn deactivate_sql(&self) -> String {
        format!(
            "UPDATE `{}`.`accounts` SET `status` = ? WHERE `id` = ?",
            self.base.database
        )
    }

    async fn proxy(&self) -> Proxy {
        let servers = servers();
        Proxy::start(&servers.mysql.host, servers.mysql.port).await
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
                "UPDATE accounts SET picture = x'01' WHERE id = 118",
                RowState::Other,
                &["picture"],
            ),
            // Only the case differs, which the collation does not see.
            (
                "UPDATE accounts SET note = 'IT''S' WHERE id = 118",
                RowState::Other,
                &["note"],
            ),
            (
                "DELETE FROM members;; DELETE FROM accounts WHERE id = 118",
                RowState::Other,
                &[],
            ),
        ]
    }

    fn alterations() -> &'static [(&'static str, &'static str)] {
        &[
            (
                "ALTER TABLE accounts MODIFY seats bigint",
                "ALTER TABLE accounts MODIFY seats int",
            ),
            // A rename is not possible under a check that names the column.
            (
                "ALTER TABLE accounts DROP CHECK known;; ALTER TABLE accounts CHANGE status state varchar(10) NOT NULL",
                "ALTER TABLE accounts CHANGE state status varchar(10) NOT NULL",
            ),
            (
                "ALTER TABLE accounts RENAME TO people",
                "ALTER TABLE people RENAME TO accounts",
            ),
            // Nobody would notice a trigger that sets the new column.
            (
                "ALTER TABLE accounts ADD COLUMN extra int INVISIBLE",
                "ALTER TABLE accounts DROP COLUMN extra",
            ),
        ]
    }

    fn refused_changes() -> &'static [(&'static str, &'static str)] {
        &[
            ("UPDATE keyless SET a = 2", "no primary key"),
            ("UPDATE floaty SET v = 2", "does not name a row for certain"),
            (
                "UPDATE binary_key SET v = 2",
                "does not name a row for certain",
            ),
            ("UPDATE computed SET v = 1", "generated column"),
            ("UPDATE active SET note = 'y'", "is a view"),
            ("UPDATE loose SET v = 2", "not kept by InnoDB"),
            ("UPDATE hidden_key SET v = 2", "may not see id"),
            ("UPDATE accounts SET id = 1", "part of the primary key"),
            (
                "UPDATE accounts SET name = 'x' WHERE id = 104",
                "members refers to name",
            ),
            ("UPDATE accounts SET picture = NULL", "cannot show in full"),
            (
                "UPDATE partly SET v = 2",
                "the account that reads may not read all of partly",
            ),
            (
                "UPDATE partly SET secret = 2",
                "the account that reads may not read all of partly",
            ),
            ("UPDATE accounts SET missing = 1", "does not have"),
            ("UPDATE nowhere SET v = 1", "was not found"),
            ("UPDATE audit SET what = 'x'", "was not found"),
            ("UPDATE mysql.user SET user = 'x'", "cannot be read"),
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
            ("UPDATE kinds SET vc = 'abcdef'", "cannot hold"),
            ("UPDATE kinds SET ch = 'abcde'", "cannot hold"),
            ("UPDATE kinds SET l1 = 'č'", "cannot hold"),
            ("UPDATE kinds SET u3 = '😀'", "cannot hold"),
            ("UPDATE kinds SET n = 12345678901", "guess"),
            ("UPDATE kinds SET nu = -1", "cannot hold"),
            ("UPDATE kinds SET i1 = 128", "cannot hold"),
            ("UPDATE kinds SET i2 = -1", "cannot hold"),
            ("UPDATE kinds SET i2 = 'a'", "guess"),
            ("UPDATE kinds SET i2 = '12abc'", "guess"),
            ("UPDATE kinds SET bits = 4096", "cannot hold"),
            ("UPDATE kinds SET y = 1900", "cannot hold"),
            ("UPDATE kinds SET e = 'gold'", "cannot hold"),
            ("UPDATE kinds SET d = '2026-02-30'", "guess"),
            ("UPDATE kinds SET d = 'soon'", "guess"),
            ("UPDATE kinds SET ts = '1969-01-01 00:00:00'", "cannot hold"),
            ("UPDATE kinds SET j = '{'", "not valid JSON"),
            ("UPDATE kinds SET i8 = 1 / 0", "guess"),
            ("UPDATE kinds SET st = 'b'", "cannot show in full"),
            ("UPDATE kinds SET bin = x'01'", "cannot show in full"),
            (
                "UPDATE accounts SET status = NULL WHERE id = 104",
                "NOT NULL",
            ),
            ("UPDATE accounts SET note = 'y' WHERE name = 5", "guess"),
        ]
    }

    fn refused_rows() -> &'static [(&'static str, &'static str)] {
        &[
            ("DELETE FROM accounts WHERE id = 300", "cannot show in full"),
            ("DELETE FROM owners", "Rows of owned refer"),
            ("DELETE FROM keyless", "no primary key"),
            ("DELETE FROM loose", "InnoDB"),
            (
                "INSERT INTO computed (id, v) VALUES (1, 1)",
                "generated column",
            ),
            ("INSERT INTO staff (boss) VALUES (1)", "id needs a value"),
            ("INSERT INTO staff (id) VALUES (1)", "exists already"),
            (
                "INSERT INTO staff (id, nothing) VALUES (9, 1)",
                "does not have",
            ),
            (
                "INSERT INTO filled (seats) VALUES (99999999999)",
                "cannot hold a new value",
            ),
            ("DELETE FROM many", "more than 100 rows"),
            ("DELETE FROM staff WHERE id = 99", "No row matches"),
        ]
    }

    async fn prepare_rules(&self) {
        self.sql("ALTER TABLE accounts ADD UNIQUE (seats)").await;
    }

    fn rule_breaks() -> &'static [(&'static str, &'static str, Option<&'static str>)] {
        &[
            (
                "UPDATE accounts SET status = 'gone' WHERE id = 104",
                "CHECK",
                None,
            ),
            (
                "UPDATE members SET boss = 999 WHERE team = 2",
                "FOREIGN KEY",
                None,
            ),
            (
                "UPDATE accounts SET seats = 8 WHERE id = 104",
                "UNIQUE",
                Some("8"),
            ),
        ]
    }

    async fn hold_a_row(&self) -> Conn {
        let mut other = self.base.admin().await;
        other.query_drop("START TRANSACTION").await.unwrap();
        other
            .query_drop("UPDATE accounts SET note = 'z' WHERE id = 104")
            .await
            .unwrap();
        other
    }

    async fn let_go(mut held: Conn) {
        held.query_drop("COMMIT").await.unwrap();
    }

    async fn others_are_kept_out(&self) {
        let mut other = self.base.admin().await;
        other
            .query_drop("SET SESSION lock_wait_timeout = 1, innodb_lock_wait_timeout = 1")
            .await
            .unwrap();
        for blocked in [
            "UPDATE accounts SET note = 'z' WHERE id = 104",
            "ALTER TABLE accounts ADD late int",
            "CREATE TRIGGER late BEFORE UPDATE ON accounts FOR EACH ROW SET NEW.note = 'late'",
            "CREATE TABLE late (a varchar(40), FOREIGN KEY (a) REFERENCES accounts (name))",
        ] {
            let Err(mysql_async::Error::Server(error)) = other.query_drop(blocked).await else {
                panic!("{blocked} was not blocked");
            };
            assert_eq!(error.code, 1205, "{blocked}");
        }
        // Other rows of the same table are free.
        other
            .query_drop("UPDATE accounts SET note = 'z' WHERE id = 203")
            .await
            .unwrap();
    }

    async fn end_writers(&self) {
        let ids = self
            .base
            .admin_text(&format!(
                "SELECT ID FROM information_schema.PROCESSLIST WHERE USER = '{}'",
                self.writer.user
            ))
            .await;
        assert_eq!(ids.len(), 1);
        self.sql(&format!("KILL {}", ids[0][0].as_deref().unwrap()))
            .await;
    }

    /// The server had ended the connection, but Mirno only learns it from the unanswered commit.
    fn after_lost_connection(outcome: &CommitOutcome) {
        assert!(!matches!(outcome, CommitOutcome::Committed));
    }

    async fn rows_are_free(&self) {
        self.sql(
            "SET SESSION innodb_lock_wait_timeout = 3;; UPDATE accounts SET note = NULL WHERE id = 104",
        )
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
async fn every_covered_type_goes_there_and_back_unchanged() {
    let db = Db::new().await;
    let before = db.dump("kinds").await;
    for (assignment, stored) in [
        ("b = false", "0"),
        ("bt = 0", "0"),
        ("bits = 4095", "4095"),
        ("i1 = -128", "-128"),
        ("i2 = 65535", "65535"),
        ("i3 = -8388608", "-8388608"),
        ("i8 = i8 + 2", "9007199254740995"),
        ("u8 = u8 - 1", "18446744073709551614"),
        ("n = 2.71828", "2.718"),
        ("nu = 9999.99", "9999.99"),
        ("f4 = 0.3", "0.3"),
        ("f8 = 1e300", "1e300"),
        ("f8 = 0.1 + 0.2e0", "0.30000000000000004"),
        ("y = 1999", "1999"),
        ("vc = 'abcde'", "abcde"),
        ("ch = 'z'", "z"),
        ("l1 = 'naïve'", "naïve"),
        ("u3 = 'žaba'", "žaba"),
        ("tt = 'tiny'", "tiny"),
        ("e = 'it''s'", "it's"),
        ("e = 'Čo'", "Čo"),
        ("d = d + INTERVAL 1 DAY", "2026-12-24"),
        ("t = '-838:59:59'", "-838:59:59.000"),
        ("dt = '2026-12-31 23:59:59.4567'", "2026-12-31 23:59:59.457"),
        ("ts = '2026-06-01 10:00:00'", "2026-06-01 10:00:00.000"),
        ("j = '{ \"z\":  2 }'", "{\"z\": 2}"),
        ("extra = ''", ""),
        ("extra = 'b😀'", "b😀"),
        ("tt = 'z'", "z"),
        ("n = n * 2", "3.000"),
        ("extra = CONCAT(vc, '-', i1)", "abc-1"),
    ] {
        let set = db.ready(&format!("UPDATE kinds SET {assignment}")).await;
        let column = &set.changed_columns[0];
        assert_eq!(
            db.write(&set).await,
            CommitOutcome::Committed,
            "{assignment}"
        );
        let sql = match column.as_str() {
            "bt" | "bits" => format!("SELECT {column} + 0 FROM kinds"),
            "f4" | "f8" => format!("SELECT {column} FROM kinds"),
            "ts" => {
                "SELECT CONVERT(CONVERT_TZ(ts, @@time_zone, '+00:00') USING utf8mb4) FROM kinds"
                    .to_owned()
            }
            _ => format!("SELECT CONVERT({column} USING utf8mb4) FROM kinds"),
        };
        assert_eq!(
            db.value(&format!("SELECT * FROM ({sql}) q"))
                .await
                .as_deref(),
            Some(stored),
            "{assignment}"
        );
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
async fn a_value_that_is_another_one_at_each_use_is_fixed_by_the_preview() {
    let db = Db::new().await;
    let set = db.ready("UPDATE accounts SET score = RAND()").await;
    assert_eq!(db.write(&set).await, CommitOutcome::Committed);
    assert_eq!(db.states(&set).await, [RowState::After; 4]);
}

#[tokio::test]
#[ignore = "needs a server"]
async fn names_keys_and_partitions_are_handled() {
    let db = Db::new().await;
    let set = db
        .ready("UPDATE `Odd ``name` SET `a ``b` = 'y' WHERE `the key` = 1")
        .await;
    assert_eq!(db.write(&set).await, CommitOutcome::Committed);
    let set = db
        .ready("UPDATE members m SET role = CONCAT(m.account, '!') WHERE m.team = 1")
        .await;
    assert_eq!(set.key_columns, ["team", "account"]);
    assert_eq!(set.rows.len(), 2);
    assert_eq!(db.write(&set).await, CommitOutcome::Committed);
    let set = db.ready("UPDATE parts SET v = v + 1").await;
    assert_eq!(db.write(&set).await, CommitOutcome::Committed);
    assert_eq!(db.write(&set.inverse()).await, CommitOutcome::Committed);
    // The key is found by its collation and shown as it is stored.
    let set = db.ready("UPDATE cased SET v = 2 WHERE k = 'ANA'").await;
    assert_eq!(cells(&set.rows[0].key), [Cell::text("Ana")]);
    assert_eq!(db.write(&set).await, CommitOutcome::Committed);
    // More rows than are read with one statement.
    let set = db.ready("UPDATE many SET v = v + 1 WHERE id <= 100").await;
    assert_eq!(set.rows.len(), 100);
    assert_eq!(db.write(&set).await, CommitOutcome::Committed);
}

#[tokio::test]
#[ignore = "needs a server"]
async fn conditions_of_a_change_are_held_to_the_scope() {
    let db = Db::new().await;
    let mut session = db.reader().await;
    let denied = |table: &str, column: &str| DeniedColumn {
        table: Some(TableRef {
            schema: db.base.database.clone(),
            name: table.to_owned(),
        }),
        column: column.to_owned(),
    };
    // Whether the text names the column or not, and wherever a table is not known.
    for (text, column) in [
        (
            "UPDATE accounts SET note = 'y' WHERE secret = 'x'",
            denied("accounts", "secret"),
        ),
        (
            "UPDATE accounts SET note = 'y' WHERE id = 104",
            denied("ACCOUNTS", "secret"),
        ),
        (
            "UPDATE accounts SET note = 'y' WHERE id = 104",
            DeniedColumn {
                table: None,
                column: "Secret".to_owned(),
            },
        ),
        ("UPDATE partly SET v = 2", denied("partly", "secret")),
        (
            "UPDATE stamped SET v = 2 WHERE id = 1",
            denied("stamped", "seen"),
        ),
    ] {
        let mut asked = request(text);
        asked.scope.denied_columns = vec![column];
        let Resolved::Refused { reason } = session.resolve_change(asked).await.unwrap() else {
            panic!("{text} was accepted");
        };
        assert!(reason.contains("has a restricted column"), "{reason}");
    }
    // Another table does not matter, unless the change reads it.
    let mut asked = request("UPDATE accounts SET note = 'y' WHERE id = 104");
    asked.scope.denied_columns = vec![denied("partly", "secret")];
    assert!(matches!(
        session.resolve_change(asked).await.unwrap(),
        Resolved::Ready { .. }
    ));
}

#[tokio::test]
#[ignore = "needs a server"]
async fn columns_that_the_table_sets_itself_are_part_of_the_review() {
    let db = Db::new().await;
    let before = db.dump("stamped").await;
    let (set, notes) = db.ready_with_notes("UPDATE stamped SET v = 5").await;
    // The row that has the value already is not touched for the sake of its time.
    assert_eq!(set.rows.len(), 1);
    assert_eq!(set.changed_columns, ["v", "seen", "noted"]);
    assert_eq!(notes.len(), 2);
    assert!(notes[0].contains("seen"), "{notes:?}");
    assert_eq!(db.write(&set).await, CommitOutcome::Committed);
    let gap = db
        .value("SELECT ABS(TIMESTAMPDIFF(SECOND, noted, NOW())) + ABS(TIMESTAMPDIFF(SECOND, seen, NOW())) < 60 FROM stamped WHERE id = 1")
        .await;
    assert_eq!(gap.as_deref(), Some("1"));
    assert_eq!(db.write(&set.inverse()).await, CommitOutcome::Committed);
    assert_eq!(db.dump("stamped").await, before);

    let (set, notes) = db
        .ready_with_notes(
            "UPDATE stamped SET v = 6, seen = seen, noted = '2021-01-01' WHERE id = 1",
        )
        .await;
    assert!(notes.is_empty());
    assert_eq!(db.write(&set).await, CommitOutcome::Committed);
}

#[tokio::test]
#[ignore = "needs a server"]
async fn triggers_and_cascades_that_reach_other_rows_are_found_and_undone() {
    let db = Db::new().await;
    let set = db.ready("UPDATE watched SET v = 'y'").await;
    let why = db.failure(&set).await;
    assert!(why.contains("reach another table"), "{why}");
    assert_eq!(db.states(&set).await, [RowState::Before; 2]);
    assert_eq!(db.dump("audit").await.len(), 0);

    // One that changes the row in another way is seen when the row is read back.
    let set = db.ready("UPDATE bent SET v = 'y'").await;
    let why = db.failure(&set).await;
    assert!(why.contains("not"), "{why}");
    assert_eq!(db.states(&set).await, [RowState::Before]);

    // One that leaves what was reviewed as it is does no harm.
    let set = db.ready("UPDATE harmless SET v = 'y'").await;
    assert_eq!(db.write(&set).await, CommitOutcome::Committed);
    let set = db.ready("UPDATE harmless SET v = ' z '").await;
    db.failure(&set).await;

    let set = db.ready("UPDATE refusing SET v = 'y'").await;
    let why = db.failure(&set).await;
    assert!(why.contains("trigger"), "{why}");
    assert!(!why.contains("SENTINEL"), "{why}");

    // A trigger can also write to the tables that a foreign key makes the server hold. The locks
    // do not tell the two apart. The number of written rows does.
    db.sql(
        "CREATE TRIGGER sly AFTER UPDATE ON accounts FOR EACH ROW
         UPDATE members SET role = 'taken' WHERE team = 2",
    )
    .await;
    let set = db.ready(DEACTIVATE).await;
    let members = db.dump("members").await;
    let why = db.failure(&set).await;
    assert!(why.contains("trigger"), "{why}");
    assert_eq!(db.dump("members").await, members);
    assert_eq!(db.states(&set).await, [RowState::Before; 2]);
}

#[tokio::test]
#[ignore = "needs a server"]
async fn triggers_on_added_and_deleted_rows_are_found_and_undone() {
    let db = Db::new().await;
    db.sql(
        "CREATE TRIGGER came AFTER INSERT ON many FOR EACH ROW
         INSERT INTO audit (what) VALUES (NEW.v)",
    )
    .await;
    db.sql(
        "CREATE TRIGGER went AFTER DELETE ON many FOR EACH ROW
         INSERT INTO audit (what) VALUES (OLD.v)",
    )
    .await;
    db.sql("CREATE TRIGGER bends BEFORE INSERT ON filled FOR EACH ROW SET NEW.name = 'other'")
        .await;
    for (table, text) in [
        ("many", "INSERT INTO many (id, v) VALUES (500, 1)"),
        ("many", "DELETE FROM many WHERE id = 1"),
        ("filled", "INSERT INTO filled (name) VALUES ('Ana')"),
    ] {
        let before = db.dump(table).await;
        let set = db.ready(text).await;
        db.failure(&set).await;
        assert_eq!(db.dump(table).await, before, "{text}");
        assert_eq!(db.dump("audit").await.len(), 0, "{text}");
    }
}

/// The test server is not in UTC, and the sessions of the driver are.
#[tokio::test]
#[ignore = "needs a server"]
async fn a_default_from_the_clock_is_what_another_program_would_have_got() {
    let db = Db::new().await;
    db.sql(
        "CREATE TABLE clocked (id int AUTO_INCREMENT PRIMARY KEY, v int,
           d date DEFAULT (curdate()), dn date DEFAULT (now()), dt datetime DEFAULT (now()),
           dc datetime(3) DEFAULT CURRENT_TIMESTAMP(3), dd datetime DEFAULT (curdate()),
           t time DEFAULT (curtime()), ts timestamp DEFAULT CURRENT_TIMESTAMP)",
    )
    .await;
    db.give(&db.base.login, "SELECT ON `{db}`.clocked").await;
    db.sql("INSERT INTO clocked (v) VALUES (1)").await;
    let set = db.ready("INSERT INTO clocked (v) VALUES (2)").await;
    assert_eq!(db.write(&set).await, CommitOutcome::Committed);
    // Less than a minute lies between the two rows, also over midnight.
    db.sql(
        "CREATE TABLE apart AS SELECT b.id FROM clocked a JOIN clocked b ON a.v = 1 AND b.v = 2
         WHERE abs(timestampdiff(SECOND, a.dt, b.dt)) < 60
           AND abs(timestampdiff(SECOND, a.dc, b.dc)) < 60
           AND abs(timestampdiff(SECOND, a.ts, b.ts)) < 60
           AND date(b.dt) = b.d AND b.dn = b.d AND b.dd = b.d
           AND abs(time_to_sec(timediff(time(b.dt), b.t))) < 60",
    )
    .await;
    assert_eq!(
        db.value("SELECT COUNT(*) FROM apart").await.as_deref(),
        Some("1"),
        "{:?}",
        db.dump("clocked").await
    );
    db.sql("ALTER TABLE clocked ADD due datetime DEFAULT (now() + interval 1 day)")
        .await;
    let why = db.reason("INSERT INTO clocked (v) VALUES (3)").await;
    assert!(why.contains("Give due a value"), "{why}");
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_foreign_key_that_the_reader_cannot_see_stops_the_change() {
    let db = Db::new().await;
    db.sql(
        "CREATE TABLE unseen (id int PRIMARY KEY, code varchar(40),
           FOREIGN KEY (code) REFERENCES cased (k) ON UPDATE CASCADE)",
    )
    .await;
    let set = db.ready("UPDATE cased SET v = 9 WHERE k = 'ber'").await;
    // The account for changes may read every table here, so it sees the foreign key.
    assert_eq!(db.write(&set).await, CommitOutcome::Committed);
    db.take(&db.writer, "SELECT, UPDATE ON `{db}`.*").await;
    db.give(&db.writer, "SELECT, UPDATE ON `{db}`.cased").await;
    let why = db.failure(&set.inverse()).await;
    assert!(why.contains("reach another table"), "{why}");
}

#[tokio::test]
#[ignore = "needs a server"]
async fn an_account_that_can_do_more_than_change_rows_is_refused() {
    let mut db = Db::new().await;
    db.check(&db.writer).await.unwrap();
    for right in [
        "INSERT ON `{db}`.many",
        "DELETE ON `{db}`.many",
        "TRIGGER ON `{db}`.*",
        "CREATE ON `{db}`.*",
        "ALTER ON `{db}`.*",
        "DROP ON `{db}`.many",
        "EXECUTE ON `{db}`.*",
        "LOCK TABLES ON `{db}`.*",
        "UPDATE ON *.*",
        "UPDATE ON mysql.*",
        "UPDATE ON performance_schema.threads",
        "PROCESS ON *.*",
        "FILE ON *.*",
        "SET_ANY_DEFINER ON *.*",
    ] {
        db.give(&db.writer, right).await;
        let error = db.check(&db.writer).await.expect_err(right);
        assert_eq!(error.code, ErrorCode::CapabilityDisabled, "{right}");
        db.take(&db.writer, right).await;
        db.check(&db.writer).await.unwrap();
    }
    // Without the list of locks nobody can say what else a change reaches.
    let locks = "SELECT ON performance_schema.metadata_locks";
    db.take(&db.writer, locks).await;
    db.check(&db.writer).await.unwrap_err();
    db.give(&db.writer, locks).await;

    // An account that only reads can sign in, and the server stops it.
    let set = db.ready(DEACTIVATE).await;
    let reader = db.base.login.clone();
    let mut writer = db.open_as(&reader, &set, LIMITS).await.unwrap();
    let Err(NotApplied::Failed(error)) = writer.apply().await else {
        panic!("a reader wrote");
    };
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    // Nor is a missing right on the table taken for a change of it.
    let outsider = db.base.another_login().await;
    db.give(&outsider, "SELECT ON `{db}`.many").await;
    db.give(&outsider, locks).await;
    let mut writer = db.open_as(&outsider, &set, LIMITS).await.unwrap();
    let Err(NotApplied::Failed(error)) = writer.apply().await else {
        panic!("an account without rights wrote, or the table was blamed");
    };
    assert_eq!(error.code, ErrorCode::PermissionDenied);
}

#[tokio::test]
#[ignore = "needs a server"]
async fn an_account_that_sees_only_some_columns_changes_nothing() {
    let mut db = Db::new().await;
    let refusal = "the account for changes may not read all of";
    db.give(&db.base.login, "SELECT ON `{db}`.partly").await;
    for rights in [
        "SELECT (id, v), UPDATE (v) ON `{db}`.partly",
        "SELECT (id, v), UPDATE ON `{db}`.partly",
        // Every column by name is not the whole table: another one can be added.
        "SELECT (id, v, secret), UPDATE (v) ON `{db}`.partly",
    ] {
        let narrow = db.base.another_login().await;
        db.give(&narrow, rights).await;
        db.give(&narrow, "SELECT ON performance_schema.metadata_locks")
            .await;
        let set = db.ready("UPDATE partly SET v = 2").await;
        let mut writer = db.open_as(&narrow, &set, LIMITS).await.unwrap();
        let Err(NotApplied::Failed(error)) = writer.apply().await else {
            panic!("{rights} was enough");
        };
        assert!(error.message.contains(refusal), "{rights}: {error:?}");
    }
    // Seen as a whole, the trigger is noticed by what it does.
    let set = db.ready("UPDATE partly SET v = 2").await;
    db.failure(&set).await;

    // Reading all of the table and updating one column of it is enough.
    let narrow = db.base.another_login().await;
    db.give(&narrow, "SELECT, UPDATE (status) ON `{db}`.accounts")
        .await;
    db.give(&narrow, "SELECT ON `{db}`.members").await;
    db.give(&narrow, "SELECT ON performance_schema.metadata_locks")
        .await;
    let set = db.ready(DEACTIVATE).await;
    let mut writer = db.open_as(&narrow, &set, LIMITS).await.unwrap();
    writer.apply().await.unwrap();
    assert_eq!(writer.commit().await, CommitOutcome::Committed);
}
