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
mod setup;
mod tools;
mod turns;
mod util;

pub use clock::{Clock, FixedClock, SystemClock};
pub use config::{
    AccessPrompt, ConnectionSeed, Connector, DriverConnector, LoweringPrompt, RemovalPrompt,
    ServiceConfig, ServiceOptions, TrustedConfirmation,
};
pub use mirno_store::{
    AuditEvent, ContentKey, MemorySecrets, SecretError, SecretKey, SecretKind, SecretStore, seal,
    unseal,
};
pub use service::{ClientSession, POLICY_VERSION, Service};
pub use setup::{
    AllowAllEndpoints, DriverHostKeyProbe, EndpointPolicy, HostKeyProbe, NoSetupHost,
    ObservedHostKey, SetupConfig, SetupHost, SetupSession, SetupTarget,
};
pub use util::is_unsafe_char;
