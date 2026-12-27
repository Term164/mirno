//! Authoritative contracts for Mirno.
//!
//! Every message between the webview, the MCP adapter and the service is defined
//! here once. TypeScript lives in `packages/contracts/src/generated` and JSON
//! Schema in `packages/contracts/schemas`; both are regenerated with
//! `pnpm contracts:generate` and checked in CI.

#![allow(
    clippy::large_enum_variant,
    reason = "messages are short-lived and serialized immediately"
)]

pub mod agent;
pub mod artifact;
pub mod catalog;
pub mod change;
pub mod connection;
pub mod defaults;
pub mod error;
pub mod follow;
pub mod grant;
pub mod help;
pub mod ids;
pub mod pairing;
pub mod protocol;
pub mod query;
pub mod review;
pub mod setup;
pub mod thread;
pub mod tools;
pub mod value;
pub mod view;

pub use agent::*;
pub use artifact::*;
pub use catalog::*;
pub use change::*;
pub use connection::*;
pub use defaults::{Defaults, defaults};
pub use error::*;
pub use follow::*;
pub use grant::*;
pub use help::*;
pub use ids::*;
pub use pairing::*;
pub use protocol::*;
pub use query::*;
pub use review::*;
pub use setup::*;
pub use thread::*;
pub use tools::{ToolDefinition, tool_definitions};
pub use value::*;
pub use view::*;

/// Bumped on any incompatible change. Requests carrying another version are refused.
pub const PROTOCOL_VERSION: u32 = 1;

/// Applies the shared derives and serde/ts settings to a contract type.
#[macro_export]
macro_rules! contract {
    ($(#[$meta:meta])* pub struct $($rest:tt)*) => {
        #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema, ts_rs::TS)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        #[ts(export)]
        $(#[$meta])*
        pub struct $($rest)*
    };
    ($(#[$meta:meta])* pub enum $($rest:tt)*) => {
        #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema, ts_rs::TS)]
        #[ts(export)]
        $(#[$meta])*
        pub enum $($rest)*
    };
}
