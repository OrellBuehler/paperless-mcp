mod common;

use common::Env;
use paperless_mcp::paperless::client::{ClientOptions, Http, Init, PaperlessClient};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use wiremock::matchers::any;
use wiremock::{Mock, ResponseTemplate};

fn unpinned_client(env: &Env, version: &str) -> PaperlessClient {
    PaperlessClient::new(
        &env.server.uri(),
        "t",
        version,
        ClientOptions {
            timeout_ms: 0,
            max_retries: 0,
            base_delay_ms: 1,
        },
        Arc::new(Http::default()),
    )
}

async fn mock_any(env: &Env, template: ResponseTemplate) {
    Mock::given(any())
        .respond_with(template)
        .mount(&env.server)
        .await;
}

async fn mock_once(env: &Env, template: ResponseTemplate) {
    Mock::given(any())
        .respond_with(template)
        .up_to_n_times(1)
        .mount(&env.server)
        .await;
}

fn with_version(version: &'static str) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .insert_header("X-Api-Version", version)
        .set_body_json(json!({}))
}

fn query_map(req: &common::Request) -> HashMap<String, String> {
    req.query.iter().cloned().collect()
}

fn expected(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

async fn env_for(version: &str) -> Env {
    Env::with(&[("PAPERLESS_API_VERSION", version)]).await
}

fn out_json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[tokio::test]
async fn uses_the_pinned_version_without_a_request() {
    let env = Env::new().await;
    let c = unpinned_client(&env, "10");
    assert_eq!(c.resolve_api_version().await.unwrap(), 10);
    assert!(env.requests().await.is_empty());
}

#[tokio::test]
async fn probes_once_and_caches_the_x_api_version_header_when_unpinned() {
    let env = Env::new().await;
    mock_any(&env, with_version("10")).await;
    let c = unpinned_client(&env, "");
    assert_eq!(c.resolve_api_version().await.unwrap(), 10);
    assert_eq!(c.resolve_api_version().await.unwrap(), 10);
    let sent = env.requests().await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].path, "/api/profile/");
}

#[tokio::test]
async fn reuses_a_version_seen_on_an_earlier_response() {
    let env = Env::new().await;
    mock_any(&env, with_version("9")).await;
    let c = unpinned_client(&env, "");
    c.fetch("/api/tags/", Init::new()).await.unwrap();
    assert_eq!(c.resolve_api_version().await.unwrap(), 9);
    assert_eq!(env.requests().await.len(), 1);
}

#[tokio::test]
async fn falls_back_to_9_without_caching_when_the_server_sends_no_header() {
    let env = Env::new().await;
    mock_once(&env, ResponseTemplate::new(200).set_body_json(json!({}))).await;
    mock_any(&env, with_version("10")).await;
    let c = unpinned_client(&env, "");
    assert_eq!(c.resolve_api_version().await.unwrap(), 9);
    assert_eq!(c.resolve_api_version().await.unwrap(), 10);
    assert_eq!(env.requests().await.len(), 2);
}

#[tokio::test]
async fn list_tasks_translates_filters_to_v9_names_and_drops_pagination_on_v9() {
    let env = env_for("9").await;
    env.mock_json(
        "GET",
        "/api/tasks/",
        200,
        json!([{"id": 1, "task_name": "check_sanity"}]),
    )
    .await;
    let out = env
        .call(
            "list_tasks",
            json!({
                "task_type": "sanity_check",
                "trigger_source": "web_ui",
                "status": "SUCCESS",
                "acknowledged": false,
                "page": 2,
            }),
        )
        .await;
    assert!(!out.is_error, "{}", out.text);
    let sent = env.requests().await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].path, "/api/tasks/");
    assert_eq!(
        query_map(&sent[0]),
        expected(&[
            ("acknowledged", "false"),
            ("status", "SUCCESS"),
            ("task_name", "check_sanity"),
            ("type", "manual_task"),
        ])
    );
    assert_eq!(
        out_json(&out.text),
        json!([{"id": 1, "task_name": "check_sanity"}])
    );
}

#[tokio::test]
async fn list_tasks_sends_v10_filters_and_pagination_on_v10() {
    let env = env_for("10").await;
    let page = json!({"count": 1, "next": null, "previous": null, "results": [{"task_type": "consume_file"}]});
    env.mock_json("GET", "/api/tasks/", 200, page.clone()).await;
    let out = env
        .call(
            "list_tasks",
            json!({
                "task_type": "consume_file",
                "trigger_source": "api_upload",
                "status": "FAILURE",
                "page": 2,
                "page_size": 10,
            }),
        )
        .await;
    assert!(!out.is_error, "{}", out.text);
    let sent = env.requests().await;
    assert_eq!(sent[0].path, "/api/tasks/");
    assert_eq!(
        query_map(&sent[0]),
        expected(&[
            ("status", "failure"),
            ("task_type", "consume_file"),
            ("trigger_source", "api_upload"),
            ("page", "2"),
            ("page_size", "10"),
        ])
    );
    assert_eq!(out_json(&out.text), page);
}

