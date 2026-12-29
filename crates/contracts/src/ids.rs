//! Opaque identifiers. Newtypes stop a connection ID from standing in for a project ID.

use serde::{Deserialize, Serialize};

macro_rules! ids {
    ($($(#[$meta:meta])* $name:ident => $prefix:literal),+ $(,)?) => {$(
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
        #[serde(transparent)]
        #[ts(export)]
        pub struct $name(pub String);

        impl $name {
            /// Creates a new time-ordered identifier.
            #[must_use]
            pub fn generate() -> Self {
                Self(format!("{}_{}", $prefix, uuid::Uuid::now_v7().simple()))
            }
            #[must_use]
            pub fn as_str(&self) -> &str { &self.0 }
        }
        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.0) }
        }
        impl From<&str> for $name { fn from(value: &str) -> Self { Self(value.to_owned()) } }
        impl From<String> for $name { fn from(value: String) -> Self { Self(value) } }
    )+};
}

ids! {
    ProjectId => "prj",
    ConnectionId => "con",
    /// A database server that several connections share.
    ServerId => "srv",
    ThreadId => "thr",
    MessageId => "msg",
    TurnId => "trn",
    ArtifactId => "art",
    SavedQueryId => "sav",
    QueryId => "qry",
    ResultId => "res",
    GrantId => "grt",
    AccessRequestId => "acc",
    ProposalId => "prp",
    ReceiptId => "rcp",
    /// One look at what a proposal would change. An approval names it and works once.
    PreviewId => "prv",
    /// A program a person paired with Mirno.
    ClientId => "cli",
    /// One connection of a paired program.
    ClientSessionId => "cse",
    /// Opens the view of one result, for the connection that asked to show it.
    ViewTicket => "vtk",
}
