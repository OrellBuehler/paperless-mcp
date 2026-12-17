mod common;

use base64::{engine::general_purpose::STANDARD, Engine};
use common::{mock_bytes, page, parse, Env};
use paperless_mcp::registry::Item;
use serde_json::json;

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

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend_from_slice(&13u32.to_be_bytes());
    bytes.extend_from_slice(b"IHDR");
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
    bytes
}

fn b64(data: &[u8]) -> String {
    STANDARD.encode(data)
}

#[tokio::test]
async fn registers_all_ocr_template_and_zone_ocr_tools() {
    let env = Env::new().await;
    let names = env.registry().names();
    for name in [
        "list_ocr_templates",
        "get_ocr_template",
        "create_ocr_template",
        "update_ocr_template",
        "get_ocr_page_image",
        "test_ocr_zone",
        "run_zone_ocr",
        "run_zone_ocr_documents",
    ] {
        assert!(names.contains(&name), "{name} not registered");
    }
}

#[tokio::test]
async fn list_ocr_templates_forwards_the_paging_parameters() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/ocr_templates/", 200, page(vec![]))
        .await;
    env.call("list_ocr_templates", json!({"page": 2, "page_size": 5}))
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].path, "/api/ocr_templates/");
    assert_eq!(sent[0].raw_query, "page=2&page_size=5");
}

#[tokio::test]
async fn get_ocr_template_gets_the_id_endpoint() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/ocr_templates/4/", 200, json!({"id": 4}))
        .await;
    let res = env.call("get_ocr_template", json!({"id": 4})).await;
    assert_eq!(parse(&res.text), json!({"id": 4}));
    assert_eq!(env.requests().await[0].path, "/api/ocr_templates/4/");
}

#[tokio::test]
async fn create_ocr_template_posts_the_template_with_its_zones_and_drops_read_only_zone_keys() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/ocr_templates/", 201, json!({"id": 1}))
        .await;
    env.call(
        "create_ocr_template",
        json!({
            "name": "Utility bill",
            "source_width": 1240,
            "source_height": 1754,
            "match": "Utility Co",
            "matching_algorithm": 3,
            "is_insensitive": true,
            "sample_document": 9,
            "enabled": true,
            "combine_formats": {"12": "{Start} - {End}"},
            "zones": [
                {"id": 3, "name": "Start", "target": "custom_field", "custom_field": 12, "page": 1, "x": 10, "y": 20, "width": 300, "height": 40, "ocr_language": "deu+eng", "transform": "date", "date_format": "%d.%m.%Y", "order": 0, "zone_source_width": 1240, "zone_source_height": 1754, "validation_regex": "\\d+"},
                {"name": "Title", "target": "title", "x": 0, "y": 0, "width": 50, "height": 50}
            ],
            "owner": null,
            "set_permissions": {"view": {"users": [2]}, "change": {"groups": [1]}},
        }),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].path, "/api/ocr_templates/");
    assert_eq!(
        sent[0].json(),
        json!({
            "name": "Utility bill",
            "source_width": 1240,
            "source_height": 1754,
            "match": "Utility Co",
            "matching_algorithm": 3,
            "is_insensitive": true,
            "sample_document": 9,
            "enabled": true,
            "combine_formats": {"12": "{Start} - {End}"},
            "zones": [
                {"name": "Start", "target": "custom_field", "custom_field": 12, "page": 1, "x": 10, "y": 20, "width": 300, "height": 40, "ocr_language": "deu+eng", "transform": "date", "date_format": "%d.%m.%Y", "order": 0, "zone_source_width": 1240, "zone_source_height": 1754, "validation_regex": "\\d+"},
                {"name": "Title", "target": "title", "x": 0, "y": 0, "width": 50, "height": 50}
            ],
            "owner": null,
            "set_permissions": {"view": {"users": [2]}, "change": {"groups": [1]}},
        })
    );
}

#[tokio::test]
async fn create_ocr_template_requires_a_name_and_the_source_size() {
    let env = Env::new().await;
    let res = env.call("create_ocr_template", json!({"name": "x"})).await;
    assert!(res.is_error);
    assert!(res.text.contains("source_width"), "{}", res.text);
    assert!(env.requests().await.is_empty());
}

