use crate::{
    AccessRequest, AccessRequestId, AgentEvent, AreaName, Artifact, ArtifactId, Catalog,
    CatalogTable, CellEdit, ChartSpec, ClientId, Connection, ConnectionId, DefinedObject, Dialect,
    ErrorCode, ExplainPlan, ExportFormat, FoundRows, Grant, GrantId, HelpPlace, MenuAction,
    Message, NewValue, ObjectDefinition, PairedClient, Project, ProjectId, Proposal, ProposalId,
    Provider, QueryEvent, QueryId, QueryParam, Receipt, ReceiptId, ResultEditing, ResultId,
    ResultPage, RowLink, SavedFile, SavedQuery, SavedQueryId, ServiceError, StatementSpan, Subject,
    SummaryDraft, TableRef, Thread, ThreadId, ThreadSummary, UpdateCheck, ViewTicket, contract,
};

contract! {
    pub struct RequestEnvelope { pub protocol: u32, pub request_id: String, pub request: Request }
}

contract! {
    pub struct ResponseEnvelope { pub protocol: u32, pub request_id: String, pub outcome: Outcome }
}

contract! {
    #[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
    pub enum Outcome { Ok { response: Box<Response> }, Error { error: ServiceError } }
}

contract! {
    /// Everything the ordinary renderer may ask for. Approval is deliberately absent:
    /// it belongs to the separate review window.
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum Request {
        Bootstrap,
        Connect { connection_id: ConnectionId },
        Disconnect { connection_id: ConnectionId },
        SetDefaultConnection { project_id: ProjectId, connection_id: ConnectionId },
        GetCatalog { connection_id: ConnectionId, refresh: bool },
        /// Reads how a view, a function or a trigger is defined. Nothing of it runs.
        GetDefinition { connection_id: ConnectionId, object: DefinedObject },
        GetAreaNames { connection_id: ConnectionId },
        /// Replaces the names of these tables' areas and leaves the others. An empty name removes one.
        NameAreas { connection_id: ConnectionId, names: Vec<AreaName> },

        ListThreads { project_id: ProjectId, search: Option<String> },
        CreateThread { project_id: ProjectId, title: Option<String> },
        GetThread { thread_id: ThreadId },
        UpdateThread { thread_id: ThreadId, title: Option<String>, pinned: Option<bool> },
        DeleteThread { thread_id: ThreadId },

        ListArtifacts { project_id: ProjectId },
        GetArtifact { artifact_id: ArtifactId },
        /// Reads an artifact to show it in a tab. One that was closed counts as open again.
        OpenArtifact { artifact_id: ArtifactId },
        /// Pins the connection's current revision for the life of the artifact.
        CreateArtifact { connection_id: ConnectionId, thread_id: Option<ThreadId>, title: String, sql: String, params: Vec<QueryParam> },
        UpdateDraft { artifact_id: ArtifactId, title: Option<String>, sql: String, params: Vec<QueryParam> },
        SetChart { artifact_id: ArtifactId, version: u32, chart: Option<ChartSpec> },
        /// Creates an unexecuted copy. Results, approvals and bound values are dropped.
        CopyArtifact { artifact_id: ArtifactId, connection_id: ConnectionId },
        CloseArtifact { artifact_id: ArtifactId },

        AnalyzeSql { dialect: Dialect, sql: String },
        /// Runs one statement on the artifact's own target.
        RunArtifact { artifact_id: ArtifactId, sql: String, params: Vec<QueryParam> },
        CancelQuery { query_id: QueryId },
        AcknowledgeBatch { query_id: QueryId, sequence: u32 },
        GetPage { result_id: ResultId, sequence: u32 },
        /// The whole text of a cell that is cut in its page. `row` counts over the whole result.
        GetCellValue { result_id: ResultId, row: u32, column_id: String },
        /// Reads one row of a result as a whole, or with a `link` the rows it is connected to. The
        /// service finds the row by its key in the result it kept, and the link has to be a foreign
        /// key of the database.
        FollowRow { result_id: ResultId, row: u32, link: Option<RowLink> },
        /// Saves every kept row as a file. The person names it in a dialog of the host, and no path is taken from here.
        SaveResult { result_id: ResultId, format: ExportFormat },
        ExplainArtifact { artifact_id: ArtifactId, sql: String, params: Vec<QueryParam> },

        ListSavedQueries { project_id: ProjectId },
        SaveQuery { artifact_id: ArtifactId, title: String },
        DeleteSavedQuery { saved_query_id: SavedQueryId },

        ListProviders { refresh: bool },
        /// Only asks: the program is picked in a file dialog of the host, and no path is taken from here.
        ChooseProgram { provider_id: String },
        /// Lets Mirno look for the program again.
        ForgetProgram { provider_id: String },
        /// `effort` is how hard the model thinks. Without a `model` or an `effort` the program chooses.
        SendPrompt { thread_id: ThreadId, connection_id: ConnectionId, provider_id: String, model: Option<String>, effort: Option<String>, text: String, summary: Option<String>, attachments: Vec<ArtifactId>, #[serde(default, skip_serializing_if = "Option::is_none")] #[ts(optional)] about: Option<Subject> },
        /// What a provider has not seen of a thread, because another one answered it.
        DraftSummary { thread_id: ThreadId, provider_id: String },
        StopTurn { thread_id: ThreadId },
        /// Denial takes effect at once. `allow: true` only asks: the service grants nothing until the
        /// host's native confirmation, which this renderer cannot reach, is accepted.
        ResolveAccess { access_request_id: AccessRequestId, allow: bool, denied_columns: Vec<String> },
        ListGrants { project_id: ProjectId },
        RevokeGrant { grant_id: GrantId },

        ListClients,
        /// Only asks: the service pairs nothing until the host's native confirmation is accepted.
        PairClient { project_id: ProjectId, name: String },
        /// Takes effect at once. Every connection of the program ends, and so does its access.
        RemoveClient { client_id: ClientId },

        ListProposals { project_id: ProjectId },
        GetProposal { proposal_id: ProposalId },
        DiscardProposal { proposal_id: ProposalId },
        /// Drafts the same change against another connection. Starts without a preview.
        CopyProposal { proposal_id: ProposalId, connection_id: ConnectionId },
        /// Drafts the same change for a production dump, as a test of this one. An open test is
        /// used again. The preview of this one ends.
        TestOnDump { proposal_id: ProposalId, connection_id: ConnectionId },
        /// Asks for the review of a change. The service decides how: production has a window of its
        /// own, and elsewhere the rows are read and the system dialog asks at once. The answer comes
        /// after that dialog. Nothing in this request approves.
        OpenReview { proposal_id: ProposalId },
        ListReceipts { project_id: ProjectId },
        /// Keeps a change that a person wrote, as a draft. Nothing runs.
        DraftChange { connection_id: ConnectionId, title: String, sql: String },
        /// Whether the cells of a result can be edited, and why not, and which table its rows are of.
        /// It runs no query of the person.
        GetEditing { result_id: ResultId },
        /// Keeps edited cells of a result as a draft of one change. The service finds the rows by
        /// their keys in the result it kept, and nothing runs.
        DraftEdits { result_id: ResultId, edits: Vec<CellEdit> },
        /// Keeps a new row for the table behind a result as a draft of a change. Nothing runs.
        DraftNewRow { result_id: ResultId, values: Vec<NewValue> },
        /// Keeps the deletion of rows of a result as a draft of one change, by their keys as in
        /// `DraftEdits`. The rows are counted from zero. Nothing runs.
        DraftDeletion { result_id: ResultId, rows: Vec<u32> },
        /// Drafts the way back from a receipt. It needs a review like any other change.
        RevertReceipt { receipt_id: ReceiptId },
        /// Reads the rows of a receipt with an unknown outcome. It decides nothing.
        CheckOutcome { receipt_id: ReceiptId },
        /// Only asks: the host's native confirmation decides what an unknown outcome was.
        SettleOutcome { receipt_id: ReceiptId, saved: bool },
        /// Only asks: the host's native confirmation deletes the way back. The receipt stays.
        ForgetRecovery { receipt_id: ReceiptId },

        /// Asks the host to open the trusted setup window, for a new connection or for an
        /// existing one. It does nothing else: the window carries its own requests.
        /// `other_databases` shows what else the server of that connection has, to add some of it.
        OpenSetup { project_id: Option<ProjectId>, connection_id: Option<ConnectionId>, other_databases: bool },
        /// Adds the made-up database as a local connection, or finds the one that is there. It never
        /// goes into a project that has connections.
        AddSample,

        /// Asks the public repository of Mirno for its newest version. Nothing else is sent, and only this request asks.
        CheckForUpdate,
        /// Reads what a person can share about a problem. It goes nowhere.
        GetProblemReport,
        OpenHelp { place: HelpPlace },
    }
}

contract! {
    /// What happens to conversations and SQL when Mirno closes.
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
    pub enum ContentStorage {
        /// They are kept, encrypted with a key from the system's credential store.
        Kept,
        /// There is no key to encrypt them with, so they stay in memory only.
        SessionOnly { reason: String },
        /// The key for the earlier ones is gone. They were set aside in the named file, and new
        /// ones are kept.
        SetAside { file: String },
    }
}

contract! {
    /// Each variant answers the request with the same `kind`.
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum Response {
        /// `access_requests` are the open questions of paired programs. Those of an agent are in
        /// its conversation. `public_pages` is whether everyone can open the pages of Mirno on the web.
        Bootstrap { app_version: String, public_pages: bool, content_storage: ContentStorage, projects: Vec<Project>, connections: Vec<Connection>, providers: Vec<Provider>, access_requests: Vec<AccessRequest> },
        Connect { connection: Connection },
        Disconnect { connection: Connection },
        SetDefaultConnection { project: Project },
        GetCatalog { catalog: Catalog },
        GetDefinition { definition: ObjectDefinition },
        GetAreaNames { names: Vec<AreaName> },
        /// Every name the connection has now.
        NameAreas { names: Vec<AreaName> },

        ListThreads { threads: Vec<ThreadSummary> },
        CreateThread { thread: ThreadSummary },
        GetThread { thread: Thread },
        UpdateThread { thread: ThreadSummary },
        DeleteThread,

        ListArtifacts { artifacts: Vec<Artifact> },
        GetArtifact { artifact: Artifact },
        OpenArtifact { artifact: Artifact },
        CreateArtifact { artifact: Artifact },
        UpdateDraft { artifact: Artifact },
        SetChart { artifact: Artifact },
        CopyArtifact { artifact: Artifact },
        CloseArtifact,

        AnalyzeSql { statements: Vec<StatementSpan> },
        RunArtifact { query_id: QueryId, version: u32 },
        CancelQuery,
        AcknowledgeBatch,
        GetPage { page: ResultPage },
        GetCellValue { value: String },
        FollowRow { found: FoundRows },
        /// `None` when the person closed the dialog.
        SaveResult { saved: Option<SavedFile> },
        ExplainArtifact { plan: ExplainPlan },

        ListSavedQueries { saved_queries: Vec<SavedQuery> },
        SaveQuery { saved_query: SavedQuery },
        DeleteSavedQuery,

        ListProviders { providers: Vec<Provider> },
        /// `None` when the person closed the dialog.
        ChooseProgram { provider: Option<Provider> },
        ForgetProgram { provider: Provider },
        SendPrompt { message: Message },
        DraftSummary { draft: Option<SummaryDraft> },
        StopTurn,
        ResolveAccess { grant: Option<Grant> },
        ListGrants { grants: Vec<Grant> },
        RevokeGrant { grant: Grant },

        /// `unavailable` says why no program can be paired here, if so.
        ListClients { clients: Vec<PairedClient>, unavailable: Option<String> },
        PairClient { client: PairedClient },
        RemoveClient,

        ListProposals { proposals: Vec<Proposal> },
        GetProposal { proposal: Proposal },
        DiscardProposal { proposal: Proposal },
        CopyProposal { proposal: Proposal },
        TestOnDump { proposal: Proposal },
        /// `window` is whether the review is in a window of its own.
        OpenReview { window: bool },
        ListReceipts { receipts: Vec<Receipt> },
        DraftChange { proposal: Proposal },
        /// `rows_of` is the table when each row is one of it that can be found again by its key. It is
        /// also there for rows that cannot be edited.
        GetEditing { editing: ResultEditing, rows_of: Option<TableRef> },
        DraftEdits { proposal: Proposal },
        DraftNewRow { proposal: Proposal },
        DraftDeletion { proposal: Proposal },
        RevertReceipt { proposal: Proposal },
        CheckOutcome { receipt: Receipt },
        SettleOutcome { receipt: Receipt },
        ForgetRecovery { receipt: Receipt },
        OpenSetup,
        AddSample { connection: Connection },

        CheckForUpdate { update: UpdateCheck },
        GetProblemReport { report: String },
        OpenHelp,
    }
}

contract! {
    /// Pushed to a subscribed window.
    #[serde(
        tag = "kind",
        rename_all = "camelCase",
        rename_all_fields = "camelCase",
        deny_unknown_fields
    )]
    pub enum ServiceEvent {
        Query { event: QueryEvent },
        Agent { event: AgentEvent },
        Connection { connection: Connection },
        Artifact { artifact: Artifact },
        /// A paired program asked to see this tab in Mirno. The window comes forward with it.
        ArtifactRequested { artifact: Artifact },
        /// The person asked in the setup window to go on with this connection. The window comes
        /// forward with it.
        ConnectionRequested { connection: Connection },
        Thread { thread: ThreadSummary },
        Grant { grant: Grant },
        /// A program was paired, or connected or left.
        Client { client: PairedClient },
        ClientRemoved { client_id: ClientId },
        Proposal { proposal: Box<Proposal> },
        Receipt { receipt: Receipt },
        /// A project was created, renamed or got another default connection.
        Project { project: Project },
        /// A connection was removed. Its threads and artifacts stay as history.
        ConnectionRemoved { connection_id: ConnectionId },
        /// Every provider, after Mirno looked for them again.
        Providers { providers: Vec<Provider> },
        Menu { action: MenuAction },
    }
}

