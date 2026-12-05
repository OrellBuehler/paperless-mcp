mod common;

use base64::{engine::general_purpose::STANDARD, Engine};
use common::Env;
use paperless_mcp::pdf;
use paperless_mcp::registry::Item;
use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

const BYTES: [u8; 7] = [0x52, 0x49, 0x46, 0x46, 0x01, 0x02, 0x03];

fn parse(text: &str) -> Value {
    serde_json::from_str(text).expect("json output")
}

fn build(objs: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (n, body) in objs {
        offsets.push(out.len());
        out.extend(format!("{n} 0 obj\n").as_bytes());
        out.extend(body);
        out.extend(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objs.len() + 1
        )
        .as_bytes(),
    );
    out
}

fn make_pdf(texts: &[&str]) -> Vec<u8> {
    let n = texts.len() as u32;
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + i * 2)).collect();
    let mut objs = vec![
        (1, b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()),
        (
            2,
            format!(
                "<< /Type /Pages /Kids [{}] /Count {n} /MediaBox [0 0 300 300] >>",
                kids.join(" ")
            )
            .into_bytes(),
        ),
        (
            3,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        ),
    ];
    for (i, text) in texts.iter().enumerate() {
        let page = 4 + i as u32 * 2;
        let content = format!("BT /F1 12 Tf 20 150 Td ({text}) Tj ET");
        objs.push((
            page,
            format!(
                "<< /Type /Page /Parent 2 0 R /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> >>",
                page + 1
            )
            .into_bytes(),
        ));
        objs.push((
            page + 1,
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            )
            .into_bytes(),
        ));
    }
    build(&objs)
}

fn texts_of(bytes: &[u8]) -> Vec<String> {
    pdf::page_texts(bytes)
        .unwrap()
        .iter()
        .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

async fn mock_bytes(env: &Env, route: &str, content_type: Option<&str>, body: Vec<u8>) {
    let mut template = ResponseTemplate::new(200).set_body_bytes(body);
    if let Some(ct) = content_type {
        template = template.insert_header("content-type", ct);
    }
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(template)
        .mount(&env.server)
        .await;
}

async fn mock_pdf(env: &Env, route: &str, bytes: Vec<u8>) {
    mock_bytes(env, route, Some("application/pdf"), bytes).await;
}

#[tokio::test]
async fn registers_every_document_tool() {
    let env = Env::new().await;
    let names = env.registry().names();
    for name in [
        "get_document_history",
        "get_document_thumbnail",
        "get_document_ai_suggestions",
        "get_document_root",
        "upload_document_version",
        "set_document_version_label",
        "delete_document_version",
        "get_selection_data",
        "bulk_download_documents",
        "extract_document_pages",
        "find_document_pages",
        "test_storage_path",
        "rotate_documents",
        "merge_documents",
        "merge_documents_as_versions",
        "edit_pdf_document",
        "remove_document_password",
        "reprocess_documents",
    ] {
        assert!(names.contains(&name), "{name} not registered");
    }
}

#[tokio::test]
async fn extract_document_pages_writes_the_requested_pages_in_order() {
    let env = Env::new().await;
    mock_pdf(
        &env,
        "/api/documents/5/download/",
        make_pdf(&["page one", "page two", "page three"]),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("out.pdf");
    let result = env
        .call(
            "extract_document_pages",
            json!({"id": 5, "pages": [3, 1], "output_path": output.to_str().unwrap()}),
        )
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].path, "/api/documents/5/download/");
    assert_eq!(sent[0].raw_query, "");
    assert!(!result.is_error, "{}", result.text);
    let data = parse(&result.text);
    assert_eq!(data["path"], output.to_str().unwrap());
    assert_eq!(data["pages"], json!([3, 1]));
    assert_eq!(data["total_pages"], 3);
    let written = std::fs::read(&output).unwrap();
    assert_eq!(data["bytes"], written.len());
    assert_eq!(pdf::page_count(&written).unwrap(), 2);
    assert_eq!(texts_of(&written), ["page three", "page one"]);
}

#[tokio::test]
async fn extract_document_pages_passes_the_original_flag() {
    let env = Env::new().await;
    mock_pdf(&env, "/api/documents/9/download/", make_pdf(&["only page"])).await;
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("orig.pdf");
    let result = env
        .call(
            "extract_document_pages",
            json!({"id": 9, "pages": [1], "output_path": output.to_str().unwrap(), "original": true}),
        )
        .await;
    assert!(!result.is_error, "{}", result.text);
    let sent = env.requests().await;
    assert_eq!(sent[0].path, "/api/documents/9/download/");
    assert_eq!(sent[0].raw_query, "original=true");
}

