mod common;

use axum::http::{HeaderMap, HeaderValue};
use common::Env;
use paperless_mcp::http::{
    extract_token, host_allowed, origin_allowed, serve, session_token_matches, HttpState,
    DEFAULT_HTTP_LIMITS,
};
use serde_json::{json, Value};

fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (k, v) in pairs {
        map.insert(*k, HeaderValue::from_static(v));
    }
    map
}

async fn config_with(extra: &[(&str, &str)]) -> paperless_mcp::config::Config {
    let env = Env::with(extra).await;
    (*env.config).clone()
}

#[test]
fn extract_token_reads_a_bearer_token() {
    assert_eq!(
        extract_token(&headers(&[("authorization", "Bearer abc123")])).as_deref(),
        Some("abc123")
    );
}

#[test]
fn extract_token_reads_x_paperless_token_as_fallback() {
    assert_eq!(
        extract_token(&headers(&[("x-paperless-token", "tok-9")])).as_deref(),
        Some("tok-9")
    );
}

#[test]
fn extract_token_prefers_authorization_over_x_paperless_token() {
    assert_eq!(
        extract_token(&headers(&[
            ("authorization", "Bearer a"),
            ("x-paperless-token", "b")
        ]))
        .as_deref(),
        Some("a")
    );
}

#[test]
fn extract_token_returns_none_when_absent_empty_or_non_bearer() {
    assert_eq!(extract_token(&headers(&[])), None);
    assert_eq!(
        extract_token(&headers(&[("authorization", "Bearer ")])),
        None
    );
    assert_eq!(
        extract_token(&headers(&[("authorization", "Basic xyz")])),
        None
    );
}

#[test]
fn session_token_matches_requires_the_sessions_original_token() {
    assert!(session_token_matches("tok-a", Some("tok-a")));
    assert!(!session_token_matches("tok-a", Some("tok-b")));
    assert!(!session_token_matches("tok-a", Some("tok")));
    assert!(!session_token_matches("tok-a", None));
}

#[tokio::test]
async fn by_default_allows_requests_without_an_origin_and_blocks_any_browser_origin() {
    let config = config_with(&[]).await;
    assert!(origin_allowed(&config, None));
    assert!(!origin_allowed(&config, Some("https://evil.example.com")));
}

#[tokio::test]
async fn by_default_disables_host_validation() {
    let config = config_with(&[]).await;
    assert!(host_allowed(&config, Some("anything:3001")));
    assert!(host_allowed(&config, None));
}

#[tokio::test]
async fn honors_a_configured_origin_allowlist_and_the_wildcard() {
    let config = config_with(&[("MCP_ALLOWED_ORIGINS", "https://app.example.com")]).await;
    assert!(origin_allowed(&config, Some("https://app.example.com")));
    assert!(!origin_allowed(&config, Some("https://evil.example.com")));
    assert!(origin_allowed(&config, None));

    let config = config_with(&[("MCP_ALLOWED_ORIGINS", "*")]).await;
    assert!(origin_allowed(&config, Some("https://evil.example.com")));
}

#[tokio::test]
async fn honors_a_configured_host_allowlist_matching_with_or_without_port() {
    let config = config_with(&[("MCP_ALLOWED_HOSTS", "mcp.example.com")]).await;
    assert!(host_allowed(&config, Some("mcp.example.com")));
    assert!(host_allowed(&config, Some("mcp.example.com:3001")));
    assert!(!host_allowed(&config, Some("127.0.0.1:3001")));
    assert!(!host_allowed(&config, None));
}

struct Live {
    env: Env,
    base: String,
    http: reqwest::Client,
}

#[allow(deprecated)]
async fn start(extra: &[(&str, &str)]) -> Live {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut pairs = vec![("MCP_TRANSPORT", "http")];
    pairs.extend_from_slice(extra);
    let env = Env::with(&pairs).await;
    env.mock_json("GET", "/api/profile/", 200, json!({"id": 1}))
        .await;
    let state = HttpState::new(
        env.config.clone(),
        env.shared.clone(),
        None,
        DEFAULT_HTTP_LIMITS,
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(serve(listener, state));
    Live {
        env,
        base,
        http: reqwest::Client::new(),
    }
}

fn parse(text: &str, content_type: &str) -> Value {
    if content_type.starts_with("text/event-stream") {
        for block in text.split("\n\n") {
            let data: Vec<&str> = block
                .lines()
                .filter_map(|l| l.strip_prefix("data:"))
                .map(str::trim_start)
                .collect();
            if let Ok(v) = serde_json::from_str::<Value>(&data.join("\n")) {
                return v;
            }
        }
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or(Value::Null)
}

struct Reply {
    status: u16,
    headers: HeaderMap,
    body: Value,
}

impl Live {
    async fn post(&self, body: &Value, token: Option<&str>, session: Option<&str>) -> Reply {
        let mut req = self
            .http
            .post(format!("{}/mcp", self.base))
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .body(body.to_string());
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        if let Some(s) = session {
            req = req
                .header("mcp-session-id", s)
                .header("mcp-protocol-version", "2025-06-18");
        }
        let res = req.send().await.unwrap();
        let status = res.status().as_u16();
        let headers = res.headers().clone();
        let ct = headers
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let text = res.text().await.unwrap();
        Reply {
            status,
            headers,
            body: parse(&text, &ct),
        }
    }

    async fn initialize(&self, token: &str) -> String {
        let res = self.post(&init(), Some(token), None).await;
        assert_eq!(res.status, 200, "{}", res.body);
        let sid = res
            .headers
            .get("mcp-session-id")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        let ack = self
            .post(
                &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
                Some(token),
                Some(&sid),
            )
            .await;
        assert_eq!(ack.status, 202);
        sid
    }
}

fn init() -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "test", "version": "1"}
        }
    })
}

