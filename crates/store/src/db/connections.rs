//! Connections: the record every one has, and the configuration of those people add.

use super::{Db, json, label, unjson, unlabel};
use crate::{
    ConnectionRecord, ConnectionUpsert, EachSecret, SecretHome, StoreError, UserConnectionRecord,
};
use mirno_contracts::{ConnectionId, ProjectId, ServerId, SharedServer};
use rusqlite::{OptionalExtension, Row, named_params, params};
use std::sync::LazyLock;

impl Db<'_> {
    /// Upserts by id. A changed endpoint, environment, restricted column set or policy version
    /// bumps the revision and forgets the recorded identity.
    pub fn upsert_connection(
        &self,
        incoming: &ConnectionRecord,
    ) -> Result<ConnectionUpsert, StoreError> {
        self.upsert_connection_keeping(incoming, false)
    }

    /// Like [`Self::upsert_connection`]. With `keep_identity` a revision bump still moves the
    /// recorded identity along, for changes that do not point the connection at another server.
    pub fn upsert_connection_keeping(
        &self,
        incoming: &ConnectionRecord,
        keep_identity: bool,
    ) -> Result<ConnectionUpsert, StoreError> {
        let existing = self.get_connection(&incoming.id)?;
        let mut record = incoming.clone();
        let mut bumped = false;
        if let Some(old) = existing {
            record.revision = old.revision;
            record.identity_fingerprint = old.identity_fingerprint;
            if old.config_fingerprint != incoming.config_fingerprint
                || old.policy_version != incoming.policy_version
            {
                record.revision = old.revision + 1;
                if !keep_identity {
                    record.identity_fingerprint = None;
                }
                bumped = true;
            }
        } else if record.revision == 0 {
            record.revision = 1;
        }
        self.conn.execute(
            &UPSERT,
            named_params! {
                ":id": record.id.as_str(),
                ":project_id": record.project_id.as_str(),
                ":name": record.name,
                ":environment": label(&record.environment)?,
                ":dialect": label(&record.dialect)?,
                ":revision": record.revision,
                ":policy_version": record.policy_version,
                ":identity_fingerprint": record.identity_fingerprint,
                ":config_fingerprint": record.config_fingerprint,
                ":endpoint_label": record.endpoint_label,
                ":database_name": record.database,
                ":schema_name": record.schema,
                ":snapshot_at": record.snapshot_at,
                ":restricted_json": json(&record.restricted_columns)?,
                ":agent_reads": label(&record.agent_reads)?,
            },
        )?;
        Ok(ConnectionUpsert {
            record,
            revision_bumped: bumped,
        })
    }

    pub fn get_connection(
        &self,
        id: &ConnectionId,
    ) -> Result<Option<ConnectionRecord>, StoreError> {
        self.query_one(
            &format!("{} WHERE id = ?1", *SELECT),
            [id.as_str()],
            connection,
        )
    }

    pub fn list_connections(&self) -> Result<Vec<ConnectionRecord>, StoreError> {
        self.query(&format!("{} ORDER BY name, id", *SELECT), [], connection)
    }

    /// Records which database a connection reached first. False when the connection has moved on
    /// to another revision, or has already learned another database.
    pub fn learn_identity(
        &self,
        id: &ConnectionId,
        revision: u32,
        fingerprint: &str,
    ) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE connections SET identity_fingerprint = ?3
             WHERE id = ?1 AND revision = ?2 AND (identity_fingerprint IS NULL OR identity_fingerprint = ?3)",
            params![id.as_str(), revision, fingerprint],
        )?;
        Ok(changed == 1)
    }

    /// Replaces the recorded identity of a connection with one the person accepted.
    pub fn set_identity(&self, id: &ConnectionId, fingerprint: &str) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE connections SET identity_fingerprint = ?2 WHERE id = ?1",
            params![id.as_str(), fingerprint],
        )?;
        if changed == 1 {
            Ok(())
        } else {
            Err(StoreError::NotFound)
        }
    }

    /// Puts a new copy of a database in the place of the known one. False when the connection has
    /// moved on, or expects another database by now.
    pub fn replace_identity(
        &self,
        id: &ConnectionId,
        revision: u32,
        known: &str,
        now: &str,
    ) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE connections SET identity_fingerprint = ?4
             WHERE id = ?1 AND revision = ?2 AND identity_fingerprint = ?3",
            params![id.as_str(), revision, known, now],
        )?;
        Ok(changed == 1)
    }

    /// The databases of a server that a person has seen in a list. `None` before the first one.
    pub fn seen_databases(&self, server: &ServerId) -> Result<Option<Vec<String>>, StoreError> {
        let names: Option<String> = self
            .conn
            .query_row(
                "SELECT names_json FROM seen_databases WHERE server_id = ?1",
                [server.as_str()],
                |row| row.get(0),
            )
            .optional()?;
        names.map(|text| unjson(&text)).transpose()
    }

    pub fn set_seen_databases(
        &self,
        server: &ServerId,
        names: &[String],
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO seen_databases (server_id, names_json) VALUES (?1, ?2)
             ON CONFLICT(server_id) DO UPDATE SET names_json = excluded.names_json",
            params![server.as_str(), json(&names)?],
        )?;
        Ok(())
    }

    /// Inserts or replaces the configuration of a connection the person added. The matching
    /// `connections` row must exist.
    pub fn put_user_connection(&self, record: &UserConnectionRecord) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO user_connections (id, endpoint_json, epoch, password_home, change_password_home, passphrase_home, server_json, follows_replaced)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET endpoint_json = excluded.endpoint_json, epoch = excluded.epoch,
                password_home = excluded.password_home, change_password_home = excluded.change_password_home,
                passphrase_home = excluded.passphrase_home, server_json = excluded.server_json,
                follows_replaced = excluded.follows_replaced",
            params![
                record.id.as_str(),
                json(&record.endpoint)?,
                record.epoch,
                home_label(record.homes.password),
                home_label(record.homes.change_password),
                home_label(record.homes.ssh_passphrase),
                record.server.as_ref().map(json).transpose()?,
                record.follows_replaced,
            ],
        )?;
        Ok(())
    }

    /// Puts a connection people added under a server, without touching anything else about it.
    pub fn set_shared_server(
        &self,
        id: &ConnectionId,
        server: &SharedServer,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE user_connections SET server_json = ?2 WHERE id = ?1",
            params![id.as_str(), json(server)?],
        )?;
        if changed == 1 {
            Ok(())
        } else {
            Err(StoreError::NotFound)
        }
    }

    pub fn get_user_connection(
        &self,
        id: &ConnectionId,
    ) -> Result<Option<UserConnectionRecord>, StoreError> {
        self.query_one(
            &format!("{USER_SELECT} WHERE user_connections.id = ?1"),
            [id.as_str()],
            user_connection,
        )
    }

    /// Every connection people added and have not removed, with its general record. Leaves out
    /// one that this build cannot read, so the others still open.
    pub fn list_user_connections(
        &self,
    ) -> Result<Vec<(ConnectionRecord, UserConnectionRecord)>, StoreError> {
        self.query_readable(
            "connection",
            &format!("{USER_SELECT} ORDER BY user_connections.id"),
            [],
            |row| {
                let user = user_connection(row)?;
                let record = self.get_connection(&user.id)?.ok_or(StoreError::NotFound)?;
                Ok((record, user))
            },
        )
    }

    /// Ends a connection people added. Its general row stays, marked removed, because threads
    /// and artifacts point at it as history. Its configuration is deleted.
    pub fn mark_connection_removed(&self, id: &ConnectionId, at: &str) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE connections SET removed_at = ?2 WHERE id = ?1 AND removed_at IS NULL",
            params![id.as_str(), at],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound);
        }
        self.conn
            .execute("DELETE FROM user_connections WHERE id = ?1", [id.as_str()])?;
        // The list of a server goes with the last of its databases.
        self.conn.execute(
            "DELETE FROM seen_databases WHERE server_id NOT IN
             (SELECT json_extract(server_json, '$.id') FROM user_connections WHERE server_json IS NOT NULL)",
            [],
        )?;
        self.set_area_names(id, &[])
    }

    pub fn removed_connection_ids(&self) -> Result<Vec<ConnectionId>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT id FROM connections WHERE removed_at IS NOT NULL")?;
        let ids = statement
            .query_map([], |row| row.get::<_, String>(0))?
            .map(|id| id.map(ConnectionId::from))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    pub fn is_connection_removed(&self, id: &ConnectionId) -> Result<bool, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT removed_at IS NOT NULL FROM connections WHERE id = ?1",
                [id.as_str()],
                |row| row.get::<_, bool>(0),
            )
            .optional()?
            .unwrap_or(false))
    }
}

