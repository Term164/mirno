use crate::{
    AccessRequest, AreaName, ArtifactId, ConnectionId, MessageId, ProjectId, ProposalId,
    QueryParam, TableRef, Target, ThreadId, TurnId, contract,
};

contract! {
    /// What a question is about, when a person asks it with a button beside the thing itself. It
    /// belongs to the connection the question goes to.
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum Subject {
        /// A statement as it stands in an editor. `problem` is why it did not run.
        Statement { sql: String, params: Vec<QueryParam>, problem: Option<String> },
        Table { table: TableRef },
        Change { proposal_id: ProposalId },
        /// The areas of a map, each with its tables. The first table is the one the area is known by.
        Areas { areas: Vec<Vec<TableRef>> },
    }
}

contract! {
    #[derive(Eq)]
    pub struct ThreadSummary {
        pub id: ThreadId,
        pub project_id: ProjectId,
        pub title: String,
        pub pinned: bool,
        pub updated_at: String,
    }
}

contract! {
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum MessageRole { User, Agent }
}

contract! {
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum ToolState { Running, Succeeded, Denied, Failed, Cancelled }
}

contract! {
    #[derive(Eq)]
    pub struct ToolActivity {
        pub call_id: String,
        pub tool: String,
        /// Past-tense verb and count, such as "Read 3 table definitions".
        pub summary: String,
        pub detail: Option<String>,
        pub state: ToolState,
    }
}

contract! {
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum AccessDecision { Pending, Allowed, Denied, Expired }
}

contract! {
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum MessagePart {
        Text { text: String },
        /// What a person let an agent know of a part that another agent answered. They checked it first.
        Summary { text: String },
        Tool { activity: ToolActivity },
        Artifact { artifact_id: ArtifactId, version: Option<u32>, title: String },
        Proposal { proposal_id: ProposalId, title: String },
        /// A map of how tables connect. `asked` is where it starts, and is among `tables`.
        Map { connection_id: ConnectionId, asked: Vec<TableRef>, tables: Vec<TableRef> },
        /// Names an agent suggests for areas of the map. A person decides whether to use them.
        AreaNames { connection_id: ConnectionId, names: Vec<AreaName> },
        Access { request: AccessRequest, decision: AccessDecision },
        Notice { text: String },
    }
}

contract! {
    #[derive(Eq)]
    /// A proposal for a person to check. Nothing is sent before they do.
    pub struct SummaryDraft {
        /// The names of the agents that answered what the chosen one has not seen.
        pub answered_by: Vec<String>,
        /// Questions and queries. Answers are left out, because they can hold values from a database.
        pub text: String,
    }
}

contract! {
    #[derive(Eq)]
    pub struct Message {
        pub id: MessageId,
        pub thread_id: ThreadId,
        pub role: MessageRole,
        /// The provider that answered. Whose answer this is follows from it, never from the name.
        pub provider_id: Option<String>,
        /// What that provider was called then.
        pub author: Option<String>,
        pub target: Target,
        pub parts: Vec<MessagePart>,
        pub created_at: String,
    }
}

contract! {
    /// The answer an agent is writing. Its message in the thread holds every change up to `change`,
    /// so an event with a higher number still has to be applied and any other is already in it.
    #[derive(Eq)]
    pub struct ActiveTurn { pub turn_id: TurnId, pub message_id: MessageId, pub change: u32 }
}

contract! {
    #[derive(Eq)]
    pub struct Thread {
        pub summary: ThreadSummary,
        pub messages: Vec<Message>,
        pub artifact_ids: Vec<ArtifactId>,
        /// `None` means that every message is complete.
        pub active_turn: Option<ActiveTurn>,
    }
}
