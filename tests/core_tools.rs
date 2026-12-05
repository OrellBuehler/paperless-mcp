mod common;

use common::{page, Env};
use serde_json::{json, Value};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, ResponseTemplate};

fn parse(text: &str) -> Value {
    serde_json::from_str(text).expect("json output")
}

fn empty_page() -> Value {
    json!({"count": 0, "next": null, "previous": null, "results": []})
}

#[tokio::test]
async fn registers_the_new_read_and_safe_write_crud_tools() {
    let env = Env::new().await;
    let names = env.registry().names();
    for name in [
        "update_correspondent",
        "update_document_type",
        "update_tag",
        "get_storage_path",
        "create_storage_path",
        "update_storage_path",
        "get_custom_field",
        "create_custom_field",
        "update_custom_field",
    ] {
        assert!(names.contains(&name), "{name} not registered");
    }
}

#[tokio::test]
async fn update_document_omits_ocr_content_from_the_response() {
    let env = Env::new().await;
    env.mock_json(
        "PATCH",
        "/api/documents/5/",
        200,
        json!({"id": 5, "title": "New", "content": "long ocr text"}),
    )
    .await;
    let res = env
        .call("update_document", json!({"id": 5, "title": "New"}))
        .await;
    assert!(!res.is_error, "{}", res.text);
    assert_eq!(parse(&res.text), json!({"id": 5, "title": "New"}));
}

#[tokio::test]
async fn update_correspondent_patches_the_id_endpoint_without_the_id_in_the_body() {
    let env = Env::new().await;
    env.mock_json("PATCH", "/api/correspondents/2/", 200, json!({"id": 2}))
        .await;
    env.call("update_correspondent", json!({"id": 2, "name": "ACME"}))
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "PATCH");
    assert_eq!(sent[0].path, "/api/correspondents/2/");
    assert_eq!(sent[0].json(), json!({"name": "ACME"}));
}

#[tokio::test]
async fn update_document_type_patches_the_id_endpoint() {
    let env = Env::new().await;
    env.mock_json("PATCH", "/api/document_types/3/", 200, json!({"id": 3}))
        .await;
    env.call("update_document_type", json!({"id": 3, "name": "Invoice"}))
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "PATCH");
    assert_eq!(sent[0].path, "/api/document_types/3/");
    assert_eq!(sent[0].json(), json!({"name": "Invoice"}));
}

#[tokio::test]
async fn update_tag_patches_the_id_endpoint() {
    let env = Env::new().await;
    env.mock_json(
        "PATCH",
        "/api/tags/5/",
        200,
        json!({"id": 5, "name": "Renamed"}),
    )
    .await;
    let res = env
        .call(
            "update_tag",
            json!({"id": 5, "name": "Renamed", "color": "#ff0000"}),
        )
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "PATCH");
    assert_eq!(sent[0].path, "/api/tags/5/");
    assert_eq!(
        sent[0].json(),
        json!({"name": "Renamed", "color": "#ff0000"})
    );
    assert!(!res.is_error);
}

#[tokio::test]
async fn get_storage_path_gets_the_id_endpoint() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/storage_paths/7/", 200, json!({"id": 7}))
        .await;
    env.call("get_storage_path", json!({"id": 7})).await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "GET");
    assert_eq!(sent[0].path, "/api/storage_paths/7/");
}

#[tokio::test]
async fn create_storage_path_posts_the_body() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/storage_paths/", 201, json!({"id": 9}))
        .await;
    env.call(
        "create_storage_path",
        json!({"name": "Invoices", "path": "{correspondent}/{created_year}"}),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].path, "/api/storage_paths/");
    assert_eq!(
        sent[0].json(),
        json!({"name": "Invoices", "path": "{correspondent}/{created_year}"})
    );
}

