mod common;

use common::Env;
use paperless_mcp::server::build_registry;
use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const USER: &str = "user-tok";

async fn call_as_user(env: &Env, name: &str, args: Value) -> paperless_mcp::registry::Outcome {
    let registry = build_registry(env.ctx_for(USER));
    let args = match args {
        Value::Object(map) => Some(map),
        _ => None,
    };
    registry.call(name, args).await
}

fn assert_user_token(sent: &[common::Request]) {
    assert!(!sent.is_empty());
    for req in sent {
        assert_eq!(
            req.headers.get("authorization").map(String::as_str),
            Some("Token user-tok"),
            "{} {}",
            req.method,
            req.path
        );
    }
}

#[tokio::test]
async fn get_status_calls_client_fetch() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/status/", 200, json!({"status": "OK"}))
        .await;
    let out = call_as_user(&env, "get_status", json!({})).await;
    assert!(!out.is_error, "{}", out.text);
    let sent = env.requests().await;
    assert_eq!(
        sent.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(),
        vec!["/api/status/"]
    );
    assert_user_token(&sent);
}

#[tokio::test]
async fn download_document_calls_client_download() {
    let env = Env::new().await;
    Mock::given(method("GET"))
        .and(path("/api/documents/5/download/"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/plain")
                .set_body_string("hi"),
        )
        .mount(&env.server)
        .await;
    let out = call_as_user(&env, "download_document", json!({"id": 5})).await;
    assert!(!out.is_error, "{}", out.text);
    let sent = env.requests().await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].path, "/api/documents/5/download/");
    assert_user_token(&sent);
    assert!(out.text.contains("hi"), "{}", out.text);
}

#[tokio::test]
async fn get_documents_calls_client_fetch_per_id() {
    let env = Env::new().await;
    env.mock_json(
        "GET",
        "/api/documents/1/",
        200,
        json!({"id": 1, "content": "x"}),
    )
    .await;
    env.mock_json(
        "GET",
        "/api/documents/2/",
        200,
        json!({"id": 2, "content": "x"}),
    )
    .await;
    let out = call_as_user(&env, "get_documents", json!({"ids": [1, 2]})).await;
    assert!(!out.is_error, "{}", out.text);
    let sent = env.requests().await;
    let mut paths: Vec<&str> = sent.iter().map(|r| r.path.as_str()).collect();
    paths.sort();
    assert_eq!(paths, vec!["/api/documents/1/", "/api/documents/2/"]);
    assert_user_token(&sent);
}

#[tokio::test]
async fn upload_from_url_calls_client_upload() {
    let env = Env::new().await;
    env.mock_json(
        "POST",
        "/api/documents/post_document/",
        200,
        json!({"task": "t"}),
    )
    .await;
    let origin = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/file.pdf"))
        .respond_with(ResponseTemplate::new(200).set_body_string("data"))
        .mount(&origin)
        .await;
    let out = call_as_user(
        &env,
        "upload_from_url",
        json!({"url": format!("{}/file.pdf", origin.uri())}),
    )
    .await;
    assert!(!out.is_error, "{}", out.text);
    let sent = env.requests().await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].path, "/api/documents/post_document/");
    assert_user_token(&sent);
    assert!(sent[0].body.contains("data"));
}

#[tokio::test]
#[ignore = "needs the tool modules that are still stubs: remove when all modules are ported"]
async fn process_inbox_queries_documents_via_client_fetch() {
    let env = Env::new().await;
    env.mock_json(
        "GET",
        "/api/documents/",
        200,
        json!({"count": 0, "results": []}),
    )
    .await;
    let out = call_as_user(&env, "process_inbox", json!({})).await;
    let sent = env.requests().await;
    assert!(!sent.is_empty(), "{}", out.text);
    assert_eq!(sent[0].path, "/api/documents/");
    assert!(
        sent[0].raw_query.contains("is_in_inbox=true"),
        "{}",
        sent[0].raw_query
    );
    assert_user_token(&sent);
}
