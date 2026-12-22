//! What the MCP server sends to the Mirno view inside an agent host.

use crate::{ChartSpec, ColumnType, Environment, Permission, contract};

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
    pub struct ViewColumn {
        pub id: String,
        pub name: String,
        #[serde(rename = "type")]
        pub column_type: ColumnType,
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
        /// Replaces the permission text, for example "18 Dec snapshot".
        pub detail: Option<String>,
    }
}

contract! {
    /// A value the statement ran with. The model sees it, so a source leaves out every value the
    /// agent did not give itself.
    #[derive(Eq)]
    pub struct ViewParam {
        pub label: String,
        pub value: String,
    }
}

contract! {
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum ViewChoice { Table, Chart }
}

contract! {
    /// Everything about a result except its rows. Those travel apart from this, where a model does
    /// not see them.
    #[derive(Eq)]
    pub struct ResultEnvelope {
        pub schema: ResultSchema,
        /// True for the synthetic data of the demo mode.
        pub sample: bool,
        pub title: String,
        pub target: ViewTarget,
        pub sql: String,
        pub params: Vec<ViewParam>,
        pub note: Option<String>,
        pub executed_at: String,
        pub columns: Vec<ViewColumn>,
        /// Rows the whole result holds, which may be more than were sent.
        pub row_count: u32,
        pub truncated: bool,
        pub chart: Option<ChartSpec>,
        /// What to show first.
        pub view: ViewChoice,
    }
}
