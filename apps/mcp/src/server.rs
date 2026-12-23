//! The protocol layer. Holds no state beyond its source of results.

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
use serde_json::json;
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
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        let tools = self.source.definitions();
        serde_json::from_value(json!({ "tools": tools }))
            .map_err(|_| internal("Tool definitions could not be built."))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let call = self.source.call(&request.name, request.arguments.as_ref());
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
        tracing::debug!(tool = %request.name, "tool call");
        let result: CallToolResult = serde_json::from_value(result)
            .map_err(|_| internal("The tool result could not be built."))?;
        Ok(result.into())
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        let resources = if self.source.has_view() {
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
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        if request.uri != view::URI || !self.source.has_view() {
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