#[tokio::test]
async fn extract_document_pages_errors_on_out_of_range_pages() {
    let env = Env::new().await;
    mock_pdf(
        &env,
        "/api/documents/5/download/",
        make_pdf(&["page one", "page two"]),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("bad.pdf");
    let result = env
        .call(
            "extract_document_pages",
            json!({"id": 5, "pages": [1, 4], "output_path": output.to_str().unwrap()}),
        )
        .await;
    assert!(result.is_error);
    assert!(result.text.contains("out of range: 4"), "{}", result.text);
    assert!(!output.exists());
}

#[tokio::test]
async fn extract_document_pages_errors_on_non_pdf_content() {
    let env = Env::new().await;
    mock_bytes(
        &env,
        "/api/documents/5/download/",
        Some("text/plain"),
        b"hello".to_vec(),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("nope.pdf");
    let result = env
        .call(
            "extract_document_pages",
            json!({"id": 5, "pages": [1], "output_path": output.to_str().unwrap()}),
        )
        .await;
    assert!(result.is_error);
    assert!(result.text.contains("not a PDF"), "{}", result.text);
}

#[tokio::test]
async fn find_document_pages_returns_matching_pages_with_snippets() {
    let env = Env::new().await;
    mock_pdf(
        &env,
        "/api/documents/7/download/",
        make_pdf(&[
            "Invoice from ACME Corp",
            "Total amount 42.50 CHF",
            "Terms and conditions apply",
        ]),
    )
    .await;
    let result = env
        .call(
            "find_document_pages",
            json!({"id": 7, "query": "Total Amount"}),
        )
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].path, "/api/documents/7/download/");
    assert_eq!(sent[0].raw_query, "");
    assert!(!result.is_error, "{}", result.text);
    let data = parse(&result.text);
    assert_eq!(data["total_pages"], 3);
    let matches = data["matches"].as_array().unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0]["page"], 2);
    assert!(matches[0]["snippet"]
        .as_str()
        .unwrap()
        .contains("total amount 42.50"));
}

#[tokio::test]
async fn find_document_pages_returns_no_matches_for_absent_text() {
    let env = Env::new().await;
    mock_pdf(
        &env,
        "/api/documents/7/download/",
        make_pdf(&["page one", "page two"]),
    )
    .await;
    let result = env
        .call(
            "find_document_pages",
            json!({"id": 7, "query": "nonexistent"}),
        )
        .await;
    assert_eq!(parse(&result.text)["matches"], json!([]));
}

#[tokio::test]
async fn get_document_thumbnail_returns_the_thumbnail_as_base64_image_content() {
    let env = Env::new().await;
    mock_bytes(
        &env,
        "/api/documents/7/thumb/",
        Some("image/webp"),
        BYTES.to_vec(),
    )
    .await;
    let result = env.call("get_document_thumbnail", json!({"id": 7})).await;
    assert_eq!(env.requests().await[0].path, "/api/documents/7/thumb/");
    assert!(!result.is_error, "{}", result.text);
    assert_eq!(
        result.items,
        vec![Item::Image {
            data: STANDARD.encode(BYTES),
            mime: "image/webp".into()
        }]
    );
}

#[tokio::test]
async fn get_document_thumbnail_uses_the_response_content_type_for_older_png_thumbnails() {
    let env = Env::new().await;
    mock_bytes(
        &env,
        "/api/documents/7/thumb/",
        Some("image/png; charset=binary"),
        BYTES.to_vec(),
    )
    .await;
    let result = env.call("get_document_thumbnail", json!({"id": 7})).await;
    assert_eq!(
        result.items,
        vec![Item::Image {
            data: STANDARD.encode(BYTES),
            mime: "image/png".into()
        }]
    );
}

#[tokio::test]
async fn get_document_thumbnail_falls_back_to_image_webp_when_no_content_type_is_sent() {
    let env = Env::new().await;
    mock_bytes(&env, "/api/documents/7/thumb/", None, BYTES.to_vec()).await;
    let result = env.call("get_document_thumbnail", json!({"id": 7})).await;
    assert_eq!(
        result.items,
        vec![Item::Image {
            data: STANDARD.encode(BYTES),
            mime: "image/webp".into()
        }]
    );
}

#[tokio::test]
async fn get_document_thumbnail_returns_an_error_on_non_2xx() {
    let env = Env::new().await;
    env.mock_text("GET", "/api/documents/7/thumb/", 404, "nope")
        .await;
    let result = env.call("get_document_thumbnail", json!({"id": 7})).await;
    assert!(result.is_error);
    assert!(result.text.contains("404"), "{}", result.text);
}

