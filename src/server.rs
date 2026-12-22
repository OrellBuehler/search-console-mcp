use crate::registry::{Ctx, Registry};
use crate::tools::{analytics, inspection, sitemaps, sites, webvitals};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData, ServerHandler};
use std::sync::Arc;

pub fn build_registry(ctx: Ctx, allow_destructive: bool) -> Registry {
    let mut r = Registry::new(ctx);
    analytics::register(&mut r);
    sitemaps::register(&mut r, allow_destructive);
    sites::register(&mut r, allow_destructive);
    inspection::register(&mut r);
    webvitals::register(&mut r);
    r
}

pub fn tools(registry: &Registry) -> Vec<Tool> {
    registry
        .entries()
        .iter()
        .map(|e| Tool::new(e.name, e.description.clone(), e.schema.input_schema()))
        .collect()
}

#[derive(Clone)]
pub struct SearchConsoleServer {
    registry: Arc<Registry>,
    tools: Arc<Vec<Tool>>,
}

impl SearchConsoleServer {
    pub fn new(registry: Registry) -> Self {
        Self {
            tools: Arc::new(tools(&registry)),
            registry: Arc::new(registry),
        }
    }
}

impl ServerHandler for SearchConsoleServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_tool_list_changed()
                .build(),
        )
        .with_server_info(Implementation::new(
            "search-console-mcp",
            env!("CARGO_PKG_VERSION"),
        ))
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(self.tools.as_ref().clone()))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.tools.iter().find(|t| t.name == name).cloned()
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let outcome = self.registry.call(&request.name, request.arguments).await;
        let mut result = CallToolResult::default();
        result.content = vec![ContentBlock::text(outcome.text)];
        if outcome.is_error {
            result.is_error = Some(true);
        }
        Ok(result.into())
    }
}
