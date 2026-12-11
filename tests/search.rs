mod common;

use paperless_mcp::embeddings::{EmbeddingConfig, Embeddings};
use paperless_mcp::registry::Outcome;
use paperless_mcp::server::{build_registry, Shared};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

fn content_hash(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))[..16].to_string()
}

struct Fixture {
    env: common::Env,
    shared: Arc<Shared>,
    embeddings: Arc<Embeddings>,
    _dir: tempfile::TempDir,
}

impl Fixture {
    async fn new() -> Self {
        let env = common::Env::with(&[
            ("PAPERLESS_TOKEN", "admin-tok"),
            ("EMBEDDINGS_ENABLED", "true"),
        ])
        .await;
        let dir = tempfile::tempdir().unwrap();
        Mock::given(method("POST"))
            .and(path("/api/embed"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"embeddings": [[0.1, 0.2, 0.3], [0.1, 0.2, 0.3]]})),
            )
            .mount(&env.server)
            .await;
        let uri = env.server.uri();
        let cfg = EmbeddingConfig::from_lookup(move |k| match k {
            "EMBEDDING_PROVIDER" => Some("ollama".into()),
            "EMBEDDING_MODEL" => Some("m".into()),
            "EMBEDDING_DIMENSIONS" => Some("3".into()),
            "OLLAMA_URL" => Some(uri.clone()),
            _ => None,
        })
        .unwrap();
        let embeddings = Arc::new(Embeddings::new(cfg, dir.path().to_path_buf()));
        embeddings
            .store
            .upsert_document(1, "A", "h1", &[0.1, 0.2, 0.3])
            .unwrap();
        embeddings
            .store
            .upsert_document(2, "B", "h2", &[0.1, 0.2, 0.4])
            .unwrap();
        embeddings
            .store
            .upsert_document(3, "C", "h3", &[0.1, 0.2, 0.6])
            .unwrap();
        let shared = Arc::new(Shared {
            config: env.config.clone(),
            pool: env.shared.pool.clone(),
            embeddings: Some(embeddings.clone()),
        });
        Self {
            env,
            shared,
            embeddings,
            _dir: dir,
        }
    }

    async fn mock_documents(&self, ids: &[i64]) {
        let results: Vec<Value> = ids.iter().map(|i| json!({"id": i})).collect();
        Mock::given(method("GET"))
            .and(path("/api/documents/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(common::page(results)))
            .mount(&self.env.server)
            .await;
    }

    fn names(&self, token: &str) -> Vec<&'static str> {
        build_registry(self.shared.ctx_for(token)).names()
    }

    async fn call(&self, token: &str, name: &str, args: Value) -> Outcome {
        let args = match args {
            Value::Object(m) => Some(m),
            _ => None,
        };
        let registry = build_registry(self.shared.ctx_for(token));
        self.env.logged(name, registry.call(name, args)).await
    }
}

