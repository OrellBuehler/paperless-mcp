mod common;

use common::{build, stream};
use serde_json::{json, Value};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

struct Mcp {
    child: Child,
    stdin: ChildStdin,
    lines: tokio::io::Lines<BufReader<ChildStdout>>,
    next: u64,
}

impl Mcp {
    async fn start(url: &str, token: &str) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_paperless-mcp"))
            .env("PAPERLESS_URL", url)
            .env("PAPERLESS_TOKEN", token)
            .env("MCP_TRANSPORT", "stdio")
            .env_remove("PAPERLESS_TOOLSETS")
            .env_remove("PAPERLESS_READ_ONLY")
            .env_remove("PAPERLESS_DISABLED_TOOLS")
            .env_remove("EMBEDDINGS_ENABLED")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut mcp = Self {
            child,
            stdin,
            lines,
            next: 0,
        };
        mcp.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "live", "version": "0"}
            }),
        )
        .await
        .unwrap();
        mcp.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await;
        mcp
    }

    async fn send(&mut self, message: Value) {
        let mut line = message.to_string();
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).await.unwrap();
        self.stdin.flush().await.unwrap();
    }

    async fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next += 1;
        let id = self.next;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await;
        loop {
            let line = self
                .lines
                .next_line()
                .await
                .unwrap()
                .expect("server closed stdout");
            let message: Value = serde_json::from_str(&line).unwrap();
            if message["id"] != json!(id) {
                continue;
            }
            return match message.get("error") {
                Some(error) => Err(error.to_string()),
                None => Ok(message["result"].clone()),
            };
        }
    }

    async fn call(&mut self, name: &str, arguments: Value) -> Result<Value, String> {
        let result = self
            .request("tools/call", json!({"name": name, "arguments": arguments}))
            .await?;
        let text = result["content"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| match c["type"].as_str() {
                Some("text") => c["text"].as_str().unwrap_or_default().to_string(),
                other => format!(
                    "[{} {}]",
                    other.unwrap_or_default(),
                    c["mimeType"].as_str().unwrap_or_default()
                ),
            })
            .collect::<Vec<_>>()
            .join("\n");
        if result["isError"] == json!(true) {
            return Err(format!("{name} failed: {text}"));
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    async fn ok(&mut self, name: &str, arguments: Value) -> Value {
        self.call(name, arguments)
            .await
            .unwrap_or_else(|e| panic!("{e}"))
    }
}

fn pdf() -> Vec<u8> {
    build(&[
        (1, b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()),
        (
            2,
            b"<< /Type /Pages /Kids [4 0 R] /Count 1 /MediaBox [0 0 595 842] >>".to_vec(),
        ),
        (
            3,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        ),
        (
            4,
            b"<< /Type /Page /Parent 2 0 R /Contents 5 0 R /Resources << /Font << /F1 3 0 R >> >> >>"
                .to_vec(),
        ),
        (5, stream("Invoice for the paperless live smoke test")),
    ])
}

async fn wait_for_task(mcp: &mut Mcp, task: &Value) {
    let deadline = Instant::now() + Duration::from_secs(240);
    let mut status = String::new();
    while Instant::now() < deadline {
        let res = mcp.ok("list_tasks", json!({"task_id": task})).await;
        let entries = if res.is_array() {
            &res
        } else {
            &res["results"]
        };
        let entry = &entries[0];
        status = entry["status"].as_str().unwrap_or_default().to_lowercase();
        if status == "success" {
            break;
        }
        assert_ne!(status, "failure", "task failed: {entry}");
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
    assert_eq!(status, "success");
}

fn run_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{nanos:x}")
}

#[tokio::test]
async fn live_paperless_instance() {
    let (Ok(url), Ok(token)) = (
        std::env::var("PAPERLESS_LIVE_URL"),
        std::env::var("PAPERLESS_LIVE_TOKEN"),
    ) else {
        eprintln!("PAPERLESS_LIVE_URL and PAPERLESS_LIVE_TOKEN not set, skipping");
        return;
    };
    let mut mcp = Mcp::start(&url, &token).await;
    let run = run_id();
    let dir = tempfile::tempdir().unwrap();

    let tag = mcp
        .ok(
            "create_tag",
            json!({"name": format!("tag-{run}"), "color": "#ff0000"}),
        )
        .await;
    let tag_id = tag["id"].clone();
    let updated = mcp
        .ok("update_tag", json!({"id": tag_id, "color": "#00ff00"}))
        .await;
    assert_eq!(updated["color"], "#00ff00");
    assert_eq!(
        mcp.ok("get_tag", json!({"id": tag_id})).await["name"],
        format!("tag-{run}")
    );

    let correspondent = mcp
        .ok(
            "create_correspondent",
            json!({"name": format!("corr-{run}")}),
        )
        .await;
    let correspondent_id = correspondent["id"].clone();
    let renamed = mcp
        .ok(
            "update_correspondent",
            json!({"id": correspondent_id, "name": format!("corr2-{run}")}),
        )
        .await;
    assert_eq!(renamed["name"], format!("corr2-{run}"));
    assert_eq!(
        mcp.ok("get_correspondent", json!({"id": correspondent_id}))
            .await["id"],
        correspondent_id
    );

    let doc_type = mcp
        .ok(
            "create_document_type",
            json!({"name": format!("type-{run}")}),
        )
        .await;
    let type_id = doc_type["id"].clone();
    assert_eq!(
        mcp.ok("get_document_type", json!({"id": type_id})).await["name"],
        format!("type-{run}")
    );

    let path = mcp
        .ok(
            "create_storage_path",
            json!({"name": format!("path-{run}"), "path": "{{ created_year }}/{{ title }}"}),
        )
        .await;
    let path_id = path["id"].clone();
    assert_eq!(
        mcp.ok("get_storage_path", json!({"id": path_id})).await["name"],
        format!("path-{run}")
    );

    let field = mcp
        .ok(
            "create_custom_field",
            json!({"name": format!("field-{run}"), "data_type": "string"}),
        )
        .await;
    let field_id = field["id"].clone();
    assert_eq!(
        mcp.ok("get_custom_field", json!({"id": field_id})).await["data_type"],
        "string"
    );

    let group = mcp
        .ok("create_group", json!({"name": format!("group-{run}")}))
        .await;
    assert_eq!(
        mcp.ok("get_group", json!({"id": group["id"]})).await["name"],
        format!("group-{run}")
    );

    let account = mcp
        .ok(
            "create_mail_account",
            json!({
                "name": format!("mail-{run}"),
                "imap_server": "imap.example.invalid",
                "imap_port": 993,
                "username": "smoke",
                "password": "smoke"
            }),
        )
        .await;
    assert_eq!(
        mcp.ok("get_mail_account", json!({"id": account["id"]}))
            .await["name"],
        format!("mail-{run}")
    );
    let rule = mcp
        .ok(
            "create_mail_rule",
            json!({"name": format!("rule-{run}"), "account": account["id"]}),
        )
        .await;
    assert_eq!(
        mcp.ok("get_mail_rule", json!({"id": rule["id"]})).await["account"],
        account["id"]
    );

    let view = mcp
        .ok(
            "create_saved_view",
            json!({
                "name": format!("view-{run}"),
                "filter_rules": [{"rule_type": 0, "value": "invoice"}],
                "show_on_dashboard": true,
                "show_in_sidebar": false
            }),
        )
        .await;
    assert_eq!(view["show_on_dashboard"], true);
    let updated = mcp
        .ok(
            "update_saved_view",
            json!({"id": view["id"], "show_in_sidebar": true}),
        )
        .await;
    assert_eq!(updated["show_in_sidebar"], true);
    assert_eq!(
        mcp.ok("get_saved_view", json!({"id": view["id"]})).await["name"],
        format!("view-{run}")
    );

    let file = dir.path().join(format!("smoke-{run}.pdf"));
    std::fs::write(&file, pdf()).unwrap();
    let task = mcp
        .ok(
            "upload_document",
            json!({
                "file_path": file.to_str().unwrap(),
                "title": format!("smoke-{run}"),
                "tags": [tag_id],
                "correspondent": correspondent_id
            }),
        )
        .await;
    assert!(task.is_string());

    wait_for_task(&mut mcp, &task).await;

    let listed = mcp
        .ok(
            "list_documents",
            json!({"title__icontains": format!("smoke-{run}"), "tags__id__all": [tag_id]}),
        )
        .await;
    assert_eq!(listed["count"], 1);
    let id = listed["results"][0]["id"].clone();

    let doc = mcp.ok("get_document", json!({"id": id})).await;
    assert_eq!(doc["correspondent"], correspondent_id);
    assert!(doc["content"]
        .as_str()
        .unwrap()
        .to_lowercase()
        .contains("invoice"));

    let edited = mcp
        .ok(
            "update_document",
            json!({
                "id": id,
                "title": format!("smoke2-{run}"),
                "document_type": type_id,
                "storage_path": path_id,
                "custom_fields": [{"field": field_id, "value": "hello"}]
            }),
        )
        .await;
    assert_eq!(edited["title"], format!("smoke2-{run}"));
    assert_eq!(edited["document_type"], type_id);

    mcp.ok("add_document_note", json!({"id": id, "note": "live note"}))
        .await;
    let notes = mcp.ok("get_document_notes", json!({"id": id})).await;
    assert_eq!(notes.as_array().unwrap().len(), 1);
    mcp.ok(
        "delete_document_note",
        json!({"id": id, "note_id": notes[0]["id"]}),
    )
    .await;
    assert!(mcp
        .ok("get_document_notes", json!({"id": id}))
        .await
        .as_array()
        .unwrap()
        .is_empty());

    let follow_ups = [
        ("get_document_metadata", json!({"id": id})),
        ("get_document_suggestions", json!({"id": id})),
        ("get_document_history", json!({"id": id})),
        ("get_document_root", json!({"id": id})),
        ("get_document_content", json!({"id": id})),
        ("get_document_thumbnail", json!({"id": id})),
        ("get_document_share_links", json!({"id": id})),
        ("get_documents", json!({"ids": [id]})),
        ("get_selection_data", json!({"documents": [id]})),
        (
            "test_storage_path",
            json!({"path": "{{ title }}", "document": id}),
        ),
        ("download_document", json!({"id": id})),
        ("download_document", json!({"id": id, "as_file": true})),
        ("find_document_pages", json!({"id": id, "query": "invoice"})),
        ("search_documents", json!({"query": "invoice"})),
        ("search_autocomplete", json!({"term": "inv"})),
        ("create_share_link", json!({"document": id})),
        (
            "bulk_edit_documents",
            json!({"documents": [id], "method": "remove_tag", "parameters": {"tag": tag_id}}),
        ),
    ];
    let mut failures = Vec::new();
    for (name, args) in follow_ups {
        if let Err(e) = mcp.call(name, args).await {
            failures.push(e);
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");

    let status = mcp.ok("get_status", json!({})).await;
    let mut version = status["pngx_version"]
        .as_str()
        .unwrap_or_default()
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|part| part.parse::<u32>().ok());
    let zone_ocr = (version.next(), version.next()) >= (Some(3), Some(6));
    if zone_ocr {
        let page = mcp
            .ok("get_ocr_page_image", json!({"id": id, "page": 1}))
            .await;
        let page = page.as_str().unwrap();
        assert!(
            page.ends_with("[image image/png]") || page.ends_with("[image image/jpeg]"),
            "{page}"
        );
        let size: Value = serde_json::from_str(page.lines().next().unwrap()).unwrap();
        let (width, height) = (
            size["width"].as_u64().unwrap(),
            size["height"].as_u64().unwrap(),
        );
        assert!(
            (1200..1300).contains(&width) && (1700..1800).contains(&height),
            "{size}"
        );
        let error = mcp
            .call("get_ocr_page_image", json!({"id": id, "page": 99}))
            .await
            .unwrap_err();
        assert!(error.contains("404"), "{error}");

        let zone = json!({
            "x": width / 10,
            "y": height * 14 / 100,
            "width": width * 70 / 100,
            "height": height * 5 / 100,
            "zone_source_width": width,
            "zone_source_height": height,
        });
        let preview = mcp
            .ok("test_ocr_zone", json!({"document": id, "zone": zone}))
            .await;
        assert!(
            preview["raw_text"]
                .as_str()
                .unwrap()
                .to_lowercase()
                .contains("invoice"),
            "{preview}"
        );

        let template = mcp
            .ok(
                "create_ocr_template",
                json!({
                    "name": format!("template-{run}"),
                    "source_width": width,
                    "source_height": height,
                    "matching_algorithm": 0,
                    "sample_document": id,
                    "zones": [{
                        "name": "Heading",
                        "target": "custom_field",
                        "custom_field": field_id,
                        "x": zone["x"],
                        "y": zone["y"],
                        "width": zone["width"],
                        "height": zone["height"],
                    }],
                }),
            )
            .await;
        let template_id = template["id"].clone();
        assert_eq!(template["zones"][0]["name"], "Heading");
        assert_eq!(
            mcp.ok("get_ocr_template", json!({"id": template_id})).await["source_width"],
            width
        );
        let templates = mcp.ok("list_ocr_templates", json!({})).await;
        assert!(templates["results"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["id"] == template_id));
        let updated = mcp
            .ok(
                "update_ocr_template",
                json!({"id": template_id, "enabled": false, "zones": [{
                    "name": "Heading",
                    "target": "custom_field",
                    "custom_field": field_id,
                    "x": zone["x"],
                    "y": zone["y"],
                    "width": zone["width"],
                    "height": zone["height"],
                    "transform": "uppercase",
                }]}),
            )
            .await;
        assert_eq!(updated["enabled"], false);
        assert_eq!(updated["zones"][0]["transform"], "uppercase");

        let skipped = mcp.ok("run_zone_ocr", json!({"id": id})).await;
        assert_eq!(skipped["result"], "skipped");
        assert_eq!(skipped["reason"], "no_template");
        let queued = mcp
            .ok("run_zone_ocr", json!({"id": id, "template": template_id}))
            .await;
        assert_eq!(queued["result"], "OK");
        wait_for_task(&mut mcp, &queued["task_id"]).await;
        let read = mcp.ok("get_document", json!({"id": id})).await;
        let value = read["custom_fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["field"] == field_id)
            .unwrap_or_else(|| panic!("{read}"))["value"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(value.contains("INVOICE"), "{value}");

        mcp.ok(
            "update_ocr_template",
            json!({"id": template_id, "zones": [{
                "name": "Heading",
                "target": "title",
                "x": zone["x"],
                "y": zone["y"],
                "width": zone["width"],
                "height": zone["height"],
            }]}),
        )
        .await;
        let queued = mcp
            .ok(
                "run_zone_ocr_documents",
                json!({"documents": [id], "template": template_id}),
            )
            .await;
        assert_eq!(queued["result"], "OK");
        wait_for_task(&mut mcp, &queued["task_id"]).await;
        let read = mcp.ok("get_document", json!({"id": id})).await;
        assert!(
            read["title"]
                .as_str()
                .unwrap()
                .to_lowercase()
                .contains("invoice"),
            "{read}"
        );

        let notes = mcp.ok("get_release_notes", json!({})).await;
        assert!(notes["version"].is_string(), "{notes}");
        assert!(notes["releases"].is_array(), "{notes}");
    }

    mcp.ok("delete_document", json!({"id": id})).await;
    let trash = mcp.ok("list_trash", json!({})).await;
    assert!(trash["results"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["id"] == id));
    mcp.ok("empty_trash", json!({"documents": [id]})).await;

    let tools = mcp.request("tools/list", json!({})).await.unwrap();
    let sweep: Vec<&str> = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| {
            t["annotations"]["readOnlyHint"] == json!(true)
                && t["inputSchema"]["required"]
                    .as_array()
                    .is_none_or(|r| r.is_empty())
                && t["name"] != "get_remote_version"
                && t["name"] != "get_release_notes"
                && (zone_ocr || t["name"] != "list_ocr_templates")
        })
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(sweep.len() > 20);
    let mut failures = Vec::new();
    for name in sweep {
        if let Err(e) = mcp.call(name, json!({})).await {
            failures.push(e);
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");

    let resources = mcp.request("resources/list", json!({})).await.unwrap();
    let resources = resources["resources"].as_array().unwrap();
    assert!(!resources.is_empty());
    for resource in resources {
        let res = mcp
            .request("resources/read", json!({"uri": resource["uri"]}))
            .await
            .unwrap();
        assert!(!res["contents"].as_array().unwrap().is_empty());
    }
    mcp.child.kill().await.ok();
}
