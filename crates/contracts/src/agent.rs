use crate::{
    AccessDecision, AccessRequest, AccessRequestId, Message, MessageId, MessagePart, ServiceError,
    ThreadId, ToolActivity, TurnId, contract,
};

contract! {
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum ProviderStatus {
        /// Mirno is still looking. An event follows.
        Checking,
        Ready { version: String },
        NotInstalled,
        NotAuthenticated { version: String },
        UnsupportedVersion { version: String, reason: String },
        Unavailable { reason: String },
    }
}

contract! {
    #[derive(Eq)]
    pub struct ProviderCapabilities { pub resume: bool, pub partial_text: bool, pub interrupt: bool, pub isolated: bool }
}

contract! {
    /// The program Mirno starts for a provider.
    #[derive(Eq)]
    pub struct AgentProgram {
        /// `None` when Mirno looked for it and found none.
        pub path: Option<String>,
        /// The person picked it. Otherwise Mirno looks for it.
        pub chosen: bool,
    }
}

contract! {
    /// What a person can do outside Mirno to get a provider ready. Mirno runs none of it.
    #[derive(Eq)]
    pub struct ProviderSetup {
        /// A command for a terminal.
        pub install: String,
        /// The same, to sign in. `None` while the program is not there.
        pub sign_in: Option<String>,
        /// Which account the provider needs.
        pub account: String,
    }
}

contract! {
    #[derive(Eq)]
    pub struct Provider {
        pub id: String,
        pub name: String,
        pub status: ProviderStatus,
        pub capabilities: ProviderCapabilities,
        /// `None` for a provider without a program a person could pick.
        pub program: Option<AgentProgram>,
        /// `None` for a provider that needs none, or that cannot work on this system.
        pub setup: Option<ProviderSetup>,
        /// True when prompts and shared rows are sent to a remote service.
        pub leaves_device: bool,
        pub models: Vec<String>,
        /// Explains any isolation the provider cannot offer.
        pub disclosure: Option<String>,
        /// The questions a provider with fixed answers is made for. Empty for one that takes any.
        pub examples: Vec<String>,
    }
}

contract! {
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum TurnOutcome { Completed, Stopped, Failed }
}

contract! {
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    /// `change` numbers the changes to one message, from 1. `ActiveTurn` says which are in a snapshot.
    pub enum AgentEvent {
        /// Carries the question, because the reply to `SendPrompt` can arrive after the first events.
        TurnStarted { turn_id: TurnId, thread_id: ThreadId, message_id: MessageId, provider_id: String, question: Message },
        TextDelta { turn_id: TurnId, thread_id: ThreadId, message_id: MessageId, change: u32, text: String },
        Tool { turn_id: TurnId, thread_id: ThreadId, message_id: MessageId, change: u32, activity: ToolActivity },
        /// Appends a finished part, such as an artifact link.
        Part { turn_id: TurnId, thread_id: ThreadId, message_id: MessageId, change: u32, part: MessagePart },
        AccessRequested { turn_id: Option<TurnId>, thread_id: Option<ThreadId>, message_id: Option<MessageId>, request: AccessRequest },
        AccessResolved { request_id: AccessRequestId, decision: AccessDecision },
        TurnFinished { turn_id: TurnId, thread_id: ThreadId, message_id: MessageId, outcome: TurnOutcome, error: Option<ServiceError> },
    }
}