#[tokio::test]
async fn create_ocr_template_rejects_an_unknown_zone_transform() {
    let env = Env::new().await;
    let res = env
        .call(
            "create_ocr_template",
            json!({
                "name": "x", "source_width": 1, "source_height": 1,
                "zones": [{"name": "z", "x": 0, "y": 0, "width": 1, "height": 1, "transform": "shout"}]
            }),
        )
        .await;
    assert!(res.is_error);
    assert!(res.text.contains("transform"), "{}", res.text);
}

#[tokio::test]
async fn update_ocr_template_patches_the_id_endpoint_without_the_id_in_the_body() {
    let env = Env::new().await;
    env.mock_json("PATCH", "/api/ocr_templates/4/", 200, json!({"id": 4}))
        .await;
    env.call(
        "update_ocr_template",
        json!({"id": 4, "enabled": false, "zones": []}),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "PATCH");
    assert_eq!(sent[0].path, "/api/ocr_templates/4/");
    assert_eq!(sent[0].json(), json!({"enabled": false, "zones": []}));
}

#[tokio::test]
async fn get_ocr_page_image_returns_the_rendered_page_with_its_pixel_size() {
    let env = Env::new().await;
    let page = png(1240, 1754);
    mock_bytes(
        &env,
        "/api/ocr_templates/document-page-image/7/2/",
        Some("image/png"),
        page.clone(),
    )
    .await;
    let res = env
        .call("get_ocr_page_image", json!({"id": 7, "page": 2}))
        .await;
    assert!(!res.is_error, "{}", res.text);
    assert_eq!(
        res.items,
        vec![
            Item::Text(
                r#"{"page":2,"content_type":"image/png","width":1240,"height":1754}"#.into()
            ),
            Item::Image {
                data: b64(&page),
                mime: "image/png".into()
            }
        ]
    );
}

#[tokio::test]
async fn get_ocr_page_image_reads_the_pixel_size_of_a_jpeg() {
    let env = Env::new().await;
    let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0];
    jpeg.extend_from_slice(&[0xff, 0xc4, 0, 3, 0]);
    jpeg.extend_from_slice(&[0xff, 0xc0, 0, 11, 8, 0x06, 0xda, 0x04, 0xd8, 1, 1, 0x11, 0]);
    mock_bytes(
        &env,
        "/api/ocr_templates/document-page-image/7/1/",
        Some("image/jpeg"),
        jpeg.clone(),
    )
    .await;
    let res = env
        .call("get_ocr_page_image", json!({"id": 7, "page": 1}))
        .await;
    assert_eq!(
        res.items,
        vec![
            Item::Text(
                r#"{"page":1,"content_type":"image/jpeg","width":1240,"height":1754}"#.into()
            ),
            Item::Image {
                data: b64(&jpeg),
                mime: "image/jpeg".into()
            }
        ]
    );
}

#[tokio::test]
async fn get_ocr_page_image_leaves_out_the_size_it_cannot_read() {
    let env = Env::new().await;
    let jpeg = vec![0xff, 0xd8, 0xff, 0xe0, 0, 16, b'J', b'F', b'I', b'F', 0];
    mock_bytes(
        &env,
        "/api/ocr_templates/document-page-image/7/1/",
        Some("image/jpeg"),
        jpeg.clone(),
    )
    .await;
    let res = env
        .call("get_ocr_page_image", json!({"id": 7, "page": 1}))
        .await;
    assert_eq!(
        res.items,
        vec![
            Item::Text(r#"{"page":1,"content_type":"image/jpeg"}"#.into()),
            Item::Image {
                data: b64(&jpeg),
                mime: "image/jpeg".into()
            }
        ]
    );
}

#[tokio::test]
async fn get_ocr_page_image_reports_the_server_error() {
    let env = Env::new().await;
    env.mock_text(
        "GET",
        "/api/ocr_templates/document-page-image/7/9/",
        404,
        r#"{"detail":"Page 9 out of range (document has 2 pages)"}"#,
    )
    .await;
    let res = env
        .call("get_ocr_page_image", json!({"id": 7, "page": 9}))
        .await;
    assert!(res.is_error);
    assert!(res.text.contains("404"), "{}", res.text);
    assert!(res.text.contains("out of range"), "{}", res.text);
}

#[tokio::test]
async fn get_ocr_page_image_refuses_a_response_that_is_not_an_image() {
    let env = Env::new().await;
    mock_bytes(
        &env,
        "/api/ocr_templates/document-page-image/7/1/",
        Some("text/html; charset=utf-8"),
        b"<!doctype html>".to_vec(),
    )
    .await;
    let res = env
        .call("get_ocr_page_image", json!({"id": 7, "page": 1}))
        .await;
    assert!(res.is_error);
    assert!(res.text.contains("text/html"), "{}", res.text);
    assert!(res.text.contains("3.6+"), "{}", res.text);
}

#[tokio::test]
async fn get_ocr_page_image_rejects_page_zero() {
    let env = Env::new().await;
    let res = env
        .call("get_ocr_page_image", json!({"id": 7, "page": 0}))
        .await;
    assert!(res.is_error);
    assert!(env.requests().await.is_empty());
}

#[tokio::test]
async fn test_ocr_zone_posts_the_document_and_zone_and_returns_the_preview() {
    let env = Env::new().await;
    let preview = json!({"raw_text": " 12.03.2025\n", "value": "2025-03-12", "regex": "", "regex_match": null});
    env.mock_json(
        "POST",
        "/api/ocr_templates/test-zone/",
        200,
        preview.clone(),
    )
    .await;
    let res = env
        .call(
            "test_ocr_zone",
            json!({
                "document": 7,
                "zone": {"x": 10, "y": 20, "width": 300, "height": 40, "page": -1, "transform": "date", "date_format": "%d.%m.%Y", "zone_source_width": 1240, "zone_source_height": 1754, "name": "ignored"}
            }),
        )
        .await;
    assert_eq!(parse(&res.text), preview);
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].path, "/api/ocr_templates/test-zone/");
    assert_eq!(
        sent[0].json(),
        json!({
            "document": 7,
            "zone": {"x": 10, "y": 20, "width": 300, "height": 40, "page": -1, "transform": "date", "date_format": "%d.%m.%Y", "zone_source_width": 1240, "zone_source_height": 1754}
        })
    );
}

