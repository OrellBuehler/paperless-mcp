mod common;

use common::Env;
use paperless_mcp::paperless::client::{ClientOptions, Form, Http, Init, PaperlessClient};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, ResponseTemplate};

fn client_at(
    url: &str,
    token: &str,
    version: &str,
    timeout_ms: u64,
    max_retries: u32,
    base_delay_ms: u64,
) -> PaperlessClient {
    PaperlessClient::new(
        url,
        token,
        version,
        ClientOptions {
            timeout_ms,
            max_retries,
            base_delay_ms,
        },
        Arc::new(Http::default()),
    )
}

fn client(env: &Env, token: &str, version: &str) -> PaperlessClient {
    client_at(&env.server.uri(), token, version, 0, 0, 1)
}

fn with_options(
    env: &Env,
    version: &str,
    timeout_ms: u64,
    max_retries: u32,
    base_delay_ms: u64,
) -> PaperlessClient {
    client_at(
        &env.server.uri(),
        "t",
        version,
        timeout_ms,
        max_retries,
        base_delay_ms,
    )
}

fn header<'a>(req: &'a common::Request, name: &str) -> Option<&'a str> {
    req.headers.get(name).map(String::as_str)
}

async fn mock_any(env: &Env, template: ResponseTemplate) {
    Mock::given(wiremock::matchers::any())
        .respond_with(template)
        .mount(&env.server)
        .await;
}

async fn mock_once(env: &Env, template: ResponseTemplate) {
    Mock::given(wiremock::matchers::any())
        .respond_with(template)
        .up_to_n_times(1)
        .mount(&env.server)
        .await;
}

fn slow() -> ResponseTemplate {
    ResponseTemplate::new(200)
        .set_body_json(json!({}))
        .set_delay(Duration::from_secs(5))
}

#[derive(Clone)]
enum Script {
    Drop,
    Hang,
    Send(Vec<(u64, Vec<u8>)>),
}

struct Raw {
    url: String,
    hits: Arc<AtomicUsize>,
}

async fn raw_server(scripts: Vec<Script>) -> Raw {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let idx = counter.fetch_add(1, Ordering::SeqCst);
            let script = scripts[idx.min(scripts.len() - 1)].clone();
            tokio::spawn(async move {
                if matches!(script, Script::Drop) {
                    return;
                }
                let mut buf = Vec::new();
                let mut chunk = [0u8; 1024];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                match script {
                    Script::Drop => {}
                    Script::Hang => tokio::time::sleep(Duration::from_secs(30)).await,
                    Script::Send(chunks) => {
                        for (delay, bytes) in chunks {
                            tokio::time::sleep(Duration::from_millis(delay)).await;
                            if stream.write_all(&bytes).await.is_err() {
                                return;
                            }
                            let _ = stream.flush().await;
                        }
                    }
                }
            });
        }
    });
    Raw { url, hits }
}

fn http_json(body: &str) -> Script {
    Script::Send(vec![(
        0,
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )
        .into_bytes(),
    )])
}

#[tokio::test]
async fn calls_base_url_plus_path_with_the_token_header() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/status/", 200, json!({"ok": true}))
        .await;
    let c = client(&env, "tok-1", "9");
    assert_eq!(
        c.fetch("/api/status/", Init::new()).await.unwrap(),
        json!({"ok": true})
    );
    let sent = env.requests().await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].method, "GET");
    assert_eq!(sent[0].path, "/api/status/");
    assert_eq!(header(&sent[0], "authorization"), Some("Token tok-1"));
}

#[tokio::test]
async fn sets_json_content_type_for_string_bodies() {
    let env = Env::new().await;
    env.mock_json("PATCH", "/x", 200, json!({})).await;
    client(&env, "t", "9")
        .fetch("/x", Init::new().method("PATCH").text("{}"))
        .await
        .unwrap();
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "PATCH");
    assert_eq!(header(&sent[0], "content-type"), Some("application/json"));
    assert_eq!(sent[0].body, "{}");
}

#[tokio::test]
async fn does_not_set_json_content_type_for_form_bodies() {
    let env = Env::new().await;
    env.mock_json("POST", "/x", 200, json!({})).await;
    client(&env, "t", "9")
        .upload("/x", Form::new().text("title", "x"), "POST")
        .await
        .unwrap();
    let sent = env.requests().await;
    let content_type = header(&sent[0], "content-type").unwrap();
    assert!(
        content_type.starts_with("multipart/form-data; boundary="),
        "{content_type}"
    );
    assert_ne!(content_type, "application/json");
}