#[tokio::test]
async fn update_storage_path_patches_the_id_endpoint() {
    let env = Env::new().await;
    env.mock_json("PATCH", "/api/storage_paths/9/", 200, json!({"id": 9}))
        .await;
    env.call("update_storage_path", json!({"id": 9, "name": "Renamed"}))
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "PATCH");
    assert_eq!(sent[0].path, "/api/storage_paths/9/");
    assert_eq!(sent[0].json(), json!({"name": "Renamed"}));
}

#[tokio::test]
async fn delete_storage_path_deletes_the_id_endpoint() {
    let env = Env::new().await;
    env.mock_text("DELETE", "/api/storage_paths/27/", 204, "")
        .await;
    let res = env.call("delete_storage_path", json!({"id": 27})).await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "DELETE");
    assert_eq!(sent[0].path, "/api/storage_paths/27/");
    assert!(!res.is_error, "{}", res.text);
}

#[tokio::test]
async fn get_custom_field_gets_the_id_endpoint() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/custom_fields/4/", 200, json!({"id": 4}))
        .await;
    env.call("get_custom_field", json!({"id": 4})).await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "GET");
    assert_eq!(sent[0].path, "/api/custom_fields/4/");
}

#[tokio::test]
async fn create_custom_field_posts_name_and_data_type() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/custom_fields/", 201, json!({"id": 1}))
        .await;
    env.call(
        "create_custom_field",
        json!({"name": "Amount", "data_type": "monetary"}),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].path, "/api/custom_fields/");
    assert_eq!(
        sent[0].json(),
        json!({"name": "Amount", "data_type": "monetary"})
    );
}

#[tokio::test]
async fn update_custom_field_patches_the_id_endpoint() {
    let env = Env::new().await;
    env.mock_json("PATCH", "/api/custom_fields/4/", 200, json!({"id": 4}))
        .await;
    env.call("update_custom_field", json!({"id": 4, "name": "Total"}))
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "PATCH");
    assert_eq!(sent[0].path, "/api/custom_fields/4/");
    assert_eq!(sent[0].json(), json!({"name": "Total"}));
}

#[tokio::test]
async fn registers_the_saved_view_write_tools() {
    let env = Env::new().await;
    let names = env.registry().names();
    assert!(names.contains(&"create_saved_view"));
    assert!(names.contains(&"update_saved_view"));
}

#[tokio::test]
async fn create_saved_view_posts_the_body() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/saved_views/", 201, json!({"id": 11}))
        .await;
    env.call(
        "create_saved_view",
        json!({
            "name": "Inbox",
            "filter_rules": [{"rule_type": 6, "value": "3"}],
            "show_on_dashboard": true,
            "show_in_sidebar": true,
        }),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].path, "/api/saved_views/");
    assert_eq!(
        sent[0].json(),
        json!({
            "name": "Inbox",
            "filter_rules": [{"rule_type": 6, "value": "3"}],
            "show_on_dashboard": true,
            "show_in_sidebar": true,
        })
    );
}

#[tokio::test]
async fn update_saved_view_patches_the_id_endpoint_without_the_id_in_the_body() {
    let env = Env::new().await;
    env.mock_json("PATCH", "/api/saved_views/11/", 200, json!({"id": 11}))
        .await;
    env.call("update_saved_view", json!({"id": 11, "name": "Renamed"}))
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "PATCH");
    assert_eq!(sent[0].path, "/api/saved_views/11/");
    assert_eq!(sent[0].json(), json!({"name": "Renamed"}));
}

#[tokio::test]
async fn returns_an_mcp_error_result_when_the_api_call_fails() {
    let env = Env::new().await;
    env.mock_text("PATCH", "/api/tags/1/", 400, "validation failed")
        .await;
    let res = env.call("update_tag", json!({"id": 1, "name": "x"})).await;
    assert!(res.is_error);
}

#[tokio::test]
async fn list_documents_strips_ocr_content_from_results() {
    let env = Env::new().await;
    env.mock_json(
        "GET",
        "/api/documents/",
        200,
        page(vec![
            json!({"id": 1, "title": "Invoice", "content": "SECRET OCR TEXT"}),
        ]),
    )
    .await;
    let res = env.call("list_documents", json!({})).await;
    assert!(!res.text.contains("SECRET OCR TEXT"));
    assert_eq!(
        parse(&res.text)["results"][0],
        json!({"id": 1, "title": "Invoice"})
    );
}

