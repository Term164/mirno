//! Initial product choices, centralised in `config/defaults.json` and shared with TypeScript.

use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Defaults {
    pub product: Product,
    pub help: Help,
    pub limits: Limits,
    pub charts: Charts,
    pub store: Store,
    pub simulator: Simulator,
    pub agents: Agents,
    pub link: Link,
    pub pairing: Pairing,
    pub grants: Grants,
    pub setup: Setup,
    pub sample: Sample,
    pub changes: Changes,
    pub windows: Windows,
    pub layout: Layout,
    pub dev_server: DevServer,
    pub bridge: Bridge,
}

/// The made-up database for a person who wants to look around first. It is written when they ask.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    pub name: String,
    /// Names the project that is made for it where a person has none yet. Their own databases can
    /// go there later. Beside other projects it is named like the sample.
    pub project_name: String,
    /// In Mirno's data folder.
    pub file_name: String,
}

/// How much one chart shows. The windows hold to it, and agents are told.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Charts {
    pub categories_max: usize,
    pub bar_series_max: usize,
    pub stack_series_max: usize,
    pub line_series_max: usize,
    pub scatter_points_max: usize,
}

/// Where the page is served from during development.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevServer {
    pub web_port: u16,
}

impl DevServer {
    #[must_use]
    pub fn origin(&self) -> String {
        format!("http://127.0.0.1:{}", self.web_port)
    }
}

/// The development bridge, which serves the app in a browser against synthetic data.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bridge {
    pub message_max_bytes: usize,
    pub connections_max: usize,
    pub in_flight_per_connection_max: usize,
    pub hello_timeout_ms: u64,
    /// Answers that wait for a slow browser, per connection.
    pub outbound_queue: usize,
    /// A shorter token is refused, so a weak one cannot be configured.
    pub token_min_chars: usize,
}

/// Mirno's own file.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Store {
    /// How long to wait for another process that holds the file.
    pub busy_wait_ms: u64,
    /// Pause between attempts when the engine has no memory left.
    pub memory_retry_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Product {
    pub name: String,
    pub slug: String,
    pub development_identifier: String,
    pub repository: Repository,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Repository {
    pub url: String,
    pub branch: String,
    /// Whether everyone can open it. Until then nothing links to it, and no newer version is
    /// looked for.
    pub public: bool,
}

/// Where help is, and what Mirno writes down about its own work.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Help {
    /// These follow the address of the repository.
    pub guide_path: String,
    pub releases_path: String,
    /// Leads on to the page of the newest release, whose address ends in its version.
    pub newest_release_path: String,
    pub problem_path: String,
    pub update_timeout_ms: u64,
    /// The head of the answer is a few thousand bytes.
    pub update_answer_max_bytes: u64,
    pub log_file: String,
    /// A longer file is set aside and a new one begins. One is kept beside the file in use.
    pub log_max_bytes: u64,
    /// How many of the last lines go into a problem report.
    pub report_log_lines: usize,
}

/// Agents a person installed, which Mirno starts for an answer.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Agents {
    /// Below the data folder. Stays empty.
    pub folder: String,
    /// Looked through after the search path. `~/` is the home folder.
    pub search_folders: Vec<String>,
    /// The only variables that are passed on, when they are set. No key or token is among them.
    pub environment: Vec<String>,
    pub probe_timeout_ms: u64,
    /// How long a session may take to show which tools it has.
    pub start_timeout_ms: u64,
    pub stop_grace_ms: u64,
    pub announce_wait_ms: u64,
    pub message_max_bytes: usize,
    pub claude_code: LiveAgent,
    pub codex: LiveAgent,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveAgent {
    pub id: String,
    pub name: String,
    pub program: String,
    pub minimum_version: String,
    pub setup: LiveAgentSetup,
    /// Variables of the person's environment that only this program gets, on top of the common
    /// list. Each program is told where its own settings are and where the other's are not.
    pub environment: Vec<String>,
    pub capabilities: crate::ProviderCapabilities,
    /// Whether what it reads goes to a provider outside this computer.
    pub leaves_device: bool,
    /// What a person reads about its tools before the first question.
    pub disclosure: String,
}

/// How a person gets a program and signs in to it. Mirno shows the commands and never runs them.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveAgentSetup {
    /// The command its maker documents for macOS and Linux.
    pub install: String,
    /// The same for PowerShell on Windows.
    pub install_windows: String,
    /// What follows the name of the program to sign in.
    pub sign_in: Vec<String>,
    /// Which account it needs, as a sentence.
    pub account: String,
}

/// The private socket other programs reach Mirno through.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    /// Below the data folder.
    pub folder: String,
    pub socket: String,
    pub hello_timeout_ms: u64,
    pub message_max_bytes: usize,
    pub connections_max: usize,
    /// Calls that run at once. More of them wait.
    pub calls_per_connection_max: usize,
    /// Calls that may be open at once, those that wait included.
    pub calls_waiting_max: usize,
}

