//! Connections: the record every one has, and the configuration of those people add.

use super::{Db, json, label, unjson, unlabel};
use crate::{ConnectionRecord, ConnectionUpsert, SecretHome, StoreError, UserConnectionRecord};
use mirno_contracts::{ConnectionId, ProjectId};
use rusqlite::{OptionalExtension, Row, params};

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
            "INSERT INTO connections (id, project_id, name, environment, dialect, revision, policy_version,
                identity_fingerprint, config_fingerprint, endpoint_label, database_name, schema_name, snapshot_at, restricted_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT(id) DO UPDATE SET project_id = excluded.project_id, name = excluded.name,
                environment = excluded.environment, dialect = excluded.dialect, revision = excluded.revision,
                policy_version = excluded.policy_version, identity_fingerprint = excluded.identity_fingerprint,
                config_fingerprint = excluded.config_fingerprint, endpoint_label = excluded.endpoint_label,
                database_name = excluded.database_name, schema_name = excluded.schema_name,
                snapshot_at = excluded.snapshot_at, restricted_json = excluded.restricted_json",
            params![
                record.id.as_str(),
                record.project_id.as_str(),
                record.name,
                label(&record.environment)?,
                label(&record.dialect)?,
                record.revision,
                record.policy_version,
                record.identity_fingerprint,
                record.config_fingerprint,
                record.endpoint_label,
                record.database,
                record.schema,
                record.snapshot_at,
                json(&record.restricted_columns)?,
            ],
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
        let row = self
            .conn
            .query_row(
                &format!("{CONNECTION_SELECT} WHERE id = ?1"),
                [id.as_str()],
                connection_raw,
            )
            .optional()?;
        row.map(connection_from_raw).transpose()
    }

    pub fn list_connections(&self) -> Result<Vec<ConnectionRecord>, StoreError> {
        let mut stmt = self
            .conn
            .prepare(&format!("{CONNECTION_SELECT} ORDER BY name, id"))?;
        let raws = stmt
            .query_map([], connection_raw)?
            .collect::<Result<Vec<_>, _>>()?;
        raws.into_iter().map(connection_from_raw).collect()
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

    /// Inserts or replaces the configuration of a connection the person added. The matching
    /// `connections` row must exist.
    pub fn put_user_connection(&self, record: &UserConnectionRecord) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO user_connections (id, endpoint_json, epoch, password_home, passphrase_home)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET endpoint_json = excluded.endpoint_json, epoch = excluded.epoch,
                password_home = excluded.password_home, passphrase_home = excluded.passphrase_home",
            params![
                record.id.as_str(),
                json(&record.endpoint)?,
                record.epoch,
                home_label(record.password),
                home_label(record.ssh_passphrase),
            ],
        )?;
        Ok(())
    }

    pub fn get_user_connection(
        &self,
        id: &ConnectionId,
    ) -> Result<Option<UserConnectionRecord>, StoreError> {
        let raw = self
            .conn
            .query_row(
                &format!("{USER_SELECT} WHERE user_connections.id = ?1"),
                [id.as_str()],
                user_raw,
            )
            .optional()?;
        raw.map(user_from_raw).transpose()
    }

    /// Every connection people added and have not removed, with its general record.
    pub fn list_user_connections(
        &self,
    ) -> Result<Vec<(ConnectionRecord, UserConnectionRecord)>, StoreError> {
        let mut statement = self
            .conn
            .prepare(&format!("{USER_SELECT} ORDER BY user_connections.id"))?;
        let raws = statement
            .query_map([], user_raw)?
            .collect::<Result<Vec<_>, _>>()?;
        raws.into_iter()
            .map(|raw| {
                let user = user_from_raw(raw)?;
                let record = self.get_connection(&user.id)?.ok_or(StoreError::NotFound)?;
                Ok((record, user))
            })
            .collect()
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
        Ok(())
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

const CONNECTION_SELECT: &str = "SELECT id, project_id, name, environment, dialect, revision, policy_version, identity_fingerprint, config_fingerprint, endpoint_label, database_name, schema_name, snapshot_at, restricted_json FROM connections";

type ConnectionRaw = (
    String,
    String,
    String,
    String,
    String,
    u32,
    u32,
    Option<String>,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    String,
);

fn connection_raw(r: &Row<'_>) -> rusqlite::Result<ConnectionRaw> {
    Ok((
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
        r.get(6)?,
        r.get(7)?,
        r.get(8)?,
        r.get(9)?,
        r.get(10)?,
        r.get(11)?,
        r.get(12)?,
        r.get(13)?,
    ))
}

fn connection_from_raw(raw: ConnectionRaw) -> Result<ConnectionRecord, StoreError> {
    Ok(ConnectionRecord {
        id: ConnectionId::from(raw.0),
        project_id: ProjectId::from(raw.1),
        name: raw.2,
        environment: unlabel(&raw.3)?,
        dialect: unlabel(&raw.4)?,
        revision: raw.5,
        policy_version: raw.6,
        identity_fingerprint: raw.7,
        config_fingerprint: raw.8,
        endpoint_label: raw.9,
        database: raw.10,
        schema: raw.11,
        snapshot_at: raw.12,
        restricted_columns: unjson(&raw.13)?,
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
        _ => Err(StoreError::Json(serde::de::Error::custom(
            "unknown secret home",
        ))),
    }
}

const USER_SELECT: &str = "SELECT user_connections.id, endpoint_json, epoch, password_home, passphrase_home
    FROM user_connections JOIN connections ON connections.id = user_connections.id AND connections.removed_at IS NULL";

type UserRaw = (String, String, u32, String, String);

fn user_raw(r: &Row<'_>) -> rusqlite::Result<UserRaw> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
}

fn user_from_raw(raw: UserRaw) -> Result<UserConnectionRecord, StoreError> {
    Ok(UserConnectionRecord {
        id: ConnectionId::from(raw.0),
        endpoint: unjson(&raw.1)?,
        epoch: raw.2,
        password: home_from(&raw.3)?,
        ssh_passphrase: home_from(&raw.4)?,
    })
}