/// Every column of `connections` that a record holds. The statements below are made from this
/// list, and a record reads each column by its name.
const COLUMNS: [&str; 15] = [
    "id",
    "project_id",
    "name",
    "environment",
    "dialect",
    "revision",
    "policy_version",
    "identity_fingerprint",
    "config_fingerprint",
    "endpoint_label",
    "database_name",
    "schema_name",
    "snapshot_at",
    "restricted_json",
    "agent_reads",
];

static SELECT: LazyLock<String> =
    LazyLock::new(|| format!("SELECT {} FROM connections", COLUMNS.join(", ")));

static UPSERT: LazyLock<String> = LazyLock::new(|| {
    let names = COLUMNS.join(", ");
    let values = COLUMNS.map(|column| format!(":{column}")).join(", ");
    let changes = COLUMNS
        .iter()
        .filter(|column| **column != "id")
        .map(|column| format!("{column} = excluded.{column}"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "INSERT INTO connections ({names}) VALUES ({values}) ON CONFLICT(id) DO UPDATE SET {changes}"
    )
});

fn connection(r: &Row<'_>) -> Result<ConnectionRecord, StoreError> {
    Ok(ConnectionRecord {
        id: ConnectionId::from(r.get::<_, String>("id")?),
        project_id: ProjectId::from(r.get::<_, String>("project_id")?),
        name: r.get("name")?,
        environment: unlabel(&r.get::<_, String>("environment")?)?,
        dialect: unlabel(&r.get::<_, String>("dialect")?)?,
        revision: r.get("revision")?,
        policy_version: r.get("policy_version")?,
        identity_fingerprint: r.get("identity_fingerprint")?,
        config_fingerprint: r.get("config_fingerprint")?,
        endpoint_label: r.get("endpoint_label")?,
        database: r.get("database_name")?,
        schema: r.get("schema_name")?,
        snapshot_at: r.get("snapshot_at")?,
        restricted_columns: unjson(&r.get::<_, String>("restricted_json")?)?,
        agent_reads: unlabel(&r.get::<_, String>("agent_reads")?)?,
    })
}

fn home_label(home: SecretHome) -> &'static str {
    match home {
        SecretHome::None => "none",
        SecretHome::Keychain => "keychain",
        SecretHome::Session => "session",
    }
}

