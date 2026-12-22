//! `mirno-bridge`: serves the real service over a loopback WebSocket for browser development.
//!
//! The token comes from `MIRNO_BRIDGE_TOKEN`, never from arguments, so it stays out of process
//! listings. Once listening it writes one line to stderr, `MIRNO_BRIDGE_LISTENING {"port":N}`,
//! which `scripts/dev-web.mjs` reads.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use mirno_bridge::server::{self, FixtureConfirmation, ServerOptions};
use mirno_bridge::{bridge_setup, sample_config, server_config};
use mirno_contracts::Dialect;
use mirno_core::Service;
use mirno_fixtures::Servers;
use tokio::sync::watch;

const TOKEN_VARIABLE: &str = "MIRNO_BRIDGE_TOKEN";
const USAGE: &str = "usage: mirno-bridge --origin <http://host:port> --data-dir <path> \
[--port <n>] [--confirm allow|deny] [--engine sqlite|postgres|mysql]";

struct Args {
    origin: String,
    data_dir: PathBuf,
    port: u16,
    confirm_allow: bool,
    engine: Dialect,
}

fn parse_args() -> Result<Args, String> {
    let mut origin = None;
    let mut data_dir = None;
    let mut port = 0u16;
    let mut confirm_allow = true;
    let mut engine = Dialect::Sqlite;
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let (name, inline) = match flag.split_once('=') {
            Some((name, value)) => (name.to_owned(), Some(value.to_owned())),
            None => (flag, None),
        };
        let mut value = || {
            inline
                .clone()
                .or_else(|| args.next())
                .ok_or(format!("{name} needs a value"))
        };
        match name.as_str() {
            "--origin" => origin = Some(value()?),
            "--data-dir" => data_dir = Some(PathBuf::from(value()?)),
            "--port" => {
                port = value()?
                    .parse()
                    .map_err(|_| "--port must be 0 to 65535".to_owned())?
            }
            "--confirm" => {
                confirm_allow = match value()?.as_str() {
                    "allow" => true,
                    "deny" => false,
                    _ => return Err("--confirm must be allow or deny".to_owned()),
                }
            }
            "--engine" => {
                engine = match value()?.as_str() {
                    "sqlite" => Dialect::Sqlite,
                    "postgres" => Dialect::Postgres,
                    "mysql" => Dialect::Mysql,
                    _ => return Err("--engine must be sqlite, postgres or mysql".to_owned()),
                }
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(Args {
        origin: origin.ok_or("--origin is required")?,
        data_dir: data_dir.ok_or("--data-dir is required")?,
        port,
        confirm_allow,
        engine,
    })
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            tracing::error!("{message}\n{USAGE}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), String> {
    let args = parse_args()?;
    let token =
        std::env::var(TOKEN_VARIABLE).map_err(|_| format!("{TOKEN_VARIABLE} is not set"))?;
    let options = ServerOptions::new(args.origin, token);

    let confirmation = Arc::new(FixtureConfirmation::new(args.confirm_allow));
    // Writing the sample databases blocks, so keep it off the async threads.
    let data_dir = args.data_dir.clone();
    let version = env!("CARGO_PKG_VERSION");
    // The disposable servers, when they run, are the only remote endpoints setup may reach.
    let fixtures = Servers::from_env().ok();
    let setup = bridge_setup(&args.data_dir, fixtures.clone());
    let config = match args.engine {
        Dialect::Sqlite => tokio::task::spawn_blocking(move || {
            sample_config(&data_dir, version, confirmation, setup)
        })
        .await
        .map_err(|error| error.to_string())?,
        engine => {
            let servers = fixtures.ok_or_else(|| {
                "MIRNO_SERVERS is not set or unreadable. Start the servers first.".to_owned()
            })?;
            server_config(&data_dir, version, confirmation, setup, engine, &servers)
        }
    }
    .map_err(|error| error.to_string())?;
    let service = Service::start(config)
        .await
        .map_err(|error| error.to_string())?;

    let listener = server::bind(args.port)
        .await
        .map_err(|error| error.to_string())?;
    let port = listener
        .local_addr()
        .map_err(|error| error.to_string())?
        .port();
    let (stop, stopped) = watch::channel(false);
    let serving = tokio::spawn(server::serve(service.clone(), listener, options, stopped));

    // Printed once the socket is bound so a launcher can read the port.
    let _ = writeln!(
        std::io::stderr(),
        "MIRNO_BRIDGE_LISTENING {{\"port\":{port}}}"
    );

    let signalled = tokio::signal::ctrl_c().await;
    if signalled.is_err() {
        tracing::warn!("could not listen for interrupt; stopping");
    }
    let _ = stop.send(true);
    let result = serving.await.map_err(|error| error.to_string())?;
    service.shutdown().await;
    result.map_err(|error| error.to_string())
}
