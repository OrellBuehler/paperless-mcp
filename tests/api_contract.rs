mod common;

use common::{mock_any, Env};
use paperless_mcp::server::Built;
use serde_json::{json, Map, Value};
use wiremock::{MockServer, ResponseTemplate};

const UNCOVERED: [&str; 41] = [
    "acknowledge_tasks",
    "create_correspondent",
    "create_document_type",
    "create_tag",
    "delete_correspondent",
    "delete_document",
    "delete_document_type",
    "delete_tag",
    "get_active_tasks",
    "get_correspondent",
    "get_document",
    "get_document_content",
    "get_document_notes",
    "get_document_suggestions",
    "get_document_type",
    "get_documents_by_correspondent",
    "get_group",
    "get_log",
    "get_next_asn",
    "get_profile",
    "get_remote_version",
    "get_saved_view",
    "get_statistics",
    "get_status",
    "get_tag",
    "get_task_status_counts",
    "get_ui_settings",
    "list_correspondents",
    "list_custom_fields",
    "list_document_types",
    "list_groups",
    "list_logs",
    "list_saved_views",
    "list_storage_paths",
    "list_trash",
    "list_users",
    "monthly_summary",
    "run_task",
    "search_autocomplete",
    "upload_document",
    "upload_from_url",
];

fn sample(schema: &Value) -> Value {
    if let Some(first) = schema.get("enum").and_then(|e| e.get(0)) {
        return first.clone();
    }
    match schema.get("type").and_then(Value::as_str) {
        Some("number") | Some("integer") => json!(1),
        Some("boolean") => json!(true),
        Some("array") => json!([sample(schema.get("items").unwrap_or(&Value::Null))]),
        Some("object") => json!({}),
        _ => json!("x"),
    }
}

fn required_args(tool: &rmcp::model::Tool) -> Map<String, Value> {
    let schema = Value::Object((*tool.input_schema).clone());
    let props = schema["properties"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|k| (k.to_string(), sample(&props[k])))
        .collect()
}

#[tokio::test]
async fn calls_the_tools_without_a_dedicated_test_for_the_api_contract_check() {
    let env = Env::with(&[("EMBEDDINGS_ENABLED", "true")]).await;
    mock_any(
        &env,
        ResponseTemplate::new(200).set_body_json(json!({
            "count": 0, "next": null, "previous": null, "results": []
        })),
    )
    .await;
    let source = MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"%PDF-1.4".to_vec()))
        .mount(&source)
        .await;
    let file = std::env::temp_dir().join(format!("api-contract-{}.pdf", std::process::id()));
    std::fs::write(&file, b"%PDF-1.4").unwrap();
    let built = Built::new(env.ctx());
    for name in UNCOVERED {
        let tool = built
            .tools
            .iter()
            .find(|t| t.name == name)
            .unwrap_or_else(|| panic!("{name} not registered"));
        let mut args = required_args(tool);
        match name {
            "upload_document" => {
                args.insert("file_path".into(), json!(file.to_string_lossy()));
            }
            "upload_from_url" => {
                args.insert("url".into(), json!(format!("{}/a.pdf", source.uri())));
            }
            _ => {}
        }
        env.call(name, Value::Object(args)).await;
    }
    std::fs::remove_file(&file).unwrap();
}