async fn last_request(env: &Env) -> common::Request {
    env.requests().await.pop().expect("a request")
}

#[tokio::test]
async fn get_document_history_root_and_ai_suggestions_read_their_routes() {
    let env = Env::new().await;
    for route in ["history", "root", "ai_suggestions"] {
        env.mock_json(
            "GET",
            &format!("/api/documents/5/{route}/"),
            200,
            json!({"r": route}),
        )
        .await;
    }
    for (tool, route) in [
        ("get_document_history", "history"),
        ("get_document_root", "root"),
        ("get_document_ai_suggestions", "ai_suggestions"),
    ] {
        let res = env.call(tool, json!({"id": 5})).await;
        assert_eq!(parse(&res.text), json!({"r": route}));
        assert_eq!(
            last_request(&env).await.path,
            format!("/api/documents/5/{route}/")
        );
    }
}

#[tokio::test]
async fn delete_document_version_deletes_the_nested_version_route() {
    let env = Env::new().await;
    env.mock_json(
        "DELETE",
        "/api/documents/5/versions/2/",
        200,
        json!({"ok": true}),
    )
    .await;
    env.call("delete_document_version", json!({"id": 5, "version_id": 2}))
        .await;
    let sent = last_request(&env).await;
    assert_eq!(sent.path, "/api/documents/5/versions/2/");
    assert_eq!(sent.method, "DELETE");
}

#[tokio::test]
async fn set_document_version_label_patches_the_nested_version_route() {
    let env = Env::new().await;
    env.mock_json(
        "PATCH",
        "/api/documents/5/versions/2/",
        200,
        json!({"ok": true}),
    )
    .await;
    env.call(
        "set_document_version_label",
        json!({"id": 5, "version_id": 2, "version_label": "signed"}),
    )
    .await;
    let sent = last_request(&env).await;
    assert_eq!(sent.path, "/api/documents/5/versions/2/");
    assert_eq!(sent.method, "PATCH");
    assert_eq!(sent.json(), json!({"version_label": "signed"}));
}

#[tokio::test]
async fn test_storage_path_posts_the_template_and_target_document() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/storage_paths/test/", 200, json!("x"))
        .await;
    env.call(
        "test_storage_path",
        json!({"path": "{created_year}/{title}", "document": 4}),
    )
    .await;
    let sent = last_request(&env).await;
    assert_eq!(sent.path, "/api/storage_paths/test/");
    assert_eq!(
        sent.json(),
        json!({"path": "{created_year}/{title}", "document": 4})
    );
}

#[tokio::test]
async fn rotate_documents_posts_to_the_dedicated_rotate_endpoint() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/documents/rotate/", 200, json!({"ok": true}))
        .await;
    env.call("rotate_documents", json!({"documents": [1], "degrees": 90}))
        .await;
    let sent = last_request(&env).await;
    assert_eq!(sent.path, "/api/documents/rotate/");
    assert_eq!(sent.json(), json!({"documents": [1], "degrees": 90}));
}

#[tokio::test]
async fn merge_documents_posts_to_the_dedicated_merge_endpoint() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/documents/merge/", 200, json!({"ok": true}))
        .await;
    env.call(
        "merge_documents",
        json!({"documents": [1, 2], "delete_originals": true}),
    )
    .await;
    let sent = last_request(&env).await;
    assert_eq!(sent.path, "/api/documents/merge/");
    assert_eq!(
        sent.json(),
        json!({"documents": [1, 2], "delete_originals": true})
    );
}

#[tokio::test]
async fn rotate_documents_forwards_excluded_documents_for_select_all_requests() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/documents/rotate/", 200, json!({"ok": true}))
        .await;
    env.call(
        "rotate_documents",
        json!({
            "all": true,
            "filters": {"tags__id__all": [3]},
            "excluded_documents": [8, 9],
            "degrees": 180,
        }),
    )
    .await;
    let sent = last_request(&env).await;
    assert_eq!(sent.path, "/api/documents/rotate/");
    assert_eq!(
        sent.json(),
        json!({
            "all": true,
            "filters": {"tags__id__all": [3]},
            "excluded_documents": [8, 9],
            "degrees": 180,
        })
    );
}

