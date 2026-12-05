use paperless_mcp::embeddings::{EmbeddingConfig, Embeddings, OPENAI_URL};
use serde_json::{json, Value};
use std::time::Duration;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn config(pairs: &[(&str, &str)]) -> EmbeddingConfig {
    let owned: Vec<(String, String)> = pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    EmbeddingConfig::from_lookup(move |k| {
        owned
            .iter()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.clone())
    })
    .unwrap()
}

fn openai_config(extra: &[(&str, &str)]) -> EmbeddingConfig {
    let mut pairs = vec![
        ("EMBEDDING_PROVIDER", "openai"),
        ("EMBEDDING_MODEL", "text-embedding-3-small"),
        ("EMBEDDING_DIMENSIONS", "1536"),
        ("OPENAI_API_KEY", "sk-test-key"),
    ];
    pairs.extend_from_slice(extra);
    let mut seen = Vec::new();
    let mut deduped = Vec::new();
    for (k, v) in pairs.into_iter().rev() {
        if !seen.contains(&k) {
            seen.push(k);
            deduped.push((k, v));
        }
    }
    config(&deduped)
}

fn ollama_config(url: &str, extra: &[(&str, &str)]) -> EmbeddingConfig {
    let mut pairs = vec![
        ("EMBEDDING_PROVIDER", "ollama"),
        ("EMBEDDING_MODEL", "nomic-embed-text"),
        ("EMBEDDING_DIMENSIONS", "768"),
        ("OLLAMA_URL", url),
    ];
    pairs.extend_from_slice(extra);
    config(&pairs)
}

fn embeddings(config: EmbeddingConfig) -> (Embeddings, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    (Embeddings::new(config, dir.path().to_path_buf()), dir)
}

fn texts(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

async fn openai_mock(server: &MockServer, status: u16, body: Value) {
    Mock::given(method("POST"))
        .and(path("/v1/embeddings"))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server)
        .await;
}

async fn openai_embeddings(server: &MockServer) -> (Embeddings, tempfile::TempDir) {
    let mut cfg = openai_config(&[]);
    cfg.openai_url = format!("{}/v1/embeddings", server.uri());
    embeddings(cfg)
}

#[test]
fn returns_provider_info_for_openai() {
    let (e, _d) = embeddings(openai_config(&[]));
    let info = e.provider_info();
    assert_eq!(info["provider"], "openai");
    assert_eq!(info["model"], "text-embedding-3-small");
    assert_eq!(info["dimensions"], 1536);
}

#[test]
fn returns_embedding_dimensions() {
    let (e, _d) = embeddings(openai_config(&[]));
    assert_eq!(e.dimensions(), 1536);
}

#[tokio::test]
async fn returns_empty_array_for_empty_input() {
    let (e, _d) = embeddings(openai_config(&[]));
    let result = e.embed(&[]).await.unwrap();
    assert!(result.is_empty());
}

#[tokio::test]
async fn aborts_a_hung_request_after_embedding_timeout_ms() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/embeddings"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(10)))
        .mount(&server)
        .await;
    let mut cfg = openai_config(&[("EMBEDDING_TIMEOUT_MS", "20")]);
    cfg.openai_url = format!("{}/v1/embeddings", server.uri());
    let (e, _d) = embeddings(cfg);
    let err = e.embed(&texts(&["x"])).await.unwrap_err();
    assert!(
        err.to_string()
            .contains("OpenAI embedding request timed out after 20ms"),
        "{err}"
    );
}

#[tokio::test]
async fn calls_openai_embedding_api_correctly() {
    let server = MockServer::start().await;
    openai_mock(
        &server,
        200,
        json!({"data": [
            {"index": 0, "embedding": [0.1, 0.2, 0.3]},
            {"index": 1, "embedding": [0.4, 0.5, 0.6]},
        ]}),
    )
    .await;
    let (e, _d) = openai_embeddings(&server).await;
    let result = e.embed(&texts(&["hello", "world"])).await.unwrap();
    assert_eq!(result, vec![vec![0.1, 0.2, 0.3], vec![0.4, 0.5, 0.6]]);
    let reqs = server.received_requests().await.unwrap();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].method.to_string(), "POST");
    assert_eq!(reqs[0].url.path(), "/v1/embeddings");
    assert_eq!(
        reqs[0]
            .headers
            .get("authorization")
            .unwrap()
            .to_str()
            .unwrap(),
        "Bearer sk-test-key"
    );
    let body: Value = serde_json::from_slice(&reqs[0].body).unwrap();
    assert_eq!(
        body,
        json!({"model": "text-embedding-3-small", "input": ["hello", "world"], "dimensions": 1536})
    );
}

