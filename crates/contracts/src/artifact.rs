use crate::{
    ArtifactId, ConnectionId, MessageId, QueryParam, ResultSummary, SavedQueryId, Target, ThreadId,
    contract,
};

contract! {
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum ChartType { Line, Bar }
}

contract! {
    /// Column IDs are checked against the scoped result before anything is drawn.
    #[derive(Eq)]
    pub struct ChartSpec {
        pub chart: ChartType,
        pub x_column_id: String,
        pub y_column_id: String,
        #[ts(optional)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub series_column_id: Option<String>,
        pub title: String,
        /// Plain description of the measure, such as "Absolute change, two weeks in UTC".
        pub measure: String,
    }
}

contract! {
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum ResultView { Table, Chart, Explain }
}

contract! {
    /// One execution or authored revision. Versions never change once a run finishes.
    #[derive(Eq)]
    pub struct ArtifactVersion {
        pub version: u32,
        pub sql: String,
        pub params: Vec<QueryParam>,
        pub chart: Option<ChartSpec>,
        /// Timezone and date boundaries, or another short note about how to read the result.
        pub note: Option<String>,
        pub message_id: Option<MessageId>,
        /// The agent that wrote that message, by name. Read from the message, so a version alone
        /// says who asked. None when a person ran it or the message is gone.
        pub author: Option<String>,
        pub created_at: String,
        pub result: Option<ResultSummary>,
        /// False once rows have been evicted or the session ended. The definition remains.
        pub result_available: bool,
    }
}

contract! {
    /// A durable workspace tab. `target` is fixed for the life of the artifact.
    #[derive(Eq)]
    pub struct Artifact {
        pub id: ArtifactId,
        pub thread_id: Option<ThreadId>,
        pub title: String,
        pub target: Target,
        /// Set when this is an unexecuted copy of work from another connection.
        pub copied_from: Option<ConnectionId>,
        pub draft_sql: String,
        pub draft_params: Vec<QueryParam>,
        pub versions: Vec<ArtifactVersion>,
        pub updated_at: String,
    }
}

contract! {
    #[derive(Eq)]
    pub struct SavedQuery { pub id: SavedQueryId, pub title: String, pub sql: String, pub target: Target, pub updated_at: String }
}
