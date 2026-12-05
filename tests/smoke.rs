mod common;

use serde_json::json;

#[tokio::test]
async fn calls_a_tool_against_the_mock() {
    let env = common::Env::new().await;
    env.mock_json(
        "GET",
        "/api/tags/",
        200,
        common::page(vec![json!({"id": 1, "name": "a"})]),
    )
    .await;
    let out = env.call("list_tags", json!({})).await;
    assert!(!out.is_error, "{}", out.text);
    let sent = env.requests().await;
    assert_eq!(sent[0].path, "/api/tags/");
    assert_eq!(
        sent[0].headers.get("authorization").map(String::as_str),
        Some("Token admin")
    );
}
