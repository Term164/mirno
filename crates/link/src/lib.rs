//! The way into Mirno for a program that is not Mirno, such as the MCP server an agent starts.
//!
//! The service listens on a socket in its own data folder that only this user can open. That is
//! not enough to be let in: a caller also shows a key. There are two kinds:
//!
//! - A [`Pass`] is for a program Mirno started. It opens one connection, for that program only.
//! - A [`Standing`] key is for a program a person paired. It is kept in a file that only this user
//!   can read, and each connection made with it gets a [`ToolHost`] of its own.
//!
//! So who is calling is decided when the key is made and never by what the caller says. A key can
//! be taken back at any moment, which ends its connections and the calls that are running.
//!
//! The answer to a call is text meant for a model, and at most a ticket for a view. Rows for a
//! view travel only when the view itself shows its ticket.

mod client;
#[cfg(windows)]
mod door;
mod gateway;
mod key;
mod key_file;
mod limited;
mod server;
mod wire;

#[doc(hidden)]
pub use client::open_silently;
pub use client::{Answer, Client, ConnectError};
pub use gateway::Gateway;
pub use key::{Key, KeyDigest};
pub use key_file::KeyFile;
pub use limited::{Limited, Place};
pub use server::{LinkServer, Pass, Standing, who_is};

use async_trait::async_trait;
use mirno_contracts::{ErrorCode, ServiceError, ToolCall, ToolOutput, ViewPage, ViewRequest};
use std::sync::Arc;

/// Holds the path of the socket in the environment of a program Mirno starts.
pub const SOCKET_VARIABLE: &str = "MIRNO_LINK_SOCKET";
/// Holds the key. The environment keeps it out of arguments and configuration files.
pub const KEY_VARIABLE: &str = "MIRNO_LINK_KEY";
/// Names the key file of a paired program. The path is no secret, so it can stand in the
/// configuration of that program.
pub const PAIRING_ARGUMENT: &str = "--pairing";

/// The service side of a tool call. The actor is fixed when the host is created.
#[async_trait]
pub trait ToolHost: Send + Sync {
    async fn call(&self, call: ToolCall) -> Result<ToolOutput, ServiceError>;

    /// One page for a view that shows its ticket. Only a paired program has views.
    async fn view(&self, _request: ViewRequest) -> Result<ViewPage, ServiceError> {
        Err(ServiceError::new(
            ErrorCode::PermissionDenied,
            "Only a paired program can show results.",
        ))
    }

    /// The connection this host was made for has ended, and none of its calls is running.
    async fn left(&self) {}
}

/// The service side of a paired program.
#[async_trait]
pub trait Guest: Send + Sync {
    /// Makes a host for one new connection.
    async fn arrive(&self) -> Result<Arc<dyn ToolHost>, ServiceError>;
}
