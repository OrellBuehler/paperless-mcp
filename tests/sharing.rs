mod common;

use common::{page, Env};
use serde_json::{json, Value};

fn parse(text: &str) -> Value {
    serde_json::from_str(text).expect("json output")
}

#[tokio::test]
async fn registers_every_sharing_tool() {
    let env = Env::new().await;
    let names = env.registry().names();
    for name in [
        "list_share_links",
        "get_share_link",
        "get_document_share_links",
        "create_share_link",
        "list_share_link_bundles",
        "get_share_link_bundle",
        "create_share_link_bundle",
        "rebuild_share_link_bundle",
        "email_document",
        "email_documents",
    ] {
        assert!(names.contains(&name), "missing tool: {name}");
    }
}

#[tokio::test]
async fn create_share_link_posts_the_document_and_file_version() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/share_links/", 201, json!({"id": 1}))
        .await;
    env.call(
        "create_share_link",
        json!({"document": 12, "file_version": "original"}),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].path, "/api/share_links/");
    assert_eq!(
        sent[0].json(),
        json!({"document": 12, "file_version": "original"})
    );
}

#[tokio::test]
async fn create_share_link_sends_a_null_expiration() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/share_links/", 201, json!({"id": 1}))
        .await;
    env.call(
        "create_share_link",
        json!({"document": 12, "expiration": null}),
    )
    .await;
    assert_eq!(
        env.requests().await[0].json(),
        json!({"document": 12, "expiration": null})
    );
}

#[tokio::test]
async fn create_share_link_rejects_an_unknown_file_version() {
    let env = Env::new().await;
    let res = env
        .call(
            "create_share_link",
            json!({"document": 12, "file_version": "zip"}),
        )
        .await;
    assert!(res.is_error);
    assert!(env.requests().await.is_empty());
}

#[tokio::test]
async fn list_and_get_tools_build_the_expected_requests() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/share_links/", 200, page(vec![]))
        .await;
    env.mock_json("GET", "/api/share_links/4/", 200, json!({"id": 4}))
        .await;
    env.mock_json("GET", "/api/documents/12/share_links/", 200, json!([]))
        .await;
    env.mock_json("GET", "/api/share_link_bundles/", 200, page(vec![]))
        .await;
    env.mock_json("GET", "/api/share_link_bundles/2/", 200, json!({"id": 2}))
        .await;
    env.call("list_share_links", json!({"page": 2, "page_size": 5}))
        .await;
    env.call("get_share_link", json!({"id": 4})).await;
    env.call("get_document_share_links", json!({"id": 12}))
        .await;
    env.call("list_share_link_bundles", json!({})).await;
    env.call("get_share_link_bundle", json!({"id": 2})).await;
    let sent = env.requests().await;
    assert_eq!(sent[0].path, "/api/share_links/");
    assert_eq!(sent[0].raw_query, "page=2&page_size=5");
    assert_eq!(sent[1].path, "/api/share_links/4/");
    assert_eq!(sent[2].path, "/api/documents/12/share_links/");
    assert_eq!(sent[3].path, "/api/share_link_bundles/");
    assert_eq!(sent[3].raw_query, "");
    assert_eq!(sent[4].path, "/api/share_link_bundles/2/");
}

#[tokio::test]
async fn create_share_link_bundle_posts_documents_and_expiration() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/share_link_bundles/", 201, json!({"id": 2}))
        .await;
    env.call(
        "create_share_link_bundle",
        json!({"document_ids": [1, 2], "expiration_days": 7}),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(
        sent[0].json(),
        json!({"document_ids": [1, 2], "expiration_days": 7})
    );
}

#[tokio::test]
async fn rebuild_share_link_bundle_posts_to_the_rebuild_action_without_a_body() {
    let env = Env::new().await;
    env.mock_json(
        "POST",
        "/api/share_link_bundles/2/rebuild/",
        200,
        json!({"id": 2}),
    )
    .await;
    let res = env
        .call("rebuild_share_link_bundle", json!({"id": 2}))
        .await;
    assert_eq!(parse(&res.text), json!({"id": 2}));
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].path, "/api/share_link_bundles/2/rebuild/");
    assert_eq!(sent[0].body, "");
}

#[tokio::test]
async fn email_document_posts_to_the_per_document_action_without_the_id_in_the_body() {
    let env = Env::new().await;
    env.mock_json(
        "POST",
        "/api/documents/42/email/",
        200,
        json!({"message": "ok"}),
    )
    .await;
    env.call(
        "email_document",
        json!({
            "id": 42,
            "addresses": "a@example.com",
            "subject": "Hi",
            "message": "See attached",
        }),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].path, "/api/documents/42/email/");
    assert_eq!(
        sent[0].json(),
        json!({"addresses": "a@example.com", "subject": "Hi", "message": "See attached"})
    );
}

#[tokio::test]
async fn email_documents_posts_the_document_list() {
    let env = Env::new().await;
    env.mock_json(
        "POST",
        "/api/documents/email/",
        200,
        json!({"message": "ok"}),
    )
    .await;
    env.call(
        "email_documents",
        json!({
            "documents": [1, 2],
            "addresses": "a@example.com",
            "subject": "Hi",
            "message": "Files",
            "use_archive_version": true,
        }),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].path, "/api/documents/email/");
    assert_eq!(
        sent[0].json(),
        json!({
            "documents": [1, 2],
            "addresses": "a@example.com",
            "subject": "Hi",
            "message": "Files",
            "use_archive_version": true,
        })
    );
}

#[tokio::test]
async fn sharing_tools_report_upstream_errors() {
    let env = Env::new().await;
    env.mock_text("POST", "/api/documents/42/email/", 500, "boom")
        .await;
    let res = env
        .call(
            "email_document",
            json!({"id": 42, "addresses": "a@b.c", "subject": "s", "message": "m"}),
        )
        .await;
    assert!(res.is_error);
    assert_eq!(res.text, "Error: 500 Internal Server Error: boom");
}
