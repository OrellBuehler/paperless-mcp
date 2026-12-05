mod common;

use common::Env;
use paperless_mcp::js;
use paperless_mcp::registry::ReadError;
use paperless_mcp::server::{build_registry, Built};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, ResponseTemplate};

const SETTINGS: [(&str, &str); 3] = [
    ("EMBEDDINGS_ENABLED", "true"),
    ("EMBEDDING_PROVIDER", "openai"),
    ("OPENAI_API_KEY", "test-key"),
];

async fn env() -> Env {
    Env::with(&SETTINGS).await
}

fn args(pairs: &[(&str, &str)]) -> Option<Map<String, Value>> {
    Some(
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), json!(v)))
            .collect(),
    )
}

fn prompt(env: &Env, name: &str, pairs: &[(&str, &str)]) -> String {
    env.registry()
        .get_prompt(name, args(pairs))
        .unwrap_or_else(|e| panic!("{}", e.message))
}

#[tokio::test]
async fn lists_all_prompts_with_their_arguments() {
    let env = env().await;
    let built = Built::new(env.ctx());
    let mut names: Vec<&str> = built.prompts.iter().map(|p| p.name.as_str()).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "cleanup_tags",
            "find_document",
            "monthly_review",
            "tax_prep",
            "triage_inbox"
        ]
    );
    let find = |name: &str| built.prompts.iter().find(|p| p.name == name).unwrap();
    let tax = find("tax_prep").arguments.clone().unwrap();
    assert_eq!(tax.len(), 1);
    assert_eq!(tax[0].name, "year");
    assert_eq!(tax[0].required, Some(true));
    let review = find("monthly_review").arguments.clone().unwrap();
    assert_eq!(review.len(), 1);
    assert_eq!(review[0].name, "month");
    assert_eq!(review[0].required, Some(false));
}

#[tokio::test]
async fn substitutes_arguments() {
    let env = env().await;
    let tax = prompt(&env, "tax_prep", &[("year", "2025")]);
    assert!(tax.contains("prepare my 2025 tax documents"));
    assert!(tax.contains("exist for 2024 but not for 2025"));
    assert!(tax.contains("created__date__lte 2025-12-31"));

    let review = prompt(&env, "monthly_review", &[("month", "2024-12")]);
    assert!(review.contains("year 2024 and month 12"));
    assert!(review.contains("added__date__gte 2024-12-01 and added__date__lt 2025-01-01"));

    let find = prompt(
        &env,
        "find_document",
        &[("description", "dentist bill from March")],
    );
    assert!(find.contains("describing: dentist bill from March"));
}

#[tokio::test]
async fn defaults_monthly_review_to_the_previous_month() {
    use chrono::{Datelike, Duration, Local};
    let env = env().await;
    let first = Local::now().date_naive().with_day(1).unwrap();
    let previous = first - Duration::days(1);
    let text = prompt(&env, "monthly_review", &[]);
    assert!(
        text.contains(&format!("for {}", previous.format("%Y-%m"))),
        "{text}"
    );
    assert!(text.contains(&format!("added__date__lt {}", first.format("%Y-%m-%d"))));
}

#[tokio::test]
async fn rejects_invalid_arguments() {
    let env = env().await;
    assert!(env
        .registry()
        .get_prompt("tax_prep", args(&[("year", "last year")]))
        .is_err());
}