#[tokio::test]
async fn merge_documents_as_versions_posts_to_the_merge_as_versions_endpoint() {
    let env = Env::new().await;
    env.mock_json(
        "POST",
        "/api/documents/merge_as_versions/",
        200,
        json!({"result": "OK", "task_id": "t-9"}),
    )
    .await;
    let res = env
        .call(
            "merge_documents_as_versions",
            json!({"documents": [10, 11], "root_document_id": 10, "version_label": "signed"}),
        )
        .await;
    let sent = last_request(&env).await;
    assert_eq!(sent.path, "/api/documents/merge_as_versions/");
    assert_eq!(sent.method, "POST");
    assert_eq!(
        sent.json(),
        json!({"documents": [10, 11], "root_document_id": 10, "version_label": "signed"})
    );
    assert_eq!(parse(&res.text), json!({"result": "OK", "task_id": "t-9"}));
}

#[tokio::test]
async fn merge_documents_as_versions_omits_version_label_when_not_given() {
    let env = Env::new().await;
    env.mock_json(
        "POST",
        "/api/documents/merge_as_versions/",
        200,
        json!({"ok": true}),
    )
    .await;
    env.call(
        "merge_documents_as_versions",
        json!({"documents": [10, 11, 12], "root_document_id": 11}),
    )
    .await;
    assert_eq!(
        last_request(&env).await.json(),
        json!({"documents": [10, 11, 12], "root_document_id": 11})
    );
}

#[tokio::test]
async fn reprocess_documents_forwards_remote_ocr() {
    let env = Env::new().await;
    env.mock_json(
        "POST",
        "/api/documents/reprocess/",
        200,
        json!({"ok": true}),
    )
    .await;
    env.call(
        "reprocess_documents",
        json!({"documents": [1, 2], "remote_ocr": true}),
    )
    .await;
    let sent = last_request(&env).await;
    assert_eq!(sent.path, "/api/documents/reprocess/");
    assert_eq!(
        sent.json(),
        json!({"documents": [1, 2], "remote_ocr": true})
    );
}

#[tokio::test]
async fn get_selection_data_posts_the_document_list() {
    let env = Env::new().await;
    env.mock_json(
        "POST",
        "/api/documents/selection_data/",
        200,
        json!({"ok": true}),
    )
    .await;
    env.call("get_selection_data", json!({"documents": [1, 2, 3]}))
        .await;
    let sent = last_request(&env).await;
    assert_eq!(sent.path, "/api/documents/selection_data/");
    assert_eq!(sent.json(), json!({"documents": [1, 2, 3]}));
}

#[tokio::test]
async fn edit_pdf_and_remove_password_post_their_bodies() {
    let env = Env::new().await;
    env.mock_json("POST", "/api/documents/edit_pdf/", 200, json!({"ok": 1}))
        .await;
    env.mock_json(
        "POST",
        "/api/documents/remove_password/",
        200,
        json!({"ok": 2}),
    )
    .await;
    let ops = json!([{"page": 2, "rotate": 90}, {"page": 1}]);
    let res = env
        .call(
            "edit_pdf_document",
            json!({"documents": [3], "operations": ops, "update_document": true}),
        )
        .await;
    assert_eq!(parse(&res.text), json!({"ok": 1}));
    assert_eq!(
        last_request(&env).await.json(),
        json!({"documents": [3], "operations": ops, "update_document": true})
    );
    env.call(
        "remove_document_password",
        json!({"documents": [3], "password": "pw", "delete_original": false}),
    )
    .await;
    assert_eq!(
        last_request(&env).await.json(),
        json!({"documents": [3], "password": "pw", "delete_original": false})
    );
}

