mod common;

use common::Env;
use paperless_mcp::annotations::{self, LOCAL_FILE_TOOLS};
use paperless_mcp::config::Config;
use paperless_mcp::server::{check_tool_selection, unknown_disabled_tools, Built, PaperlessServer};
use rmcp::model::Tool;
use rmcp::ServerHandler;
use serde_json::{json, Value};

const FILE_TOOLS: [&str; 4] = [
    "bulk_download_documents",
    "extract_document_pages",
    "upload_document",
    "upload_document_version",
];

struct Conn {
    env: Env,
    built: Built,
    names: Vec<String>,
}

impl Conn {
    fn has(&self, name: &str) -> bool {
        self.names.iter().any(|n| n == name)
    }

    fn tool(&self, name: &str) -> &Tool {
        self.built
            .tools
            .iter()
            .find(|t| t.name == name)
            .unwrap_or_else(|| panic!("{name} not registered"))
    }

    fn props(&self, name: &str) -> Value {
        Value::Object((*self.tool(name).input_schema).clone())["properties"].clone()
    }
}

async fn env_with(extra: &[(&str, &str)]) -> Env {
    let mut pairs = vec![("EMBEDDINGS_ENABLED", "true")];
    pairs.extend_from_slice(extra);
    Env::with(&pairs).await
}

async fn connect_as(extra: &[(&str, &str)], token: Option<&str>) -> Conn {
    let env = env_with(extra).await;
    let token = token.unwrap_or(&env.config.admin_token).to_string();
    let built = Built::new(env.ctx_for(&token));
    let mut names: Vec<String> = built
        .registry
        .names()
        .into_iter()
        .map(str::to_string)
        .collect();
    names.sort();
    Conn { env, built, names }
}

async fn connect(extra: &[(&str, &str)]) -> Conn {
    connect_as(extra, None).await
}

fn sorted_known() -> Vec<String> {
    let mut names: Vec<String> = annotations::known_names().map(str::to_string).collect();
    names.sort();
    names
}

#[tokio::test]
async fn local_file_tools_are_registered_over_stdio() {
    let conn = connect(&[]).await;
    for tool in FILE_TOOLS {
        assert!(conn.has(tool), "{tool}");
    }
}

#[tokio::test]
async fn local_file_tools_are_not_registered_over_the_http_transport() {
    let conn = connect(&[("MCP_TRANSPORT", "http")]).await;
    let present: Vec<&String> = conn
        .names
        .iter()
        .filter(|n| FILE_TOOLS.contains(&n.as_str()))
        .collect();
    assert!(present.is_empty(), "{present:?}");
    assert!(conn.has("upload_from_url"));
    assert_eq!(conn.names.len(), sorted_known().len() - FILE_TOOLS.len());
}

#[test]
fn local_file_tools_cover_every_tool_that_reads_or_writes_the_local_disk() {
    let mut local: Vec<&str> = LOCAL_FILE_TOOLS.to_vec();
    local.sort();
    assert_eq!(local, FILE_TOOLS);
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tools");
    for file in [
        "core",
        "documents",
        "helpers",
        "workflow",
        "system",
        "sharing",
        "mail",
    ] {
        let source = std::fs::read_to_string(dir.join(format!("{file}.rs"))).unwrap();
        for block in source.split("r.tool(").skip(1) {
            let name = block.split('"').nth(1).unwrap();
            let touches_disk = [
                "read_file(",
                "write_file(",
                "fs::read",
                "fs::write",
                ".file(",
            ]
            .iter()
            .any(|p| block.contains(p));
            if touches_disk {
                assert!(FILE_TOOLS.contains(&name), "{file}: {name}");
            }
        }
    }
}

#[tokio::test]
async fn classifies_every_registered_tool_and_has_no_stale_entries() {
    let conn = connect(&[]).await;
    assert_eq!(conn.names, sorted_known());
    for tool in &conn.built.tools {
        let expected = annotations::lookup(&tool.name).unwrap_or_else(|| panic!("{}", tool.name));
        let a = tool
            .annotations
            .as_ref()
            .unwrap_or_else(|| panic!("{}", tool.name));
        assert_eq!(a.read_only_hint, Some(expected.read_only), "{}", tool.name);
        assert_eq!(
            a.destructive_hint,
            Some(expected.destructive),
            "{}",
            tool.name
        );
        assert_eq!(
            a.idempotent_hint,
            Some(expected.idempotent),
            "{}",
            tool.name
        );
        assert_eq!(
            a.open_world_hint,
            Some(expected.open_world),
            "{}",
            tool.name
        );
    }
}