#[tokio::test]
#[ignore = "needs the tool modules that are still stubs: remove when all modules are ported"]
async fn only_references_tools_that_exist() {
    let env = Env::with(&[
        ("PAPERLESS_TOKEN", "admin-token"),
        ("EMBEDDINGS_ENABLED", "true"),
        ("EMBEDDING_PROVIDER", "openai"),
        ("OPENAI_API_KEY", "test-key"),
    ])
    .await;
    let registry = env.registry();
    let tool_names: HashSet<&str> = registry.names().into_iter().collect();
    for p in registry.prompts() {
        let given = match p.name {
            "tax_prep" => args(&[("year", "2025")]),
            "find_document" => args(&[("description", "x")]),
            _ => None,
        };
        let text = registry.get_prompt(p.name, given).unwrap();
        let refs: Vec<&str> = text
            .split('`')
            .skip(1)
            .step_by(2)
            .filter(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
            .collect();
        let tools: Vec<&&str> = refs.iter().filter(|r| r.contains('_')).collect();
        assert!(!tools.is_empty(), "{}", p.name);
        for t in tools {
            assert!(tool_names.contains(*t), "{} -> {t}", p.name);
        }
    }
}

#[tokio::test]
async fn lists_the_static_resources_and_the_document_template() {
    let env = env().await;
    let registry = env.registry();
    let mut statics: Vec<String> = registry
        .resources()
        .iter()
        .filter(|r| !r.template)
        .map(|r| r.uri.clone())
        .collect();
    statics.sort();
    assert_eq!(
        statics,
        [
            "paperless://correspondents",
            "paperless://custom-fields",
            "paperless://document-types",
            "paperless://saved-views",
            "paperless://storage-paths",
            "paperless://tags",
        ]
    );
    let templates: Vec<&str> = registry
        .resources()
        .iter()
        .filter(|r| r.template)
        .map(|r| r.uri.as_str())
        .collect();
    assert_eq!(templates, ["paperless://documents/{id}"]);
    assert!(env.requests().await.is_empty());
}

async fn read(env: &Env, uri: &str) -> (String, Value, &'static str) {
    match env.registry().read_resource(uri).await {
        Ok(r) => r,
        Err(ReadError::NotFound(m)) | Err(ReadError::Failed(m)) => panic!("{m}"),
    }
}

#[tokio::test]
async fn reads_tags_across_all_pages_as_compact_json() {
    let env = env().await;
    Mock::given(method("GET"))
        .and(path("/api/tags/"))
        .and(query_param("page", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "count": 2,
            "next": format!("{}/api/tags/?page=2", env.server.uri()),
            "previous": null,
            "results": [{
                "id": 1,
                "name": "Inbox",
                "slug": "inbox",
                "color": "#fff",
                "match": "",
                "is_inbox_tag": true,
                "parent": null,
                "document_count": 3
            }]
        })))
        .mount(&env.server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/tags/"))
        .and(query_param("page", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(common::page(vec![
            json!({"id": 2, "name": "Tax", "color": "#000", "is_inbox_tag": false, "document_count": 0}),
        ])))
        .mount(&env.server)
        .await;
    let (href, data, mime) = read(&env, "paperless://tags").await;
    let sent = env.requests().await;
    let queries: Vec<&str> = sent.iter().map(|r| r.raw_query.as_str()).collect();
    assert_eq!(queries, ["page=1&page_size=100", "page=2&page_size=100"]);
    assert!(sent.iter().all(|r| r.path == "/api/tags/"));
    assert_eq!(href, "paperless://tags");
    assert_eq!(mime, "application/json");
    let text = js::stringify(&data);
    assert!(!text.contains('\n') && !text.contains(": "));
    assert_eq!(
        serde_json::from_str::<Value>(&text).unwrap(),
        json!([
            {"id": 1, "name": "Inbox", "color": "#fff", "is_inbox_tag": true, "parent": null, "document_count": 3},
            {"id": 2, "name": "Tax", "color": "#000", "is_inbox_tag": false, "document_count": 0}
        ])
    );
}

async fn reads_list_resource(uri: &str, api_path: &str) {
    let env = env().await;
    env.mock_json(
        "GET",
        api_path,
        200,
        common::page(vec![
            json!({"id": 7, "name": "X", "owner": 1, "user_can_change": true}),
        ]),
    )
    .await;
    let (_, data, _) = read(&env, uri).await;
    let sent = env.requests().await;
    assert_eq!(sent[0].path, api_path);
    assert_eq!(sent[0].raw_query, "page=1&page_size=100");
    assert_eq!(
        serde_json::from_str::<Value>(&js::stringify(&data)).unwrap(),
        json!([{"id": 7, "name": "X"}])
    );
}

#[tokio::test]
async fn reads_paperless_correspondents_from_api_correspondents() {
    reads_list_resource("paperless://correspondents", "/api/correspondents/").await;
}

#[tokio::test]
async fn reads_paperless_document_types_from_api_document_types() {
    reads_list_resource("paperless://document-types", "/api/document_types/").await;
}

#[tokio::test]
async fn reads_paperless_storage_paths_from_api_storage_paths() {
    reads_list_resource("paperless://storage-paths", "/api/storage_paths/").await;
}

#[tokio::test]
async fn reads_paperless_custom_fields_from_api_custom_fields() {
    reads_list_resource("paperless://custom-fields", "/api/custom_fields/").await;
}

#[tokio::test]
async fn reads_paperless_saved_views_from_api_saved_views() {
    reads_list_resource("paperless://saved-views", "/api/saved_views/").await;
}

#[tokio::test]
async fn reads_a_document_with_its_content_via_the_template() {
    let env = env().await;
    let doc = json!({"id": 42, "title": "Invoice", "correspondent": 3, "tags": [1], "content": "OCR text"});
    env.mock_json("GET", "/api/documents/42/", 200, doc.clone())
        .await;
    let (href, data, _) = read(&env, "paperless://documents/42").await;
    let sent = env.requests().await;
    assert_eq!(sent[0].path, "/api/documents/42/");
    assert_eq!(href, "paperless://documents/42");
    assert_eq!(
        serde_json::from_str::<Value>(&js::stringify(&data)).unwrap(),
        doc
    );
}

#[tokio::test]
async fn truncates_long_document_content() {
    let env = env().await;
    let content = "a".repeat(20005);
    env.mock_json(
        "GET",
        "/api/documents/5/",
        200,
        json!({"id": 5, "title": "Big", "content": content}),
    )
    .await;
    let (_, data, _) = read(&env, "paperless://documents/5").await;
    let doc: Value = serde_json::from_str(&js::stringify(&data)).unwrap();
    assert_eq!(
        doc,
        json!({
            "id": 5,
            "title": "Big",
            "content": "a".repeat(20000),
            "content_length": 20005,
            "content_truncated": true
        })
    );
}

#[tokio::test]
async fn rejects_non_numeric_document_ids() {
    let env = env().await;
    let result = env
        .registry()
        .read_resource("paperless://documents/..%2Fusers")
        .await;
    assert!(result.is_err());
    assert!(env.requests().await.is_empty());
}

#[tokio::test]
async fn uses_the_client_passed_to_the_server_not_the_admin_client() {
    let env = env().await;
    env.mock_json("GET", "/api/tags/", 200, common::page(vec![]))
        .await;
    env.mock_json("GET", "/api/documents/1/", 200, json!({"id": 1}))
        .await;
    let registry = build_registry(env.ctx_for("user-token"));
    registry
        .read_resource("paperless://tags")
        .await
        .ok()
        .unwrap();
    registry
        .read_resource("paperless://documents/1")
        .await
        .ok()
        .unwrap();
    let sent = env.requests().await;
    assert_eq!(sent.len(), 2);
    for r in sent {
        assert_eq!(
            r.headers.get("authorization").map(String::as_str),
            Some("Token user-token")
        );
    }
}