#[tokio::test]
async fn returns_success_true_on_204() {
    let env = Env::new().await;
    mock_any(&env, ResponseTemplate::new(204)).await;
    let out = client(&env, "t", "9")
        .fetch("/x", Init::new().method("DELETE"))
        .await
        .unwrap();
    assert_eq!(out, json!({"success": true}));
    assert_eq!(env.requests().await[0].method, "DELETE");
}

#[tokio::test]
async fn throws_status_status_text_and_body_on_error() {
    let env = Env::new().await;
    env.mock_text("GET", "/x", 403, "nope").await;
    let err = client(&env, "t", "9")
        .fetch("/x", Init::new())
        .await
        .unwrap_err();
    assert!(
        err.message.contains("403 Forbidden: nope"),
        "{}",
        err.message
    );
}

#[tokio::test]
async fn calls_on_unauthorized_only_on_401() {
    let env = Env::new().await;
    env.mock_json("GET", "/forbidden", 403, json!({})).await;
    env.mock_json("GET", "/unauthorized", 401, json!({})).await;
    let c = client(&env, "t", "9");
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    c.set_on_unauthorized(Some(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    })));
    let err = c.fetch("/forbidden", Init::new()).await.unwrap_err();
    assert!(err.message.contains("403"), "{}", err.message);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let err = c.fetch("/unauthorized", Init::new()).await.unwrap_err();
    assert!(err.message.contains("401 Unauthorized"), "{}", err.message);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn strips_trailing_slashes_from_base_url() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/status/", 200, json!({})).await;
    let c = client_at(&format!("{}///", env.server.uri()), "t", "9", 0, 0, 1);
    c.fetch("/api/status/", Init::new()).await.unwrap();
    assert_eq!(env.requests().await[0].path, "/api/status/");
}

#[tokio::test]
async fn fetch_all_pages_follows_pagination_until_next_is_null() {
    let env = Env::new().await;
    Mock::given(method("GET"))
        .and(path("/api/documents/"))
        .and(query_param("page", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"count": 2, "next": "x", "previous": null, "results": [{"id": 1}]}),
        ))
        .mount(&env.server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/documents/"))
        .and(query_param("page", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"count": 2, "next": null, "previous": null, "results": [{"id": 2}]}),
        ))
        .mount(&env.server)
        .await;
    let all = client(&env, "t", "9")
        .fetch_all_pages("/api/documents/")
        .await
        .unwrap();
    assert_eq!(all, vec![json!({"id": 1}), json!({"id": 2})]);
    let sent = env.requests().await;
    assert_eq!(sent.len(), 2);
    assert!(
        sent[0].raw_query.contains("page=1&page_size=100"),
        "{}",
        sent[0].raw_query
    );
    assert!(sent[0].path == "/api/documents/");
    assert!(
        sent[1].raw_query.contains("page=2"),
        "{}",
        sent[1].raw_query
    );
}

#[tokio::test]
async fn fetch_all_pages_uses_ampersand_when_the_path_already_has_a_query() {
    let env = Env::new().await;
    env.mock_json(
        "GET",
        "/api/documents/",
        200,
        json!({"count": 1, "next": null, "previous": null, "results": [{"id": 1}]}),
    )
    .await;
    client(&env, "t", "9")
        .fetch_all_pages("/api/documents/?ordering=-created")
        .await
        .unwrap();
    let sent = env.requests().await;
    assert!(
        sent[0].raw_query.contains("&page=1&page_size=100"),
        "{}",
        sent[0].raw_query
    );
    assert_eq!(sent[0].param("ordering"), Some("-created"));
}