#[tokio::test]
async fn list_tasks_looks_up_a_bulk_edit_task_by_id_on_v9() {
    let env = env_for("9").await;
    let task = json!({"task_id": "t-1", "task_name": "bulk_update", "status": "SUCCESS"});
    env.mock_json("GET", "/api/tasks/", 200, json!([task.clone()]))
        .await;
    let out = env
        .call(
            "list_tasks",
            json!({"task_id": "t-1", "task_type": "bulk_update"}),
        )
        .await;
    assert!(!out.is_error, "{}", out.text);
    let sent = env.requests().await;
    assert_eq!(sent[0].path, "/api/tasks/");
    assert_eq!(
        query_map(&sent[0]),
        expected(&[("task_id", "t-1"), ("task_name", "bulk_update")])
    );
    assert_eq!(out_json(&out.text), json!([task]));
}

#[tokio::test]
async fn list_tasks_looks_up_a_bulk_edit_task_by_id_on_v10() {
    let env = env_for("10").await;
    env.mock_json("GET", "/api/tasks/", 200, common::page(vec![]))
        .await;
    let out = env
        .call(
            "list_tasks",
            json!({"task_id": "t-2", "task_type": "bulk_delete"}),
        )
        .await;
    assert!(!out.is_error, "{}", out.text);
    let sent = env.requests().await;
    assert_eq!(
        query_map(&sent[0]),
        expected(&[("task_id", "t-2"), ("task_type", "bulk_delete")])
    );
}

#[tokio::test]
async fn list_tasks_detects_v10_when_no_version_is_pinned() {
    let env = env_for("").await;
    mock_any(
        &env,
        ResponseTemplate::new(200)
            .insert_header("X-Api-Version", "10")
            .set_body_json(json!({"count": 0, "results": []})),
    )
    .await;
    let out = env.call("list_tasks", json!({"page": 1})).await;
    assert!(!out.is_error, "{}", out.text);
    let sent = env.requests().await;
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].path, "/api/profile/");
    assert_eq!(sent[1].path, "/api/tasks/");
    assert_eq!(sent[1].raw_query, "page=1");
}

async fn create_saved_view_sends_v9(version: &str) {
    let env = env_for(version).await;
    env.mock_json(
        "POST",
        "/api/saved_views/",
        200,
        json!({"id": 12, "show_on_dashboard": true, "show_in_sidebar": false}),
    )
    .await;
    let out = env
        .call(
            "create_saved_view",
            json!({
                "name": "Inbox",
                "filter_rules": [],
                "show_on_dashboard": true,
                "show_in_sidebar": false,
            }),
        )
        .await;
    assert!(!out.is_error, "{}", out.text);
    let sent = env.requests().await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].path, "/api/saved_views/");
    assert_eq!(sent[0].method, "POST");
    assert_eq!(
        sent[0].headers.get("accept").map(String::as_str),
        Some("application/json; version=9")
    );
    assert_eq!(
        sent[0].json(),
        json!({
            "name": "Inbox",
            "filter_rules": [],
            "show_on_dashboard": true,
            "show_in_sidebar": false,
        })
    );
    assert_eq!(out_json(&out.text)["show_on_dashboard"], json!(true));
}

#[tokio::test]
async fn create_saved_view_sends_v9_with_the_visibility_flags_configured_9() {
    create_saved_view_sends_v9("9").await;
}

#[tokio::test]
async fn create_saved_view_sends_v9_with_the_visibility_flags_configured_10() {
    create_saved_view_sends_v9("10").await;
}

#[tokio::test]
async fn create_saved_view_sends_v9_with_the_visibility_flags_configured_empty() {
    create_saved_view_sends_v9("").await;
}

#[tokio::test]
async fn update_saved_view_sends_v9_with_the_visibility_flags_under_v10() {
    let env = env_for("10").await;
    env.mock_json("PATCH", "/api/saved_views/11/", 200, json!({"id": 11}))
        .await;
    let out = env
        .call(
            "update_saved_view",
            json!({"id": 11, "show_in_sidebar": false}),
        )
        .await;
    assert!(!out.is_error, "{}", out.text);
    let sent = env.requests().await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].path, "/api/saved_views/11/");
    assert_eq!(sent[0].method, "PATCH");
    assert_eq!(
        sent[0].headers.get("accept").map(String::as_str),
        Some("application/json; version=9")
    );
    assert_eq!(sent[0].json(), json!({"show_in_sidebar": false}));
}
