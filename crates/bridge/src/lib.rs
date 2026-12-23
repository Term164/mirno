//! The development bridge: a loopback WebSocket server that lets a normal browser use the real
//! service. It serves synthetic fixtures only, and no released app contains it.

mod config;
pub mod server;
mod setup;

pub use config::bridge_config;
pub use setup::{BridgeSetupHost, FixtureEndpoints, bridge_setup};