#[tokio::test]
async fn search_documents_strips_ocr_content_from_results() {
    let env = Env::new().await;
    env.mock_json(
        "GET",
        "/api/search/",
        200,
        json!({"count": 1, "results": [{"id": 2, "title": "X", "content": "HIDDEN"}]}),
    )
    .await;
    let res = env.call("search_documents", json!({"query": "x"})).await;
    assert!(!res.is_error, "{}", res.text);
    assert!(!res.text.contains("HIDDEN"));
}

#[tokio::test]
async fn get_documents_returns_full_content_for_the_requested_ids() {
    let env = Env::new().await;
    env.mock_json(
        "GET",
        "/api/documents/1/",
        200,
        json!({"id": 1, "title": "A", "content": "full text one"}),
    )
    .await;
    env.mock_json(
        "GET",
        "/api/documents/2/",
        200,
        json!({"id": 2, "title": "B", "content": "full text two"}),
    )
    .await;
    let res = env.call("get_documents", json!({"ids": [1, 2]})).await;
    let payload = parse(&res.text);
    assert_eq!(payload.as_array().unwrap().len(), 2);
    assert_eq!(payload[0]["content"], "full text one");
    assert_eq!(payload[1]["content"], "full text two");
}

#[tokio::test]
async fn get_documents_truncates_content_when_max_content_length_is_set() {
    let env = Env::new().await;
    env.mock_json(
        "GET",
        "/api/documents/1/",
        200,
        json!({"id": 1, "title": "A", "content": "abcdefghij"}),
    )
    .await;
    let res = env
        .call(
            "get_documents",
            json!({"ids": [1], "max_content_length": 4}),
        )
        .await;
    let payload = parse(&res.text);
    assert_eq!(payload[0]["content"], "abcd");
    assert_eq!(payload[0]["content_truncated"], true);
    assert_eq!(payload[0]["content_length"], 10);
}

#[tokio::test]
async fn update_tag_forwards_owner_and_set_permissions_in_the_patch_body() {
    let env = Env::new().await;
    env.mock_json("PATCH", "/api/tags/5/", 200, json!({"id": 5}))
        .await;
    env.call(
        "update_tag",
        json!({
            "id": 5,
            "owner": 2,
            "set_permissions": {"view": {"groups": [1]}, "change": {"groups": [1]}},
        }),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "PATCH");
    assert_eq!(sent[0].path, "/api/tags/5/");
    assert_eq!(
        sent[0].json(),
        json!({
            "owner": 2,
            "set_permissions": {"view": {"groups": [1]}, "change": {"groups": [1]}},
        })
    );
}

#[tokio::test]
async fn update_storage_path_forwards_set_permissions() {
    let env = Env::new().await;
    env.mock_json("PATCH", "/api/storage_paths/9/", 200, json!({"id": 9}))
        .await;
    env.call(
        "update_storage_path",
        json!({
            "id": 9,
            "set_permissions": {"view": {"groups": [1]}, "change": {"groups": [1]}},
        }),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "PATCH");
    assert_eq!(sent[0].path, "/api/storage_paths/9/");
    assert_eq!(
        sent[0].json(),
        json!({"set_permissions": {"view": {"groups": [1]}, "change": {"groups": [1]}}})
    );
}

#[tokio::test]
async fn registers_bulk_set_object_permissions() {
    let env = Env::new().await;
    assert!(env
        .registry()
        .names()
        .contains(&"bulk_set_object_permissions"));
}

