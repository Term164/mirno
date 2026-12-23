use mirno_link::PAIRING_ARGUMENT;
use mirno_mcp::backend::Offline;
use mirno_mcp::demo::Demo;
use mirno_mcp::linked::Linked;
use mirno_mcp::server::MirnoServer;
use mirno_mcp::source::{Local, Source};
use rmcp::{ServiceExt, transport::stdio};
use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

const USAGE: &str = "mirno-mcp [--pairing <file> | --demo]\n\n\
Stdio MCP server for Mirno.\n\n\
  --pairing  The key file of a program that was paired in Mirno. Mirno's settings show the path.\n\
  --demo     Serve synthetic sample data. Every result is labelled \"Sample data\".\n\
  --version  Print the version.\n\
  --help     Print this text.\n\n\
Mirno starts this server for an agent and gives it a key in the environment. Without any key,\n\
and without --demo, every tool answers APP_NOT_RUNNING.\n\
Logs go to standard error. Set MIRNO_LOG to change the level.";

/// Where the tools come from.
#[derive(Debug, PartialEq, Eq)]
enum Tools {
    Demo,
    Paired(PathBuf),
    /// From the app that started this server, if it was Mirno.
    Started,
}

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Run(Tools),
    Print(String),
    Refuse(String),
}

fn refuse(reason: &str) -> Command {
    Command::Refuse(format!("{reason}\n\n{USAGE}"))
}

fn parse<I: Iterator<Item = OsString>>(mut args: I) -> Command {
    let mut tools = Tools::Started;
    while let Some(arg) = args.next() {
        let Some(name) = arg.to_str() else {
            return refuse("An argument is not readable text.");
        };
        let wanted = match name {
            "--demo" => Tools::Demo,
            PAIRING_ARGUMENT => match args.next() {
                Some(file) => Tools::Paired(file.into()),
                None => return refuse("--pairing needs the path of a key file."),
            },
            "--help" | "-h" => return Command::Print(USAGE.to_owned()),
            "--version" | "-V" => {
                return Command::Print(format!("mirno-mcp {}", env!("CARGO_PKG_VERSION")));
            }
            other => return refuse(&format!("Unknown argument: {other}")),
        };
        if tools != Tools::Started {
            return refuse("Use one of --pairing and --demo, once.");
        }
        tools = wanted;
    }
    Command::Run(tools)
}

#[tokio::main]
async fn main() -> ExitCode {
    let tools = match parse(std::env::args_os().skip(1)) {
        Command::Run(tools) => tools,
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
    let source: Arc<dyn Source> = match tools {
        Tools::Demo => Arc::new(Local(Arc::new(Demo))),
        Tools::Paired(ticket) => Arc::new(Linked::paired(ticket)),
        Tools::Started => match Linked::from_environment().await {
            Some(linked) => Arc::new(linked),
            None => Arc::new(Local(Arc::new(Offline))),
        },
    };
    tracing::info!("mirno-mcp starting");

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

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Command {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn tools_come_from_one_place() {
        assert_eq!(parsed(&[]), Command::Run(Tools::Started));
        assert_eq!(parsed(&["--demo"]), Command::Run(Tools::Demo));
        assert_eq!(
            parsed(&["--pairing", "/some where/cli_1.json"]),
            Command::Run(Tools::Paired("/some where/cli_1.json".into()))
        );
        for args in [
            &["--pairing"][..],
            &["--pairing", "a", "--demo"],
            &["--pairing", "a", "--pairing", "b"],
            &["--key", "a"],
        ] {
            assert!(matches!(parsed(args), Command::Refuse(_)), "{args:?}");
        }
    }
}