fn ann(name: &str) -> annotations::Annotation {
    annotations::lookup(name).unwrap_or_else(|| panic!("{name}"))
}

#[test]
fn marks_reads_deletes_and_external_tools_as_expected() {
    assert!(ann("list_documents").read_only);
    assert!(ann("test_storage_path").read_only);
    assert!(!ann("sync_embeddings").read_only);
    assert!(ann("delete_document").destructive);
    assert!(ann("empty_trash").destructive);
    assert!(!ann("create_tag").destructive);
    assert!(ann("upload_from_url").open_world);
    assert!(ann("email_documents").open_world);
    assert!(!ann("get_document").open_world);
    assert!(ann("run_task").open_world);
}

#[test]
fn treats_manual_workflow_runs_and_version_merges_as_destructive() {
    let run = ann("run_workflow");
    assert_eq!(
        (
            run.read_only,
            run.destructive,
            run.idempotent,
            run.open_world
        ),
        (false, true, false, true)
    );
    let merge = ann("merge_documents_as_versions");
    assert!(merge.destructive);
    assert!(!merge.read_only);
}

#[test]
fn marks_zone_ocr_runs_as_destructive_and_previews_as_read_only() {
    for name in ["run_zone_ocr", "run_zone_ocr_documents"] {
        let run = ann(name);
        assert_eq!(
            (
                run.read_only,
                run.destructive,
                run.idempotent,
                run.open_world
            ),
            (false, true, true, false),
            "{name}"
        );
    }
    for name in [
        "list_ocr_templates",
        "get_ocr_template",
        "get_ocr_page_image",
        "test_ocr_zone",
    ] {
        assert!(ann(name).read_only, "{name}");
    }
    assert!(!ann("create_ocr_template").read_only);
    assert!(!ann("create_ocr_template").destructive);
    assert!(ann("update_ocr_template").destructive);
    let notes = ann("get_release_notes");
    assert!(notes.read_only && notes.open_world);
}

#[tokio::test]
async fn hides_the_ocr_template_writers_and_zone_ocr_runs_in_read_only_mode() {
    let conn = connect(&[("PAPERLESS_READ_ONLY", "true")]).await;
    for name in [
        "create_ocr_template",
        "update_ocr_template",
        "run_zone_ocr",
        "run_zone_ocr_documents",
    ] {
        assert!(!conn.has(name), "{name}");
    }
    for name in [
        "list_ocr_templates",
        "get_ocr_template",
        "get_ocr_page_image",
        "test_ocr_zone",
        "get_release_notes",
    ] {
        assert!(conn.has(name), "{name}");
    }
}

#[tokio::test]
async fn registers_the_ocr_template_tools_with_the_automation_group_and_release_notes_with_system()
{
    let automation = connect(&[("PAPERLESS_TOOLSETS", "automation")]).await;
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
        assert!(automation.has(name), "{name}");
    }
    assert!(!automation.has("get_release_notes"));
    let system = connect(&[("PAPERLESS_TOOLSETS", "system")]).await;
    assert!(system.has("get_release_notes"));
    assert!(!system.has("run_zone_ocr"));
}

#[tokio::test]
async fn hides_the_manual_workflow_and_version_merge_tools_in_read_only_mode() {
    let conn = connect(&[("PAPERLESS_READ_ONLY", "true")]).await;
    assert!(!conn.has("run_workflow"));
    assert!(!conn.has("merge_documents_as_versions"));
}

#[tokio::test]
async fn registers_run_workflow_with_the_automation_group_and_merge_as_versions_with_documents() {
    let conn = connect(&[("PAPERLESS_TOOLSETS", "automation")]).await;
    assert!(conn.has("run_workflow"));
    assert!(!conn.has("merge_documents_as_versions"));
    let documents = connect(&[("PAPERLESS_TOOLSETS", "documents")]).await;
    assert!(documents.has("merge_documents_as_versions"));
    assert!(!documents.has("run_workflow"));
}

