mod common;

use common::Env;
use serde_json::{json, Value};

fn parse(text: &str) -> Value {
    serde_json::from_str(text).expect("json output")
}

#[tokio::test]
async fn registers_all_workflow_tools() {
    let env = Env::new().await;
    let names = env.registry().names();
    for name in [
        "list_workflows",
        "get_workflow",
        "create_workflow",
        "update_workflow",
        "run_workflow",
    ] {
        assert!(names.contains(&name), "{name} not registered");
    }
}

#[tokio::test]
async fn create_workflow_passes_a_manual_trigger_and_the_newer_action_types_through() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/workflows/", 200, json!({"id": 2}))
        .await;
    let triggers = json!([{"type": 5, "filter_has_tags": [3]}]);
    let actions = json!([{"type": 8, "ai_suggestion_fields": ["title", "tags"], "ai_overwrite_existing": true}]);
    env.call(
        "create_workflow",
        json!({"name": "Manual AI", "triggers": triggers, "actions": actions}),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].path, "/api/workflows/");
    assert_eq!(
        sent[0].body,
        r#"{"name":"Manual AI","triggers":[{"type":5,"filter_has_tags":[3]}],"actions":[{"type":8,"ai_suggestion_fields":["title","tags"],"ai_overwrite_existing":true}]}"#
    );
}

#[tokio::test]
async fn list_workflows_forwards_the_trigger_type_and_enabled_filters() {
    let env = Env::new().await;
    env.mock_json(
        "GET",
        "/api/workflows/",
        200,
        json!({"count": 0, "results": []}),
    )
    .await;
    env.call(
        "list_workflows",
        json!({"trigger_type": 5, "enabled": true}),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].path, "/api/workflows/");
    assert_eq!(
        sent[0].query,
        vec![
            ("trigger_type".to_string(), "5".to_string()),
            ("enabled".to_string(), "true".to_string())
        ]
    );
}

#[tokio::test]
async fn run_workflow_queues_the_run_workflow_bulk_edit_method() {
    let env = Env::new().await;
    env.mock_json(
        "POST",
        "/api/documents/bulk_edit/",
        200,
        json!({"result": "OK", "task_id": "abc"}),
    )
    .await;
    let res = env
        .call("run_workflow", json!({"documents": [1, 2], "workflow": 7}))
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].path, "/api/documents/bulk_edit/");
    assert_eq!(
        sent[0].body,
        r#"{"documents":[1,2],"method":"run_workflow","parameters":{"workflow":7}}"#
    );
    assert_eq!(parse(&res.text), json!({"result": "OK", "task_id": "abc"}));
}

#[tokio::test]
async fn run_workflow_sends_filter_documents_only_when_given() {
    let env = Env::new().await;
    env.mock_json(
        "POST",
        "/api/documents/bulk_edit/",
        200,
        json!({"result": "OK", "task_id": "abc"}),
    )
    .await;
    env.call(
        "run_workflow",
        json!({"documents": [4], "workflow": 7, "filter_documents": false}),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(
        sent[0].json(),
        json!({"documents": [4], "method": "run_workflow", "parameters": {"workflow": 7, "filter_documents": false}})
    );
}

#[tokio::test]
async fn run_workflow_returns_the_server_error_when_the_workflow_has_no_manual_trigger() {
    let env = Env::new().await;
    env.mock_text(
        "POST",
        "/api/documents/bulk_edit/",
        400,
        r#"{"parameters":["Workflow does not have a manual trigger"]}"#,
    )
    .await;
    let res = env
        .call("run_workflow", json!({"documents": [1], "workflow": 9}))
        .await;
    assert!(res.is_error);
    assert!(res.text.contains("manual trigger"), "{}", res.text);
}

#[tokio::test]
async fn create_workflow_posts_name_with_inline_triggers_and_actions() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/workflows/", 200, json!({"id": 1}))
        .await;
    env.call(
        "create_workflow",
        json!({
            "name": "Tag PDFs",
            "order": 1,
            "enabled": true,
            "triggers": [{"type": 1, "sources": [1], "filter_filename": "*.pdf"}],
            "actions": [{"type": 1, "assign_tags": [5]}],
        }),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(
        sent[0].body,
        r#"{"name":"Tag PDFs","order":1,"enabled":true,"triggers":[{"type":1,"sources":[1],"filter_filename":"*.pdf"}],"actions":[{"type":1,"assign_tags":[5]}]}"#
    );
}

#[tokio::test]
async fn update_workflow_patches_the_id_endpoint_without_the_id_in_the_body() {
    let env = Env::new().await;
    env.mock_json("PATCH", "/api/workflows/1/", 200, json!({"id": 1}))
        .await;
    env.call("update_workflow", json!({"id": 1, "enabled": false}))
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "PATCH");
    assert_eq!(sent[0].path, "/api/workflows/1/");
    assert_eq!(sent[0].body, r#"{"enabled":false}"#);
}

#[tokio::test]
async fn get_workflow_gets_the_id_endpoint() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/workflows/1/", 200, json!({"id": 1}))
        .await;
    let res = env.call("get_workflow", json!({"id": 1})).await;
    assert_eq!(parse(&res.text), json!({"id": 1}));
    assert_eq!(env.requests().await[0].path, "/api/workflows/1/");
}

#[tokio::test]
async fn returns_an_error_result_when_the_api_call_fails() {
    let env = Env::new().await;
    env.mock_text("POST", "/api/workflows/", 400, "invalid trigger")
        .await;
    let res = env.call("create_workflow", json!({"name": "x"})).await;
    assert!(res.is_error);
    assert!(res.text.contains("invalid trigger"), "{}", res.text);
}