#[tokio::test]
async fn run_zone_ocr_posts_the_template_and_passes_the_version_as_a_query_parameter() {
    let env = Env::new().await;
    env.mock_json(
        "POST",
        "/api/documents/7/run-zone-ocr/",
        200,
        json!({"result": "OK", "task_id": "abc"}),
    )
    .await;
    let res = env
        .call(
            "run_zone_ocr",
            json!({"id": 7, "template": 3, "version": 12}),
        )
        .await;
    assert_eq!(parse(&res.text), json!({"result": "OK", "task_id": "abc"}));
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].path, "/api/documents/7/run-zone-ocr/");
    assert_eq!(sent[0].raw_query, "version=12");
    assert_eq!(sent[0].json(), json!({"template": 3}));
}

#[tokio::test]
async fn run_zone_ocr_without_a_template_sends_an_empty_body_and_reports_a_skipped_run() {
    let env = Env::new().await;
    let skipped = json!({"result": "skipped", "reason": "no_template"});
    env.mock_json(
        "POST",
        "/api/documents/7/run-zone-ocr/",
        200,
        skipped.clone(),
    )
    .await;
    let res = env.call("run_zone_ocr", json!({"id": 7})).await;
    assert_eq!(parse(&res.text), skipped);
    let sent = env.requests().await;
    assert_eq!(sent[0].raw_query, "");
    assert_eq!(sent[0].json(), json!({}));
}

#[tokio::test]
async fn run_zone_ocr_returns_the_server_error_when_the_document_file_is_missing() {
    let env = Env::new().await;
    env.mock_text(
        "POST",
        "/api/documents/7/run-zone-ocr/",
        404,
        r#"{"error":"Document file not found"}"#,
    )
    .await;
    let res = env.call("run_zone_ocr", json!({"id": 7})).await;
    assert!(res.is_error);
    assert!(res.text.contains("Document file not found"), "{}", res.text);
}

#[tokio::test]
async fn run_zone_ocr_documents_posts_the_selection_and_template() {
    let env = Env::new().await;
    env.mock_json(
        "POST",
        "/api/documents/run_zone_ocr/",
        200,
        json!({"result": "OK", "task_id": "abc"}),
    )
    .await;
    env.call(
        "run_zone_ocr_documents",
        json!({"documents": [1, 2], "template": 3}),
    )
    .await;
    env.call(
        "run_zone_ocr_documents",
        json!({"all": true, "filters": {"tags__id__all": [3]}, "excluded_documents": [5]}),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].path, "/api/documents/run_zone_ocr/");
    assert_eq!(sent[0].json(), json!({"documents": [1, 2], "template": 3}));
    assert_eq!(
        sent[1].json(),
        json!({"all": true, "filters": {"tags__id__all": [3]}, "excluded_documents": [5]})
    );
}