#[tokio::test]
async fn options_preflight_answers_204_on_any_path() {
    let live = start(&[]).await;
    for path in ["/mcp", "/other"] {
        let res = live
            .http
            .request(reqwest::Method::OPTIONS, format!("{}{path}", live.base))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status().as_u16(), 204);
    }
}

#[tokio::test]
async fn unknown_paths_are_404() {
    let live = start(&[]).await;
    let res = live
        .http
        .get(format!("{}/health", live.base))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 404);
    let res = live
        .post_to("/mcp/extra", &init(), Some("admin"))
        .await
        .status();
    assert_eq!(res.as_u16(), 404);
}

impl Live {
    async fn post_to(&self, path: &str, body: &Value, token: Option<&str>) -> reqwest::Response {
        let mut req = self
            .http
            .post(format!("{}{path}", self.base))
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .body(body.to_string());
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        req.send().await.unwrap()
    }
}

#[tokio::test]
async fn a_missing_token_is_rejected_with_401() {
    let live = start(&[]).await;
    let res = live.post(&init(), None, None).await;
    assert_eq!(res.status, 401);
    assert_eq!(
        res.body["error"],
        "Missing Paperless token (Authorization: Bearer <token>)"
    );
}

#[tokio::test]
async fn a_token_paperless_rejects_is_a_401() {
    let live = start(&[]).await;
    live.env.server.reset().await;
    live.env.mock_text("GET", "/api/profile/", 401, "bad").await;
    let res = live.post(&init(), Some("nope"), None).await;
    assert_eq!(res.status, 401);
    assert_eq!(res.body["error"], "Paperless rejected the token");
}

#[tokio::test]
async fn the_token_may_come_from_x_paperless_token() {
    let live = start(&[]).await;
    let res = live
        .http
        .post(format!("{}/mcp", live.base))
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .header("x-paperless-token", "admin")
        .body(init().to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 200);
    assert!(res.headers().contains_key("mcp-session-id"));
}

#[tokio::test]
async fn initialize_opens_a_session_that_only_its_own_token_may_use() {
    let live = start(&[]).await;
    let sid = live.initialize("admin").await;
    let list = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"});
    let own = live.post(&list, Some("admin"), Some(&sid)).await;
    assert_eq!(own.status, 200);
    let other = live.post(&list, Some("someone-else"), Some(&sid)).await;
    assert_eq!(other.status, 404);
    assert_eq!(other.body["error"], "Unknown or expired session");
}

#[tokio::test]
async fn local_file_tools_are_not_listed_over_http() {
    let live = start(&[]).await;
    let sid = live.initialize("admin").await;
    let res = live
        .post(
            &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
            Some("admin"),
            Some(&sid),
        )
        .await;
    let names: Vec<&str> = res.body["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"get_status"));
    assert!(names.contains(&"list_documents"));
    for tool in paperless_mcp::annotations::LOCAL_FILE_TOOLS {
        assert!(!names.contains(&tool), "{tool}");
    }
}

#[tokio::test]
async fn a_tool_call_over_http_uses_the_callers_token() {
    let live = start(&[]).await;
    live.env
        .mock_json("GET", "/api/status/", 200, json!({"ok": true}))
        .await;
    let sid = live.initialize("admin").await;
    let res = live
        .post(
            &json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
                "params": {"name": "get_status", "arguments": {}}}),
            Some("admin"),
            Some(&sid),
        )
        .await;
    assert_eq!(res.status, 200);
    assert!(res.body["result"]["isError"].is_null() || res.body["result"]["isError"] == false);
    let sent = live.env.requests().await;
    let status = sent.iter().find(|r| r.path == "/api/status/").unwrap();
    assert_eq!(
        status.headers.get("authorization").map(String::as_str),
        Some("Token admin")
    );
}

#[tokio::test]
async fn delete_ends_the_session() {
    let live = start(&[]).await;
    let sid = live.initialize("admin").await;
    let res = live
        .http
        .delete(format!("{}/mcp", live.base))
        .header("authorization", "Bearer admin")
        .header("mcp-session-id", &sid)
        .header("mcp-protocol-version", "2025-06-18")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 200);
    let list = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"});
    let after = live.post(&list, Some("admin"), Some(&sid)).await;
    assert_eq!(after.status, 404);
}

#[tokio::test]
async fn browser_origins_are_blocked_unless_allowed() {
    let live = start(&[("MCP_ALLOWED_ORIGINS", "https://app.example.com")]).await;
    let send = |origin: &'static str| {
        let live = &live;
        async move {
            live.http
                .post(format!("{}/mcp", live.base))
                .header("origin", origin)
                .header("content-type", "application/json")
                .header("accept", "application/json, text/event-stream")
                .header("authorization", "Bearer admin")
                .body(init().to_string())
                .send()
                .await
                .unwrap()
        }
    };
    let blocked = send("https://evil.example.com").await;
    assert_eq!(blocked.status().as_u16(), 403);
    let allowed = send("https://app.example.com").await;
    assert_eq!(allowed.status().as_u16(), 200);
}

#[tokio::test]
async fn hosts_outside_the_allowlist_are_blocked() {
    let live = start(&[("MCP_ALLOWED_HOSTS", "mcp.example.com")]).await;
    let res = live.post(&init(), Some("admin"), None).await;
    assert_eq!(res.status, 403);
    let ok = live
        .http
        .post(format!("{}/mcp", live.base))
        .header("host", "mcp.example.com")
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .header("authorization", "Bearer admin")
        .body(init().to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status().as_u16(), 200);
}
