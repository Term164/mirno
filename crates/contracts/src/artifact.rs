use crate::{
    ArtifactId, ConnectionId, MessageId, QueryParam, ResultSummary, SavedQueryId, Target, ThreadId,
    contract,
};

contract! {
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum ChartType { Line, Area, Bar, Stacked, Share, Scatter, Histogram, Heatmap, Number }
}

contract! {
    /// Column IDs are checked against the scoped result before anything is drawn.
    #[derive(Eq)]
    pub struct ChartSpec {
        /// `line`: a course over time. `area`: the same, filled, or parts that add up over time.
        /// `bar`: compare categories. `stacked`: bars made of parts. `share`: the parts as shares of
        /// 100 percent. `scatter`: how two numbers go together, one dot for each row. `histogram`:
        /// how often values of each size occur, from the single values. `heatmap`: a shade for each
        /// pair of two columns, such as weekday and hour. `number`: the one value of a single row.
        pub chart: ChartType,
        /// The horizontal axis, or what is compared. Not used by `histogram` and `number`, required
        /// by all others.
        #[ts(optional)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub x_column_id: Option<String>,
        /// The numbers.
        pub y_column_id: String,
        /// One line, part or group of dots for each value of this column. The rows of a `heatmap`.
        /// Required by `stacked`, `share` and `heatmap`.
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
