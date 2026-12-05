use crate::config::Config;
use crate::oauth::{Credential, OAuth};
use crate::paperless::client::PaperlessClient;
use crate::server::{PaperlessServer, Shared};
use axum::body::Body;
use axum::http::{header, HeaderMap, HeaderValue, Method, Request, Response, StatusCode};
use indexmap::IndexMap;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub struct HttpLimits {
    pub max_body_bytes: usize,
    pub max_sessions: usize,
    pub session_idle_ms: u64,
}

pub const DEFAULT_HTTP_LIMITS: HttpLimits = HttpLimits {
    max_body_bytes: 4 * 1024 * 1024,
    max_sessions: 1000,
    session_idle_ms: 24 * 60 * 60 * 1000,
};

pub fn extract_token(headers: &HeaderMap) -> Option<String> {
    if let Some(auth) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        if let Some(rest) = auth.strip_prefix("Bearer ") {
            let t = rest.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    let x = headers.get("x-paperless-token")?.to_str().ok()?.trim();
    (!x.is_empty()).then(|| x.to_string())
}

pub fn origin_allowed(config: &Config, origin: Option<&str>) -> bool {
    match origin {
        None | Some("") => true,
        Some(o) => config.allowed_origins.iter().any(|a| a == "*" || a == o),
    }
}

pub fn host_allowed(config: &Config, host: Option<&str>) -> bool {
    if config.allowed_hosts.is_empty() {
        return true;
    }
    let Some(host) = host.filter(|h| !h.is_empty()) else {
        return false;
    };
    let bare = host.split(':').next().unwrap_or("");
    config.allowed_hosts.iter().any(|a| a == host || a == bare)
}

pub fn session_token_matches(expected: &str, actual: Option<&str>) -> bool {
    let Some(actual) = actual.filter(|a| !a.is_empty()) else {
        return false;
    };
    let (a, b) = (expected.as_bytes(), actual.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

struct Session {
    key: String,
    seen: Instant,
}

pub struct HttpState {
    config: Arc<Config>,
    shared: Arc<Shared>,
    oauth: Option<OAuth>,
    limits: HttpLimits,
    sessions: Mutex<IndexMap<String, Session>>,
    manager: Arc<LocalSessionManager>,
    service: StreamableHttpService<PaperlessServer, LocalSessionManager>,
}

type Resp = Response<Body>;

fn json_error(status: u16, message: &str) -> Resp {
    let mut r = Response::new(Body::from(
        serde_json::to_string(&json!({"error": message})).unwrap_or_default(),
    ));
    *r.status_mut() = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    if status == 413 {
        r.headers_mut()
            .insert(header::CONNECTION, HeaderValue::from_static("close"));
    }
    r
}

fn rpc_error(status: u16, code: i32, message: &str) -> Resp {
    let mut r = Response::new(Body::from(
        serde_json::to_string(
            &json!({"jsonrpc": "2.0", "error": {"code": code, "message": message}, "id": null}),
        )
        .unwrap_or_default(),
    ));
    *r.status_mut() = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    r
}

const SUPPORTED_PROTOCOLS: [&str; 5] = [
    "2025-11-25",
    "2025-06-18",
    "2025-03-26",
    "2024-11-05",
    "2024-10-07",
];

fn is_int_id(v: &Value) -> bool {
    match v {
        Value::String(_) => true,
        Value::Number(n) => {
            n.is_i64() || n.is_u64() || n.as_f64().is_some_and(|f| f.fract() == 0.0)
        }
        _ => false,
    }
}

fn only_keys(o: &serde_json::Map<String, Value>, allowed: &[&str]) -> bool {
    o.keys().all(|k| allowed.contains(&k.as_str()))
}

fn is_request(v: &Value) -> bool {
    let Some(o) = v.as_object() else { return false };
    o.get("jsonrpc").and_then(Value::as_str) == Some("2.0")
        && only_keys(o, &["jsonrpc", "id", "method", "params"])
        && o.get("id").is_some_and(is_int_id)
        && o.get("method").is_some_and(Value::is_string)
        && o.get("params").is_none_or(Value::is_object)
}

fn is_notification(v: &Value) -> bool {
    let Some(o) = v.as_object() else { return false };
    o.get("jsonrpc").and_then(Value::as_str) == Some("2.0")
        && only_keys(o, &["jsonrpc", "method", "params"])
        && o.get("method").is_some_and(Value::is_string)
        && o.get("params").is_none_or(Value::is_object)
}

fn is_response(v: &Value) -> bool {
    let Some(o) = v.as_object() else { return false };
    if o.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return false;
    }
    if let Some(result) = o.get("result") {
        return only_keys(o, &["jsonrpc", "id", "result"])
            && o.get("id").is_some_and(is_int_id)
            && result.is_object();
    }
    let Some(err) = o.get("error").and_then(Value::as_object) else {
        return false;
    };
    only_keys(o, &["jsonrpc", "id", "error"])
        && o.get("id").is_none_or(is_int_id)
        && err.get("code").is_some_and(is_int_id_number)
        && err.get("message").is_some_and(Value::is_string)
}

fn is_int_id_number(v: &Value) -> bool {
    v.is_number() && is_int_id(v)
}

fn is_message(v: &Value) -> bool {
    is_request(v) || is_notification(v) || is_response(v)
}

fn is_initialize(v: &Value) -> bool {
    if !is_request(v) || v.get("method").and_then(Value::as_str) != Some("initialize") {
        return false;
    }
    let Some(p) = v.get("params").and_then(Value::as_object) else {
        return false;
    };
    p.get("protocolVersion").is_some_and(Value::is_string)
        && p.get("capabilities").is_some_and(Value::is_object)
        && p.get("clientInfo")
            .and_then(Value::as_object)
            .is_some_and(|c| {
                c.get("name").is_some_and(Value::is_string)
                    && c.get("version").is_some_and(Value::is_string)
            })
}

fn media_type(value: Option<&str>) -> Option<String> {
    let v = value?;
    let essence = v
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if essence.is_empty() {
        None
    } else {
        Some(essence)
    }
}

fn protocol_error(headers: &HeaderMap) -> Option<Resp> {
    let v = headers.get("mcp-protocol-version")?.to_str().ok()?;
    if SUPPORTED_PROTOCOLS.contains(&v) {
        return None;
    }
    Some(rpc_error(
        400,
        -32000,
        &format!(
            "Bad Request: Unsupported protocol version: {v} (supported versions: {})",
            SUPPORTED_PROTOCOLS.join(", ")
        ),
    ))
}

fn session_error(headers: &HeaderMap, has_session: bool) -> Option<Resp> {
    if !has_session {
        return Some(rpc_error(
            400,
            -32000,
            "Bad Request: Server not initialized",
        ));
    }
    protocol_error(headers)
}

fn sdk_check(method: &Method, headers: &HeaderMap, body: &[u8], has_session: bool) -> Option<Resp> {
    let header_str = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    match *method {
        Method::GET => {
            if !header_str("accept").is_some_and(|a| a.contains("text/event-stream")) {
                return Some(rpc_error(
                    406,
                    -32000,
                    "Not Acceptable: Client must accept text/event-stream",
                ));
            }
            session_error(headers, has_session)
        }
        Method::DELETE => session_error(headers, has_session),
        Method::POST => {
            let accept = header_str("accept");
            if !accept.is_some_and(|a| a.contains("application/json"))
                || !accept.is_some_and(|a| a.contains("text/event-stream"))
            {
                return Some(rpc_error(
                    406,
                    -32000,
                    "Not Acceptable: Client must accept both application/json and text/event-stream",
                ));
            }
            if media_type(header_str("content-type")).as_deref() != Some("application/json") {
                return Some(rpc_error(
                    415,
                    -32000,
                    "Unsupported Media Type: Content-Type must be application/json",
                ));
            }
            let Ok(raw) = serde_json::from_slice::<Value>(body) else {
                return Some(rpc_error(400, -32700, "Parse error: Invalid JSON"));
            };
            let messages: Vec<&Value> = match &raw {
                Value::Array(a) => {
                    if a.len() > 100 {
                        return Some(rpc_error(
                            400,
                            -32600,
                            "Invalid Request: Batch must not exceed 100 messages",
                        ));
                    }
                    a.iter().collect()
                }
                other => vec![other],
            };
            if !messages.iter().all(|m| is_message(m)) {
                return Some(rpc_error(
                    400,
                    -32700,
                    "Parse error: Invalid JSON-RPC message",
                ));
            }
            if messages.iter().any(|m| is_initialize(m)) {
                if has_session {
                    return Some(rpc_error(
                        400,
                        -32600,
                        "Invalid Request: Server already initialized",
                    ));
                }
                if messages.len() > 1 {
                    return Some(rpc_error(
                        400,
                        -32600,
                        "Invalid Request: Only one initialization request is allowed",
                    ));
                }
                return None;
            }
            session_error(headers, has_session)
        }
        _ => {
            let mut r = rpc_error(405, -32000, "Method not allowed.");
            r.headers_mut()
                .insert(header::ALLOW, HeaderValue::from_static("GET, POST, DELETE"));
            Some(r)
        }
    }
}

fn unbatch(bytes: Vec<u8>) -> Vec<u8> {
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Array(mut a)) if a.len() == 1 => {
            serde_json::to_vec(&a.remove(0)).unwrap_or(bytes)
        }
        _ => bytes,
    }
}

