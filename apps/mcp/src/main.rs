use mirno_mcp::backend::Offline;
use mirno_mcp::demo::Demo;
use mirno_mcp::linked::Linked;
use mirno_mcp::server::MirnoServer;
use mirno_mcp::source::{Local, Source};
use rmcp::{ServiceExt, transport::stdio};
use std::io::Write;
use std::process::ExitCode;
use std::sync::Arc;

const USAGE: &str = "mirno-mcp [--demo]\n\n\
Stdio MCP server for Mirno.\n\n\
  --demo     Serve synthetic sample data. Every result is labelled \"Sample data\".\n\
  --version  Print the version.\n\
  --help     Print this text.\n\n\
Mirno starts this server for an agent and gives it a key. Without one, and without --demo,\n\
every tool answers APP_NOT_RUNNING.\n\
Logs go to standard error. Set MIRNO_LOG to change the level.";

enum Command {
    Run { demo: bool },
    Print(String),
    Refuse(String),
}

fn parse<I: Iterator<Item = String>>(args: I) -> Command {
    let mut demo = false;
    for arg in args {
        match arg.as_str() {
            "--demo" => demo = true,
            "--help" | "-h" => return Command::Print(USAGE.to_owned()),
            "--version" | "-V" => {
                return Command::Print(format!("mirno-mcp {}", env!("CARGO_PKG_VERSION")));
            }
            other => return Command::Refuse(format!("Unknown argument: {other}\n\n{USAGE}")),
        }
    }
    Command::Run { demo }
}

#[tokio::main]
async fn main() -> ExitCode {
    let demo = match parse(std::env::args().skip(1)) {
        Command::Run { demo } => demo,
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
    let linked = if demo {
        None
    } else {
        Linked::from_environment().await
    };
    let source: Arc<dyn Source> = match linked {
        Some(linked) => Arc::new(linked),
        None if demo => Arc::new(Local(Arc::new(Demo))),
        None => Arc::new(Local(Arc::new(Offline))),
    };
    tracing::info!(source = ?source, "mirno-mcp starting");

    let service = match MirnoServer::new(source).serve(stdio()).await {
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
