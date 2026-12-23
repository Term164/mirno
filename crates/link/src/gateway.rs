use crate::LinkServer;
use mirno_contracts::defaults;
use std::{
    io,
    path::{Path, PathBuf},
};

/// The MCP server that ships next to every Mirno program.
const TOOL_SERVER: &str = "mirno-mcp";

/// The link of a running Mirno and the program that brings its tools to others.
pub struct Gateway {
    link: Result<LinkServer, String>,
    tool_server: PathBuf,
}

impl Gateway {
    /// Never fails: whoever needs the link is told why there is none.
    pub async fn open(data_dir: &Path) -> Self {
        let link = LinkServer::start(data_dir, defaults()).await;
        if let Err(error) = &link {
            tracing::warn!(%error, "other programs cannot reach Mirno's tools");
        }
        Self {
            link: link.map_err(|error| match error.kind() {
                io::ErrorKind::Unsupported => {
                    "Other programs need a private link to Mirno, which this version does not have on this system yet."
                }
                io::ErrorKind::AddrInUse => {
                    "Another Mirno is open with the same data. Close it, then check again."
                }
                _ => "Mirno could not open its private link for other programs.",
            }
            .to_owned()),
            tool_server: beside_this_program(TOOL_SERVER),
        }
    }

    /// One that lets nobody in, for a host that offers no link.
    #[must_use]
    pub fn closed(reason: &str) -> Self {
        Self {
            link: Err(reason.to_owned()),
            tool_server: PathBuf::new(),
        }
    }

    #[must_use]
    pub fn with_tool_server(mut self, program: PathBuf) -> Self {
        self.tool_server = program;
        self
    }

    #[must_use]
    pub fn tool_server(&self) -> &Path {
        &self.tool_server
    }

    /// The link, when a program could use it.
    ///
    /// # Errors
    /// Returns a sentence that says why no program can.
    pub fn link(&self) -> Result<&LinkServer, String> {
        let link = self.link.as_ref().map_err(Clone::clone)?;
        if !self.tool_server.is_file() {
            return Err(format!(
                "Mirno's tool program, {TOOL_SERVER}, is missing. Install Mirno again."
            ));
        }
        Ok(link)
    }
}

fn beside_this_program(name: &str) -> PathBuf {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .ok()
        .and_then(|program| Some(program.parent()?.join(&file)))
        .unwrap_or_else(|| PathBuf::from(file))
}
