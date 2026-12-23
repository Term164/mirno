//! The protocol layer. Holds no state beyond its source of results: what the host offered is read from the
//! connection on every request.

use crate::{source::Source, view};
use rmcp::{
    ErrorData as McpError, RoleServer, ServerHandler,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, Implementation,
        ListResourcesResult, ListToolsResult, PaginatedRequestParams, ReadResourceRequestParams,
        ReadResourceResponse, ReadResourceResult, ServerCapabilities, ServerConfig,
    },
    service::RequestContext,
};
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct MirnoServer {
    source: Arc<dyn Source>,
}

impl MirnoServer {
    #[must_use]
    pub fn new(source: Arc<dyn Source>) -> Self {
        Self { source }
    }

    /// Whether the connected host offered MCP Apps views during `initialize`.
    fn ui_supported(context: &RequestContext<RoleServer>) -> bool {
        context.peer.peer_info().is_some_and(|info| {
            view::client_supports_ui(
                info.capabilities
                    .extensions
                    .as_ref()
                    .map(to_object)
                    .as_ref(),
            )
        })
    }
}

fn to_object(
    extensions: &std::collections::BTreeMap<String, serde_json::Map<String, Value>>,
) -> serde_json::Map<String, Value> {
    extensions
        .iter()
        .map(|(key, value)| (key.clone(), Value::Object(value.clone())))
        .collect()
}

fn internal(message: &str) -> McpError {
    McpError::internal_error(message.to_owned(), None)
}

impl ServerHandler for MirnoServer {
    fn get_info(&self) -> ServerConfig {
        let capabilities = ServerCapabilities::builder()
            .enable_tools()
            .enable_resources()
            .build();
        let mut identity = Implementation::new("mirno-mcp", env!("CARGO_PKG_VERSION"));
        identity.title = Some("Mirno".to_owned());
        ServerConfig::new(capabilities)
            .with_server_info(identity)
            .with_instructions(self.source.instructions())
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        let tools = self.source.definitions(Self::ui_supported(&context));
        serde_json::from_value(json!({ "tools": tools }))
            .map_err(|_| internal("Tool definitions could not be built."))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let ui = Self::ui_supported(&context);
        let call = self
            .source
            .call(&request.name, request.arguments.as_ref(), ui);
        let result = tokio::select! {
            // The host waits no longer. Dropping the call stops it in Mirno as well.
            () = context.ct.cancelled() => return Err(internal("The call was cancelled.")),
            result = call => result,
        };
        let Some(result) = result else {
            return Err(McpError::invalid_params(
                format!("Unknown tool: {}", request.name),
                None,
            ));
        };
        tracing::debug!(tool = %request.name, ui, "tool call");
        let result: CallToolResult = serde_json::from_value(result)
            .map_err(|_| internal("The tool result could not be built."))?;
        Ok(result.into())
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        // Without MCP Apps support there is no UI surface at all.
        let resources = if Self::ui_supported(&context) {
            vec![json!({
                "uri": view::URI,
                "name": "mirno_result",
                "title": "Mirno result",
                "description": "A table or chart of a query result, with its target, SQL and date note.",
                "mimeType": view::MIME_TYPE,
                "_meta": view::resource_meta()
            })]
        } else {
            Vec::new()
        };
        serde_json::from_value(json!({ "resources": resources }))
            .map_err(|_| internal("Resource list could not be built."))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        if request.uri != view::URI || !Self::ui_supported(&context) {
            return Err(McpError::resource_not_found(
                format!("No resource at {}", request.uri),
                None,
            ));
        }
        let result: ReadResourceResult = serde_json::from_value(json!({
            "contents": [{
                "uri": view::URI,
                "mimeType": view::MIME_TYPE,
                "text": view::HTML,
                "_meta": view::resource_meta()
            }]
        }))
        .map_err(|_| internal("The view could not be built."))?;
        Ok(result.into())
    }
}