fn echo_session<B>(res: &mut Response<B>, sid: &str) {
    let sse = res
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/event-stream"));
    if sse && !res.headers().contains_key("mcp-session-id") {
        if let Ok(v) = HeaderValue::from_str(sid) {
            res.headers_mut().insert("mcp-session-id", v);
        }
    }
}

fn empty(status: u16) -> Resp {
    let mut r = Response::new(Body::empty());
    *r.status_mut() = StatusCode::from_u16(status).unwrap_or(StatusCode::OK);
    r
}

fn set_cors(config: &Config, oauth: bool, origin: Option<&str>, res: &mut Resp) {
    let h = res.headers_mut();
    let put = |h: &mut HeaderMap, k: &'static str, v: &str| {
        if let Ok(v) = HeaderValue::from_str(v) {
            h.insert(header::HeaderName::from_static(k), v);
        }
    };
    if config.allowed_origins.iter().any(|o| o == "*") {
        put(h, "access-control-allow-origin", "*");
    } else if let Some(o) = origin.filter(|o| config.allowed_origins.iter().any(|a| a == o)) {
        put(h, "access-control-allow-origin", o);
        put(h, "vary", "Origin");
    }
    put(
        h,
        "access-control-allow-methods",
        "GET, POST, DELETE, OPTIONS",
    );
    put(
        h,
        "access-control-allow-headers",
        "Content-Type, Authorization, X-Paperless-Token, mcp-session-id",
    );
    put(
        h,
        "access-control-expose-headers",
        if oauth {
            "mcp-session-id, WWW-Authenticate"
        } else {
            "mcp-session-id"
        },
    );
}

