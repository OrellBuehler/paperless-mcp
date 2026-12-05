mod common;

use base64::{engine::general_purpose::STANDARD, Engine};
use common::Env;
use paperless_mcp::registry::Item;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

const BYTES: [u8; 7] = [0x52, 0x49, 0x46, 0x46, 0x01, 0x02, 0x03];

fn b64(data: &[u8]) -> String {
    STANDARD.encode(data)
}

fn parse(text: &str) -> Value {
    serde_json::from_str(text).expect("json output")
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

async fn oversized_declared_length(content_type: &str, declared: usize) -> Env {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let content_type = content_type.to_string();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let content_type = content_type.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let mut seen = Vec::new();
                while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => seen.extend_from_slice(&buf[..n]),
                    }
                }
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: {content_type}\r\ncontent-length: {declared}\r\n\r\n"
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&BYTES).await;
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            });
        }
    });
    Env::with(&[("PAPERLESS_URL", &format!("http://{addr}"))]).await
}

#[tokio::test]
async fn download_document_images_returns_image_documents_as_image_content() {
    let env = Env::new().await;
    mock_bytes(
        &env,
        "/api/documents/3/download/",
        Some("image/jpeg"),
        BYTES.to_vec(),
    )
    .await;
    let result = env
        .call("download_document", json!({"id": 3, "original": true}))
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].path, "/api/documents/3/download/");
    assert_eq!(sent[0].raw_query, "original=true");
    assert!(!result.is_error, "{}", result.text);
    assert_eq!(
        result.items,
        vec![Item::Image {
            data: b64(&BYTES),
            mime: "image/jpeg".into()
        }]
    );
}

#[tokio::test]
async fn download_document_images_strips_parameters_from_the_image_content_type() {
    let env = Env::new().await;
    mock_bytes(
        &env,
        "/api/documents/3/download/",
        Some("image/png; charset=binary"),
        BYTES.to_vec(),
    )
    .await;
    let result = env.call("download_document", json!({"id": 3})).await;
    assert_eq!(
        result.items,
        vec![Item::Image {
            data: b64(&BYTES),
            mime: "image/png".into()
        }]
    );
}

#[tokio::test]
async fn download_document_images_returns_the_binary_summary_for_unsupported_image_types_like_tiff()
{
    let env = Env::new().await;
    mock_bytes(
        &env,
        "/api/documents/3/download/",
        Some("image/tiff"),
        BYTES.to_vec(),
    )
    .await;
    let result = env
        .call("download_document", json!({"id": 3, "original": true}))
        .await;
    assert!(matches!(result.items[0], Item::Text(_)));
    let payload = parse(&result.text);
    assert_eq!(payload["content_type"], "image/tiff");
    assert_eq!(payload["size"], BYTES.len());
}

#[tokio::test]
async fn download_document_images_rejects_images_over_the_size_cap() {
    let env = Env::new().await;
    mock_bytes(
        &env,
        "/api/documents/3/download/",
        Some("image/png"),
        vec![0u8; 5 * 1024 * 1024 + 1],
    )
    .await;
    let result = env.call("download_document", json!({"id": 3})).await;
    assert!(result.is_error);
    assert!(result.text.contains("get_document_thumbnail"));
}

#[tokio::test]
async fn download_document_images_rejects_by_content_length_before_reading_the_body() {
    let env = oversized_declared_length("image/png", 6 * 1024 * 1024).await;
    let result = env.call("download_document", json!({"id": 3})).await;
    assert!(result.is_error);
    assert!(result.text.contains("6291456 bytes"), "{}", result.text);
}

#[tokio::test]
async fn download_document_images_keeps_the_binary_summary_for_pdfs() {
    let env = Env::new().await;
    mock_bytes(
        &env,
        "/api/documents/3/download/",
        Some("application/pdf"),
        BYTES.to_vec(),
    )
    .await;
    let result = env.call("download_document", json!({"id": 3})).await;
    let payload = parse(&result.text);
    assert_eq!(payload["content_type"], "application/pdf");
    assert_eq!(payload["size"], BYTES.len());
}

