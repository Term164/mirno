//! The sample projects. A host adds them to its own service configuration; without them Mirno
//! starts empty and works the same.
//!
//! Everything here is synthetic: the databases come from `mirno-fixtures` and the agent is the
//! simulator, which talks to no provider.

use mirno_agents::{
    AgentProvider,
    simulator::{Simulator, SimulatorConfig},
};
use mirno_contracts::{Dialect, Project};
use mirno_core::{ConnectionSeed, FixedClock, ServiceConfig};
use mirno_drivers::{Credentials, Endpoint, Secret, ServerEndpoint, TlsPolicy};
use mirno_fixtures::{
    ACTIVITY_SAMPLE_ROWS, FixtureConnection, FixtureServer, Servers, add_activity_samples,
    build_sqlite, clock_now, connections, path_for, projects,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// The one connection that gets the million-row table, for the slow-query scenario.
const ACTIVITY_CONNECTION: &str = "con_lumen_production";

/// Folder inside the data directory that holds the synthetic databases.
const FOLDER: &str = "sample";

#[derive(Debug, thiserror::Error)]
pub enum SampleError {
    #[error("The sample databases could not be written: {0}")]
    Write(#[from] std::io::Error),
    #[error("The disposable servers do not hold this sample database.")]
    NotOnServer,
}

/// Where the synthetic SQLite files of a data directory are.
#[must_use]
pub fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join(FOLDER)
}

/// The sample projects with a place for each of their connections.
pub struct Samples {
    projects: Vec<Project>,
    connections: Vec<ConnectionSeed>,
}

impl Samples {
    /// SQLite files under [`folder`]. Writes the ones that are missing, which blocks and takes
    /// about two seconds the first time, so call it off an async thread.
    ///
    /// # Errors
    /// Returns an error when the files cannot be written.
    pub fn in_files(data_dir: &Path) -> Result<Self, SampleError> {
        let folder = folder(data_dir);
        build_sqlite(&folder)?;
        let fixtures = connections();
        if let Some(busy) = fixtures
            .iter()
            .find(|c| c.id.as_str() == ACTIVITY_CONNECTION)
        {
            add_activity_samples(&path_for(&folder, busy), ACTIVITY_SAMPLE_ROWS)?;
        }
        Ok(Self {
            projects: projects(),
            connections: fixtures
                .into_iter()
                .map(|fixture| in_file(&folder, fixture))
                .collect(),
        })
    }

    /// The same connections on a disposable PostgreSQL or MySQL server that `pnpm servers up`
    /// started. Development and tests only.
    ///
    /// # Errors
    /// Returns an error for SQLite, which has no server, and when a fixture has no reader account.
    pub fn on_server(dialect: Dialect, servers: &Servers) -> Result<Self, SampleError> {
        let server = servers.server(dialect).ok_or(SampleError::NotOnServer)?;
        Ok(Self {
            projects: projects(),
            connections: connections()
                .into_iter()
                .map(|fixture| on_server(dialect, server, &servers.ca_file, fixture))
                .collect::<Result<_, _>>()?,
        })
    }

    /// Adds the samples to what a host starts with. The simulated agent sees the fixtures' own
    /// date, so the known totals stay true. Security time is left alone.
    pub fn add_to(self, config: &mut ServiceConfig) {
        let simulator: Arc<dyn AgentProvider> =
            Arc::new(Simulator::new(SimulatorConfig::default()));
        config.projects.extend(self.projects);
        config.connections.extend(self.connections);
        config.providers.push(simulator);
        config.agent_clock = Arc::new(FixedClock(clock_now()));
    }
}

fn in_file(folder: &Path, fixture: FixtureConnection) -> ConnectionSeed {
    ConnectionSeed {
        dialect: fixture.dialect,
        endpoint: Endpoint::Sqlite {
            path: folder.join(&fixture.file_name),
        },
        credentials: Credentials::default(),
        endpoint_label: fixture.file_name,
        schema: fixture.schema,
        connection_id: fixture.id,
        project_id: fixture.project_id,
        name: fixture.name,
        environment: fixture.environment,
        database: fixture.database,
        snapshot_at: fixture.snapshot_at,
        restricted_columns: fixture.restricted_columns,
    }
}

fn on_server(
    dialect: Dialect,
    server: &FixtureServer,
    ca_file: &Path,
    fixture: FixtureConnection,
) -> Result<ConnectionSeed, SampleError> {
    let login = server
        .readers
        .get(&fixture.database)
        .ok_or(SampleError::NotOnServer)?;
    let schema = fixture.schema.filter(|_| dialect == Dialect::Postgres);
    let endpoint = ServerEndpoint {
        host: server.host.clone(),
        port: server.port,
        database: fixture.database.clone(),
        schema: schema.clone(),
        user: login.user.clone(),
        tls: TlsPolicy::Verify {
            ca_file: Some(ca_file.to_path_buf()),
        },
        ssh: None,
    };
    Ok(ConnectionSeed {
        dialect,
        endpoint: match dialect {
            Dialect::Mysql => Endpoint::Mysql(endpoint),
            Dialect::Postgres => Endpoint::Postgres(endpoint),
            Dialect::Sqlite => return Err(SampleError::NotOnServer),
        },
        credentials: Credentials {
            password: Some(Secret::new(&login.password)),
            ssh_passphrase: None,
        },
        endpoint_label: format!("{}:{}", server.host, server.port),
        schema,
        connection_id: fixture.id,
        project_id: fixture.project_id,
        name: fixture.name,
        environment: fixture.environment,
        database: fixture.database,
        snapshot_at: fixture.snapshot_at,
        restricted_columns: fixture.restricted_columns,
    })
}