enum BodyError {
    TooLarge(usize),
    Invalid,
}

impl BodyError {
    fn response(&self) -> Resp {
        match self {
            BodyError::TooLarge(max) => {
                json_error(413, &format!("Request body exceeds {max} bytes"))
            }
            BodyError::Invalid => json_error(400, "Request body is not valid JSON"),
        }
    }
}

async fn read_body(headers: &HeaderMap, body: Body, max: usize) -> Result<Vec<u8>, BodyError> {
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<f64>().ok());
    if declared.map(|n| n > max as f64).unwrap_or(false) {
        return Err(BodyError::TooLarge(max));
    }
    let bytes = axum::body::to_bytes(body, max)
        .await
        .map_err(|_| BodyError::TooLarge(max))?;
    if !bytes.is_empty() && serde_json::from_slice::<Value>(&bytes).is_err() {
        return Err(BodyError::Invalid);
    }
    Ok(bytes.to_vec())
}

async fn verify_token(client: &PaperlessClient) -> Result<(), Resp> {
    match client.get("/api/profile/").await {
        Ok(_) => Ok(()),
        Err(e) => {
            let m = &e.message;
            let rejected = m.starts_with("401 ") || m.starts_with("403 ");
            if rejected && e.is_plain() {
                return Err(json_error(401, "Paperless rejected the token"));
            }
            eprintln!("paperless-mcp: could not verify a token with Paperless: {m}");
            Err(json_error(
                502,
                "Could not reach Paperless to verify the token",
            ))
        }
    }
}

impl HttpState {
    pub fn new(
        config: Arc<Config>,
        shared: Arc<Shared>,
        oauth: Option<OAuth>,
        limits: HttpLimits,
    ) -> Arc<Self> {
        let manager = Arc::new(LocalSessionManager::default());
        let factory_shared = shared.clone();
        let service = StreamableHttpService::new(
            move || Ok(PaperlessServer::per_session(factory_shared.clone())),
            manager.clone(),
            StreamableHttpServerConfig::default()
                .disable_allowed_hosts()
                .disable_allowed_origins()
                .with_sse_keep_alive(None)
                .with_max_request_body_bytes(limits.max_body_bytes),
        );
        Arc::new(Self {
            config,
            shared,
            oauth,
            limits,
            sessions: Mutex::new(IndexMap::new()),
            manager,
            service,
        })
    }

