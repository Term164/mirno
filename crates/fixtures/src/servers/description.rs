//! What the disposable servers are called and how to log in to them.

use super::{SERVER_HOST, SERVERS_ENV};
use crate::connections::connections;
use mirno_contracts::Dialect;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io, path::PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Login {
    pub user: String,
    pub password: String,
}

/// One running disposable server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FixtureServer {
    pub host: String,
    /// Zero until the containers run and the port is known.
    pub port: u16,
    /// Owns everything. For tests that build their own tables, never for a connection.
    pub admin: Login,
    /// A restricted reader for each fixture database, by database name.
    pub readers: BTreeMap<String, Login>,
    /// The account for reviewed changes of each fixture database, on an engine that has them.
    pub writers: BTreeMap<String, Login>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Servers {
    /// Signs the certificate both servers use.
    pub ca_file: PathBuf,
    /// Signs nothing. For tests that expect a certificate to be refused.
    pub other_ca_file: PathBuf,
    pub postgres: FixtureServer,
    pub mysql: FixtureServer,
}

impl Servers {
    /// Reads the description named by `MIRNO_SERVERS`.
    ///
    /// # Errors
    /// Returns an error that says how to start the servers when they are not described.
    pub fn from_env() -> io::Result<Self> {
        let path = std::env::var_os(SERVERS_ENV).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("{SERVERS_ENV} is not set. Run the tests with `pnpm test:servers`."),
            )
        })?;
        serde_json::from_slice(&fs::read(path)?).map_err(io::Error::other)
    }

    #[must_use]
    pub fn server(&self, dialect: Dialect) -> Option<&FixtureServer> {
        match dialect {
            Dialect::Sqlite => None,
            Dialect::Postgres => Some(&self.postgres),
            Dialect::Mysql => Some(&self.mysql),
        }
    }
}

fn random_password() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// One login for each fixture database.
fn accounts(role: &str) -> BTreeMap<String, Login> {
    connections()
        .into_iter()
        .map(|c| {
            let login = Login {
                user: format!("{}_{role}", c.database),
                password: random_password(),
            };
            (c.database, login)
        })
        .collect()
}

pub(super) fn logins() -> FixtureServer {
    FixtureServer {
        host: SERVER_HOST.to_owned(),
        port: 0,
        admin: Login {
            user: String::new(),
            password: random_password(),
        },
        readers: accounts("reader"),
        writers: accounts("writer"),
    }
}