#[tokio::test]
async fn fetch_all_pages_reports_malformed_replies_like_the_spread_in_node() {
    let cases: Vec<(Value, Result<Vec<Value>, &str>)> = vec![
        (
            json!({"count": 1}),
            Err("data.results is not iterable (cannot read property undefined)"),
        ),
        (
            json!({"results": null}),
            Err("data.results is not iterable (cannot read property null)"),
        ),
        (
            Value::Null,
            Err("Cannot read properties of null (reading 'results')"),
        ),
        (
            json!(5),
            Err("data.results is not iterable (cannot read property undefined)"),
        ),
        (
            json!("x"),
            Err("data.results is not iterable (cannot read property undefined)"),
        ),
        (
            json!([]),
            Err("data.results is not iterable (cannot read property undefined)"),
        ),
        (
            json!({"results": 5}),
            Err("Spread syntax requires ...iterable[Symbol.iterator] to be a function"),
        ),
        (
            json!({"results": {"a": 1}}),
            Err("Spread syntax requires ...iterable[Symbol.iterator] to be a function"),
        ),
        (
            json!({"results": true}),
            Err("Spread syntax requires ...iterable[Symbol.iterator] to be a function"),
        ),
        (
            json!({"results": "a\u{1F600}"}),
            Ok(vec![json!("a"), json!("\u{1F600}")]),
        ),
    ];
    for (reply, expected) in cases {
        let env = Env::new().await;
        env.mock_json("GET", "/api/documents/", 200, reply.clone())
            .await;
        let got = client(&env, "t", "9")
            .fetch_all_pages("/api/documents/")
            .await;
        match (got, expected) {
            (Ok(items), Ok(want)) => assert_eq!(items, want, "{reply}"),
            (Err(e), Err(want)) => {
                assert_eq!(e.name, "TypeError", "{reply}");
                assert_eq!(e.message, want, "{reply}");
            }
            (got, want) => panic!("{reply}: {got:?} vs {want:?}"),
        }
    }
}

#[tokio::test]
async fn upload_posts_a_form_with_the_token_and_no_json_content_type() {
    let env = Env::new().await;
    env.mock_json(
        "POST",
        "/api/documents/post_document/",
        200,
        json!({"task": "t1"}),
    )
    .await;
    let res = client(&env, "tok", "9")
        .upload(
            "/api/documents/post_document/",
            Form::new().text("title", "x"),
            "POST",
        )
        .await
        .unwrap();
    assert!(res.ok());
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].path, "/api/documents/post_document/");
    assert_eq!(header(&sent[0], "authorization"), Some("Token tok"));
    let content_type = header(&sent[0], "content-type").unwrap();
    assert!(
        content_type.starts_with("multipart/form-data"),
        "{content_type}"
    );
    assert!(sent[0].body.contains("name=\"title\""));
    assert!(sent[0].body.contains("\r\n\r\nx\r\n"));
}

#[tokio::test]
async fn download_returns_the_raw_response() {
    let env = Env::new().await;
    Mock::given(method("GET"))
        .and(path("/api/documents/1/download/"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/pdf")
                .set_body_bytes(b"%PDF".to_vec()),
        )
        .mount(&env.server)
        .await;
    let res = client(&env, "tok", "9")
        .download("/api/documents/1/download/", Init::new())
        .await
        .unwrap();
    assert!(res.ok());
    assert_eq!(res.status(), 200);
    assert_eq!(
        res.header("content-type").as_deref(),
        Some("application/pdf")
    );
    assert_eq!(res.bytes().await.unwrap(), b"%PDF".to_vec());
    assert_eq!(env.requests().await[0].path, "/api/documents/1/download/");
}

#[tokio::test]
async fn download_forwards_method_and_body_for_post_downloads() {
    let env = Env::new().await;
    env.mock_text("POST", "/api/documents/bulk_download/", 200, "zip")
        .await;
    client(&env, "tok", "9")
        .download(
            "/api/documents/bulk_download/",
            Init::new()
                .method("POST")
                .text(serde_json::to_string(&json!({"documents": [1]})).unwrap()),
        )
        .await
        .unwrap();
    let sent = env.requests().await;
    assert_eq!(sent[0].method, "POST");
    assert_eq!(header(&sent[0], "content-type"), Some("application/json"));
    assert_eq!(sent[0].json(), json!({"documents": [1]}));
}

#[tokio::test]
async fn pins_the_accept_header_to_v9_by_default() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/tasks/", 200, json!({})).await;
    env.client()
        .fetch("/api/tasks/", Init::new())
        .await
        .unwrap();
    assert_eq!(
        header(&env.requests().await[0], "accept"),
        Some("application/json; version=9")
    );
}

