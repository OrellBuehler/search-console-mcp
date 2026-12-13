use rmcp::ServiceExt;
use search_console_mcp::config::Config;
use search_console_mcp::server::{build_registry, SearchConsoleServer};

#[tokio::main]
async fn main() {
    let config = match Config::from_env() {
        Ok(c) => c,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(1);
        }
    };
    let server = SearchConsoleServer::new(build_registry(config.ctx(), config.allow_destructive));
    let result = async {
        let running = server.serve(rmcp::transport::stdio()).await?;
        running.waiting().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    }
    .await;
    if let Err(e) = result {
        eprintln!("Failed to start search-console-mcp: {e}");
        std::process::exit(1);
    }
}
