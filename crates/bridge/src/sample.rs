use std::path::Path;
use std::sync::Arc;

use mirno_agents::AgentProvider;
use mirno_agents::simulator::{Simulator, SimulatorConfig};
use mirno_core::{ConnectionSeed, FixedClock, ServiceConfig, SystemClock, TrustedConfirmation};
use mirno_drivers::{Credentials, Endpoint};
use mirno_fixtures::{
    ACTIVITY_SAMPLE_ROWS, add_activity_samples, build_sqlite, clock_now, connections, path_for,
    projects,
};

/// The one connection that gets the million-row table, for the slow-query scenario.
const ACTIVITY_CONNECTION: &str = "con_lumen_production";

/// Folder inside the data directory that holds the synthetic databases.
const SAMPLE_DIR: &str = "sample";

#[derive(Debug, thiserror::Error)]
pub enum SampleError {
    #[error("The sample databases could not be written: {0}")]
    Write(#[from] std::io::Error),
}

/// A service configuration made only of synthetic fixtures.
///
/// It writes the fixture databases under `<data_dir>/sample` when they are missing (blocking, so call it off an async thread) and points
/// every connection at them. Agents see the fixture clock so the known totals stay true; security time is the system clock.
/// `confirmation` is the only path to an agent grant: the desktop passes a native dialog, the
/// development bridge passes a fixed answer.
///
/// # Errors
/// Returns an error when the sample databases cannot be written.
pub fn sample_config(
    data_dir: &Path,
    app_version: &str,
    confirmation: Arc<dyn TrustedConfirmation>,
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
        .map(|fixture| ConnectionSeed {
            connection_id: fixture.id,
            project_id: fixture.project_id,
            name: fixture.name,
            environment: fixture.environment,
            dialect: fixture.dialect,
            endpoint: Endpoint::Sqlite {
                path: sample_dir.join(&fixture.file_name),
            },
            credentials: Credentials::default(),
            endpoint_label: fixture.file_name,
            database: fixture.database,
            schema: fixture.schema,
            snapshot_at: fixture.snapshot_at,
            restricted_columns: fixture.restricted_columns,
        })
        .collect();
    let simulator: Arc<dyn AgentProvider> = Arc::new(Simulator::new(SimulatorConfig::default()));
    Ok(ServiceConfig {
        data_dir: data_dir.to_path_buf(),
        app_version: app_version.to_owned(),
        clock: Arc::new(SystemClock),
        agent_clock: Arc::new(FixedClock(clock_now())),
        projects: projects(),
        connections: seeds,
        providers: vec![simulator],
        confirmation,
    })
}
