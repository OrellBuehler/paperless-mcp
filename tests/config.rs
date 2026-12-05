mod common;

use paperless_mcp::config::{Config, Transport};
use paperless_mcp::paperless::client::{ClientOptions, ClientPool, PaperlessClient};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn load(extra: &[(&str, &str)]) -> Config {
    let mut pairs = vec![
        (
            "PAPERLESS_URL".to_string(),
            "https://p.example.com/".to_string(),
        ),
        ("PAPERLESS_TOKEN".to_string(), "admin-tok".to_string()),
    ];
    for (k, v) in extra {
        pairs.retain(|(key, _)| key != k);
        pairs.push((k.to_string(), v.to_string()));
    }
    Config::from_lookup(common::lookup_from(pairs)).expect("config")
}

fn pool_for(config: &Config) -> ClientPool {
    ClientPool::new(
        &config.base_url,
        &config.admin_token,
        &config.api_version,
        ClientOptions {
            timeout_ms: config.timeout_ms,
            max_retries: config.max_retries,
            base_delay_ms: 1,
        },
    )
}

async fn same_client(a: &PaperlessClient, b: &PaperlessClient, env: &common::Env) -> bool {
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    a.set_on_unauthorized(Some(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    })));
    env.mock_text("GET", "/api/probe/", 401, "no").await;
    let _ = b.get("/api/probe/").await;
    a.set_on_unauthorized(None);
    hits.load(Ordering::SeqCst) == 1
}

#[tokio::test]
async fn defaults_transport_stdio_port_3001_embeddings_off_strips_trailing_slash() {
    let config = load(&[]);
    assert_eq!(config.transport, Transport::Stdio);
    assert_eq!(config.port, Some(3001));
    assert!(!config.embeddings_enabled);
    assert_eq!(config.base_url, "https://p.example.com");
    assert_eq!(config.admin_token, "admin-tok");
    assert!(config.allowed_origins.is_empty());
    assert!(config.allowed_hosts.is_empty());
}

#[tokio::test]
async fn parses_comma_separated_origin_and_host_allowlists() {
    let config = load(&[
        (
            "MCP_ALLOWED_ORIGINS",
            "https://a.example.com, https://b.example.com",
        ),
        ("MCP_ALLOWED_HOSTS", "mcp.example.com"),
    ]);
    assert_eq!(
        config.allowed_origins,
        vec!["https://a.example.com", "https://b.example.com"]
    );
    assert_eq!(config.allowed_hosts, vec!["mcp.example.com"]);
}

#[tokio::test]
async fn reads_http_transport_custom_port_embeddings_on() {
    let config = load(&[
        ("MCP_TRANSPORT", "http"),
        ("PORT", "9000"),
        ("EMBEDDINGS_ENABLED", "true"),
    ]);
    assert_eq!(config.transport, Transport::Http);
    assert_eq!(config.port, Some(9000));
    assert!(config.embeddings_enabled);
}

#[tokio::test]
async fn admin_client_uses_the_admin_token_and_base_url() {
    let config = load(&[]);
    let pool = pool_for(&config);
    assert_eq!(pool.admin.token(), "admin-tok");
    assert_eq!(pool.admin.base_url(), config.base_url);
}

#[tokio::test]
async fn defaults_client_timeout_and_retries() {
    let config = load(&[]);
    let pool = pool_for(&config);
    assert_eq!(pool.admin.timeout_ms(), 60000);
    assert_eq!(pool.admin.max_retries(), 2);
    assert_eq!(pool.client_for("u1").timeout_ms(), 60000);
}

#[tokio::test]
async fn reads_paperless_timeout_ms_and_max_retries_falling_back_on_invalid_values() {
    let config = load(&[
        ("PAPERLESS_TIMEOUT_MS", "0"),
        ("PAPERLESS_MAX_RETRIES", "5"),
    ]);
    let pool = pool_for(&config);
    assert_eq!(pool.admin.timeout_ms(), 0);
    assert_eq!(pool.client_for("u1").max_retries(), 5);

    let config = load(&[
        ("PAPERLESS_TIMEOUT_MS", "soon"),
        ("PAPERLESS_MAX_RETRIES", "-1"),
    ]);
    let pool = pool_for(&config);
    assert_eq!(pool.admin.timeout_ms(), 60000);
    assert_eq!(pool.admin.max_retries(), 2);
}

#[tokio::test]
async fn falls_back_for_timeouts_beyond_the_timer_limit_and_caps_retries_at_10() {
    let config = load(&[
        ("PAPERLESS_TIMEOUT_MS", "9999999999"),
        ("PAPERLESS_MAX_RETRIES", "50"),
    ]);
    let pool = pool_for(&config);
    assert_eq!(pool.admin.timeout_ms(), 60000);
    assert_eq!(pool.admin.max_retries(), 10);

    let config = load(&[
        ("PAPERLESS_TIMEOUT_MS", "2147483647"),
        ("PAPERLESS_MAX_RETRIES", "50"),
    ]);
    let pool = pool_for(&config);
    assert_eq!(pool.admin.timeout_ms(), 2147483647);
}

#[tokio::test]
async fn client_for_caches_by_token_admin_token_returns_the_admin_client() {
    let env = common::Env::new().await;
    let pool = &env.shared.pool;
    assert!(same_client(&pool.client_for("u1"), &pool.client_for("u1"), &env).await);
    assert!(!same_client(&pool.client_for("u1"), &pool.client_for("u2"), &env).await);
    assert_eq!(pool.client_for("u2").token(), "u2");
    assert!(same_client(&pool.client_for("admin"), &pool.admin, &env).await);
}
