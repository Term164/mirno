use crate::{ArtifactId, Cell, QueryId, ResultColumn, ResultId, ServiceError, Target, contract};

contract! {
    /// Each query emits exactly one of `finished`, `cancelled` or `failed`.
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum QueryEvent {
        Started { query_id: QueryId, artifact_id: Option<ArtifactId>, version: Option<u32>, target: Target, columns: Vec<ResultColumn>, result_id: ResultId },
        /// `sequence` starts at zero and is contiguous. Fetch the page, then acknowledge it.
        Batch { query_id: QueryId, sequence: u32, page_id: String, rows: u32 },
        Finished { query_id: QueryId, summary: ResultSummary },
        Cancelled { query_id: QueryId, #[doc = "False when the server could not confirm that the work stopped."] confirmed: bool },
        Failed { query_id: QueryId, error: ServiceError },
    }
}

contract! {
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum TruncationReason { RowLimit, ByteLimit }
}

contract! {
    #[derive(Eq)]
    pub struct ResultSummary {
        pub result_id: ResultId,
        pub target: Target,
        pub columns: Vec<ResultColumn>,
        pub rows: u32,
        pub pages: u32,
        pub elapsed_ms: u32,
        pub truncated: Option<TruncationReason>,
        pub executed_at: String,
    }
}

contract! {
    #[derive(Eq)]
    pub struct ResultPage {
        pub result_id: ResultId,
        pub sequence: u32,
        pub first_row: u32,
        pub rows: Vec<Vec<Cell>>,
    }
}

contract! {
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum ExportFormat {
        /// Every value as it is.
        Csv,
        /// Text that a spreadsheet would run as a formula gets an apostrophe in front.
        SpreadsheetCsv,
        Json,
    }
}

impl ExportFormat {
    /// The ending of the file, without the dot.
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Self::Csv | Self::SpreadsheetCsv => "csv",
            Self::Json => "json",
        }
    }
}

contract! {
    #[derive(Eq)]
    pub struct SavedFile {
        /// As the person named it, without its folder.
        pub name: String,
        pub rows: u32,
        /// Values that are cut or only described in the file, such as binary ones.
        pub not_whole: u32,
    }
}

contract! {
    #[derive(Eq)]
    pub struct ExplainNode { pub label: String, pub detail: Option<String>, pub estimated_cost: Option<String>, #[ts(type = "number | null")] pub estimated_rows: Option<u64>, pub children: Vec<ExplainNode> }
}

contract! {
    #[derive(Eq)]
    pub struct ExplainPlan {
        pub target: Target,
        pub nodes: Vec<ExplainNode>,
        pub raw: String,
        /// Says what the numbers are, such as an estimate that was never measured.
        pub caveats: Vec<String>,
    }
}

contract! {
    /// UTF-8 byte offsets into the submitted text.
    #[derive(Eq)]
    pub struct StatementSpan { pub start: u32, pub end: u32, pub classification: Classification }
}

contract! {
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum Classification {
        Read { parameters: u32 },
        Write { action: String },
        Rejected { error: ServiceError },
    }
}
