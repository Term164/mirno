//! The way into Mirno for a program that is not Mirno, such as the MCP server an agent starts.
//!
//! The service listens on a socket in its own data folder that only this user can open. That is
//! not enough to be let in: a caller also shows a key. Each key stands for one [`ToolHost`], so
//! who is calling is decided when the key is made and never by what the caller says. A key can be
//! taken back at any moment, which ends its connections and the calls that are running.
//!
//! Only text meant for a model travels here. The display-only part of an answer stays in Mirno.

mod client;
mod server;
mod wire;

pub use client::{Client, ConnectError};
pub use server::{LinkServer, Pass};

use async_trait::async_trait;
use mirno_contracts::{ServiceError, ToolCall, ToolOutput};

/// Holds the path of the socket in the environment of a program Mirno starts.
pub const SOCKET_VARIABLE: &str = "MIRNO_LINK_SOCKET";
/// Holds the key. The environment keeps it out of arguments and configuration files.
pub const KEY_VARIABLE: &str = "MIRNO_LINK_KEY";

/// The service side of a tool call. The actor is fixed when the host is created.
#[async_trait]
pub trait ToolHost: Send + Sync {
    async fn call(&self, call: ToolCall) -> Result<ToolOutput, ServiceError>;
}
