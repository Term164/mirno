//! The one execution path used by every caller: the desktop window, the MCP adapter and tests.

mod access;
mod clock;
mod config;
mod events;
mod handler;
mod query;
mod restricted;
mod results;
mod runtime;
mod service;
mod tools;
mod turns;
mod util;

pub use clock::{Clock, FixedClock, SystemClock};
pub use config::{
    AccessPrompt, ConnectionSeed, Connector, DriverConnector, ServiceConfig, ServiceOptions,
    TrustedConfirmation,
};
pub use mirno_store::AuditEvent;
pub use service::{ClientSession, POLICY_VERSION, Service};
