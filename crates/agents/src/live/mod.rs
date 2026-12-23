//! Agents a person has installed themselves. Mirno starts their unmodified program, gives it
//! Mirno's tools and nothing else, and leaves the sign-in to it.
//!
//! A program runs for one answer. What was said before comes from Mirno's own encrypted store, so
//! no second copy of a conversation is kept by the program, and stopping leaves nothing behind.

mod briefing;
mod claude;
mod gate;
mod process;
mod program;

pub use claude::ClaudeCode;

use crate::AgentProvider;
use mirno_contracts::defaults;
use mirno_link::LinkServer;
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

/// The MCP server that ships next to every Mirno program.
const TOOL_SERVER: &str = "mirno-mcp";

/// What every live provider needs from the host.
pub struct Surroundings {
    link: Result<LinkServer, String>,
    /// The program that brings Mirno's tools to an agent.
    tool_server: PathBuf,
    /// An empty folder the programs run in, so there is nothing of the person around them.
    folder: PathBuf,
}

impl Surroundings {
    /// Never fails: a provider that lacks something says so when it is asked for its status.
    pub async fn prepare(data_dir: &Path) -> Self {
        let folder = data_dir.join(&defaults().agents.folder);
        let link = match std::fs::create_dir_all(&folder) {
            Ok(()) => LinkServer::start(data_dir, defaults()).await,
            Err(error) => Err(error),
        };
        if let Err(error) = &link {
            tracing::warn!(%error, "agents cannot reach Mirno's tools");
        }
        Self {
            link: link.map_err(|error| match error.kind() {
                io::ErrorKind::Unsupported => {
                    "Agents need a private link to Mirno, which this version does not have on this system yet.".to_owned()
                }
                io::ErrorKind::AddrInUse => {
                    "Another Mirno is open with the same data. Close it, then check again.".to_owned()
                }
                _ => "Mirno could not open its private link for agents.".to_owned(),
            }),
            tool_server: beside_this_program(TOOL_SERVER),
            folder,
        }
    }

    #[must_use]
    pub fn with_tool_server(mut self, program: PathBuf) -> Self {
        self.tool_server = program;
        self
    }

    /// Why no agent can work here, if so.
    fn obstacle(&self) -> Option<String> {
        if let Err(reason) = &self.link {
            return Some(reason.clone());
        }
        (!self.tool_server.is_file()).then(|| {
            format!("Mirno's tool program, {TOOL_SERVER}, is missing. Install Mirno again.")
        })
    }
}

fn beside_this_program(name: &str) -> PathBuf {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .ok()
        .and_then(|program| Some(program.parent()?.join(&file)))
        .unwrap_or_else(|| PathBuf::from(file))
}

/// Every live provider this version supports.
pub async fn providers(data_dir: &Path) -> Vec<Arc<dyn AgentProvider>> {
    let surroundings = Arc::new(Surroundings::prepare(data_dir).await);
    vec![Arc::new(ClaudeCode::new(surroundings))]
}
