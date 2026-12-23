//! What the protocol layer serves: a list of tools and a way to call them.

use async_trait::async_trait;
use serde_json::{Map, Value};

#[async_trait]
pub trait Source: std::fmt::Debug + Send + Sync {
    /// Told to the host when it connects.
    fn instructions(&self) -> &'static str;

    /// Whether results can be drawn in the host. What the host says it supports is not asked:
    /// Claude Code passes a view on to the program that runs it and does not say so.
    fn has_view(&self) -> bool;

    /// Tool definitions for `tools/list`.
    fn definitions(&self) -> Vec<Value>;

    /// A `CallToolResult` as JSON, or `None` when there is no such tool.
    async fn call(&self, name: &str, arguments: Option<&Map<String, Value>>) -> Option<Value>;
}