#[test]
fn openai_endpoint_is_the_public_api_url() {
    assert_eq!(OPENAI_URL, "https://api.openai.com/v1/embeddings");
    assert_eq!(openai_config(&[]).openai_url, OPENAI_URL);
}

#[tokio::test]
async fn sorts_openai_results_by_index() {
    let server = MockServer::start().await;
    openai_mock(
        &server,
        200,
        json!({"data": [
            {"index": 1, "embedding": [0.4, 0.5]},
            {"index": 0, "embedding": [0.1, 0.2]},
        ]}),
    )
    .await;
    let (e, _d) = openai_embeddings(&server).await;
    let result = e.embed(&texts(&["first", "second"])).await.unwrap();
    assert_eq!(result, vec![vec![0.1, 0.2], vec![0.4, 0.5]]);
}

#[tokio::test]
async fn throws_on_openai_api_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/embeddings"))
        .respond_with(ResponseTemplate::new(429).set_body_string("Rate limited"))
        .mount(&server)
        .await;
    let (e, _d) = openai_embeddings(&server).await;
    let err = e.embed(&texts(&["test"])).await.unwrap_err();
    assert!(
        err.to_string().contains("OpenAI embedding error: 429"),
        "{err}"
    );
    assert!(err.to_string().contains("Rate limited"), "{err}");
}

#[tokio::test]
async fn embed_single_wraps_embed_for_single_text() {
    let server = MockServer::start().await;
    openai_mock(
        &server,
        200,
        json!({"data": [{"index": 0, "embedding": [0.1, 0.2, 0.3]}]}),
    )
    .await;
    let (e, _d) = openai_embeddings(&server).await;
    let result = e.embed_single("hello").await.unwrap();
    assert_eq!(result, vec![0.1, 0.2, 0.3]);
}

#[tokio::test]
async fn throws_when_openai_api_key_is_missing() {
    let cfg = config(&[("EMBEDDING_PROVIDER", "openai"), ("OPENAI_API_KEY", "")]);
    let (e, _d) = embeddings(cfg);
    let err = e.embed(&texts(&["test"])).await.unwrap_err();
    assert!(
        err.to_string().contains("OPENAI_API_KEY is required"),
        "{err}"
    );
}

#[test]
fn returns_provider_info_for_ollama() {
    let (e, _d) = embeddings(ollama_config("http://localhost:11434", &[]));
    let info = e.provider_info();
    assert_eq!(info["provider"], "ollama");
    assert_eq!(info["model"], "nomic-embed-text");
    assert_eq!(info["dimensions"], 768);
}

#[tokio::test]
async fn calls_ollama_embedding_api_correctly() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/embed"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"embeddings": [[0.1, 0.2], [0.3, 0.4]]})),
        )
        .mount(&server)
        .await;
    let (e, _d) = embeddings(ollama_config(&server.uri(), &[]));
    assert_eq!(e.config.ollama_url, server.uri());
    let result = e.embed(&texts(&["hello", "world"])).await.unwrap();
    assert_eq!(result, vec![vec![0.1, 0.2], vec![0.3, 0.4]]);
    let reqs = server.received_requests().await.unwrap();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].method.to_string(), "POST");
    assert_eq!(reqs[0].url.path(), "/api/embed");
    let body: Value = serde_json::from_slice(&reqs[0].body).unwrap();
    assert_eq!(
        body,
        json!({"model": "nomic-embed-text", "input": ["hello", "world"]})
    );
}

#[tokio::test]
async fn throws_on_ollama_api_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/embed"))
        .respond_with(ResponseTemplate::new(500).set_body_string("Internal error"))
        .mount(&server)
        .await;
    let (e, _d) = embeddings(ollama_config(&server.uri(), &[]));
    let err = e.embed(&texts(&["test"])).await.unwrap_err();
    assert!(
        err.to_string().contains("Ollama embedding error: 500"),
        "{err}"
    );
}

#[tokio::test]
async fn strips_trailing_slashes_from_ollama_url() {
    let cfg = ollama_config("http://localhost:11434///", &[]);
    assert_eq!(cfg.ollama_url, "http://localhost:11434");
    assert_eq!(
        format!("{}/api/embed", cfg.ollama_url),
        "http://localhost:11434/api/embed"
    );

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/embed"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"embeddings": [[0.1]]})))
        .mount(&server)
        .await;
    let (e, _d) = embeddings(ollama_config(&format!("{}///", server.uri()), &[]));
    e.embed(&texts(&["test"])).await.unwrap();
    let reqs = server.received_requests().await.unwrap();
    assert_eq!(reqs[0].url.path(), "/api/embed");
}