#[tokio::test]
async fn documents_the_accepted_bulk_edit_methods_and_the_asynchronous_behaviour() {
    let conn = connect(&[]).await;
    let bulk = conn.tool("bulk_edit_documents");
    let description = bulk.description.as_deref().unwrap();
    for method in [
        "modify_custom_fields",
        "run_workflow",
        "delete_pages",
        "remove_password",
    ] {
        assert!(description.contains(method), "{method}");
    }
    assert!(!description.contains("redo_ocr"));
    assert!(!description.contains("convert"));
    assert!(description.contains("task_id"));
    assert!(description.contains("list_tasks"));
    let method_description = conn.props("bulk_edit_documents")["method"]["description"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(method_description.contains("modify_custom_fields"));
    assert!(method_description.contains("run_workflow"));
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

#[tokio::test]
async fn exposes_the_new_filters_and_fields_in_the_input_schemas() {
    let conn = connect(&[]).await;
    let list_documents = conn.props("list_documents");
    assert_eq!(list_documents["has_duplicates"]["type"], "boolean");
    assert!(text(&list_documents["custom_field_query"]["description"]).contains("in 30 days"));
    assert!(text(&list_documents["query"]["description"]).contains("barcodes.format:"));
    let contains = |v: &Value, item: &str| v.as_array().is_some_and(|a| a.contains(&json!(item)));
    assert!(contains(
        &conn.props("create_saved_view")["icon"]["enum"],
        "receipt"
    ));
    assert!(contains(
        &conn.props("update_saved_view")["icon"]["enum"],
        "funnel"
    ));
    assert_eq!(
        conn.props("add_document_note")["format"]["enum"],
        json!(["plain", "markdown"])
    );
    assert!(!conn.props("update_config")["barcode_store_values"].is_null());
    assert_eq!(
        conn.props("list_workflows")["trigger_type"]["type"],
        "number"
    );
    assert!(text(&conn.props("create_workflow")["triggers"]["description"]).contains("5=manual"));
    let run = conn.props("run_workflow");
    assert_eq!(run["filter_documents"]["type"], "boolean");
    assert_eq!(run["documents"]["minItems"], 1);
    assert_eq!(
        conn.props("merge_documents_as_versions")["documents"]["minItems"],
        2
    );
    let zone = &conn.props("create_ocr_template")["zones"]["items"];
    assert!(contains(
        &zone["properties"]["transform"]["enum"],
        "qr_code"
    ));
    assert!(contains(&zone["properties"]["target"]["enum"], "asn"));
    assert!(contains(&zone["required"], "width"));
    assert!(!contains(&zone["required"], "transform"));
    assert_eq!(conn.props("get_ocr_page_image")["page"]["minimum"], 1);
    assert!(contains(
        &conn.props("test_ocr_zone")["zone"]["required"],
        "height"
    ));
}

#[tokio::test]
async fn reports_the_package_version() {
    let pkg: Value = serde_json::from_str(
        &std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("package.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let conn = connect(&[]).await;
    let info = PaperlessServer::fixed(conn.built).get_info();
    assert_eq!(info.server_info.name, "paperless-mcp");
    assert_eq!(info.server_info.version, pkg["version"].as_str().unwrap());
    assert_eq!(info.server_info.version, env!("CARGO_PKG_VERSION"));
    drop(conn.env);
}

#[tokio::test]
async fn keeps_sync_embeddings_admin_only() {
    let conn = connect_as(&[], Some("user-tok")).await;
    assert!(conn.has("semantic_search"));
    assert!(!conn.has("sync_embeddings"));
}

#[tokio::test]
async fn paperless_read_only_registers_only_read_only_tools() {
    let conn = connect(&[("PAPERLESS_READ_ONLY", "true")]).await;
    let mut expected: Vec<String> = annotations::known_names()
        .filter(|n| annotations::lookup(n).unwrap().read_only)
        .map(str::to_string)
        .collect();
    expected.sort();
    assert_eq!(conn.names, expected);
    assert!(conn
        .built
        .tools
        .iter()
        .all(|t| t.annotations.as_ref().and_then(|a| a.read_only_hint) == Some(true)));
    assert!(!conn.has("delete_document"));
}

#[tokio::test]
async fn paperless_toolsets_limits_the_registered_groups() {
    let conn = connect(&[("PAPERLESS_TOOLSETS", "system, search")]).await;
    assert!(conn.has("get_config"));
    assert!(conn.has("semantic_search"));
    assert!(!conn.has("list_documents"));
    assert!(!conn.has("list_users"));
}

#[tokio::test]
async fn skips_search_tools_when_the_search_toolset_is_not_selected() {
    let conn = connect(&[("PAPERLESS_TOOLSETS", "core")]).await;
    assert!(conn.has("list_documents"));
    assert!(!conn.has("semantic_search"));
    assert!(!conn.has("get_config"));
}

#[tokio::test]
async fn paperless_disabled_tools_skips_named_tools() {
    let conn = connect(&[("PAPERLESS_DISABLED_TOOLS", "delete_document, empty_trash")]).await;
    assert!(!conn.has("delete_document"));
    assert!(!conn.has("empty_trash"));
    assert!(conn.has("get_document"));
}

#[test]
fn rejects_unknown_toolsets_listing_the_valid_names() {
    let pairs = vec![
        (
            "PAPERLESS_URL".to_string(),
            "https://p.example.com".to_string(),
        ),
        ("PAPERLESS_TOKEN".to_string(), "admin-tok".to_string()),
        ("PAPERLESS_TOOLSETS".to_string(), "core,bogus".to_string()),
    ];
    let error = Config::from_lookup(common::lookup_from(pairs)).unwrap_err();
    let bogus = error.find("bogus").expect(&error);
    let core = error.find("core, workflow").expect(&error);
    let search = error.rfind("search").expect(&error);
    assert!(bogus < core && core < search, "{error}");
}

#[tokio::test]
async fn check_tool_selection_passes_for_a_selection_with_tools_and_warns_about_unknown_disabled_tools(
) {
    let env = env_with(&[("PAPERLESS_DISABLED_TOOLS", "delete_document, not_a_tool")]).await;
    assert!(check_tool_selection(env.ctx()).is_ok());
    let unknown = unknown_disabled_tools(&env.config);
    assert_eq!(unknown, ["not_a_tool"]);
}

#[tokio::test]
async fn check_tool_selection_warns_when_search_is_selected_without_embeddings_and_fails_when_nothing_is_left(
) {
    let env = Env::with(&[
        ("PAPERLESS_TOOLSETS", "search"),
        ("EMBEDDINGS_ENABLED", "false"),
    ])
    .await;
    assert!(env
        .config
        .warnings
        .iter()
        .any(|w| w.contains("EMBEDDINGS_ENABLED=true")));
    let error = check_tool_selection(env.ctx()).unwrap_err();
    assert!(error.contains("No tools left to register"), "{error}");
}

#[tokio::test]
async fn check_tool_selection_does_not_warn_about_search_when_toolsets_is_unset() {
    let env = Env::with(&[("EMBEDDINGS_ENABLED", "false")]).await;
    assert!(env.config.warnings.is_empty());
}

#[tokio::test]
async fn check_tool_selection_fails_when_the_read_only_and_disabled_filters_leave_no_tools() {
    let env = env_with(&[
        ("PAPERLESS_TOOLSETS", "automation"),
        ("PAPERLESS_READ_ONLY", "true"),
        (
            "PAPERLESS_DISABLED_TOOLS",
            "list_workflows,get_workflow,list_ocr_templates,get_ocr_template,get_ocr_page_image,test_ocr_zone",
        ),
    ])
    .await;
    assert!(check_tool_selection(env.ctx()).is_err());
}

#[tokio::test]
async fn check_tool_selection_passes_when_the_filters_leave_at_least_one_tool() {
    let env = env_with(&[
        ("PAPERLESS_TOOLSETS", "automation"),
        ("PAPERLESS_READ_ONLY", "true"),
        ("PAPERLESS_DISABLED_TOOLS", "list_workflows"),
    ])
    .await;
    assert!(check_tool_selection(env.ctx()).is_ok());
}

#[test]
fn logs_every_tool_for_the_api_contract_check() {
    common::log_tools(&sorted_known());
}
