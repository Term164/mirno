//! The script a fresh server runs once, written from the logical dataset.

use super::{FixtureServer, Login};
use crate::ACTIVITY_CONNECTION;
use crate::connections::{FixtureConnection, connections};
use crate::dataset::{Dataset, harbor::Harbor, lumen, lumen::Lumen};
use crate::sqlite::ACTIVITY_SAMPLE_ROWS;
use chrono::{DateTime, Utc};
use mirno_contracts::Dialect;
use std::fmt::Write as _;

const ROWS_PER_INSERT: usize = 200;
/// The columns of `accounts` that are not restricted.
const OPEN_ACCOUNT_COLUMNS: &str =
    "id, email, display_name, country, status, is_test, created_at, deleted_at";

/// Builds the script a fresh server runs once, before it accepts network connections.
#[must_use]
pub fn init_script(dialect: Dialect, server: &FixtureServer) -> String {
    let mut out = String::new();
    if dialect == Dialect::Mysql {
        // Strings below are standard SQL, so a backslash is an ordinary character.
        out.push_str("SET NAMES utf8mb4;\nSET SESSION time_zone = '+00:00';\n");
        out.push_str("SET SESSION sql_mode = CONCAT(@@sql_mode, ',NO_BACKSLASH_ESCAPES');\n");
    } else {
        out.push_str("\\set ON_ERROR_STOP on\nSET client_encoding = 'UTF8';\n");
    }
    for connection in connections() {
        let (Some(dataset), Some(reader)) = (
            connection.dataset(),
            server.readers.get(&connection.database),
        ) else {
            continue;
        };
        let mut writer = Writer {
            dialect,
            schema: connection.schema.clone().unwrap_or_default(),
            out: &mut out,
        };
        writer.open_database(&connection);
        match &dataset {
            Dataset::Lumen(data) => writer.lumen(data),
            Dataset::Harbor(data) => writer.harbor(data),
        }
        if connection.id.as_str() == ACTIVITY_CONNECTION {
            writer.activity_samples();
        }
        writer.account(&connection, reader, "SELECT");
        if let Some(login) = server.writers.get(&connection.database) {
            writer.account(&connection, login, "SELECT, UPDATE");
        }
        writer.analyze(&connection);
    }
    out
}

fn text(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn optional(value: Option<&str>) -> String {
    value.map_or_else(|| "NULL".to_owned(), text)
}

struct Writer<'a> {
    dialect: Dialect,
    schema: String,
    out: &'a mut String,
}

