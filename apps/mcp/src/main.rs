use mirno_mcp::server::MirnoServer;
use mirno_mcp::tools::Mode;
use rmcp::{ServiceExt, transport::stdio};
use std::io::Write;
use std::process::ExitCode;

const USAGE: &str = "mirno-mcp [--demo]\n\n\
Stdio MCP server for Mirno.\n\n\
  --demo     Serve synthetic sample data. Every result is labelled \"Sample data\".\n\
  --version  Print the version.\n\
  --help     Print this text.\n\n\
Without --demo every tool answers APP_NOT_RUNNING until the Mirno desktop app is connected.\n\
Logs go to standard error. Set MIRNO_LOG to change the level.";

enum Command {
    Run(Mode),
    Print(String),
    Refuse(String),
}

fn parse<I: Iterator<Item = String>>(args: I) -> Command {
    let mut mode = Mode::Offline;
    for arg in args {
        match arg.as_str() {
            "--demo" => mode = Mode::Demo,
            "--help" | "-h" => return Command::Print(USAGE.to_owned()),
            "--version" | "-V" => {
                return Command::Print(format!("mirno-mcp {}", env!("CARGO_PKG_VERSION")));
            }
            other => return Command::Refuse(format!("Unknown argument: {other}\n\n{USAGE}")),
        }
    }
    Command::Run(mode)
}

#[tokio::main]
async fn main() -> ExitCode {
    let mode = match parse(std::env::args().skip(1)) {
        Command::Run(mode) => mode,
        Command::Print(text) => {
            return if writeln!(std::io::stdout(), "{text}").is_ok() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        }
        Command::Refuse(text) => {
            let _ = writeln!(std::io::stderr(), "{text}");
            return ExitCode::from(2);
        }
    };

    // Standard output belongs to the protocol. Logs go to standard error only.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("MIRNO_LOG")
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("mirno_mcp=info,rmcp=warn")),
        )
        .init();
    tracing::info!(demo = mode == Mode::Demo, "mirno-mcp starting");

    let service = match MirnoServer::new(mode).serve(stdio()).await {
        Ok(service) => service,
        Err(error) => {
            tracing::error!(%error, "could not start the MCP session");
            return ExitCode::FAILURE;
        }
    };
    match service.waiting().await {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "the MCP session ended with an error");
            ExitCode::FAILURE
        }
    }
}
