use crate::{server::FixtureConfirmation, setup::bridge_setup};
use mirno_contracts::Dialect;
use mirno_core::ServiceConfig;
use mirno_fixtures::Servers;
use mirno_samples::{SampleError, Samples};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// The bridge's service: the sample projects on the chosen engine, and nothing else. Setup may
/// reach `servers` and the bridge's own files. Blocks while it writes the SQLite files.
///
/// # Errors
/// Returns an error when the samples cannot be written, or are not on the servers.
pub fn bridge_config(
    data_dir: &Path,
    confirmation: FixtureConfirmation,
    engine: Dialect,
    servers: Option<Servers>,
    program_file: Option<PathBuf>,
) -> Result<ServiceConfig, SampleError> {
    let samples = match engine {
        Dialect::Sqlite => Samples::in_files(data_dir)?,
        Dialect::Postgres | Dialect::Mysql => {
            let servers = servers.as_ref().ok_or(SampleError::NoServerFor(engine))?;
            Samples::on_server(engine, servers)?
        }
    };
    let mut config = ServiceConfig::new(
        data_dir,
        env!("CARGO_PKG_VERSION"),
        Arc::new(confirmation),
        bridge_setup(data_dir, servers, program_file),
    );
    samples.add_to(&mut config);
    Ok(config)
}
