mod common;

use common::{page, Env};
use serde_json::{json, Value};

fn parse(text: &str) -> Value {
    serde_json::from_str(text).expect("json output")
}

#[tokio::test]
async fn registers_every_mail_tool() {
    let env = Env::new().await;
    let names = env.registry().names();
    for name in [
        "list_mail_accounts",
        "get_mail_account",
        "create_mail_account",
        "update_mail_account",
        "test_mail_account",
        "process_mail_account",
        "list_mail_rules",
        "get_mail_rule",
        "create_mail_rule",
        "update_mail_rule",
        "list_processed_mail",
    ] {
        assert!(names.contains(&name), "missing tool: {name}");
    }
}

#[tokio::test]
async fn create_mail_account_posts_to_the_accounts_endpoint() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/mail_accounts/", 201, json!({"id": 1}))
        .await;
    let res = env
        .call(
            "create_mail_account",
            json!({
                "name": "Gmail",
                "imap_server": "imap.gmail.com",
                "username": "me",
                "password": "pw",
                "imap_security": 2,
            }),
        )
        .await;
    assert!(!res.is_error, "{}", res.text);
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].path, "/api/mail_accounts/");
    assert_eq!(
        sent[0].json(),
        json!({
            "name": "Gmail",
            "imap_server": "imap.gmail.com",
            "username": "me",
            "password": "pw",
            "imap_security": 2,
        })
    );
}

#[tokio::test]
async fn create_mail_account_sends_the_body_in_schema_order() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/mail_accounts/", 201, json!({"id": 1}))
        .await;
    env.call(
        "create_mail_account",
        json!({
            "set_permissions": {"view": {"users": [1]}},
            "imap_port": 993,
            "password": "pw",
            "username": "me",
            "imap_server": "s",
            "name": "n",
        }),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(
        sent[0].body,
        r#"{"name":"n","imap_server":"s","username":"me","password":"pw","imap_port":993,"set_permissions":{"view":{"users":[1]}}}"#
    );
}

#[tokio::test]
async fn update_mail_account_patches_without_the_id_in_the_body() {
    let env = Env::new().await;
    env.mock_json("PATCH", "/api/mail_accounts/3/", 200, json!({"id": 3}))
        .await;
    env.call("update_mail_account", json!({"id": 3, "owner": null}))
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "PATCH");
    assert_eq!(sent[0].path, "/api/mail_accounts/3/");
    assert_eq!(sent[0].json(), json!({"owner": null}));
}

#[tokio::test]
async fn test_mail_account_posts_the_connection_details() {
    let env = Env::new().await;
    env.mock_json(
        "POST",
        "/api/mail_accounts/test/",
        200,
        json!({"success": true}),
    )
    .await;
    let res = env
        .call(
            "test_mail_account",
            json!({"name": "n", "imap_server": "s", "username": "u", "password": "p"}),
        )
        .await;
    assert_eq!(parse(&res.text), json!({"success": true}));
    let sent = env.requests().await;
    assert_eq!(sent[0].path, "/api/mail_accounts/test/");
    assert_eq!(
        sent[0].json(),
        json!({"name": "n", "imap_server": "s", "username": "u", "password": "p"})
    );
}

#[tokio::test]
async fn process_mail_account_posts_to_the_process_action_without_a_body() {
    let env = Env::new().await;
    env.mock_json(
        "POST",
        "/api/mail_accounts/3/process/",
        200,
        json!({"ok": true}),
    )
    .await;
    let res = env.call("process_mail_account", json!({"id": 3})).await;
    assert!(!res.is_error, "{}", res.text);
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].path, "/api/mail_accounts/3/process/");
    assert_eq!(sent[0].body, "");
}

#[tokio::test]
async fn list_and_get_tools_build_the_expected_requests() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/mail_accounts/", 200, page(vec![]))
        .await;
    env.mock_json("GET", "/api/mail_rules/", 200, page(vec![]))
        .await;
    env.mock_json("GET", "/api/mail_rules/7/", 200, json!({"id": 7}))
        .await;
    env.mock_json("GET", "/api/mail_accounts/3/", 200, json!({"id": 3}))
        .await;
    env.mock_json("GET", "/api/processed_mail/", 200, page(vec![]))
        .await;
    env.call("list_mail_accounts", json!({"page": 2, "page_size": 5}))
        .await;
    env.call("list_mail_rules", json!({})).await;
    env.call("get_mail_rule", json!({"id": 7})).await;
    env.call("get_mail_account", json!({"id": 3})).await;
    env.call("list_processed_mail", json!({"rule": 7, "page_size": 10}))
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].raw_query, "page=2&page_size=5");
    assert_eq!(sent[1].raw_query, "");
    assert_eq!(sent[2].path, "/api/mail_rules/7/");
    assert_eq!(sent[3].path, "/api/mail_accounts/3/");
    assert_eq!(sent[4].path, "/api/processed_mail/");
    assert_eq!(sent[4].raw_query, "rule=7&page_size=10");
}

#[tokio::test]
async fn update_mail_rule_patches_and_drops_the_id_from_the_body() {
    let env = Env::new().await;
    env.mock_json("PATCH", "/api/mail_rules/7/", 200, json!({"id": 7}))
        .await;
    env.call(
        "update_mail_rule",
        json!({"id": 7, "name": "Renamed", "action": 3}),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "PATCH");
    assert_eq!(sent[0].path, "/api/mail_rules/7/");
    assert_eq!(sent[0].json(), json!({"name": "Renamed", "action": 3}));
}

#[tokio::test]
async fn create_mail_rule_posts_nullable_and_permission_fields() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/mail_rules/", 201, json!({"id": 8}))
        .await;
    env.call(
        "create_mail_rule",
        json!({
            "name": "r",
            "account": 3,
            "filter_from": null,
            "assign_tags": [1, 2],
            "set_permissions": {"change": {"groups": [4]}},
        }),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].path, "/api/mail_rules/");
    assert_eq!(
        sent[0].json(),
        json!({
            "name": "r",
            "account": 3,
            "filter_from": null,
            "assign_tags": [1, 2],
            "set_permissions": {"change": {"groups": [4]}},
        })
    );
}

#[tokio::test]
async fn mail_tools_report_upstream_errors() {
    let env = Env::new().await;
    env.mock_json(
        "POST",
        "/api/mail_accounts/",
        400,
        json!({"imap_port": ["This field is required."]}),
    )
    .await;
    let res = env
        .call(
            "create_mail_account",
            json!({"name": "n", "imap_server": "s", "username": "u", "password": "p"}),
        )
        .await;
    assert!(res.is_error);
    assert_eq!(
        res.text,
        r#"Error: 400 Bad Request: {"imap_port":["This field is required."]}"#
    );
}

#[tokio::test]
async fn mail_tools_reject_invalid_arguments_before_calling_upstream() {
    let env = Env::new().await;
    let res = env.call("get_mail_account", json!({"id": "x"})).await;
    assert!(res.is_error);
    assert!(env.requests().await.is_empty());
}
