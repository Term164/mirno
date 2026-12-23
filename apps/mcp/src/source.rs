//! What the protocol layer serves: a list of tools and a way to call them.

use crate::{backend::Backend, tools};
use async_trait::async_trait;
use serde_json::{Map, Value};
use std::sync::Arc;

#[async_trait]
pub trait Source: std::fmt::Debug + Send + Sync {
    /// Told to the host when it connects.
    fn instructions(&self) -> &'static str;

    /// Tool definitions for `tools/list`. `ui` is true when the host offers MCP Apps.
    fn definitions(&self, ui: bool) -> Vec<Value>;

    /// A `CallToolResult` as JSON, or `None` when there is no such tool.
    async fn call(
        &self,
        name: &str,
        arguments: Option<&Map<String, Value>>,
        ui: bool,
    ) -> Option<Value>;
}

/// The two viewing tools over a [`Backend`] inside this program.
#[derive(Debug)]
pub struct Local(pub Arc<dyn Backend>);

#[async_trait]
impl Source for Local {
    fn instructions(&self) -> &'static str {
        self.0.instructions()
    }

    fn definitions(&self, ui: bool) -> Vec<Value> {
        tools::definitions(self.0.as_ref(), ui)
    }

    async fn call(
        &self,
        name: &str,
        arguments: Option<&Map<String, Value>>,
        ui: bool,
    ) -> Option<Value> {
        tools::call(self.0.as_ref(), name, arguments, ui)
    }
}
