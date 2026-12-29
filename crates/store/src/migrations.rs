use crate::StoreError;
use rusqlite::Connection;

/// Forward-only. Each entry runs once, in order; `PRAGMA user_version` records progress.
const MIGRATIONS: &[&str] = &[
    r#"
CREATE TABLE projects (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    default_connection_id TEXT,
    sample_data INTEGER NOT NULL
);
CREATE TABLE connections (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id),
    name TEXT NOT NULL,
    environment TEXT NOT NULL,
    dialect TEXT NOT NULL,
    revision INTEGER NOT NULL,
    policy_version INTEGER NOT NULL,
    identity_fingerprint TEXT,
    config_fingerprint TEXT NOT NULL,
    endpoint_label TEXT NOT NULL,
    database_name TEXT NOT NULL,
    schema_name TEXT,
    snapshot_at TEXT,
    restricted_json TEXT NOT NULL
);
CREATE TABLE threads (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id),
    title TEXT NOT NULL,
    pinned INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX threads_project ON threads(project_id, updated_at);
CREATE TABLE messages (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    role TEXT NOT NULL,
    author TEXT,
    target_json TEXT NOT NULL,
    parts_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX messages_thread ON messages(thread_id, seq);
CREATE TABLE artifacts (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id),
    thread_id TEXT REFERENCES threads(id) ON DELETE SET NULL,
    title TEXT NOT NULL,
    target_json TEXT NOT NULL,
    copied_from TEXT,
    draft_sql TEXT NOT NULL,
    draft_params_json TEXT NOT NULL,
    closed INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX artifacts_project ON artifacts(project_id, updated_at);
CREATE TABLE artifact_versions (
    artifact_id TEXT NOT NULL REFERENCES artifacts(id) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    sql TEXT NOT NULL,
    params_json TEXT NOT NULL,
    chart_json TEXT,
    note TEXT,
    message_id TEXT,
    created_at TEXT NOT NULL,
    result_json TEXT,
    PRIMARY KEY (artifact_id, version)
);
CREATE TABLE saved_queries (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id),
    title TEXT NOT NULL,
    sql TEXT NOT NULL,
    target_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE grants (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    connection_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    expires_at TEXT NOT NULL,
    revoked_at TEXT,
    json TEXT NOT NULL
);
CREATE INDEX grants_connection ON grants(connection_id);
CREATE TABLE audit_events (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    at TEXT NOT NULL,
    kind TEXT NOT NULL,
    actor_json TEXT NOT NULL,
    project_id TEXT,
    connection_id TEXT,
    revision INTEGER,
    request_id TEXT NOT NULL,
    authorization TEXT NOT NULL,
    elapsed_ms INTEGER NOT NULL,
    row_count INTEGER,
    outcome TEXT NOT NULL
);
CREATE TABLE proposals (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    created_at TEXT NOT NULL,
    json TEXT NOT NULL
);
CREATE TABLE receipts (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    json TEXT NOT NULL
);
"#,
    // Who created each artifact. Rows from before this column belong to a person.
    r#"
ALTER TABLE artifacts ADD COLUMN created_by_json TEXT;
"#,
    // Connections people add themselves. The endpoint is stored without secrets: a secret is
    // only ever recorded as where it lives (`none`, `keychain` or `session`). `epoch` moves when
    // credentials change, so that the connection's configuration fingerprint changes with them.
    // A removed connection keeps its row in `connections` as history for threads and artifacts.
    r#"
ALTER TABLE connections ADD COLUMN removed_at TEXT;
CREATE TABLE user_connections (
    id TEXT PRIMARY KEY REFERENCES connections(id),
    endpoint_json TEXT NOT NULL,
    epoch INTEGER NOT NULL,
    password_home TEXT NOT NULL,
    passphrase_home TEXT NOT NULL
);
"#,
    // Says which key sealed the messages, SQL and titles in this file. Never the key itself.
    // `cleaned` is set once no page can hold readable text from before.
    r#"
CREATE TABLE content_key (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    sealed BLOB NOT NULL,
    cleaned INTEGER NOT NULL DEFAULT 0
);
"#,
    // Programs a person paired. `key_digest` recognises the key of a program and cannot be used
    // as one. The key itself is only in the file made for that program.
    r#"
CREATE TABLE clients (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id),
    name TEXT NOT NULL,
    key_digest TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL
);
"#,
    // The program a person picked for an agent, instead of the one Mirno finds.
    r#"
CREATE TABLE agent_programs (
    provider_id TEXT PRIMARY KEY,
    path TEXT NOT NULL
);
"#,
    // Whose answer a message is. Until now only the name said so. These are the names that every
    // version before this one gave its agents.
    r#"
ALTER TABLE messages ADD COLUMN provider_id TEXT;
UPDATE messages SET provider_id = CASE author
    WHEN 'Claude Code' THEN 'claude-code'
    WHEN 'Codex' THEN 'codex'
    WHEN 'Simulated agent' THEN 'simulator'
END;
"#,
    // The way back from a change: the rows it wrote, with their old and new values. Kept apart
    // from the receipt, because the receipt stays when this is deleted.
    r#"
CREATE TABLE recoveries (
    receipt_id TEXT PRIMARY KEY REFERENCES receipts(id) ON DELETE CASCADE,
    expires_at TEXT NOT NULL,
    json TEXT NOT NULL
);
CREATE INDEX recoveries_expiry ON recoveries(expires_at);
"#,
    // Where the password of the account for changes is kept.
    r#"
ALTER TABLE user_connections ADD COLUMN change_password_home TEXT NOT NULL DEFAULT 'none';
"#,
    // The form of the JSON in each row. Everything from before this column has the first one.
    r#"
ALTER TABLE proposals ADD COLUMN format INTEGER NOT NULL DEFAULT 1;
ALTER TABLE receipts ADD COLUMN format INTEGER NOT NULL DEFAULT 1;
ALTER TABLE recoveries ADD COLUMN format INTEGER NOT NULL DEFAULT 1;
"#,
    // What agents may do on a connection. Until now they always asked.
    r#"
ALTER TABLE connections ADD COLUMN agent_reads TEXT NOT NULL DEFAULT 'ask';
"#,
    // What a person calls the areas of the map of a connection.
    r#"
CREATE TABLE area_names (
    connection_id TEXT PRIMARY KEY,
    json TEXT NOT NULL
);
"#,
    // The server that several connections were picked from.
    r#"
ALTER TABLE user_connections ADD COLUMN server_json TEXT;
"#,
    // Whether a new copy of a database takes the place of the known one, and the databases of each
    // server that a person has seen in a list.
    r#"
ALTER TABLE user_connections ADD COLUMN follows_replaced INTEGER NOT NULL DEFAULT 0;
CREATE TABLE seen_databases (
    server_id TEXT PRIMARY KEY,
    names_json TEXT NOT NULL
);
"#,
];

/// The newest schema this build understands.
pub const SCHEMA_VERSION: u32 = MIGRATIONS.len() as u32;

pub fn migrate(conn: &mut Connection) -> Result<(), StoreError> {
    let found: u32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if found > SCHEMA_VERSION {
        return Err(StoreError::NewerSchema {
            found,
            supported: SCHEMA_VERSION,
        });
    }
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(found as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", index as u32 + 1)?;
        tx.commit()?;
    }
    Ok(())
}
