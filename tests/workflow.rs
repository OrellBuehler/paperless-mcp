mod common;

use common::Env;
use serde_json::{json, Value};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, ResponseTemplate};

fn parse(text: &str) -> Value {
    serde_json::from_str(text).expect("json output")
}

#[tokio::test]
async fn bulk_tag_by_content_tags_matches_across_all_pages() {
    let env = Env::new().await;
    Mock::given(method("GET"))
        .and(path("/api/documents/"))
        .and(query_param("page", "1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(
                json!({"count": 2, "next": "p2", "results": [{"id": 1, "title": "a"}]}),
            ),
        )
        .mount(&env.server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/documents/"))
        .and(query_param("page", "2"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(
                json!({"count": 2, "next": null, "results": [{"id": 2, "title": "b"}]}),
            ),
        )
        .mount(&env.server)
        .await;
    env.mock_json(
        "POST",
        "/api/documents/bulk_edit/",
        200,
        json!({"result": "OK"}),
    )
    .await;
    let res = env
        .call(
            "bulk_tag_by_content",
            json!({"query": "invoice", "tag_id": 9}),
        )
        .await;
    assert!(!res.is_error, "{}", res.text);
    let sent = env.requests().await;
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[0].param("page"), Some("1"));
    assert_eq!(sent[0].param("query"), Some("invoice"));
    assert_eq!(sent[0].param("fields"), Some("id,title"));
    assert_eq!(sent[1].param("page"), Some("2"));
    assert_eq!(
        sent[2].json(),
        json!({"documents": [1, 2], "method": "add_tag", "parameters": {"tag": 9}})
    );
    assert_eq!(parse(&res.text)["tagged_count"], json!(2));
}

#[tokio::test]
async fn bulk_tag_by_content_returns_the_queued_task_from_the_bulk_edit() {
    let env = Env::new().await;
    env.mock_json(
        "GET",
        "/api/documents/",
        200,
        json!({"count": 1, "next": null, "results": [{"id": 7, "title": "Invoice"}]}),
    )
    .await;
    env.mock_json(
        "POST",
        "/api/documents/bulk_edit/",
        200,
        json!({"result": "OK", "task_id": "t-3"}),
    )
    .await;
    let res = env
        .call(
            "bulk_tag_by_content",
            json!({"query": "invoice", "tag_id": 9}),
        )
        .await;
    assert_eq!(
        parse(&res.text)["result"],
        json!({"result": "OK", "task_id": "t-3"})
    );
}

#[tokio::test]
async fn bulk_tag_by_content_dry_run_changes_nothing() {
    let env = Env::new().await;
    env.mock_json(
        "GET",
        "/api/documents/",
        200,
        json!({"count": 1, "next": null, "results": [{"id": 7, "title": "Invoice", "extra": 1}]}),
    )
    .await;
    let res = env
        .call(
            "bulk_tag_by_content",
            json!({"query": "invoice", "tag_id": 9, "dry_run": true}),
        )
        .await;
    assert_eq!(
        parse(&res.text),
        json!({
            "query": "invoice",
            "tag_id": 9,
            "matching_documents": [{"id": 7, "title": "Invoice"}],
            "count": 1,
            "note": "Dry run — no changes made. Set dry_run to false to apply.",
        })
    );
    assert_eq!(env.requests().await.len(), 1);
}

#[tokio::test]
async fn bulk_tag_by_content_reports_when_nothing_matches() {
    let env = Env::new().await;
    env.mock_json(
        "GET",
        "/api/documents/",
        200,
        json!({"count": 0, "next": null, "results": []}),
    )
    .await;
    let res = env
        .call("bulk_tag_by_content", json!({"query": "x", "tag_id": 9}))
        .await;
    assert_eq!(
        parse(&res.text),
        json!({"query": "x", "tag_id": 9, "message": "No documents matched the query"})
    );
    assert_eq!(env.requests().await.len(), 1);
}

#[tokio::test]
async fn process_inbox_proposes_classifications_without_applying_them() {
    let env = Env::new().await;
    env.mock_json(
        "GET",
        "/api/documents/",
        200,
        json!({"count": 5, "results": [
            {"id": 1, "title": "A", "correspondent": 4, "document_type": null, "tags": [1], "storage_path": 8},
            {"id": 2, "title": "B", "correspondent": null, "document_type": null, "tags": [], "storage_path": null},
        ]}),
    )
    .await;
    env.mock_json(
        "GET",
        "/api/documents/1/suggestions/",
        200,
        json!({"correspondents": [3, 4], "document_types": [2], "tags": [5], "storage_paths": [9]}),
    )
    .await;
    env.mock_text("GET", "/api/documents/2/suggestions/", 404, "gone")
        .await;
    let res = env.call("process_inbox", json!({"limit": 2})).await;
    assert!(!res.is_error, "{}", res.text);
    let sent = env.requests().await;
    assert_eq!(sent[0].raw_query, "is_in_inbox=true&page_size=2");
    assert!(sent.iter().all(|r| r.method == "GET"));
    let out = parse(&res.text);
    assert_eq!(out["total_inbox"], json!(5));
    assert_eq!(out["processed"], json!(2));
    assert_eq!(
        out["proposals"][0],
        json!({
            "id": 1,
            "title": "A",
            "current": {"correspondent": 4, "document_type": null, "tags": [1], "storage_path": 8},
            "suggested": {"correspondent": 3, "document_type": 2, "tags": [5], "storage_path": 9},
        })
    );
    assert_eq!(
        out["proposals"][1],
        json!({"id": 2, "title": "B", "error": "Error: 404 Not Found: gone"})
    );
}

#[tokio::test]
async fn process_inbox_uses_twenty_when_the_limit_is_zero() {
    let env = Env::new().await;
    env.mock_json(
        "GET",
        "/api/documents/",
        200,
        json!({"count": 0, "results": []}),
    )
    .await;
    env.call("process_inbox", json!({"limit": 0})).await;
    assert_eq!(
        env.requests().await[0].raw_query,
        "is_in_inbox=true&page_size=20"
    );
}

#[tokio::test]
async fn auto_classify_document_applies_the_first_suggestions_and_merges_tags() {
    let env = Env::new().await;
    env.mock_json(
        "GET",
        "/api/documents/7/suggestions/",
        200,
        json!({"correspondents": [3, 4], "document_types": [2], "tags": [5, 1], "storage_paths": [9]}),
    )
    .await;
    env.mock_json(
        "GET",
        "/api/documents/7/",
        200,
        json!({"id": 7, "tags": [1, 2]}),
    )
    .await;
    env.mock_json(
        "PATCH",
        "/api/documents/7/",
        200,
        json!({"id": 7, "title": "T"}),
    )
    .await;
    let res = env
        .call(
            "auto_classify_document",
            json!({"id": 7, "apply_storage_path": false}),
        )
        .await;
    assert!(!res.is_error, "{}", res.text);
    let sent = env.requests().await;
    let patch = sent.iter().find(|r| r.method == "PATCH").expect("patch");
    assert_eq!(
        patch.body,
        r#"{"correspondent":3,"document_type":2,"tags":[1,2,5]}"#
    );
    let out = parse(&res.text);
    assert_eq!(out["applied"], patch.json());
    assert_eq!(out["updated_document"], json!({"id": 7, "title": "T"}));
}

#[tokio::test]
async fn auto_classify_document_reports_when_there_is_nothing_to_apply() {
    let env = Env::new().await;
    let none = json!({"correspondents": [], "document_types": [], "tags": [], "storage_paths": []});
    env.mock_json("GET", "/api/documents/7/suggestions/", 200, none.clone())
        .await;
    env.mock_json(
        "GET",
        "/api/documents/7/",
        200,
        json!({"id": 7, "tags": []}),
    )
    .await;
    let res = env.call("auto_classify_document", json!({"id": 7})).await;
    assert_eq!(
        parse(&res.text),
        json!({"id": 7, "message": "No suggestions available", "suggestions": none})
    );
    assert!(env.requests().await.iter().all(|r| r.method == "GET"));
}

#[tokio::test]
async fn process_inbox_walks_a_string_results_value_character_by_character() {
    let env = Env::new().await;
    env.mock_json(
        "GET",
        "/api/documents/",
        200,
        json!({"count": 2, "results": "ab"}),
    )
    .await;
    env.mock_json(
        "GET",
        "/api/documents/undefined/suggestions/",
        200,
        json!({"tags": [1]}),
    )
    .await;
    let res = env.call("process_inbox", json!({})).await;
    assert!(!res.is_error, "{}", res.text);
    let out = parse(&res.text);
    assert_eq!(out["processed"], json!(2));
    assert_eq!(out["proposals"][0]["current"], json!({}));
    assert_eq!(out["proposals"][0].get("id"), None);
}

#[tokio::test]
async fn process_inbox_fails_on_a_null_result_element() {
    let env = Env::new().await;
    env.mock_json(
        "GET",
        "/api/documents/",
        200,
        json!({"count": 1, "results": [null]}),
    )
    .await;
    let res = env.call("process_inbox", json!({})).await;
    assert!(res.is_error);
    assert_eq!(
        res.text,
        "TypeError: Cannot read properties of null (reading 'id')"
    );
}

#[tokio::test]
async fn auto_classify_document_spreads_string_tags_and_rejects_other_non_arrays() {
    for (tags, expected) in [
        (json!("ab"), Ok(json!(["a", "b", 9]))),
        (json!(5), Err("TypeError: doc.tags is not iterable")),
        (json!(null), Err("TypeError: doc.tags is not iterable")),
        (json!({"a": 1}), Err("TypeError: doc.tags is not iterable")),
    ] {
        let env = Env::new().await;
        env.mock_json(
            "GET",
            "/api/documents/7/suggestions/",
            200,
            json!({"tags": [9]}),
        )
        .await;
        env.mock_json(
            "GET",
            "/api/documents/7/",
            200,
            json!({"id": 7, "tags": tags}),
        )
        .await;
        env.mock_json("PATCH", "/api/documents/7/", 200, json!({"id": 7}))
            .await;
        let res = env.call("auto_classify_document", json!({"id": 7})).await;
        match expected {
            Ok(merged) => {
                assert!(!res.is_error, "{}", res.text);
                assert_eq!(parse(&res.text)["applied"]["tags"], merged);
            }
            Err(text) => {
                assert!(res.is_error);
                assert_eq!(res.text, text);
            }
        }
    }
}