#[tokio::test]
async fn honours_an_explicit_version() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/tasks/", 200, json!({})).await;
    client(&env, "tok", "10")
        .fetch("/api/tasks/", Init::new())
        .await
        .unwrap();
    assert_eq!(
        header(&env.requests().await[0], "accept"),
        Some("application/json; version=10")
    );
}

#[tokio::test]
async fn omits_the_accept_header_when_the_version_is_empty() {
    let env = Env::new().await;
    env.mock_json("GET", "/api/tasks/", 200, json!({})).await;
    client(&env, "tok", "")
        .fetch("/api/tasks/", Init::new())
        .await
        .unwrap();
    let sent = env.requests().await;
    let accept = header(&sent[0], "accept");
    assert!(
        accept.is_none() || !accept.unwrap().contains("version="),
        "{accept:?}"
    );
}

#[tokio::test]
async fn lets_a_per_request_accept_header_override_the_pinned_version() {
    let env = Env::new().await;
    mock_any(&env, ResponseTemplate::new(200).set_body_json(json!({}))).await;
    let c = client(&env, "tok", "10");
    c.fetch(
        "/api/saved_views/",
        Init::new()
            .method("POST")
            .text("{}")
            .header("Accept", "application/json; version=9"),
    )
    .await
    .unwrap();
    c.download(
        "/api/documents/1/download/",
        Init::new().header("Accept", "application/json; version=9"),
    )
    .await
    .unwrap();
    let sent = env.requests().await;
    assert_eq!(sent.len(), 2);
    for req in sent {
        assert_eq!(header(&req, "accept"), Some("application/json; version=9"));
    }
}

#[tokio::test]
async fn pins_the_version_on_downloads_and_uploads_too() {
    let env = Env::new().await;
    mock_any(&env, ResponseTemplate::new(200)).await;
    let c = client(&env, "tok", "9");
    c.download("/api/documents/1/download/", Init::new())
        .await
        .unwrap();
    c.upload("/api/documents/post_document/", Form::new(), "POST")
        .await
        .unwrap();
    let sent = env.requests().await;
    assert_eq!(sent.len(), 2);
    for req in sent {
        assert_eq!(header(&req, "accept"), Some("application/json; version=9"));
    }
}

#[tokio::test]
async fn aborts_and_throws_a_clear_error_after_timeout_ms() {
    let env = Env::new().await;
    mock_any(&env, slow()).await;
    let c = with_options(&env, "9", 20, 0, 1);
    let err = c.fetch("/api/documents/", Init::new()).await.unwrap_err();
    assert!(
        err.message
            .contains("Paperless request timed out after 20ms: GET /api/documents/"),
        "{}",
        err.message
    );
}