/// Programs a person paired with Mirno.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pairing {
    /// Holds the key file of each program. Below the folder of the link.
    pub folder: String,
    pub name_max_chars: usize,
    pub clients_max: usize,
    /// Of all programs together. Below the most connections the link takes, so Mirno's own agents
    /// always find a place.
    pub sessions_max: usize,
    /// A host can start the tool server once for each of its own conversations.
    pub sessions_per_client_max: usize,
    /// How long a no counts for the same question of the same program.
    pub refusal_seconds: u32,
    /// After so many in that time, the program can ask nothing until the oldest is over.
    pub refusals_max: usize,
    /// Results one connection can show at a time. The oldest view ends first.
    pub views_per_session_max: usize,
    /// How often one program can bring the window forward in `opening_seconds`.
    pub openings_max: usize,
    pub opening_seconds: u32,
    /// Drafts of one program that wait for a person.
    pub drafts_max: usize,
    /// What the rows for programs may take of the result memory. The rest stays for the person.
    pub result_store_bytes: usize,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryBudget {
    pub timeout_ms: u64,
    pub max_rows: u32,
    pub max_bytes: usize,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetadataBudget {
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShutdownBudget {
    /// How long work in progress may take to stop.
    pub work_ms: u64,
    /// After this the app exits, whatever is left.
    pub total_ms: u64,
}

/// How much of a name or list the native dialogs show.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DialogLimits {
    /// Projects, connections, agents and endpoints.
    pub name_max_chars: usize,
    pub reason_max_chars: usize,
    /// Tables and columns.
    pub object_max_chars: usize,
    pub denied_columns_shown: usize,
    /// Rows of a change. The review window shows all of them.
    pub changed_rows_shown: usize,
    pub value_max_chars: usize,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Batch {
    pub max_rows: u32,
    pub max_bytes: usize,
    pub unacknowledged_window: usize,
    pub acknowledge_timeout_ms: u64,
}

/// How much text is kept so that a person can read a long value in full.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LongValueLimits {
    /// A longer value is only ever a preview.
    pub value_max_bytes: usize,
    /// All the long values of one result.
    pub result_max_bytes: usize,
}

/// Names for the areas of a map.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AreaNameLimits {
    pub name_max_chars: usize,
    /// Most names one connection keeps.
    pub kept_max: usize,
    /// Most areas one question is about.
    pub areas_max: usize,
    /// Most tables of one area that an agent hears of.
    pub tables_told_max: usize,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    pub agent: QueryBudget,
    pub manual: QueryBudget,
    /// One read of a row that a person follows, or of the rows connected to it.
    pub follow: QueryBudget,
    pub metadata: MetadataBudget,
    pub shutdown: ShutdownBudget,
    pub dialogs: DialogLimits,
    pub batch: Batch,
    pub result_store_bytes: usize,
    pub cell_preview_bytes: usize,
    pub long_values: LongValueLimits,
    pub concurrent_queries_per_target: usize,
    pub agent_summary_rows: usize,
    /// Rows are left out of what an agent reads once this much is written.
    pub agent_result_max_bytes: usize,
    /// How much of a conversation a live agent is reminded of.
    pub agent_history_max_chars: usize,
    /// Longest summary of what another agent answered.
    pub agent_summary_max_chars: usize,
    /// Longest SQL of an attached tab that goes along with a question.
    pub attached_sql_max_chars: usize,
    /// Most tables one schema search returns to an agent.
    pub search_result_tables: usize,
    /// Most function names one schema search returns to an agent.
    pub search_result_routines: usize,
    /// Most tables one map of relationships shows.
    pub map_tables_max: usize,
    pub area_names: AreaNameLimits,
    /// How much of the code of one view, function or trigger is shown.
    pub definition_max_bytes: usize,
    /// Results whose rows are gone but which can still say so.
    pub result_handles_max: usize,
    /// How much of the first prompt becomes the thread title.
    pub thread_title_max_chars: usize,
    /// Longest name of a table or column inside a sentence.
    pub names_in_text_max_chars: usize,
    /// Longest key of a row inside a sentence. The rows below it show it in full.
    pub keys_in_text_max_chars: usize,
    /// Longest name Mirno gives a file with the rows of a result, without its ending.
    pub export_name_max_chars: usize,
    /// Longest title or measure of a chart.
    pub chart_text_max_chars: usize,
    pub sessions: SessionLimits,
    /// Events a window may fall behind by before senders wait for it.
    pub events_per_window_max: usize,
    /// Events an agent's program may have sent that the service has not taken yet.
    pub provider_events_max: usize,
    /// What a stored page of rows weighs beyond its cells.
    pub result_page_overhead_bytes: usize,
    /// What each row of a stored page weighs beyond its cells.
    pub result_row_overhead_bytes: usize,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Simulator {
    /// Pause between text chunks from the simulated agent.
    pub chunk_delay_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Grants {
    pub default_ttl_seconds: i64,
    pub maximum_ttl_seconds: i64,
    /// How long an agent waits for a person to answer an access request.
    pub access_request_timeout_seconds: u64,
    /// Most tables one access request may name. The native dialog lists all of them.
    pub tables_per_request_max: usize,
    /// Most columns a person may exclude from one grant.
    pub denied_columns_max: usize,
}

/// How long database sessions are kept for reuse.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionLimits {
    /// A tab's own session is closed after this long without a query. The next one opens another.
    pub console_idle_ms: u64,
    /// Most tab sessions one connection keeps. The one unused the longest goes first.
    pub consoles_max: usize,
    /// An agent session older than this is replaced, so the account's rights are checked again.
    pub agent_max_age_ms: u64,
    /// Idle tab sessions are looked at at least this often, however short the idle time is.
    pub sweep_min_ms: u64,
}

/// Limits and fixed words for adding, checking and saving connections. Both the service and the
/// setup window read them, so the window never repeats a number.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    pub name_max_chars: usize,
    pub project_name_max_chars: usize,
    pub host_max_chars: usize,
    /// Database, schema, table and column names.
    pub identifier_max_chars: usize,
    pub user_max_chars: usize,
    pub path_max_chars: usize,
    /// Longest password or passphrase.
    pub entry_max_chars: usize,
    pub restricted_columns_max: usize,
    /// Words that make the setup window suggest hiding a column. Words of one entry follow each
    /// other in the name, however the name writes them.
    pub sensitive_column_names: Vec<String>,
    /// How many columns the window lists at once when a person looks for one to hide.
    pub columns_listed_max: usize,
    pub projects_max: usize,
    pub connections_max: usize,
    /// The whole of one check: reading the SSH host key, connecting and reading the catalog.
    pub check_deadline_ms: u64,
    pub max_concurrent_checks: usize,
    pub window: WindowSize,
    pub default_ports: DefaultPorts,
    /// Databases and schemas that cannot be a connection's default (compared without case).
    pub system_names: Vec<String>,
    /// PostgreSQL reserves this prefix for its own schemas.
    pub postgres_reserved_prefix: String,
    /// Where Mirno signs in to list the databases when the person names none.
    pub postgres_first_database: String,
    /// The account the script creates. Never the one that was checked, which exists already.
    pub script_user: String,
    /// The account for changes that the other script creates.
    pub script_change_user: String,
    /// How many random characters follow those names in an account Mirno makes itself, so that it
    /// never meets one that exists.
    pub account_suffix_chars: usize,
    /// Written into the account script where the password belongs. Not valid SQL, so the script
    /// fails until the administrator replaces it.
    pub script_password_placeholder: String,
    /// Written into the MySQL account script where the client host belongs.
    pub script_host_placeholder: String,
    pub file_extensions: FileExtensions,
}