#[tokio::test]
async fn bulk_set_object_permissions_posts_a_set_permissions_operation() {
    let env = Env::new().await;
    env.mock_json(
        "POST",
        "/api/bulk_edit_objects/",
        200,
        json!({"result": "OK"}),
    )
    .await;
    env.call(
        "bulk_set_object_permissions",
        json!({
            "object_type": "tags",
            "objects": [9, 6],
            "permissions": {"view": {"groups": [1]}, "change": {"groups": [1]}},
            "merge": true,
        }),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].path, "/api/bulk_edit_objects/");
    assert_eq!(
        sent[0].json(),
        json!({
            "objects": [9, 6],
            "object_type": "tags",
            "operation": "set_permissions",
            "permissions": {"view": {"groups": [1]}, "change": {"groups": [1]}},
            "merge": true,
        })
    );
}

#[tokio::test]
async fn bulk_set_object_permissions_can_set_owner_only() {
    let env = Env::new().await;
    env.mock_json(
        "POST",
        "/api/bulk_edit_objects/",
        200,
        json!({"result": "OK"}),
    )
    .await;
    env.call(
        "bulk_set_object_permissions",
        json!({"object_type": "correspondents", "objects": [3], "owner": 2}),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].path, "/api/bulk_edit_objects/");
    assert_eq!(
        sent[0].json(),
        json!({
            "objects": [3],
            "object_type": "correspondents",
            "operation": "set_permissions",
            "owner": 2,
        })
    );
}

#[tokio::test]
async fn list_documents_forwards_custom_field_query_inclusive_date_and_in_filters() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/documents/", 200, empty_page())
        .await;
    env.call(
        "list_documents",
        json!({
            "custom_field_query": "[\"Betrag\", \"gt\", 100]",
            "created__date__gte": "2025-01-01",
            "created__date__lte": "2025-12-31",
            "correspondent__id__in": [1, 2],
            "document_type__id__in": [10, 11],
        }),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(
        sent[0].param("custom_field_query"),
        Some("[\"Betrag\", \"gt\", 100]")
    );
    assert_eq!(sent[0].param("created__date__gte"), Some("2025-01-01"));
    assert_eq!(sent[0].param("created__date__lte"), Some("2025-12-31"));
    assert_eq!(sent[0].param("correspondent__id__in"), Some("1,2"));
    assert_eq!(sent[0].param("document_type__id__in"), Some("10,11"));
}

#[tokio::test]
async fn yearly_document_check_reports_combos_missing_versus_the_previous_year() {
    let env = Env::new().await;
    env.mock_json(
        "GET",
        "/api/correspondents/",
        200,
        page(vec![
            json!({"id": 1, "name": "Employer"}),
            json!({"id": 2, "name": "Bank"}),
        ]),
    )
    .await;
    env.mock_json(
        "GET",
        "/api/document_types/",
        200,
        page(vec![
            json!({"id": 10, "name": "Lohnausweis"}),
            json!({"id": 11, "name": "Steuerauszug"}),
        ]),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/api/documents/"))
        .and(query_param("created__date__gte", "2025-01-01"))
        .respond_with(ResponseTemplate::new(200).set_body_json(page(vec![json!({
            "id": 100,
            "title": "Lohnausweis 2025",
            "correspondent": 1,
            "document_type": 10,
        })])))
        .mount(&env.server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/documents/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(page(vec![
            json!({"id": 90, "title": "Lohnausweis 2024", "correspondent": 1, "document_type": 10}),
            json!({"id": 91, "title": "Steuerauszug 2024", "correspondent": 2, "document_type": 11}),
        ])))
        .mount(&env.server)
        .await;

    let res = env
        .call("yearly_document_check", json!({"year": 2025}))
        .await;
    assert!(!res.is_error, "{}", res.text);
    let payload = parse(&res.text);
    assert_eq!(payload["total_documents"], json!({"2025": 1, "2024": 2}));
    assert_eq!(
        payload["missing_this_year"],
        json!([{
            "correspondent": 2,
            "correspondent_name": "Bank",
            "document_type": 11,
            "document_type_name": "Steuerauszug",
            "count": 1,
            "example_titles_from_previous_year": ["Steuerauszug 2024"],
        }])
    );
    assert_eq!(payload["new_this_year"], json!([]));
    assert_eq!(payload["combos_in_both"], 1);

    let docs: Vec<_> = env
        .requests()
        .await
        .into_iter()
        .filter(|r| r.path == "/api/documents/")
        .collect();
    assert!(docs
        .iter()
        .any(|r| r.param("created__date__lt") == Some("2026-01-01")));
    assert!(docs
        .iter()
        .any(|r| r.param("created__date__gte") == Some("2024-01-01")));
}

#[tokio::test]
async fn yearly_document_check_scopes_both_years_to_the_given_tags() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/documents/", 200, empty_page())
        .await;
    env.mock_json("GET", "/api/correspondents/", 200, empty_page())
        .await;
    env.mock_json("GET", "/api/document_types/", 200, empty_page())
        .await;
    let res = env
        .call(
            "yearly_document_check",
            json!({"year": 2025, "tags__id__all": [5, 6]}),
        )
        .await;
    assert!(!res.is_error, "{}", res.text);
    let docs: Vec<_> = env
        .requests()
        .await
        .into_iter()
        .filter(|r| r.path == "/api/documents/")
        .collect();
    assert!(!docs.is_empty());
    for r in docs {
        assert_eq!(r.param("tags__id__all"), Some("5,6"));
    }
}

