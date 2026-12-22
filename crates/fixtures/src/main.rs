//! `cargo run -p mirno-fixtures -- seed <dir>` creates the synthetic SQLite files.
//! `-- samples <dir>` adds the million-row table to Production. `-- reset <dir>` removes only
//! files this tool created.

use mirno_fixtures::{
    ACTIVITY_SAMPLE_ROWS, add_activity_samples, build_sqlite, connections, path_for, reset_sqlite,
};
use std::{
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

fn run(args: &[String]) -> Result<String, String> {
    let (command, dir) = match args {
        [command, dir] => (command.as_str(), PathBuf::from(dir)),
        _ => return Err("Usage: mirno-fixtures <seed|samples|reset> <directory>".to_owned()),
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
                .find(|c| c.id.as_str() == "con_lumen_production")
                .ok_or_else(|| "The Production fixture is missing.".to_owned())?;
            add_activity_samples(&path_for(&dir, &production), ACTIVITY_SAMPLE_ROWS)
                .map_err(|e| format!("Could not add activity samples: {e}"))?;
            Ok(format!("Added {ACTIVITY_SAMPLE_ROWS} activity samples."))
        }
        "reset" => {
            let removed = reset_sqlite(&dir).map_err(|e| format!("Could not reset: {e}"))?;
            Ok(format!("Removed {} fixture files.", removed.len()))
        }
        _ => Err("Usage: mirno-fixtures <seed|samples|reset> <directory>".to_owned()),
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
