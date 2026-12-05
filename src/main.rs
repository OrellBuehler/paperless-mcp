use paperless_mcp::config::{Config, Transport};
use paperless_mcp::embeddings::{EmbeddingConfig, Embeddings};
use paperless_mcp::paperless::client::{ClientOptions, ClientPool};
use paperless_mcp::server::{check_tool_selection, Built, PaperlessServer, Shared};
use rmcp::ServiceExt;
use std::sync::Arc;

fn lookup(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

#[tokio::main]
async fn main() {
    let config = match Config::from_env() {
        Ok(c) => Arc::new(c),
        Err(message) => fail(&message),
    };
    for warning in &config.warnings {
        eprintln!("{warning}");
    }
    let embeddings = if config.embeddings_enabled {
        match EmbeddingConfig::from_lookup(lookup) {
            Ok(c) => Some(Arc::new(Embeddings::new(
                c,
                paperless_mcp::config::data_dir(lookup),
            ))),
            Err(message) => fail(&message),
        }
    } else {
        None
    };
    let pool = Arc::new(ClientPool::new(
        &config.base_url,
        &config.admin_token,
        &config.api_version,
        ClientOptions {
            timeout_ms: config.timeout_ms,
            max_retries: config.max_retries,
            base_delay_ms: 500,
        },
    ));
    let shared = Arc::new(Shared {
        config: config.clone(),
        pool: pool.clone(),
        embeddings,
    });
    if let Err(message) = check_tool_selection(shared.ctx_for(&config.admin_token)) {
        fail(&message);
    }
    if config.transport == Transport::Http {
        if let Err(message) = paperless_mcp::http::start_http_server(config, shared, lookup).await {
            fail(&message);
        }
        return;
    }
    let built = Built::new(shared.ctx_for(&config.admin_token));
    let result = async {
        let running = PaperlessServer::fixed(built)
            .serve(rmcp::transport::stdio())
            .await?;
        running.waiting().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    }
    .await;
    if let Err(e) = result {
        eprintln!("Failed to start paperless-mcp: {e}");
        std::process::exit(1);
    }
}