#[tokio::test]
async fn bulk_edit_documents_posts_the_method_and_parameters_and_passes_the_task_id_through() {
    let env = Env::new().await;
    env.mock_json(
        "POST",
        "/api/documents/bulk_edit/",
        200,
        json!({"result": "OK", "task_id": "t-1"}),
    )
    .await;
    let res = env
        .call(
            "bulk_edit_documents",
            json!({
                "documents": [1, 2],
                "method": "modify_custom_fields",
                "parameters": {"add_custom_fields": {"3": "x"}, "remove_custom_fields": [4]},
            }),
        )
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].path, "/api/documents/bulk_edit/");
    assert_eq!(
        sent[0].json(),
        json!({
            "documents": [1, 2],
            "method": "modify_custom_fields",
            "parameters": {"add_custom_fields": {"3": "x"}, "remove_custom_fields": [4]},
        })
    );
    assert_eq!(parse(&res.text), json!({"result": "OK", "task_id": "t-1"}));
}

#[tokio::test]
async fn bulk_edit_documents_sends_empty_parameters_when_none_are_given() {
    let env = Env::new().await;
    env.mock_json(
        "POST",
        "/api/documents/bulk_edit/",
        200,
        json!({"result": "OK", "task_id": "t-2"}),
    )
    .await;
    env.call(
        "bulk_edit_documents",
        json!({"documents": [5], "method": "delete"}),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(
        sent[0].json(),
        json!({"documents": [5], "method": "delete", "parameters": {}})
    );
}

#[tokio::test]
async fn list_documents_forwards_has_duplicates() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/documents/", 200, empty_page())
        .await;
    env.call("list_documents", json!({"has_duplicates": true}))
        .await;
    env.call("list_documents", json!({"has_duplicates": false}))
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].param("has_duplicates"), Some("true"));
    assert_eq!(sent[1].param("has_duplicates"), Some("false"));
}

#[tokio::test]
async fn list_documents_omits_has_duplicates_when_not_given() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/documents/", 200, empty_page())
        .await;
    env.call("list_documents", json!({"is_in_inbox": true}))
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].param("has_duplicates"), None);
}

#[tokio::test]
async fn list_documents_forwards_barcode_queries() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/documents/", 200, empty_page())
        .await;
    env.call(
        "list_documents",
        json!({"query": "barcodes:DE89370400440532013000"}),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].path, "/api/documents/");
    assert_eq!(
        sent[0].param("query"),
        Some("barcodes:DE89370400440532013000")
    );
}