impl RequestEnvelope {
    /// Rejects requests from an incompatible client before anything is interpreted.
    pub fn check_protocol(&self) -> Result<(), ServiceError> {
        if self.protocol == crate::PROTOCOL_VERSION {
            Ok(())
        } else {
            Err(ServiceError::new(
                ErrorCode::UnsupportedProtocol,
                format!(
                    "Protocol {} is not supported. This build uses {}.",
                    self.protocol,
                    crate::PROTOCOL_VERSION
                ),
            ))
        }
    }
}

impl ResponseEnvelope {
    #[must_use]
    pub fn from_result(request_id: String, result: Result<Response, ServiceError>) -> Self {
        let outcome = match result {
            Ok(response) => Outcome::Ok {
                response: Box::new(response),
            },
            Err(error) => Outcome::Error { error },
        };
        Self {
            protocol: crate::PROTOCOL_VERSION,
            request_id,
            outcome,
        }
    }
}

contract! {
    /// Tools offered to agents and MCP clients. There is no approve, commit, credential or grant tool.
    #[serde(tag = "tool", content = "arguments", rename_all = "snake_case", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum ToolCall {
        /// List the databases you can ask about, with their connection ids, environment and permission. Start here.
        ListTargets {},
        /// Find tables and columns by name. Returns definitions only, never row values. An empty query lists the first tables.
        SearchSchema { connection_id: ConnectionId, query: String },
        /// Read one table's columns, keys and indexes. Use it before you write SQL for a table.
        DescribeTable { connection_id: ConnectionId, schema: Option<String>, table: String },
        /// Show the person how tables connect through their foreign keys, as a map. Name the tables to start from; the tables next to them are added. Without a name it shows all tables you may see. You get the connections as text.
        ShowRelationships {
            connection_id: ConnectionId,
            /// Schema and name as `search_schema` gives them.
            #[serde(default)]
            tables: Vec<TableRef>,
        },
        /// Suggest names for areas of the map, when the person asks for them. They see the names and decide whether to use them.
        SuggestAreaNames {
            connection_id: ConnectionId,
            /// One for each area, with the `schema` and `table` the area came with, and a name of one to three words.
            names: Vec<AreaName>,
        },
        /// Run one read-only SELECT statement. It opens as a tab the person can see. The answer holds a result id and, where a person allowed it, the first rows.
        RunReadQuery {
            connection_id: ConnectionId,
            /// One SELECT in the dialect of the connection. Statements that change anything are refused.
            sql: String,
            /// Values for the placeholders in the statement, in order.
            #[serde(default)]
            params: Vec<QueryParam>,
            /// A short name for the tab.
            title: String,
            /// What a reader has to know to trust the figures, such as the period and what was left out.
            note: Option<String>,
        },
        /// Read the plan of a statement without running it.
        ExplainQuery { connection_id: ConnectionId, sql: String, #[serde(default)] params: Vec<QueryParam> },
        /// Show an earlier result to the person, as a table or as a chart of its columns.
        ShowResult { result_id: ResultId, chart: Option<ChartSpec> },
        /// Bring a tab that already exists to the front. Nothing runs.
        OpenWorkspace { artifact_id: ArtifactId },
        /// Draft a change for a person to review. Nothing is applied, and you cannot apply it.
        ProposeChange {
            connection_id: ConnectionId,
            title: String,
            /// Why the change is wanted, in one or two sentences.
            intent: String,
            sql: String,
        },
    }
}