fn result_ids(out: &Outcome) -> Vec<i64> {
    let parsed: Value = serde_json::from_str(&out.text).unwrap();
    parsed["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_i64().unwrap())
        .collect()
}

#[test]
fn content_hash_returns_a_16_char_hex_string() {
    let h = content_hash("hello world");
    assert_eq!(h.len(), 16);
    assert!(h.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')));
}

#[test]
fn content_hash_is_stable_and_input_sensitive() {
    assert_eq!(content_hash("a"), content_hash("a"));
    assert_ne!(content_hash("a"), content_hash("b"));
}

#[tokio::test]
async fn returns_only_docs_the_users_token_can_see_preserving_vector_order() {
    let f = Fixture::new().await;
    f.mock_documents(&[1, 3]).await;
    let res = f
        .call("user-tok", "semantic_search", json!({"query": "q"}))
        .await;
    assert!(!res.is_error, "{}", res.text);
    let parsed: Value = serde_json::from_str(&res.text).unwrap();
    assert_eq!(result_ids(&res), vec![1, 3]);
    assert_eq!(parsed["count"], 2);
    assert_eq!(parsed["results"][0]["title"], "A");
    assert!(parsed["results"][0]["distance"].as_f64().unwrap() < 1e-5);
    let reqs = f.env.requests().await;
    let docs = reqs.iter().find(|r| r.path == "/api/documents/").unwrap();
    assert_eq!(
        docs.headers.get("authorization").map(String::as_str),
        Some("Token user-tok")
    );
}

#[tokio::test]
async fn sizes_the_permission_query_to_cover_every_candidate_id() {
    let f = Fixture::new().await;
    f.mock_documents(&[1, 2, 3]).await;
    f.call("user-tok", "semantic_search", json!({"query": "q"}))
        .await;
    let reqs = f.env.requests().await;
    let docs = reqs.iter().find(|r| r.path == "/api/documents/").unwrap();
    assert!(
        docs.raw_query.contains("id__in=1%2C2%2C3"),
        "{}",
        docs.raw_query
    );
    assert!(docs.raw_query.contains("page_size=3"), "{}", docs.raw_query);
}

#[tokio::test]
async fn never_returns_more_than_the_requested_limit() {
    let f = Fixture::new().await;
    f.mock_documents(&[1, 2, 3]).await;
    let res = f
        .call(
            "user-tok",
            "semantic_search",
            json!({"query": "q", "limit": 2}),
        )
        .await;
    let parsed: Value = serde_json::from_str(&res.text).unwrap();
    assert_eq!(result_ids(&res), vec![1, 2]);
    assert_eq!(parsed["count"], 2);
}

#[tokio::test]
async fn sync_embeddings_is_registered_for_the_admin_token() {
    let f = Fixture::new().await;
    assert!(f.names("admin-tok").contains(&"sync_embeddings"));
}

#[tokio::test]
async fn sync_embeddings_is_not_registered_for_a_non_admin_token_search_and_status_still_are() {
    let f = Fixture::new().await;
    let names = f.names("user-tok");
    assert!(!names.contains(&"sync_embeddings"));
    assert!(names.contains(&"semantic_search"));
    assert!(names.contains(&"embedding_status"));
}

#[tokio::test]
async fn embedding_status_includes_db_path_for_the_admin_token() {
    let f = Fixture::new().await;
    let res = f.call("admin-tok", "embedding_status", json!({})).await;
    assert!(!res.is_error, "{}", res.text);
    let parsed: Value = serde_json::from_str(&res.text).unwrap();
    assert_eq!(
        parsed["db_path"].as_str().unwrap(),
        f.embeddings.store.db_path().to_string_lossy()
    );
    assert_eq!(parsed["indexed_documents"], 3);
    assert_eq!(parsed["provider"], "ollama");
}

#[tokio::test]
async fn embedding_status_omits_db_path_for_a_non_admin_token() {
    let f = Fixture::new().await;
    let res = f.call("user-tok", "embedding_status", json!({})).await;
    assert!(!res.is_error, "{}", res.text);
    let parsed: Value = serde_json::from_str(&res.text).unwrap();
    assert!(parsed.get("db_path").is_none());
    assert_eq!(parsed["indexed_documents"], 3);
}

#[tokio::test]
async fn sync_embeddings_indexes_changed_documents_and_removes_deleted_ones() {
    let f = Fixture::new().await;
    Mock::given(method("GET"))
        .and(path("/api/documents/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(common::page(vec![
            json!({"id": 1, "title": "A", "content": "alpha"}),
            json!({"id": 4, "title": "D", "content": "delta"}),
        ])))
        .mount(&f.env.server)
        .await;
    let res = f.call("admin-tok", "sync_embeddings", json!({})).await;
    assert!(!res.is_error, "{}", res.text);
    let parsed: Value = serde_json::from_str(&res.text).unwrap();
    assert_eq!(parsed["removed"], 2);
    assert_eq!(parsed["indexed"], 2);
    assert_eq!(parsed["total_in_db"], 2);
    assert!(parsed.get("errors").is_none(), "{parsed}");
    assert_eq!(
        f.embeddings.store.document_hash(4).unwrap(),
        Some(content_hash("delta"))
    );
}

#[tokio::test]
async fn semantic_search_without_embeddings_reports_an_error() {
    let f = Fixture::new().await;
    let shared = Shared {
        config: f.env.config.clone(),
        pool: f.env.shared.pool.clone(),
        embeddings: None,
    };
    let res = build_registry(shared.ctx_for("user-tok"))
        .call(
            "semantic_search",
            json!({"query": "q"}).as_object().cloned(),
        )
        .await;
    assert!(res.is_error);
    assert!(
        res.text.contains("Embeddings are not enabled"),
        "{}",
        res.text
    );
}