/// The file endings a file dialog offers, without the dot.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileExtensions {
    pub sqlite: Vec<String>,
    pub certificate_authority: Vec<String>,
}

/// Where a new connection's port starts.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultPorts {
    pub postgres: u16,
    pub mysql: u16,
}

/// Changes to data, from the preview to the way back.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Changes {
    /// How long a preview can be approved.
    pub preview_seconds: u32,
    pub rows_max: u32,
    /// How long a receipt keeps the way back.
    pub retention_days: u32,
    /// A longer text could not be reviewed in full, so a change of it is refused.
    pub value_max_bytes: usize,
    /// For the reads of a preview, a revert and an outcome check.
    pub read_timeout_ms: u64,
    /// How long the writer waits for another program to let go of the database.
    pub lock_timeout_ms: u64,
    /// From the first lock to the last check, before the commit.
    pub write_timeout_ms: u64,
    /// After this without an answer to the commit the outcome is unknown.
    pub commit_timeout_ms: u64,
    /// How often ways back that are over their time are deleted.
    pub sweep_ms: u64,
    pub window: WindowSize,
}

/// The first size of a second window, and the smallest it can be made.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowSize {
    pub width_px: u32,
    pub height_px: u32,
    pub min_width_px: u32,
    pub min_height_px: u32,
}

/// What the host does about closing a window.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Windows {
    /// How long a page has to answer "close" or "stay" before the host closes the window anyway,
    /// so a page that hangs can still be closed.
    pub close_answer_ms: u64,
}

/// Pane sizes and the ranges a person can drag them through. The desktop app reads the same file.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Layout {
    pub rail_px: u32,
    pub agent_px: u32,
    pub top_bar_px: u32,
    pub status_bar_px: u32,
    pub center_min_px: u32,
    pub collapse_agent_below_px: u32,
    pub collapse_rail_below_px: u32,
    pub rail_min_px: u32,
    pub rail_max_px: u32,
    pub agent_min_px: u32,
    pub agent_max_px: u32,
    /// The editor never gets shorter than this, so a few lines of SQL stay readable.
    pub editor_min_px: u32,
    /// Share of the centre column the editor gets above the results at first.
    pub editor_split: f64,
    pub editor_split_min: f64,
    pub editor_split_max: f64,
}

static DEFAULTS: LazyLock<Defaults> = LazyLock::new(|| {
    #[expect(
        clippy::expect_used,
        reason = "the file is compiled in and covered by a test"
    )]
    serde_json::from_str(include_str!("../../../config/defaults.json"))
        .expect("config/defaults.json matches Defaults")
});

#[must_use]
pub fn defaults() -> &'static Defaults {
    &DEFAULTS
}
