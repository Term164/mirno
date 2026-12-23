//! Initial product choices, centralised in `config/defaults.json` and shared with TypeScript.

use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Defaults {
    pub product: Product,
    pub limits: Limits,
    pub simulator: Simulator,
    pub changes: Changes,
    pub grants: Grants,
    pub layout: Layout,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Product {
    pub name: String,
    pub slug: String,
    pub development_identifier: String,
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
pub struct Batch {
    pub max_rows: u32,
    pub max_bytes: usize,
    pub unacknowledged_window: usize,
    pub acknowledge_timeout_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    pub agent: QueryBudget,
    pub manual: QueryBudget,
    pub metadata: MetadataBudget,
    pub batch: Batch,
    pub result_store_bytes: usize,
    pub cell_preview_bytes: usize,
    pub concurrent_queries_per_target: usize,
    pub agent_summary_rows: usize,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Simulator {
    /// Pause between text chunks from the simulated agent.
    pub chunk_delay_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Changes {
    pub max_rows: usize,
    pub preview_ttl_seconds: i64,
    pub recovery_retention_days: u32,
    pub lock_timeout_ms: u64,
    pub statement_timeout_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Grants {
    pub default_ttl_seconds: i64,
    pub maximum_ttl_seconds: i64,
    /// How long an agent waits for a person to answer an access request.
    pub access_request_timeout_seconds: u64,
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