#[tokio::test]
async fn applies_the_timeout_to_post_requests_through_fetch() {
    let raw = raw_server(vec![http_json("{}"), Script::Hang]).await;
    let c = client_at(&raw.url, "t", "9", 20, 2, 1);
    c.fetch("/warm", Init::new()).await.unwrap();
    let err = c
        .fetch("/api/documents/bulk_edit/", Init::new().method("POST"))
        .await
        .unwrap_err();
    assert!(
        err.message
            .contains("timed out after 20ms: POST /api/documents/bulk_edit/"),
        "{}",
        err.message
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(raw.hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn applies_the_timeout_to_get_downloads() {
    let env = Env::new().await;
    mock_any(&env, slow()).await;
    let c = with_options(&env, "9", 20, 0, 1);
    let err = match c.download("/api/documents/1/download/", Init::new()).await {
        Ok(_) => panic!("expected a timeout"),
        Err(e) => e,
    };
    assert!(
        err.message
            .contains("timed out after 20ms: GET /api/documents/1/download/"),
        "{}",
        err.message
    );
}

#[tokio::test]
async fn does_not_time_out_uploads_or_post_downloads() {
    let env = Env::new().await;
    mock_any(
        &env,
        ResponseTemplate::new(200).set_delay(Duration::from_millis(400)),
    )
    .await;
    let c = with_options(&env, "9", 50, 2, 1);
    let up = c
        .upload("/api/documents/post_document/", Form::new(), "POST")
        .await
        .unwrap();
    assert_eq!(up.status(), 200);
    let bulk = c
        .download(
            "/api/documents/bulk_download/",
            Init::new().method("POST").text("{}"),
        )
        .await
        .unwrap();
    assert_eq!(bulk.status(), 200);
    assert_eq!(env.requests().await.len(), 2);
}

#[tokio::test]
async fn does_not_time_out_when_timeout_ms_is_0() {
    let env = Env::new().await;
    mock_any(
        &env,
        ResponseTemplate::new(200)
            .set_body_json(json!({"ok": 1}))
            .set_delay(Duration::from_millis(400)),
    )
    .await;
    let c = with_options(&env, "9", 0, 0, 1);
    assert_eq!(c.fetch("/x", Init::new()).await.unwrap(), json!({"ok": 1}));
}

#[tokio::test]
async fn stops_the_timer_once_download_headers_arrive_so_the_body_can_stream() {
    let head = b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 10\r\nConnection: close\r\n\r\nhello".to_vec();
    let raw = raw_server(vec![Script::Send(vec![
        (0, head),
        (300, b"world".to_vec()),
    ])])
    .await;
    let c = client_at(&raw.url, "t", "9", 50, 0, 1);
    let res = c
        .download("/api/documents/1/download/", Init::new())
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(res.text().await.unwrap(), "helloworld");
}

#[tokio::test]
async fn dropping_a_request_future_cancels_it_without_retrying() {
    let raw = raw_server(vec![http_json("{}"), Script::Hang]).await;
    let c = client_at(&raw.url, "t", "9", 10000, 2, 1);
    c.fetch("/warm", Init::new()).await.unwrap();
    let handle = tokio::spawn(async move { c.fetch("/x", Init::new()).await });
    tokio::time::sleep(Duration::from_millis(200)).await;
    handle.abort();
    assert!(handle.await.unwrap_err().is_cancelled());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(raw.hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn retries_get_on_503_then_succeeds() {
    let env = Env::new().await;
    mock_once(&env, ResponseTemplate::new(503).set_body_json(json!({}))).await;
    mock_any(
        &env,
        ResponseTemplate::new(200).set_body_json(json!({"ok": true})),
    )
    .await;
    let c = with_options(&env, "9", 0, 2, 1);
    assert_eq!(
        c.fetch("/x", Init::new()).await.unwrap(),
        json!({"ok": true})
    );
    assert_eq!(env.requests().await.len(), 2);
}

#[tokio::test]
async fn retries_on_network_errors_and_timeouts_with_exponential_backoff() {
    let raw = raw_server(vec![Script::Drop, Script::Hang, http_json("{\"ok\":true}")]).await;
    let c = client_at(&raw.url, "t", "9", 150, 2, 100);
    let started = std::time::Instant::now();
    let out = c.fetch("/x", Init::new()).await.unwrap();
    let elapsed = started.elapsed();
    assert_eq!(out, json!({"ok": true}));
    assert_eq!(raw.hits.load(Ordering::SeqCst), 3);
    assert!(
        elapsed >= Duration::from_millis(50 + 150 + 100),
        "{elapsed:?}"
    );
    assert!(elapsed < Duration::from_millis(1000), "{elapsed:?}");
}

#[tokio::test]
async fn retries_downloads() {
    let env = Env::new().await;
    mock_once(&env, ResponseTemplate::new(502).set_body_json(json!({}))).await;
    mock_any(&env, ResponseTemplate::new(200).set_body_string("pdf")).await;
    let c = with_options(&env, "9", 0, 2, 1);
    let res = c
        .download("/api/documents/1/download/", Init::new())
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(res.text().await.unwrap(), "pdf");
    assert_eq!(env.requests().await.len(), 2);
}

#[tokio::test]
async fn gives_up_after_max_retries_and_surfaces_the_last_error() {
    let env = Env::new().await;
    mock_any(
        &env,
        ResponseTemplate::new(504).set_body_json(json!("busy")),
    )
    .await;
    let c = with_options(&env, "9", 0, 2, 1);
    let err = c.fetch("/x", Init::new()).await.unwrap_err();
    assert!(
        err.message.contains("504 Gateway Timeout"),
        "{}",
        err.message
    );
    assert_eq!(env.requests().await.len(), 3);
}

#[tokio::test]
async fn gives_up_on_repeated_network_errors() {
    let raw = raw_server(vec![Script::Drop]).await;
    let c = client_at(&raw.url, "t", "9", 0, 1, 1);
    let err = c.fetch("/x", Init::new()).await.unwrap_err();
    assert_eq!(err.message, "fetch failed");
    assert_eq!(raw.hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn never_retries_post_patch_put_delete_or_uploads() {
    let env = Env::new().await;
    mock_any(&env, ResponseTemplate::new(503).set_body_json(json!({}))).await;
    let c = with_options(&env, "9", 0, 2, 1);
    for verb in ["POST", "PATCH", "PUT", "DELETE"] {
        let err = c
            .fetch("/x", Init::new().method(verb).text("{}"))
            .await
            .unwrap_err();
        assert!(err.message.contains("503"), "{verb}: {}", err.message);
    }
    let res = c
        .upload("/api/documents/post_document/", Form::new(), "POST")
        .await
        .unwrap();
    assert_eq!(res.status(), 503);
    assert_eq!(env.requests().await.len(), 5);
}

#[tokio::test]
async fn never_retries_401_or_other_4xx_and_on_unauthorized_still_fires_once() {
    let env = Env::new().await;
    env.mock_json("GET", "/unauthorized", 401, json!({})).await;
    env.mock_json("GET", "/bad", 400, json!({})).await;
    let c = with_options(&env, "9", 0, 2, 1);
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    c.set_on_unauthorized(Some(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    })));
    let err = c.fetch("/unauthorized", Init::new()).await.unwrap_err();
    assert!(err.message.contains("401"), "{}", err.message);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let err = c.fetch("/bad", Init::new()).await.unwrap_err();
    assert!(err.message.contains("400"), "{}", err.message);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(env.requests().await.len(), 2);
}

#[tokio::test]
async fn does_not_retry_when_max_retries_is_0() {
    let env = Env::new().await;
    mock_any(&env, ResponseTemplate::new(503).set_body_json(json!({}))).await;
    let c = with_options(&env, "9", 60000, 0, 1);
    let err = c.fetch("/x", Init::new()).await.unwrap_err();
    assert!(err.message.contains("503"), "{}", err.message);
    assert_eq!(env.requests().await.len(), 1);
}

fn retry_after(value: &str) -> ResponseTemplate {
    ResponseTemplate::new(429)
        .insert_header("retry-after", value)
        .set_body_json(json!({}))
}

async fn run_retry_after(value: &str) -> (Value, Duration, usize) {
    let env = Env::new().await;
    mock_once(&env, retry_after(value)).await;
    mock_any(
        &env,
        ResponseTemplate::new(200).set_body_json(json!({"ok": 1})),
    )
    .await;
    let c = with_options(&env, "9", 0, 2, 1);
    let started = std::time::Instant::now();
    let out = c.fetch("/x", Init::new()).await.unwrap();
    (out, started.elapsed(), env.requests().await.len())
}

#[tokio::test]
async fn honours_retry_after_in_seconds() {
    let (out, elapsed, requests) = run_retry_after("1").await;
    assert_eq!(out, json!({"ok": 1}));
    assert_eq!(requests, 2);
    assert!(elapsed >= Duration::from_millis(1000), "{elapsed:?}");
    assert!(elapsed < Duration::from_millis(1800), "{elapsed:?}");
}

#[tokio::test]
async fn honours_retry_after_as_an_http_date() {
    let at = chrono::Utc::now() + chrono::Duration::seconds(2);
    let value = at.format("%a, %d %b %Y %H:%M:%S GMT").to_string();
    let (out, elapsed, requests) = run_retry_after(&value).await;
    assert_eq!(out, json!({"ok": 1}));
    assert_eq!(requests, 2);
    assert!(elapsed >= Duration::from_millis(900), "{elapsed:?}");
    assert!(elapsed <= Duration::from_millis(2500), "{elapsed:?}");
}

#[tokio::test]
async fn caps_retry_after_at_10s() {
    let (out, elapsed, requests) = run_retry_after("3600").await;
    assert_eq!(out, json!({"ok": 1}));
    assert_eq!(requests, 2);
    assert!(elapsed >= Duration::from_millis(10000), "{elapsed:?}");
    assert!(elapsed < Duration::from_millis(10500), "{elapsed:?}");
}