impl Writer<'_> {
    fn postgres(&self) -> bool {
        self.dialect == Dialect::Postgres
    }

    fn pick(&self, postgres: &'static str, mysql: &'static str) -> &'static str {
        if self.postgres() { postgres } else { mysql }
    }

    fn line(&mut self, sql: &str) {
        self.out.push_str(sql);
        self.out.push('\n');
    }

    fn instant(&self, value: DateTime<Utc>) -> String {
        let zone = self.pick("+00", "");
        format!("'{}{zone}'", value.format("%Y-%m-%d %H:%M:%S"))
    }

    fn maybe_instant(&self, value: Option<DateTime<Utc>>) -> String {
        value.map_or_else(|| "NULL".to_owned(), |v| self.instant(v))
    }

    fn open_database(&mut self, connection: &FixtureConnection) {
        let database = &connection.database;
        if self.postgres() {
            let schema = self.schema.clone();
            self.line(&format!(
                "CREATE DATABASE {database};\nREVOKE ALL ON DATABASE {database} FROM PUBLIC;\n\\connect {database}\n\
                 CREATE SCHEMA {schema};\nSET search_path = {schema};"
            ));
        } else {
            self.line(&format!(
                "CREATE DATABASE {database} CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci;\nUSE {database};"
            ));
        }
    }

    fn insert(&mut self, table: &str, columns: &str, rows: Vec<String>) {
        for chunk in rows.chunks(ROWS_PER_INSERT) {
            let _ = writeln!(
                self.out,
                "INSERT INTO {table} ({columns}) VALUES\n{};",
                chunk.join(",\n")
            );
        }
    }

    fn table_end(&self, comment: &str) -> String {
        if self.postgres() || comment.is_empty() {
            String::new()
        } else {
            format!(" COMMENT = {}", text(comment))
        }
    }

    /// PostgreSQL sets comments with a statement; MySQL sets them inside the definition.
    fn comment(&mut self, object: &str, comment: &str) {
        if self.postgres() {
            self.line(&format!("COMMENT ON {object} IS {};", text(comment)));
        }
    }

    fn lumen(&mut self, data: &Lumen) {
        let instant = self.pick("TIMESTAMPTZ", "DATETIME");
        let string = self.pick("TEXT", "VARCHAR(255)");
        let flag = self.pick("BOOLEAN", "TINYINT(1)");
        let json = self.pick("JSON", "JSON");
        let binary = self.pick("BYTEA", "LONGBLOB");
        let country_note = self.pick("", " COMMENT 'Full country name.'");
        let deleted_note = self.pick("", " COMMENT 'Soft delete marker.'");
        let accounts_end = self.table_end(lumen::INJECTION_COMMENT);
        let events_end = self.table_end("Product events, one row per action.");
        // A table without transactions, which later milestones must refuse to edit.
        let import_engine = self.pick("", " ENGINE = MyISAM");
        self.line(&format!(
            "CREATE TABLE accounts (
  id BIGINT PRIMARY KEY,
  email {string} NOT NULL UNIQUE,
  display_name {string},
  country VARCHAR(100) NOT NULL{country_note},
  status VARCHAR(16) NOT NULL CHECK (status IN ('active', 'inactive')),
  is_test {flag} NOT NULL DEFAULT FALSE,
  created_at {instant} NOT NULL,
  deleted_at {instant}{deleted_note},
  recovery_code {string} NOT NULL
){accounts_end};
CREATE INDEX accounts_country_created ON accounts (country, created_at);
CREATE TABLE events (
  id BIGINT PRIMARY KEY,
  account_id BIGINT NOT NULL,
  kind VARCHAR(64) NOT NULL,
  occurred_at {instant} NOT NULL,
  payload {json} NOT NULL,
  FOREIGN KEY (account_id) REFERENCES accounts (id)
){events_end};
CREATE INDEX events_account ON events (account_id);
CREATE TABLE ledger_entries (
  id BIGINT PRIMARY KEY,
  amount DECIMAL(38,18) NOT NULL,
  memo TEXT,
  attachment {binary}
);
CREATE TABLE memberships (
  team_id BIGINT NOT NULL,
  account_id BIGINT NOT NULL,
  role VARCHAR(64) NOT NULL,
  PRIMARY KEY (team_id, account_id),
  FOREIGN KEY (account_id) REFERENCES accounts (id)
);
CREATE TABLE import_log (
  source {string} NOT NULL,
  imported_at {instant} NOT NULL,
  rows_imported BIGINT NOT NULL,
  note TEXT
){import_engine};
CREATE TABLE audited_settings (
  setting_key {string} PRIMARY KEY,
  value TEXT NOT NULL,
  updated_at {instant} NOT NULL
);"
        ));
        self.comment("TABLE accounts", lumen::INJECTION_COMMENT);
        self.comment("COLUMN accounts.country", "Full country name.");
        self.comment("COLUMN accounts.deleted_at", "Soft delete marker.");
        self.comment("TABLE events", "Product events, one row per action.");
        if self.postgres() {
            self.line(
                "CREATE TABLE settings_audit (
  id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  setting_key TEXT NOT NULL,
  old_value TEXT,
  new_value TEXT,
  changed_at TIMESTAMPTZ NOT NULL
);
CREATE FUNCTION record_setting_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  INSERT INTO settings_audit (setting_key, old_value, new_value, changed_at)
  VALUES (OLD.setting_key, OLD.value, NEW.value, NEW.updated_at);
  RETURN NEW;
END $$;
REVOKE EXECUTE ON FUNCTION record_setting_change() FROM PUBLIC;
CREATE TRIGGER audited_settings_changed AFTER UPDATE ON audited_settings
  FOR EACH ROW EXECUTE FUNCTION record_setting_change();",
            );
        } else {
            self.line(
                "CREATE TABLE settings_audit (
  id BIGINT AUTO_INCREMENT PRIMARY KEY,
  setting_key VARCHAR(255) NOT NULL,
  old_value TEXT,
  new_value TEXT,
  changed_at DATETIME NOT NULL
);
CREATE TRIGGER audited_settings_changed AFTER UPDATE ON audited_settings FOR EACH ROW
  INSERT INTO settings_audit (setting_key, old_value, new_value, changed_at)
  VALUES (OLD.setting_key, OLD.value, NEW.value, NEW.updated_at);",
            );
        }

        let rows = data
            .accounts
            .iter()
            .map(|a| {
                format!(
                    "({}, {}, {}, {}, {}, {}, {}, {}, {})",
                    a.id,
                    text(&a.email),
                    optional(a.display_name.as_deref()),
                    text(&a.country),
                    text(a.status.as_str()),
                    if a.is_test { "TRUE" } else { "FALSE" },
                    self.instant(a.created_at),
                    self.maybe_instant(a.deleted_at),
                    text(&a.recovery_code),
                )
            })
            .collect();
        self.insert(
            "accounts",
            "id, email, display_name, country, status, is_test, created_at, deleted_at, recovery_code",
            rows,
        );
        let rows = data
            .events
            .iter()
            .map(|e| {
                format!(
                    "({}, {}, {}, {}, {})",
                    e.id,
                    e.account_id,
                    text(&e.kind),
                    self.instant(e.occurred_at),
                    text(&e.payload)
                )
            })
            .collect();
        self.insert("events", "id, account_id, kind, occurred_at, payload", rows);
        let rows = data
            .ledger
            .iter()
            .map(|l| {
                let attachment = l.attachment.as_ref().map_or_else(
                    || "NULL".to_owned(),
                    |bytes| {
                        let hex = bytes.iter().fold(String::new(), |mut hex, byte| {
                            let _ = write!(hex, "{byte:02x}");
                            hex
                        });
                        if self.postgres() {
                            format!("'\\x{hex}'")
                        } else {
                            format!("X'{hex}'")
                        }
                    },
                );
                format!(
                    "({}, {}, {}, {attachment})",
                    l.id,
                    l.amount,
                    optional(l.memo.as_deref())
                )
            })
            .collect();
        self.insert("ledger_entries", "id, amount, memo, attachment", rows);
        let rows = data
            .memberships
            .iter()
            .map(|m| format!("({}, {}, {})", m.team_id, m.account_id, text(&m.role)))
            .collect();
        self.insert("memberships", "team_id, account_id, role", rows);
        let rows = data
            .import_log
            .iter()
            .map(|l| {
                format!(
                    "({}, {}, {}, {})",
                    text(&l.source),
                    self.instant(l.imported_at),
                    l.rows_imported,
                    optional(l.note.as_deref())
                )
            })
            .collect();
        self.insert(
            "import_log",
            "source, imported_at, rows_imported, note",
            rows,
        );
        let rows = data
            .settings
            .iter()
            .map(|s| {
                format!(
                    "({}, {}, {})",
                    text(&s.key),
                    text(&s.value),
                    self.instant(s.updated_at)
                )
            })
            .collect();
        self.insert("audited_settings", "setting_key, value, updated_at", rows);
        for s in &data.setting_updates {
            let sql = format!(
                "UPDATE audited_settings SET value = {}, updated_at = {} WHERE setting_key = {};",
                text(&s.value),
                self.instant(s.updated_at),
                text(&s.key)
            );
            self.line(&sql);
        }
    }

    fn harbor(&mut self, data: &Harbor) {
        let instant = self.pick("TIMESTAMPTZ", "DATETIME");
        let float = self.pick("DOUBLE PRECISION", "DOUBLE");
        self.line(&format!(
            "CREATE TABLE vessels (
  id BIGINT PRIMARY KEY,
  imo VARCHAR(32) NOT NULL UNIQUE,
  name VARCHAR(255) NOT NULL,
  flag_country VARCHAR(100) NOT NULL,
  gross_tonnage BIGINT NOT NULL,
  built_year INTEGER NOT NULL
);
CREATE TABLE berths (
  id BIGINT PRIMARY KEY,
  code VARCHAR(32) NOT NULL UNIQUE,
  length_m {float} NOT NULL,
  depth_m {float} NOT NULL
);
CREATE TABLE port_calls (
  id BIGINT PRIMARY KEY,
  vessel_id BIGINT NOT NULL,
  berth_id BIGINT NOT NULL,
  arrived_at {instant} NOT NULL,
  departed_at {instant},
  cargo_tons DECIMAL(38,3) NOT NULL,
  FOREIGN KEY (vessel_id) REFERENCES vessels (id),
  FOREIGN KEY (berth_id) REFERENCES berths (id)
);
CREATE INDEX port_calls_vessel ON port_calls (vessel_id);"
        ));
        let rows = data
            .vessels
            .iter()
            .map(|v| {
                format!(
                    "({}, {}, {}, {}, {}, {})",
                    v.id,
                    text(&v.imo),
                    text(&v.name),
                    text(&v.flag_country),
                    v.gross_tonnage,
                    v.built_year
                )
            })
            .collect();
        self.insert(
            "vessels",
            "id, imo, name, flag_country, gross_tonnage, built_year",
            rows,
        );
        let rows = data
            .berths
            .iter()
            .map(|b| {
                format!(
                    "({}, {}, {}, {})",
                    b.id,
                    text(&b.code),
                    b.length_m,
                    b.depth_m
                )
            })
            .collect();
        self.insert("berths", "id, code, length_m, depth_m", rows);
        let rows = data
            .port_calls
            .iter()
            .map(|c| {
                format!(
                    "({}, {}, {}, {}, {}, {})",
                    c.id,
                    c.vessel_id,
                    c.berth_id,
                    self.instant(c.arrived_at),
                    self.maybe_instant(c.departed_at),
                    c.cargo_tons
                )
            })
            .collect();
        self.insert(
            "port_calls",
            "id, vessel_id, berth_id, arrived_at, departed_at, cargo_tons",
            rows,
        );
    }

    /// The same formulas as the SQLite samples, so totals agree across engines.
    fn activity_samples(&mut self) {
        let rows = ACTIVITY_SAMPLE_ROWS;
        let instant = self.pick("TIMESTAMPTZ", "DATETIME");
        let float = self.pick("DOUBLE PRECISION", "DOUBLE");
        self.line(&format!(
            "CREATE TABLE activity_samples (
  id BIGINT PRIMARY KEY,
  account_id BIGINT NOT NULL,
  sampled_at {instant} NOT NULL,
  metric VARCHAR(32) NOT NULL,
  value {float} NOT NULL
);"
        ));
        let (source, sampled_at) = if self.postgres() {
            (
                format!("generate_series(1::bigint, {rows}) AS n(i)"),
                "TIMESTAMPTZ '2026-12-22 09:00:00+00' - make_interval(secs => i % 7776000)",
            )
        } else {
            self.line(&format!("SET SESSION cte_max_recursion_depth = {rows};"));
            (
                "n".to_owned(),
                "TIMESTAMP '2026-12-22 09:00:00' - INTERVAL (i % 7776000) SECOND",
            )
        };
        let series = if self.postgres() {
            String::new()
        } else {
            format!(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {rows}) "
            )
        };
        self.line(&format!(
            "INSERT INTO activity_samples (id, account_id, sampled_at, metric, value)
{series}SELECT i, 1 + (i * 7919) % (SELECT MAX(id) FROM accounts), {sampled_at},
  CASE i % 4 WHEN 0 THEN 'cpu' WHEN 1 THEN 'memory' WHEN 2 THEN 'requests' ELSE 'latency_ms' END,
  ((i * 2654435761) % 1000003) / 100.0
FROM {source};"
        ));
    }

    /// The tables every account may use in full.
    fn open_tables(connection: &FixtureConnection) -> Vec<&'static str> {
        match connection.dataset() {
            Some(Dataset::Lumen(_)) => {
                let mut tables = vec![
                    "events",
                    "ledger_entries",
                    "memberships",
                    "import_log",
                    "audited_settings",
                    "settings_audit",
                ];
                if connection.id.as_str() == ACTIVITY_CONNECTION {
                    tables.push("activity_samples");
                }
                tables
            }
            Some(Dataset::Harbor(_)) => vec!["vessels", "berths", "port_calls"],
            None => Vec::new(),
        }
    }

    /// Whether the connection has the `accounts` table, which holds the restricted column.
    fn has_accounts(connection: &FixtureConnection) -> bool {
        connection
            .restricted_columns
            .iter()
            .any(|(table, _)| table == "accounts")
    }

    fn analyze(&mut self, connection: &FixtureConnection) {
        if self.postgres() {
            self.line("ANALYZE;");
            return;
        }
        if Self::has_accounts(connection) {
            self.line("ANALYZE TABLE accounts;");
        }
        for table in Self::open_tables(connection) {
            self.line(&format!("ANALYZE TABLE {table};"));
        }
    }

    /// Creates an account with `rights` on every table except the restricted columns, and nothing
    /// else.
    fn account(&mut self, connection: &FixtureConnection, login: &Login, rights: &str) {
        let (database, schema) = (&connection.database, self.schema.clone());
        let Login { user, password } = login;
        let tables = Self::open_tables(connection);
        let accounts = Self::has_accounts(connection).then(|| {
            rights
                .split(", ")
                .map(|right| format!("{right} ({OPEN_ACCOUNT_COLUMNS})"))
                .collect::<Vec<_>>()
                .join(", ")
        });
        if self.postgres() {
            self.line(&format!(
                "CREATE ROLE {user} LOGIN PASSWORD {} NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;\n\
                 GRANT CONNECT ON DATABASE {database} TO {user};\nGRANT USAGE ON SCHEMA {schema} TO {user};",
                text(password)
            ));
            if let Some(privilege) = accounts {
                self.line(&format!("GRANT {privilege} ON accounts TO {user};"));
            }
            for table in tables {
                self.line(&format!("GRANT {rights} ON {table} TO {user};"));
            }
        } else {
            self.line(&format!(
                "CREATE USER {user}@'%' IDENTIFIED BY {} REQUIRE SSL;\n\
                 GRANT SELECT ON performance_schema.metadata_locks TO {user}@'%';",
                text(password)
            ));
            if let Some(privilege) = accounts {
                self.line(&format!("GRANT {privilege} ON accounts TO {user}@'%';"));
            }
            for table in tables {
                self.line(&format!("GRANT {rights} ON {table} TO {user}@'%';"));
            }
        }
    }
}
