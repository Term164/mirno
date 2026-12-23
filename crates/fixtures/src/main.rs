//! `cargo run -p mirno-fixtures -- seed <dir>` creates the synthetic SQLite files.
//! `-- samples <dir>` adds the million-row table to Production. `-- reset <dir>` removes only
//! files this tool created. `-- servers <dir>` writes the scripts, certificates and random
//! passwords for the disposable PostgreSQL and MySQL containers.

use mirno_fixtures::{
    ACTIVITY_CONNECTION, ACTIVITY_SAMPLE_ROWS, add_activity_samples, build_sqlite, connections,
    path_for, reset_sqlite,
};
use std::{
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

#[cfg(feature = "servers")]
fn write_servers(dir: &std::path::Path) -> Result<String, String> {
    mirno_fixtures::write_server_files(dir)
        .map_err(|e| format!("Could not write the server files: {e}"))?;
    Ok(format!("Server files are ready in {}.", dir.display()))
}

#[cfg(not(feature = "servers"))]
fn write_servers(_dir: &std::path::Path) -> Result<String, String> {
    Err("This build has no server files. Build it with the servers feature.".to_owned())
}

fn run(args: &[String]) -> Result<String, String> {
    let (command, dir) = match args {
        [command, dir] => (command.as_str(), PathBuf::from(dir)),
        _ => {
            return Err(
                "Usage: mirno-fixtures <seed|samples|reset|servers> <directory>".to_owned(),
            );
        }
    };
    match command {
        "seed" => {
            build_sqlite(&dir).map_err(|e| format!("Could not write the fixtures: {e}"))?;
            Ok(format!("Fixtures are ready in {}.", dir.display()))
        }
        "samples" => {
            build_sqlite(&dir).map_err(|e| format!("Could not write the fixtures: {e}"))?;
            let production = connections()
                .into_iter()
                .find(|c| c.id.as_str() == ACTIVITY_CONNECTION)
                .ok_or_else(|| "The Production fixture is missing.".to_owned())?;
            add_activity_samples(&path_for(&dir, &production), ACTIVITY_SAMPLE_ROWS)
                .map_err(|e| format!("Could not add activity samples: {e}"))?;
            Ok(format!("Added {ACTIVITY_SAMPLE_ROWS} activity samples."))
        }
        "reset" => {
            let removed = reset_sqlite(&dir).map_err(|e| format!("Could not reset: {e}"))?;
            Ok(format!("Removed {} fixture files.", removed.len()))
        }
        "servers" => write_servers(&dir),
        _ => Err("Usage: mirno-fixtures <seed|samples|reset|servers> <directory>".to_owned()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(message) => {
            let _ = writeln!(io::stdout(), "{message}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            let _ = writeln!(io::stderr(), "{message}");
            ExitCode::FAILURE
        }
    }
}