#[tokio::test]
async fn list_documents_forwards_relative_date_custom_field_queries() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/documents/", 200, empty_page())
        .await;
    let query = "[\"Ablauf\", \"range\", [\"today\", \"in 30 days\"]]";
    env.call("list_documents", json!({"custom_field_query": query}))
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].param("custom_field_query"), Some(query));
}

#[tokio::test]
async fn get_document_metadata_keeps_the_barcodes_field() {
    let env = Env::new().await;
    let meta = json!({
        "original_filename": "scan.pdf",
        "barcodes": [{"page": 1, "value": "DE89370400440532013000", "format": "QRCode"}],
    });
    env.mock_json("GET", "/api/documents/3/metadata/", 200, meta.clone())
        .await;
    let res = env.call("get_document_metadata", json!({"id": 3})).await;
    let sent = env.requests().await;
    assert_eq!(sent[0].path, "/api/documents/3/metadata/");
    assert_eq!(parse(&res.text), meta);
}

#[tokio::test]
async fn list_documents_strips_only_content_and_keeps_duplicate_and_barcode_fields() {
    let env = Env::new().await;
    let doc = json!({
        "id": 1,
        "content": "OCR",
        "duplicate_documents": [{"id": 2, "title": "Copy", "deleted_at": null}],
        "barcodes": [{"page": 1, "value": "x", "format": "QRCode"}],
    });
    env.mock_json("GET", "/api/documents/", 200, page(vec![doc.clone()]))
        .await;
    let res = env.call("list_documents", json!({"query": "x"})).await;
    assert_eq!(
        parse(&res.text)["results"][0],
        json!({
            "id": 1,
            "duplicate_documents": doc["duplicate_documents"],
            "barcodes": doc["barcodes"],
        })
    );
}

#[tokio::test]
async fn add_document_note_sends_only_the_note_by_default() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/documents/4/notes/", 200, json!([]))
        .await;
    env.call("add_document_note", json!({"id": 4, "note": "plain"}))
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].path, "/api/documents/4/notes/");
    assert_eq!(sent[0].json(), json!({"note": "plain"}));
}

#[tokio::test]
async fn delete_document_note_passes_the_note_id_as_a_query_parameter() {
    let env = Env::new().await;
    env.mock_json("DELETE", "/api/documents/4/notes/", 200, json!([]))
        .await;
    env.call("delete_document_note", json!({"id": 4, "note_id": 9}))
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "DELETE");
    assert_eq!(sent[0].path, "/api/documents/4/notes/");
    assert_eq!(sent[0].raw_query, "id=9");
    assert_eq!(sent[0].body, "");
}

#[tokio::test]
async fn add_document_note_sends_the_note_format_when_given() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/documents/4/notes/", 200, json!([]))
        .await;
    env.call(
        "add_document_note",
        json!({"id": 4, "note": "**bold**", "format": "markdown"}),
    )
    .await;
    let sent = env.requests().await;
    assert_eq!(
        sent[0].json(),
        json!({"note": "**bold**", "format": "markdown"})
    );
}

#[tokio::test]
async fn create_saved_view_and_update_saved_view_send_the_icon() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/saved_views/", 200, json!({"id": 12}))
        .await;
    env.mock_json("PATCH", "/api/saved_views/12/", 200, json!({"id": 12}))
        .await;
    env.call(
        "create_saved_view",
        json!({
            "name": "Invoices",
            "filter_rules": [{"rule_type": 50, "value": "true"}],
            "icon": "receipt",
            "show_on_dashboard": false,
            "show_in_sidebar": true,
        }),
    )
    .await;
    env.call("update_saved_view", json!({"id": 12, "icon": "bank"}))
        .await;
    let sent = env.requests().await;
    assert_eq!(
        sent[0].json(),
        json!({
            "name": "Invoices",
            "filter_rules": [{"rule_type": 50, "value": "true"}],
            "icon": "receipt",
            "show_on_dashboard": false,
            "show_in_sidebar": true,
        })
    );
    assert_eq!(sent[1].path, "/api/saved_views/12/");
    assert_eq!(sent[1].json(), json!({"icon": "bank"}));
}