#[tokio::test]
async fn bulk_download_documents_writes_the_zip_to_disk() {
    let env = Env::new().await;
    Mock::given(method("POST"))
        .and(path("/api/documents/bulk_download/"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/zip")
                .set_body_bytes(vec![1u8, 2, 3, 4, 5]),
        )
        .mount(&env.server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("docs.zip");
    let result = env
        .call(
            "bulk_download_documents",
            json!({
                "documents": [1, 2],
                "output_path": output.to_str().unwrap(),
                "content": "originals",
                "compression": "none",
                "follow_formatting": true,
            }),
        )
        .await;
    assert!(!result.is_error, "{}", result.text);
    assert_eq!(
        parse(&result.text),
        json!({"path": output.to_str().unwrap(), "bytes": 5, "documents": 2})
    );
    assert_eq!(std::fs::read(&output).unwrap(), vec![1, 2, 3, 4, 5]);
    let sent = last_request(&env).await;
    assert_eq!(
        sent.json(),
        json!({"documents": [1, 2], "content": "originals", "compression": "none", "follow_formatting": true})
    );
}

#[tokio::test]
async fn bulk_download_documents_reports_upstream_errors_without_writing() {
    let env = Env::new().await;
    env.mock_text("POST", "/api/documents/bulk_download/", 400, "bad ids")
        .await;
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("docs.zip");
    let result = env
        .call(
            "bulk_download_documents",
            json!({"documents": [1], "output_path": output.to_str().unwrap()}),
        )
        .await;
    assert!(result.is_error);
    assert_eq!(result.text, "Error: 400 Bad Request: bad ids");
    assert!(!output.exists());
}

#[tokio::test]
async fn upload_document_version_posts_the_file_and_label() {
    let env = Env::new().await;
    env.mock_json(
        "POST",
        "/api/documents/5/update_version/",
        200,
        json!({"task": "abc"}),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("new.pdf");
    std::fs::write(&file, b"file-bytes").unwrap();
    let result = env
        .call(
            "upload_document_version",
            json!({"id": 5, "file_path": file.to_str().unwrap(), "version_label": "v2"}),
        )
        .await;
    assert!(!result.is_error, "{}", result.text);
    assert_eq!(parse(&result.text), json!({"task": "abc"}));
    let sent = last_request(&env).await;
    assert!(sent.headers["content-type"].starts_with("multipart/form-data"));
    assert!(sent
        .body
        .contains("name=\"document\"; filename=\"new.pdf\""));
    assert!(sent.body.contains("file-bytes"));
    assert!(sent.body.contains("name=\"version_label\"\r\n\r\nv2"));
}

#[tokio::test]
async fn upload_document_version_accepts_an_empty_reply_and_reports_failures() {
    let env = Env::new().await;
    Mock::given(method("POST"))
        .and(path("/api/documents/5/update_version/"))
        .respond_with(ResponseTemplate::new(202))
        .up_to_n_times(1)
        .mount(&env.server)
        .await;
    env.mock_text("POST", "/api/documents/5/update_version/", 403, "denied")
        .await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("new.pdf");
    std::fs::write(&file, b"x").unwrap();
    let args = json!({"id": 5, "file_path": file.to_str().unwrap()});
    let first = env.call("upload_document_version", args.clone()).await;
    assert_eq!(parse(&first.text), json!({"status": "accepted"}));
    let second = env.call("upload_document_version", args).await;
    assert!(second.is_error);
    assert_eq!(second.text, "Error: 403: denied");
    let missing = env
        .call(
            "upload_document_version",
            json!({"id": 5, "file_path": dir.path().join("none.pdf").to_str().unwrap()}),
        )
        .await;
    assert!(missing.is_error);
    assert!(
        missing
            .text
            .starts_with("Error: ENOENT: no such file or directory, open"),
        "{}",
        missing.text
    );
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/pdf/{name}.pdf",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

#[tokio::test]
async fn find_document_pages_reads_pdfs_encrypted_with_an_empty_user_password() {
    for name in [
        "encrypted-rc4-128",
        "encrypted-aes-128",
        "encrypted-aes-256",
        "encrypted-inline-aes-256",
    ] {
        let env = Env::new().await;
        mock_pdf(&env, "/api/documents/7/download/", fixture(name)).await;
        let result = env
            .call("find_document_pages", json!({"id": 7, "query": "Beta"}))
            .await;
        assert!(!result.is_error, "{name}: {}", result.text);
        assert_eq!(
            parse(&result.text),
            json!({"query": "Beta", "total_pages": 3, "matches": [{"page": 2, "snippet": "beta two"}]}),
            "{name}"
        );
    }
}

#[tokio::test]
async fn find_document_pages_fails_for_pdfs_that_need_a_password() {
    for name in [
        "encrypted-aes-256-user-password",
        "encrypted-inline-aes-256-user-password",
    ] {
        let env = Env::new().await;
        mock_pdf(&env, "/api/documents/7/download/", fixture(name)).await;
        let result = env
            .call("find_document_pages", json!({"id": 7, "query": "beta"}))
            .await;
        assert!(result.is_error);
        assert_eq!(
            result.text, "PasswordException: No password given",
            "{name}"
        );
    }
}

#[tokio::test]
async fn extract_document_pages_refuses_encrypted_pdfs_like_pdf_lib() {
    let env = Env::new().await;
    mock_pdf(
        &env,
        "/api/documents/5/download/",
        fixture("encrypted-aes-256"),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("out.pdf");
    let result = env
        .call(
            "extract_document_pages",
            json!({"id": 5, "pages": [1], "output_path": output.to_str().unwrap()}),
        )
        .await;
    assert!(result.is_error);
    assert!(
        result
            .text
            .starts_with("Error: Input document to `PDFDocument.load` is encrypted."),
        "{}",
        result.text
    );
    assert!(!output.exists());
}
