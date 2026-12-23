use crate::{
    AccessRequestId, ClientId, ClientSessionId, ConnectionId, GrantId, ProjectId, Target, ThreadId,
    contract,
};

contract! {
    /// Permissions are separate. Running a query does not allow its rows to leave the device.
    #[derive(Eq, Copy, Hash)]
    #[serde(rename_all = "camelCase")]
    pub enum GrantAction { ReadMetadata, RunQuery, ShareWithProvider, ShowInHost }
}

contract! {
    /// Assigned by the service from the authenticated channel. Never accepted from a client.
    #[derive(Eq, Hash)]
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum Actor {
        Person,
        Agent { provider_id: String, thread_id: ThreadId },
        /// One connection of a paired program. What it was granted, ran or opened belongs to that
        /// connection and not to the next one.
        ExternalClient { client_id: ClientId, session_id: ClientSessionId, name: String },
    }
}

impl Actor {
    /// The conversation an agent acts in. Nobody else has one.
    #[must_use]
    pub fn thread_id(&self) -> Option<&ThreadId> {
        match self {
            Self::Agent { thread_id, .. } => Some(thread_id),
            Self::Person | Self::ExternalClient { .. } => None,
        }
    }

    /// The paired program, or `None` for anybody else.
    #[must_use]
    pub fn client_id(&self) -> Option<&ClientId> {
        match self {
            Self::ExternalClient { client_id, .. } => Some(client_id),
            Self::Person | Self::Agent { .. } => None,
        }
    }

    /// The connection a paired program acts in. Nobody else has one.
    #[must_use]
    pub fn session_id(&self) -> Option<&ClientSessionId> {
        match self {
            Self::ExternalClient { session_id, .. } => Some(session_id),
            Self::Person | Self::Agent { .. } => None,
        }
    }
}

contract! {
    #[derive(Eq, Hash)]
    pub struct TableRef { pub schema: String, pub name: String }
}

contract! {
    #[derive(Eq)]
    pub struct Grant {
        pub id: GrantId,
        pub actor: Actor,
        pub project_id: ProjectId,
        pub connection_id: ConnectionId,
        pub revision: u32,
        pub actions: Vec<GrantAction>,
        /// Empty means every table visible to the restricted reader.
        pub tables: Vec<TableRef>,
        pub denied_columns: Vec<String>,
        pub created_at: String,
        pub expires_at: String,
        pub revoked_at: Option<String>,
    }
}

contract! {
    #[derive(Eq)]
    pub struct AccessRequest {
        pub id: AccessRequestId,
        pub actor: Actor,
        pub target: Target,
        pub actions: Vec<GrantAction>,
        pub tables: Vec<TableRef>,
        pub reason: String,
        /// Named when approval would let data leave the device.
        pub provider_name: Option<String>,
        pub leaves_device: bool,
    }
}
