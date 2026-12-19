mod common;

use common::Env;
use serde_json::json;

#[tokio::test]
async fn registers_all_system_tools() {
    let env = Env::new().await;
    let names = env.registry().names();
    for name in [
        "get_config",
        "update_config",
        "get_ui_settings",
        "get_profile",
        "get_remote_version",
        "get_release_notes",
        "list_logs",
        "get_log",
        "list_trash",
        "restore_from_trash",
        "empty_trash",
        "acknowledge_tasks",
        "run_task",
        "get_task_summary",
        "get_task_status_counts",
        "get_active_tasks",
    ] {
        assert!(names.contains(&name), "{name} not registered");
    }
}

#[tokio::test]
async fn restore_from_trash_sends_the_restore_action() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/trash/", 200, json!({"result": "OK"}))
        .await;
    env.call("restore_from_trash", json!({"documents": [1, 2]}))
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].path, "/api/trash/");
    assert_eq!(
        sent[0].json(),
        json!({"action": "restore", "documents": [1, 2]})
    );
}

#[tokio::test]
async fn empty_trash_omits_documents_when_purging_everything() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/trash/", 200, json!({"result": "OK"}))
        .await;
    env.call("empty_trash", json!({})).await;
    assert_eq!(env.requests().await[0].json(), json!({"action": "empty"}));
}

#[tokio::test]
async fn empty_trash_scopes_to_the_given_documents_when_provided() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/trash/", 200, json!({"result": "OK"}))
        .await;
    env.call("empty_trash", json!({"documents": [9]})).await;
    assert_eq!(
        env.requests().await[0].json(),
        json!({"action": "empty", "documents": [9]})
    );
}

#[tokio::test]
async fn get_task_summary_passes_the_days_window_as_a_query_param() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/tasks/summary/", 200, json!([]))
        .await;
    env.call("get_task_summary", json!({"days": 7})).await;
    let sent = env.requests().await;
    assert_eq!(sent[0].path, "/api/tasks/summary/");
    assert_eq!(sent[0].raw_query, "days=7");
}

#[tokio::test]
async fn update_config_patches_the_id_endpoint_without_the_id_in_the_body() {
    let env = Env::new().await;
    env.mock_json("PATCH", "/api/config/1/", 200, json!({"id": 1}))
        .await;
    env.call("update_config", json!({"id": 1, "language": "deu"}))
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "PATCH");
    assert_eq!(sent[0].path, "/api/config/1/");
    assert_eq!(sent[0].json(), json!({"language": "deu"}));
}

#[tokio::test]
async fn update_config_can_enable_barcode_content_storage() {
    let env = Env::new().await;
    env.mock_json("PATCH", "/api/config/1/", 200, json!({"id": 1}))
        .await;
    env.call(
        "update_config",
        json!({"id": 1, "barcode_store_values": true}),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "PATCH");
    assert_eq!(sent[0].path, "/api/config/1/");
    assert_eq!(sent[0].json(), json!({"barcode_store_values": true}));
}

#[tokio::test]
async fn surfaces_api_errors_as_error_results() {
    let env = Env::new().await;
    env.mock_text("GET", "/api/config/", 403, "nope").await;
    let res = env.call("get_config", json!({})).await;
    assert!(res.is_error);
    assert!(res.text.contains("403"), "{}", res.text);
}

#[tokio::test]
async fn get_release_notes_passes_the_version_range_as_query_parameters() {
    let env = Env::new().await;
    let notes = json!({"version": "3.6.0", "releases": [], "stars": null});
    env.mock_json("GET", "/api/release_notes/", 200, notes.clone())
        .await;
    let res = env
        .call(
            "get_release_notes",
            json!({"since": "3.5.1", "until": "3.6.0"}),
        )
        .await;
    assert_eq!(common::parse(&res.text), notes);
    let sent = env.requests().await;
    assert_eq!(sent[0].path, "/api/release_notes/");
    assert_eq!(sent[0].raw_query, "since=3.5.1&until=3.6.0");
}

#[tokio::test]
async fn get_release_notes_sends_no_query_without_arguments() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/release_notes/", 200, json!({"releases": []}))
        .await;
    env.call("get_release_notes", json!({})).await;
    assert_eq!(env.requests().await[0].raw_query, "");
}
