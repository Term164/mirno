//! What the protocol layer serves: a list of tools and a way to call them.

use crate::{backend::Backend, tools};
use async_trait::async_trait;
use serde_json::{Map, Value};
use std::sync::Arc;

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

/// The two viewing tools over a [`Backend`] inside this program.
#[derive(Debug)]
pub struct Local(pub Arc<dyn Backend>);

#[async_trait]
impl Source for Local {
    fn instructions(&self) -> &'static str {
        self.0.instructions()
    }

    fn has_view(&self) -> bool {
        true
    }

    fn definitions(&self) -> Vec<Value> {
        tools::definitions(self.0.as_ref())
    }

    async fn call(&self, name: &str, arguments: Option<&Map<String, Value>>) -> Option<Value> {
        tools::call(self.0.as_ref(), name, arguments)
    }
}