#[tokio::test]
async fn download_document_as_file_returns_a_pdf_as_an_embedded_resource() {
    let env = Env::new().await;
    mock_bytes(
        &env,
        "/api/documents/3/download/",
        Some("application/pdf"),
        BYTES.to_vec(),
    )
    .await;
    let result = env
        .call("download_document", json!({"id": 3, "as_file": true}))
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].path, "/api/documents/3/download/");
    assert_eq!(sent[0].raw_query, "");
    assert!(!result.is_error, "{}", result.text);
    assert_eq!(
        result.items,
        vec![
            Item::Text(json!({"content_type": "application/pdf", "size": BYTES.len()}).to_string()),
            Item::Resource {
                uri: "paperless://documents/3/download".into(),
                mime: "application/pdf".into(),
                blob: b64(&BYTES),
            },
        ]
    );
}

#[tokio::test]
async fn download_document_as_file_downloads_the_original_when_asked_and_strips_content_type_parameters(
) {
    let env = Env::new().await;
    mock_bytes(
        &env,
        "/api/documents/3/download/",
        Some("image/tiff; charset=binary"),
        BYTES.to_vec(),
    )
    .await;
    let result = env
        .call(
            "download_document",
            json!({"id": 3, "original": true, "as_file": true}),
        )
        .await;
    let sent = env.requests().await;
    assert_eq!(sent[0].raw_query, "original=true");
    assert_eq!(
        result.items[1],
        Item::Resource {
            uri: "paperless://documents/3/download?original=true".into(),
            mime: "image/tiff".into(),
            blob: b64(&BYTES),
        }
    );
}

#[tokio::test]
async fn download_document_as_file_falls_back_to_application_octet_stream_when_no_content_type_is_sent(
) {
    let env = Env::new().await;
    mock_bytes(&env, "/api/documents/3/download/", None, BYTES.to_vec()).await;
    let result = env
        .call("download_document", json!({"id": 3, "as_file": true}))
        .await;
    match &result.items[1] {
        Item::Resource { mime, .. } => assert_eq!(mime, "application/octet-stream"),
        other => panic!("expected resource, got {other:?}"),
    }
}

#[tokio::test]
async fn download_document_as_file_still_returns_text_files_as_text_and_supported_images_as_image_content(
) {
    let env = Env::new().await;
    mock_bytes(
        &env,
        "/api/documents/3/download/",
        Some("text/plain"),
        b"hello".to_vec(),
    )
    .await;
    let text = env
        .call("download_document", json!({"id": 3, "as_file": true}))
        .await;
    assert_eq!(parse(&text.text)["content"], "hello");

    let env = Env::new().await;
    mock_bytes(
        &env,
        "/api/documents/3/download/",
        Some("image/png"),
        BYTES.to_vec(),
    )
    .await;
    let img = env
        .call("download_document", json!({"id": 3, "as_file": true}))
        .await;
    assert_eq!(
        img.items,
        vec![Item::Image {
            data: b64(&BYTES),
            mime: "image/png".into()
        }]
    );
}

#[tokio::test]
async fn download_document_as_file_rejects_files_over_the_size_cap() {
    let env = Env::new().await;
    mock_bytes(
        &env,
        "/api/documents/3/download/",
        Some("application/pdf"),
        vec![0u8; 10 * 1024 * 1024 + 1],
    )
    .await;
    let result = env
        .call("download_document", json!({"id": 3, "as_file": true}))
        .await;
    assert!(result.is_error);
    assert!(result.text.contains("10485761 bytes"));
    assert!(result.text.contains("get_document"));
}

#[tokio::test]
async fn download_document_as_file_rejects_by_content_length_before_reading_the_body() {
    let env = oversized_declared_length("application/pdf", 11 * 1024 * 1024).await;
    let result = env
        .call("download_document", json!({"id": 3, "as_file": true}))
        .await;
    assert!(result.is_error);
    assert!(result.text.contains("11534336 bytes"), "{}", result.text);
}
