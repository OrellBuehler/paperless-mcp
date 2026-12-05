mod common;

use common::Env;
use serde_json::json;

#[tokio::test]
async fn registers_all_user_and_group_tools() {
    let env = Env::new().await;
    let names = env.registry().names();
    for name in [
        "list_users",
        "get_user",
        "create_user",
        "update_user",
        "list_groups",
        "get_group",
        "create_group",
        "update_group",
    ] {
        assert!(names.contains(&name), "{name} not registered");
    }
}

#[tokio::test]
async fn create_user_posts_the_body() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/users/", 200, json!({"id": 2}))
        .await;
    env.call(
        "create_user",
        json!({"username": "andri", "password": "pw", "groups": [1]}),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].path, "/api/users/");
    assert_eq!(
        sent[0].body,
        r#"{"username":"andri","password":"pw","groups":[1]}"#
    );
}

#[tokio::test]
async fn update_user_patches_the_id_endpoint_without_the_id_in_the_body() {
    let env = Env::new().await;
    env.mock_json("PATCH", "/api/users/2/", 200, json!({"id": 2}))
        .await;
    env.call("update_user", json!({"id": 2, "is_superuser": true}))
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "PATCH");
    assert_eq!(sent[0].path, "/api/users/2/");
    assert_eq!(sent[0].body, r#"{"is_superuser":true}"#);
}

#[tokio::test]
async fn create_group_posts_name_and_permissions() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/groups/", 200, json!({"id": 3}))
        .await;
    env.call(
        "create_group",
        json!({"name": "household", "permissions": ["documents.view_document"]}),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].path, "/api/groups/");
    assert_eq!(
        sent[0].body,
        r#"{"name":"household","permissions":["documents.view_document"]}"#
    );
}

#[tokio::test]
async fn create_group_sends_empty_permissions_when_none_are_given() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/groups/", 200, json!({"id": 3}))
        .await;
    env.call("create_group", json!({"name": "household"})).await;
    let sent = env.requests().await;
    assert_eq!(
        sent[0].json(),
        json!({"name": "household", "permissions": []})
    );
}

#[tokio::test]
async fn update_group_patches_the_id_endpoint() {
    let env = Env::new().await;
    env.mock_json("PATCH", "/api/groups/3/", 200, json!({"id": 3}))
        .await;
    env.call("update_group", json!({"id": 3, "name": "family"}))
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "PATCH");
    assert_eq!(sent[0].path, "/api/groups/3/");
    assert_eq!(sent[0].body, r#"{"name":"family"}"#);
}

#[tokio::test]
async fn get_user_gets_the_id_endpoint() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/users/2/", 200, json!({"id": 2}))
        .await;
    let res = env.call("get_user", json!({"id": 2})).await;
    assert!(!res.is_error, "{}", res.text);
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "GET");
    assert_eq!(sent[0].path, "/api/users/2/");
}

#[tokio::test]
async fn returns_an_error_result_when_the_api_call_fails() {
    let env = Env::new().await;
    env.mock_text("POST", "/api/users/", 403, "permission denied")
        .await;
    let res = env.call("create_user", json!({"username": "x"})).await;
    assert!(res.is_error);
}