    async fn drop_session(&self, sid: &str) {
        use rmcp::transport::streamable_http_server::session::SessionManager;
        let id: rmcp::transport::streamable_http_server::session::SessionId =
            sid.to_string().into();
        let _ = self.manager.close_session(&id).await;
    }

    async fn make_room(&self) {
        let mut doomed = Vec::new();
        {
            let mut sessions = self.sessions.lock().unwrap();
            let idle = Duration::from_millis(self.limits.session_idle_ms);
            while let Some((sid, s)) = sessions.get_index(0) {
                if s.seen.elapsed() <= idle && sessions.len() < self.limits.max_sessions {
                    break;
                }
                let sid = sid.clone();
                sessions.shift_remove(&sid);
                doomed.push(sid);
            }
        }
        for sid in doomed {
            self.drop_session(&sid).await;
        }
    }

    fn credential(&self, headers: &HeaderMap) -> Option<Credential> {
        match &self.oauth {
            Some(oauth) => oauth.resolve(headers),
            None => extract_token(headers).map(|token| Credential {
                key: token.clone(),
                token,
                oauth: false,
            }),
        }
    }

    pub async fn handle(self: &Arc<Self>, req: Request<Body>) -> Resp {
        let origin = req
            .headers()
            .get(header::ORIGIN)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let mut res = self.route(req, origin.as_deref()).await;
        if res
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|v| v.starts_with("text/event-stream"))
            .unwrap_or(false)
        {
            res.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("no-cache, no-transform"),
            );
        }
        set_cors(
            &self.config,
            self.oauth.is_some(),
            origin.as_deref(),
            &mut res,
        );
        res
    }

    async fn route(self: &Arc<Self>, req: Request<Body>, origin: Option<&str>) -> Resp {
        if req.method() == Method::OPTIONS {
            return empty(204);
        }
        let host = req
            .headers()
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        if !host_allowed(&self.config, host.as_deref()) {
            return json_error(403, "Host not allowed");
        }
        let raw_target = req
            .uri()
            .path_and_query()
            .map(|p| p.as_str().to_string())
            .unwrap_or_else(|| "/".into());
        let consent = self
            .oauth
            .as_ref()
            .map(|o| o.consent_origin(req.method(), &raw_target, origin))
            .unwrap_or(false);
        if !origin_allowed(&self.config, origin) && !consent {
            return json_error(403, "Origin not allowed");
        }
        let path = req.uri().path().to_string();
        if let Some(oauth) = &self.oauth {
            if let Some(route) = OAuth::route(req.method(), &path) {
                let query: Vec<(String, String)> =
                    url::form_urlencoded::parse(req.uri().query().unwrap_or("").as_bytes())
                        .map(|(k, v)| (k.into_owned(), v.into_owned()))
                        .collect();
                let (parts, body) = req.into_parts();
                return oauth.handle(route, &parts.headers, query, body).await;
            }
        }
        if path != "/mcp" {
            return empty(404);
        }
        let credential = self.credential(req.headers());
        if let Some(oauth) = &self.oauth {
            if credential.is_none() {
                return oauth.challenge(req.headers());
            }
        }
        let session_id = req
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let (mut parts, body) = req.into_parts();
        if let Some(sid) = &session_id {
            {
                let mut sessions = self.sessions.lock().unwrap();
                let matches = sessions
                    .get(sid)
                    .map(|s| {
                        session_token_matches(&s.key, credential.as_ref().map(|c| c.key.as_str()))
                    })
                    .unwrap_or(false);
                if !matches {
                    return json_error(404, "Unknown or expired session");
                }
                let mut s = sessions.shift_remove(sid).unwrap();
                s.seen = Instant::now();
                sessions.insert(sid.clone(), s);
            }
            let bytes = match read_body(&parts.headers, body, self.limits.max_body_bytes).await {
                Ok(b) => b,
                Err(e) => return e.response(),
            };
            if let Some(r) = sdk_check(&parts.method, &parts.headers, &bytes, true) {
                return r;
            }
            if parts.method == Method::DELETE {
                self.sessions.lock().unwrap().shift_remove(sid);
                self.drop_session(sid).await;
                return empty(200);
            }
            let credential = credential.unwrap();
            parts.extensions.insert(credential);
            let mut response = self
                .service
                .handle(Request::from_parts(parts, Body::from(unbatch(bytes))))
                .await;
            echo_session(&mut response, sid);
            return response.map(Body::new);
        }
        let Some(credential) = credential else {
            return json_error(
                401,
                "Missing Paperless token (Authorization: Bearer <token>)",
            );
        };
        let client = self.shared.pool.client_for(&credential.token);
        if let (Some(oauth), true) = (&self.oauth, credential.oauth) {
            let oauth = oauth.clone();
            let token = credential.token.clone();
            client.set_on_unauthorized(Some(Arc::new(move || {
                oauth.revoke_paperless_token(&token);
            })));
        } else if let Err(r) = verify_token(&client).await {
            return r;
        }
        let bytes = match read_body(&parts.headers, body, self.limits.max_body_bytes).await {
            Ok(b) => b,
            Err(e) => return e.response(),
        };
        if let Some(r) = sdk_check(&parts.method, &parts.headers, &bytes, false) {
            return r;
        }
        let key = credential.key.clone();
        parts.extensions.insert(credential);
        let response = self
            .service
            .handle(Request::from_parts(parts, Body::from(unbatch(bytes))))
            .await;
        if let Some(sid) = response
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
        {
            self.make_room().await;
            self.sessions.lock().unwrap().insert(
                sid.to_string(),
                Session {
                    key,
                    seen: Instant::now(),
                },
            );
        }
        response.map(Body::new)
    }

    pub fn session_count(&self) -> usize {
        self.sessions.lock().unwrap().len()
    }
}

