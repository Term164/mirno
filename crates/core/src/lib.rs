//! The one execution path used by every caller: the desktop window, the MCP adapter and tests.

mod access;
mod artifacts;
mod audit;
mod changes;
mod clients;
mod clock;
mod config;
mod engine;
mod events;
mod explain;
mod export;
mod help;
mod publish;
mod query;
mod requests;
mod restricted;
mod results;
mod rows;
mod rules;
mod runtime;
mod service;
mod setup;
mod spell;
mod state;
mod statement;
mod tools;
mod turns;
mod util;

pub use changes::ReviewSession;
pub use clock::{Clock, FixedClock, SystemClock};
pub use config::{
    AccessPrompt, AccountsPrompt, ChangeLogin, ChangePrompt, ConnectionSeed, Connector,
    DriverConnector, ForgetPrompt, LoweringPrompt, PairingPrompt, Question, ReadingPrompt,
    RemovalPrompt, ReviewedIn, ServiceConfig, ServiceOptions, SettlePrompt, TrustedConfirmation,
};
pub use help::{HelpHost, NoHelpHost};
pub use mirno_link::Gateway;
pub use mirno_store::{
    AuditEvent, ContentKey, MemorySecrets, SecretError, SecretKey, SecretKind, SecretStore, seal,
    unseal,
};
pub use service::{ClientSession, POLICY_VERSION, Service};
pub use setup::{
    AllowAllEndpoints, DriverHostKeyProbe, EndpointPolicy, EndpointRefused, FileDialogs,
    HostKeyProbe, HostWindows, NoFileDialogs, NoWindows, ObservedHostKey, SetupConfig,
    SetupSession, SetupTarget,
};
pub use util::is_unsafe_char;