impl ToolCall {
    /// The name agents and clients call the tool by. A test keeps it equal to the wire format.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::ListTargets {} => "list_targets",
            Self::SearchSchema { .. } => "search_schema",
            Self::DescribeTable { .. } => "describe_table",
            Self::ShowRelationships { .. } => "show_relationships",
            Self::SuggestAreaNames { .. } => "suggest_area_names",
            Self::RunReadQuery { .. } => "run_read_query",
            Self::ExplainQuery { .. } => "explain_query",
            Self::ShowResult { .. } => "show_result",
            Self::OpenWorkspace { .. } => "open_workspace",
            Self::ProposeChange { .. } => "propose_change",
        }
    }

    /// Whether the call leaves nothing behind that a person did not ask for. Hosts may run such a
    /// tool unasked, so a new tool has to be placed here before it compiles.
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        match self {
            Self::ListTargets {}
            | Self::SearchSchema { .. }
            | Self::DescribeTable { .. }
            | Self::ShowRelationships { .. }
            | Self::SuggestAreaNames { .. }
            | Self::RunReadQuery { .. }
            | Self::ExplainQuery { .. } => true,
            Self::ShowResult { .. } | Self::OpenWorkspace { .. } | Self::ProposeChange { .. } => {
                false
            }
        }
    }

    /// Whether the call only means something in a conversation in Mirno. Paired programs are not
    /// offered such a tool.
    #[must_use]
    pub fn is_conversation_only(&self) -> bool {
        matches!(self, Self::SuggestAreaNames { .. })
    }
}

contract! {
    #[derive(Eq)]
    pub struct ToolTarget { pub connection_id: ConnectionId, pub name: String, pub environment: crate::Environment, pub dialect: Dialect, pub permission: crate::Permission }
}

contract! {
    /// Result of a tool call. `text` is what a model may read; `view` is display-only data for an
    /// authorized host and must never be copied into model-visible content. `ticket` opens the
    /// view in a paired program, and is not for a model either.
    pub struct ToolOutput {
        pub text: String,
        pub view: Option<ToolView>,
        pub ticket: Option<ViewTicket>,
    }
}

contract! {
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum ToolView {
        Targets { targets: Vec<ToolTarget> },
        Tables { tables: Vec<CatalogTable>, indexed_at: String },
        Result { artifact_id: ArtifactId, title: String, connection_name: String, environment: crate::Environment, permission: crate::Permission, sql: String, note: Option<String>, summary: crate::ResultSummary, first_page: Option<ResultPage>, chart: Option<ChartSpec> },
        Plan { plan: ExplainPlan },
        Proposal { proposal_id: ProposalId, title: String },
    }
}