pub fn router(state: Arc<HttpState>) -> axum::Router {
    axum::Router::new().fallback(move |req: Request<Body>| {
        let state = state.clone();
        async move { state.handle(req).await }
    })
}

pub async fn serve(
    listener: tokio::net::TcpListener,
    state: Arc<HttpState>,
) -> std::io::Result<()> {
    axum::serve(listener, router(state)).await
}

pub async fn start_http_server(
    config: Arc<Config>,
    shared: Arc<Shared>,
    lookup: impl Fn(&str) -> Option<String>,
) -> Result<(), String> {
    let mut oauth = None;
    if config.oauth_enabled {
        let settings = crate::oauth::settings_from_lookup(&lookup)?;
        let store = crate::oauth_state::state_store_from_lookup(&lookup)?;
        let has_store = store.is_some();
        let o = OAuth::try_new(
            settings,
            &config.base_url,
            crate::oauth::DEFAULT_LIMITS,
            store.map(|s| Box::new(s) as Box<dyn crate::oauth_state::StateStore>),
            crate::oauth::system_clock(),
        )?;
        if has_store {
            flush_on_shutdown(o.clone());
        }
        oauth = Some(o);
    }
    if config.allowed_hosts.is_empty() {
        eprintln!("Warning: MCP_ALLOWED_HOSTS is not set, so any Host header is accepted. Set it to the hostname(s) clients use to enable DNS-rebinding protection.");
    }
    let port = config.port.ok_or("PORT is not a valid port number")?;
    let listener = match tokio::net::TcpListener::bind(("::", port)).await {
        Ok(l) => l,
        Err(_) => tokio::net::TcpListener::bind(("0.0.0.0", port))
            .await
            .map_err(|e| format!("listen failed: {e}"))?,
    };
    let tag = if oauth.is_some() {
        " (OAuth enabled)"
    } else {
        ""
    };
    let state = HttpState::new(config, shared, oauth, DEFAULT_HTTP_LIMITS);
    eprintln!("paperless-mcp HTTP server listening on :{port}/mcp{tag}");
    serve(listener, state).await.map_err(|e| e.to_string())
}

fn flush_on_shutdown(oauth: OAuth) {
    tokio::spawn(async move {
        let signal = shutdown_signal().await;
        oauth.flush();
        std::process::exit(128 + signal);
    });
}

#[cfg(unix)]
async fn shutdown_signal() -> i32 {
    use tokio::signal::unix::{signal, SignalKind};
    let Ok(mut term) = signal(SignalKind::terminate()) else {
        return std::future::pending().await;
    };
    tokio::select! {
        _ = term.recv() => 15,
        _ = tokio::signal::ctrl_c() => 2,
    }
}

#[cfg(not(unix))]
async fn shutdown_signal() -> i32 {
    let _ = tokio::signal::ctrl_c().await;
    2
}
