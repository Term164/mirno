//! What the Mirno view inside another program asks for and gets.
//!
//! The answer to an agent names no rows for a view. It carries a [`ViewTicket`] where the agent
//! does not see it. The view shows that ticket and gets the rows itself, one page at a time.

use crate::{
    ArtifactId, Cell, ChartSpec, Environment, Permission, QueryParam, ResultColumn, ViewTicket,
    contract,
};

contract! {
    /// Lets the view refuse anything it was not built for. A change that an older view would
    /// misread gets a new name.
    #[derive(Eq, Copy)]
    pub enum ResultSchema {
        #[serde(rename = "mirno.result/1")]
        V1,
    }
}

contract! {
    #[derive(Eq)]
    pub struct ViewTarget {
        /// Connection name.
        pub name: String,
        pub project: Option<String>,
        pub environment: Environment,
        pub permission: Permission,
        /// For dumps: when the snapshot was taken, as an RFC 3339 timestamp.
        pub snapshot_at: Option<String>,
    }
}

contract! {
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum ViewChoice { Table, Chart }
}

contract! {
    /// Everything about a result except its rows.
    #[derive(Eq)]
    pub struct ResultEnvelope {
        pub schema: ResultSchema,
        /// True for the synthetic data of the demo mode.
        pub sample: bool,
        pub title: String,
        pub target: ViewTarget,
        pub sql: String,
        pub params: Vec<QueryParam>,
        pub note: Option<String>,
        pub executed_at: String,
        pub columns: Vec<ResultColumn>,
        /// Rows the whole result holds.
        pub row_count: u32,
        pub truncated: bool,
        pub chart: Option<ChartSpec>,
        /// What to show first.
        pub view: ViewChoice,
    }
}

contract! {
    /// A view asks for one page of the result it was opened for.
    #[derive(Eq)]
    pub struct ViewRequest {
        pub ticket: ViewTicket,
        #[serde(default)]
        pub page: u32,
    }
}

contract! {
    /// One page for a view. A model never gets this.
    #[derive(Eq)]
    pub struct ViewPage {
        pub result: ResultEnvelope,
        /// The tab in Mirno that holds the result. `None` for sample data.
        pub artifact_id: Option<ArtifactId>,
        pub page: u32,
        pub pages: u32,
        pub rows: Vec<Vec<Cell>>,
    }
}
