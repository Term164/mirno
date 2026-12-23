//! Shared by both hosts: builds a service configuration over the synthetic fixtures.
//!
//! With the `server` feature this crate also provides the development bridge, a loopback
//! WebSocket server for a normal browser. The desktop app depends on this crate with default
//! features off, so none of the server code is linked into it.

mod sample;
#[cfg(feature = "server")]
pub use sample::server_config;
pub use sample::{SampleError, sample_config};

#[cfg(feature = "server")]
pub mod server;

#[cfg(feature = "server")]
mod setup;
#[cfg(feature = "server")]
pub use setup::{BridgeSetupHost, FixtureEndpoints, bridge_setup};
