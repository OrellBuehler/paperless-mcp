mod common;

use paperless_mcp::config::Config;
use paperless_mcp::embeddings::{EmbeddingConfig, Embeddings};
use paperless_mcp::paperless::client::{ClientOptions, ClientPool};
use paperless_mcp::server::{Built, Shared};
use rmcp::model::Tool;
use serde_json::{json, Value};
use std::sync::Arc;

fn shared(pairs: &[(&str, &str)], data_dir: &std::path::Path) -> Arc<Shared> {
    let mut all = vec![
        (
            "PAPERLESS_URL".to_string(),
            "https://p.example.com".to_string(),
        ),
        ("PAPERLESS_TOKEN".to_string(), "admin-tok".to_string()),
    ];
    for (k, v) in pairs {
        all.push((k.to_string(), v.to_string()));
    }
    let lookup = common::lookup_from(all.clone());
    let config = Arc::new(Config::from_lookup(common::lookup_from(all.clone())).unwrap());
    let embeddings = if config.embeddings_enabled {
        let cfg = EmbeddingConfig::from_lookup(lookup).unwrap();
        Some(Arc::new(Embeddings::new(cfg, data_dir.to_path_buf())))
    } else {
        None
    };
    let pool = Arc::new(ClientPool::new(
        &config.base_url,
        &config.admin_token,
        &config.api_version,
        ClientOptions::default(),
    ));
    Arc::new(Shared {
        config,
        pool,
        embeddings,
    })
}

fn schema(tools: &[Tool], name: &str) -> Value {
    let tool = tools
        .iter()
        .find(|t| t.name == name)
        .unwrap_or_else(|| panic!("{name} not registered"));
    Value::Object((*tool.input_schema).clone())
}

#[tokio::test]
async fn builds_a_server_without_throwing_when_embeddings_are_enabled() {
    let dir = tempfile::tempdir().unwrap();
    let shared = shared(
        &[
            ("EMBEDDINGS_ENABLED", "true"),
            ("EMBEDDING_PROVIDER", "openai"),
            ("OPENAI_API_KEY", "test-key"),
        ],
        dir.path(),
    );
    assert!(shared.embeddings.is_some());
    let built = Built::new(shared.ctx_for("admin-tok"));
    assert!(!built.tools.is_empty());
}

#[tokio::test]
async fn builds_a_server_without_throwing_when_embeddings_are_disabled() {
    let dir = tempfile::tempdir().unwrap();
    let shared = shared(&[("EMBEDDINGS_ENABLED", "false")], dir.path());
    assert!(shared.embeddings.is_none());
    let built = Built::new(shared.ctx_for("admin-tok"));
    assert!(!built.tools.is_empty());
}

#[tokio::test]
async fn advertises_populated_input_schemas_over_tools_list() {
    let dir = tempfile::tempdir().unwrap();
    let shared = shared(&[("EMBEDDINGS_ENABLED", "false")], dir.path());
    let built = Built::new(shared.ctx_for("admin-tok"));
    let tools = &built.tools;

    for tool in tools {
        assert_eq!(
            tool.input_schema.get("type"),
            Some(&json!("object")),
            "{}",
            tool.name
        );
    }
    assert_eq!(schema(tools, "get_status")["properties"], json!({}));

    let get_document = schema(tools, "get_document");
    assert_eq!(get_document["properties"]["id"]["type"], "number");
    assert_eq!(get_document["required"], json!(["id"]));

    let update_document = schema(tools, "update_document");
    assert_eq!(update_document["required"], json!(["id"]));
    assert_eq!(
        update_document["properties"]["correspondent"]["type"],
        json!(["number", "null"])
    );
    assert_eq!(update_document["properties"]["tags"]["type"], "array");
    assert_eq!(
        update_document["properties"]["tags"]["items"]["type"],
        "number"
    );
    assert_eq!(
        update_document["properties"]["custom_fields"]["items"]["required"],
        json!(["field"])
    );

    let bulk = schema(tools, "bulk_edit_documents");
    assert_eq!(bulk["properties"]["parameters"]["type"], "object");
    assert_eq!(
        bulk["properties"]["parameters"]["description"],
        "Operation-specific parameters"
    );
    let triggers = schema(tools, "list_tasks")["properties"]["trigger_source"]["enum"].clone();
    assert!(triggers.as_array().unwrap().contains(&json!("scheduled")));
}