fn home_from(text: &str) -> Result<SecretHome, StoreError> {
    match text {
        "none" => Ok(SecretHome::None),
        "keychain" => Ok(SecretHome::Keychain),
        "session" => Ok(SecretHome::Session),
        _ => Err(StoreError::Unreadable),
    }
}

const USER_SELECT: &str = "SELECT user_connections.id AS id, endpoint_json, epoch, password_home,
    change_password_home, passphrase_home, server_json, follows_replaced FROM user_connections JOIN connections ON connections.id = user_connections.id AND connections.removed_at IS NULL";

fn user_connection(r: &Row<'_>) -> Result<UserConnectionRecord, StoreError> {
    Ok(UserConnectionRecord {
        id: ConnectionId::from(r.get::<_, String>("id")?),
        endpoint: unjson(&r.get::<_, String>("endpoint_json")?)?,
        epoch: r.get("epoch")?,
        homes: EachSecret {
            password: home_from(&r.get::<_, String>("password_home")?)?,
            change_password: home_from(&r.get::<_, String>("change_password_home")?)?,
            ssh_passphrase: home_from(&r.get::<_, String>("passphrase_home")?)?,
        },
        server: r
            .get::<_, Option<String>>("server_json")?
            .map(|text| unjson(&text))
            .transpose()?,
        follows_replaced: r.get("follows_replaced")?,
    })
}
