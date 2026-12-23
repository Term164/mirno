use std::path::Path;
use std::sync::Arc;

use mirno_agents::AgentProvider;
use mirno_agents::simulator::{Simulator, SimulatorConfig};
use mirno_contracts::Dialect;
use mirno_core::{
    ConnectionSeed, FixedClock, ServiceConfig, SetupConfig, SystemClock, TrustedConfirmation,
};
use mirno_drivers::{Credentials, Endpoint};
#[cfg(feature = "server")]
use mirno_drivers::{Secret, ServerEndpoint, TlsPolicy};
#[cfg(feature = "server")]
use mirno_fixtures::Servers;
use mirno_fixtures::{
    ACTIVITY_SAMPLE_ROWS, FixtureConnection, add_activity_samples, build_sqlite, clock_now,
    connections, path_for, projects,
};

/// The one connection that gets the million-row table, for the slow-query scenario.
const ACTIVITY_CONNECTION: &str = "con_lumen_production";

/// Folder inside the data directory that holds the synthetic databases.
const SAMPLE_DIR: &str = "sample";

#[derive(Debug, thiserror::Error)]
pub enum SampleError {
    #[error("The sample databases could not be written: {0}")]
    Write(#[from] std::io::Error),
    #[error("The disposable servers do not hold this sample database.")]
    NoServer,
}

/// A service configuration made only of synthetic fixtures.
///
/// It writes the fixture databases under `<data_dir>/sample` when they are missing (blocking, so call it off an async thread) and points
/// every connection at them. Agents see the fixture clock so the known totals stay true; security time is the system clock.
/// `confirmation` is the only path to an agent grant: the desktop passes a native dialog, the
/// development bridge passes a fixed answer. `setup` is how the host stores secrets, opens the
/// setup window and limits which endpoints a person may add.
///
/// # Errors
/// Returns an error when the sample databases cannot be written.
pub fn sample_config(
    data_dir: &Path,
    app_version: &str,
    confirmation: Arc<dyn TrustedConfirmation>,
    setup: SetupConfig,
) -> Result<ServiceConfig, SampleError> {
    let sample_dir = data_dir.join(SAMPLE_DIR);
    build_sqlite(&sample_dir)?;
    let all = connections();
    if let Some(production) = all.iter().find(|c| c.id.as_str() == ACTIVITY_CONNECTION) {
        // Takes about two seconds the first time and is a no-op afterwards.
        add_activity_samples(&path_for(&sample_dir, production), ACTIVITY_SAMPLE_ROWS)?;
    }
    let seeds = all
        .into_iter()
        .map(|fixture| {
            let place = Place {
                dialect: fixture.dialect,
                endpoint: Endpoint::Sqlite {
                    path: sample_dir.join(&fixture.file_name),
                },
                credentials: Credentials::default(),
                label: fixture.file_name.clone(),
                schema: fixture.schema.clone(),
            };
            seed(fixture, place)
        })
        .collect();
    Ok(config(data_dir, app_version, confirmation, setup, seeds))
}

/// Where one fixture lives on a particular engine.
struct Place {
    dialect: Dialect,
    endpoint: Endpoint,
    credentials: Credentials,
    label: String,
    schema: Option<String>,
}

fn seed(fixture: FixtureConnection, place: Place) -> ConnectionSeed {
    ConnectionSeed {
        connection_id: fixture.id,
        project_id: fixture.project_id,
        name: fixture.name,
        environment: fixture.environment,
        dialect: place.dialect,
        endpoint: place.endpoint,
        credentials: place.credentials,
        endpoint_label: place.label,
        database: fixture.database,
        schema: place.schema,
        snapshot_at: fixture.snapshot_at,
        restricted_columns: fixture.restricted_columns,
    }
}

/// The same projects and connections as [`sample_config`], on a disposable PostgreSQL or MySQL
/// server that `pnpm servers up` started. Development and tests only.
///
/// # Errors
/// Returns an error for SQLite, which has no server, and when a fixture has no reader account.
#[cfg(feature = "server")]
pub fn server_config(
    data_dir: &Path,
    app_version: &str,
    confirmation: Arc<dyn TrustedConfirmation>,
    setup: SetupConfig,
    dialect: Dialect,
    servers: &Servers,
) -> Result<ServiceConfig, SampleError> {
    let server = servers.server(dialect).ok_or(SampleError::NoServer)?;
    let seeds = connections()
        .into_iter()
        .map(|fixture| {
            let login = server
                .readers
                .get(&fixture.database)
                .ok_or(SampleError::NoServer)?;
            let schema = match dialect {
                Dialect::Postgres => fixture.schema.clone(),
                Dialect::Sqlite | Dialect::Mysql => None,
            };
            let endpoint = ServerEndpoint {
                host: server.host.clone(),
                port: server.port,
                database: fixture.database.clone(),
                schema: schema.clone(),
                user: login.user.clone(),
                tls: TlsPolicy::Verify {
                    ca_file: Some(servers.ca_file.clone()),
                },
                ssh: None,
            };
            let place = Place {
                dialect,
                endpoint: match dialect {
                    Dialect::Mysql => Endpoint::Mysql(endpoint),
                    Dialect::Sqlite | Dialect::Postgres => Endpoint::Postgres(endpoint),
                },
                credentials: Credentials {
                    password: Some(Secret::new(&login.password)),
                    ssh_passphrase: None,
                },
                label: format!("{}:{}", server.host, server.port),
                schema,
            };
            Ok(seed(fixture, place))
        })
        .collect::<Result<_, SampleError>>()?;
    Ok(config(data_dir, app_version, confirmation, setup, seeds))
}

fn config(
    data_dir: &Path,
    app_version: &str,
    confirmation: Arc<dyn TrustedConfirmation>,
    setup: SetupConfig,
    connections: Vec<ConnectionSeed>,
) -> ServiceConfig {
    let simulator: Arc<dyn AgentProvider> = Arc::new(Simulator::new(SimulatorConfig::default()));
    ServiceConfig {
        data_dir: data_dir.to_path_buf(),
        app_version: app_version.to_owned(),
        clock: Arc::new(SystemClock),
        agent_clock: Arc::new(FixedClock(clock_now())),
        projects: projects(),
        connections,
        providers: vec![simulator],
        confirmation,
        setup,
    }
}
