mod common;

use axum::http::{HeaderMap, HeaderName, HeaderValue};
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use paperless_mcp::http::{router, HttpLimits, HttpState};
use paperless_mcp::oauth::{
    decode_jwt_payload, settings_from_lookup, verify_pkce, Clock, OAuth, OAuthLimits,
    OAuthSettings, DEFAULT_LIMITS,
};
use paperless_mcp::oauth_state::{
    create_state_store, state_store_from_lookup, FileStore, StateStore,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::task::JoinHandle;
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, Request, Respond, ResponseTemplate};

const INIT: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#;
const MCP_HEADERS: [(&str, &str); 2] = [
    ("Content-Type", "application/json"),
    ("Accept", "application/json, text/event-stream"),
];
const REDIRECT_URI: &str = "http://localhost:9999/cb";

fn verifier() -> String {
    "v".repeat(50)
}

fn challenge_for(v: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(v.as_bytes()))
}

fn jwt(payload: Value) -> String {
    let part = |v: Value| URL_SAFE_NO_PAD.encode(serde_json::to_vec(&v).unwrap());
    format!("{}.{}.sig", part(json!({"alg": "RS256"})), part(payload))
}

fn hm(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut h = HeaderMap::new();
    for (k, v) in pairs {
        h.insert(
            HeaderName::from_bytes(k.as_bytes()).unwrap(),
            HeaderValue::from_str(v).unwrap(),
        );
    }
    h
}

fn sys_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    common::lookup_from(
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
    )
}

fn http_client() -> reqwest::Client {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
}

struct R {
    status: u16,
    headers: reqwest::header::HeaderMap,
    body: String,
}

impl R {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|e| panic!("{e}: {}", self.body))
    }

    fn h(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok())
    }

    fn location(&self) -> Url {
        Url::parse(self.h("location").expect("location header")).unwrap()
    }

    fn cookie(&self) -> String {
        self.h("set-cookie")
            .expect("set-cookie")
            .split(';')
            .next()
            .unwrap()
            .to_string()
    }
}

async fn send(rb: reqwest::RequestBuilder) -> R {
    let res = rb.send().await.unwrap();
    let status = res.status().as_u16();
    let headers = res.headers().clone();
    let body = res.text().await.unwrap();
    R {
        status,
        headers,
        body,
    }
}

fn enc<K: AsRef<str>, V: AsRef<str>>(pairs: &[(K, V)]) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs.iter().map(|(k, v)| (k.as_ref(), v.as_ref())))
        .finish()
}

fn form<K: AsRef<str>, V: AsRef<str>>(
    rb: reqwest::RequestBuilder,
    pairs: &[(K, V)],
) -> reqwest::RequestBuilder {
    rb.header("Content-Type", "application/x-www-form-urlencoded")
        .body(enc(pairs))
}

fn q(u: &Url, key: &str) -> Option<String> {
    u.query_pairs()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
}

fn origin_path(u: &Url) -> String {
    format!("{}{}", u.origin().ascii_serialization(), u.path())
}

async fn mcp_post(http: &reqwest::Client, base: &str, headers: &[(&str, &str)], body: &str) -> R {
    let mut rb = http.post(format!("{base}/mcp"));
    for (k, v) in MCP_HEADERS.iter().chain(headers.iter()) {
        rb = rb.header(*k, *v);
    }
    send(rb.body(body.to_string())).await
}

async fn initialize(http: &reqwest::Client, base: &str, token: &str, extra: &[(&str, &str)]) -> R {
    let bearer = format!("Bearer {token}");
    let mut headers = vec![("Authorization", bearer.as_str())];
    headers.extend_from_slice(extra);
    mcp_post(http, base, &headers, INIT).await
}

async fn start_front(
    env: &common::Env,
    oauth: Option<OAuth>,
    limits: HttpLimits,
) -> (String, JoinHandle<()>) {
    let state = HttpState::new(env.config.clone(), env.shared.clone(), oauth, limits);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let app = router(state);
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (base, handle)
}

fn probe(kind: &str, envs: &[(&str, &str)]) -> String {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "zz_stderr_probe",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("OAUTH_PROBE", kind)
        .envs(envs.iter().copied())
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn zz_stderr_probe() {
    let Ok(kind) = std::env::var("OAUTH_PROBE") else {
        return;
    };
    let var = |k: &str| std::env::var(k).unwrap_or_default();
    match kind.as_str() {
        "public_url" => {
            let _ = settings_from_lookup(lookup(&[
                ("MCP_OAUTH_ISSUER", "https://idp.example.com"),
                ("MCP_OAUTH_CLIENT_ID", "cid"),
                ("MCP_OAUTH_PAPERLESS_PROVIDER", "authentik"),
                ("MCP_PUBLIC_URL", &var("PROBE_URL")),
            ]));
        }
        "state_key_missing" => {
            let dir = var("PROBE_DIR");
            let _ = state_store_from_lookup(lookup(&[("PAPERLESS_MCP_DATA", &dir)]));
        }
        "wrong_key" => {
            let store =
                create_state_store(PathBuf::from(var("PROBE_DIR")), &var("PROBE_KEY")).unwrap();
            let _ = store.read();
        }
        _ => {}
    }
}

#[derive(Default)]
struct Idp {
    nonces: HashMap<String, String>,
    last_nonce: String,
    nonce_override: Option<String>,
    login_status: u16,
    login_body: Value,
}

struct IdpToken(Arc<Mutex<Idp>>);

impl Respond for IdpToken {
    fn respond(&self, req: &Request) -> ResponseTemplate {
        let code = url::form_urlencoded::parse(&req.body)
            .find(|(k, _)| k == "code")
            .map(|(_, v)| v.into_owned())
            .unwrap_or_default();
        let idp = self.0.lock().unwrap();
        let nonce = idp.nonce_override.clone().unwrap_or_else(|| {
            idp.nonces
                .get(&code)
                .cloned()
                .unwrap_or(idp.last_nonce.clone())
        });
        ResponseTemplate::new(200).set_body_json(json!({"id_token": jwt(json!({"nonce": nonce}))}))
    }
}

struct PaperlessLogin(Arc<Mutex<Idp>>);

impl Respond for PaperlessLogin {
    fn respond(&self, _: &Request) -> ResponseTemplate {
        let idp = self.0.lock().unwrap();
        ResponseTemplate::new(idp.login_status).set_body_json(idp.login_body.clone())
    }
}

fn base_settings(issuer: &str) -> OAuthSettings {
    OAuthSettings {
        issuer: issuer.to_string(),
        client_id: "paperless-client".into(),
        client_secret: "idp-secret".into(),
        provider: "authentik".into(),
        public_url: "https://mcp.example.com".into(),
        scopes: "openid email profile".into(),
        token_auth_method: String::new(),
        access_token_ttl: 3600,
        refresh_token_ttl: 86400,
    }
}

fn clock(offset: Arc<AtomicI64>) -> Clock {
    Arc::new(move || sys_ms() + offset.load(Ordering::SeqCst))
}

struct Ctx {
    env: common::Env,
    idp: Arc<Mutex<Idp>>,
    offset: Arc<AtomicI64>,
    oauth: OAuth,
    base: String,
    handle: JoinHandle<()>,
    http: reqwest::Client,
}

impl Drop for Ctx {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl Ctx {
    async fn new() -> Self {
        let env = common::Env::new().await;
        let idp = Arc::new(Mutex::new(Idp {
            login_status: 200,
            login_body: json!({"status": 200, "meta": {"access_token": "user-tok"}}),
            ..Idp::default()
        }));
        let uri = env.server.uri();
        Mock::given(method("GET"))
            .and(path("/.well-known/openid-configuration"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "issuer": uri,
                "authorization_endpoint": "https://idp.example.com/auth",
                "token_endpoint": format!("{uri}/idp/token"),
                "token_endpoint_auth_methods_supported": ["client_secret_basic", "client_secret_post"],
            })))
            .mount(&env.server)
            .await;
        Mock::given(method("POST"))
            .and(path("/idp/token"))
            .respond_with(IdpToken(idp.clone()))
            .mount(&env.server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/auth/headless/app/v1/auth/provider/token"))
            .respond_with(PaperlessLogin(idp.clone()))
            .mount(&env.server)
            .await;
        env.mock_json("GET", "/api/profile/", 200, json!({})).await;
        let offset = Arc::new(AtomicI64::new(0));
        let (oauth, base, handle) = launch(&env, &offset, DEFAULT_LIMITS, |_| {}, None).await;
        Self {
            env,
            idp,
            offset,
            oauth,
            base,
            handle,
            http: http_client(),
        }
    }

    async fn restart(
        &mut self,
        limits: OAuthLimits,
        tweak: impl FnOnce(&mut OAuthSettings),
        store: Option<Box<dyn StateStore>>,
    ) {
        self.handle.abort();
        let (oauth, base, handle) = launch(&self.env, &self.offset, limits, tweak, store).await;
        self.oauth = oauth;
        self.base = base;
        self.handle = handle;
    }

    fn advance(&self, ms: i64) {
        self.offset.fetch_add(ms, Ordering::SeqCst);
    }

    fn now(&self) -> i64 {
        sys_ms() + self.offset.load(Ordering::SeqCst)
    }

    fn url(&self, p: &str) -> String {
        format!("{}{p}", self.base)
    }

    async fn get(&self, p: &str) -> R {
        send(self.http.get(self.url(p))).await
    }

    async fn requests_to(&self, p: &str) -> Vec<common::Request> {
        self.env
            .requests()
            .await
            .into_iter()
            .filter(|r| r.path == p)
            .collect()
    }

    async fn mcp(&self, headers: &[(&str, &str)]) -> R {
        mcp_post(&self.http, &self.base, headers, INIT).await
    }

    async fn raw_register(&self, extra: Value) -> R {
        let mut body = json!({"redirect_uris": [REDIRECT_URI], "client_name": "test"});
        if let Value::Object(map) = extra {
            for (k, v) in map {
                body[k] = v;
            }
        }
        send(
            self.http
                .post(self.url("/register"))
                .header("Content-Type", "application/json")
                .body(body.to_string()),
        )
        .await
    }

    async fn register_client(&self, extra: Value) -> Value {
        let r = self.raw_register(extra).await;
        assert_eq!(r.status, 201, "{}", r.body);
        r.json()
    }

    async fn client_id(&self) -> String {
        self.register_client(json!({})).await["client_id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    async fn authorize(&self, client_id: &str, extra: &[(&str, &str)]) -> R {
        let mut params: Vec<(String, String)> = vec![
            ("response_type".into(), "code".into()),
            ("client_id".into(), client_id.into()),
            ("redirect_uri".into(), REDIRECT_URI.into()),
            ("code_challenge".into(), challenge_for(&verifier())),
            ("code_challenge_method".into(), "S256".into()),
            ("state".into(), "client-state".into()),
            ("resource".into(), "https://mcp.example.com/mcp".into()),
        ];
        for (k, v) in extra {
            params.retain(|(pk, _)| pk != k);
            params.push((k.to_string(), v.to_string()));
        }
        send(
            self.http
                .get(format!("{}?{}", self.url("/authorize"), enc(&params))),
        )
        .await
    }

    async fn start_consent(&self, client_id: &str) -> (String, String) {
        let a = self.authorize(client_id, &[]).await;
        assert_eq!(a.status, 200, "{}", a.body);
        let marker = "name=\"id\" value=\"";
        let start = a.body.find(marker).unwrap() + marker.len();
        let id = a.body[start..].split('"').next().unwrap().to_string();
        (a.cookie(), id)
    }

    async fn post_consent(&self, id: &str, action: &str, cookie: &str, origin: Option<&str>) -> R {
        let mut rb = form(
            self.http
                .post(self.url("/oauth/consent"))
                .header("Cookie", cookie),
            &[("id", id), ("action", action)],
        );
        if let Some(o) = origin {
            rb = rb.header("Origin", o);
        }
        send(rb).await
    }

    async fn approve(&self, client_id: &str) -> (String, Url) {
        let (cookie, id) = self.start_consent(client_id).await;
        let r = self.post_consent(&id, "approve", &cookie, None).await;
        assert_eq!(r.status, 303, "{}", r.body);
        let idp = r.location();
        self.idp.lock().unwrap().last_nonce = q(&idp, "nonce").unwrap_or_default();
        (cookie, idp)
    }

    async fn callback(&self, cookie: Option<&str>, idp: &Url, code: &str) -> R {
        let state = q(idp, "state").unwrap_or_default();
        let mut rb = self.http.get(format!(
            "{}?{}",
            self.url("/oauth/callback"),
            enc(&[("code", code), ("state", state.as_str())])
        ));
        if let Some(c) = cookie {
            rb = rb.header("Cookie", c);
        }
        send(rb).await
    }

    async fn finish_with(&self, cookie: &str, idp: &Url, code: &str) -> Url {
        if code != "idp-code" {
            self.idp
                .lock()
                .unwrap()
                .nonces
                .insert(code.to_string(), q(idp, "nonce").unwrap());
        }
        let cb = self.callback(Some(cookie), idp, code).await;
        assert_eq!(cb.status, 302, "{}", cb.body);
        cb.location()
    }

    async fn finish(&self, cookie: &str, idp: &Url) -> Url {
        self.finish_with(cookie, idp, "idp-code").await
    }

    async fn sign_in(&self, client_id: &str) -> Url {
        let (cookie, idp) = self.approve(client_id).await;
        self.finish(&cookie, &idp).await
    }

    async fn exchange(&self, params: &[(&str, &str)]) -> R {
        send(form(self.http.post(self.url("/token")), params)).await
    }

    async fn login(&self) -> (String, Value) {
        let client_id = self.client_id().await;
        let back = self.sign_in(&client_id).await;
        let code = q(&back, "code").unwrap();
        let v = verifier();
        let r = self
            .exchange(&[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("code_verifier", &v),
                ("client_id", &client_id),
                ("redirect_uri", REDIRECT_URI),
            ])
            .await;
        assert_eq!(r.status, 200, "{}", r.body);
        (client_id, r.json())
    }

    async fn refresh_with(&self, client_id: &str, refresh_token: &str) -> R {
        self.exchange(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", client_id),
        ])
        .await
    }

    fn resolve_token(&self, token: &str) -> Option<String> {
        self.oauth
            .resolve(&hm(&[("authorization", &format!("Bearer {token}"))]))
            .map(|c| c.token)
    }
}

async fn launch(
    env: &common::Env,
    offset: &Arc<AtomicI64>,
    limits: OAuthLimits,
    tweak: impl FnOnce(&mut OAuthSettings),
    store: Option<Box<dyn StateStore>>,
) -> (OAuth, String, JoinHandle<()>) {
    let mut settings = base_settings(&env.server.uri());
    tweak(&mut settings);
    let oauth = OAuth::try_new(
        settings,
        &env.config.base_url,
        limits,
        store,
        clock(offset.clone()),
    )
    .unwrap();
    let (base, handle) = start_front(
        env,
        Some(oauth.clone()),
        HttpLimits {
            max_body_bytes: 4 * 1024 * 1024,
            max_sessions: 1000,
            session_idle_ms: 24 * 60 * 60 * 1000,
        },
    )
    .await;
    (oauth, base, handle)
}

fn tok(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap().to_string()
}

#[tokio::test]
async fn leaves_oauth_disabled_without_mcp_oauth_issuer() {
    let env = common::Env::new().await;
    assert!(!env.config.oauth_enabled);
}

#[tokio::test]
async fn serves_no_oauth_endpoints() {
    let env = common::Env::new().await;
    let (base, handle) = start_front(&env, None, default_http_limits()).await;
    let http = http_client();
    for p in [
        "/.well-known/oauth-protected-resource",
        "/.well-known/oauth-protected-resource/mcp",
        "/.well-known/oauth-authorization-server",
        "/authorize",
        "/oauth/callback",
    ] {
        assert_eq!(
            send(http.get(format!("{base}{p}"))).await.status,
            404,
            "{p}"
        );
    }
    assert_eq!(send(http.post(format!("{base}/token"))).await.status, 404);
    assert_eq!(
        send(http.post(format!("{base}/register"))).await.status,
        404
    );
    assert_eq!(
        send(http.post(format!("{base}/oauth/consent")))
            .await
            .status,
        404
    );
    let foreign = send(
        http.post(format!("{base}/oauth/consent"))
            .header("Origin", "https://mcp.example.com"),
    )
    .await;
    assert_eq!(foreign.status, 403);
    handle.abort();
}

fn default_http_limits() -> HttpLimits {
    HttpLimits {
        max_body_bytes: 4 * 1024 * 1024,
        max_sessions: 1000,
        session_idle_ms: 24 * 60 * 60 * 1000,
    }
}

#[tokio::test]
async fn returns_the_same_401_without_a_token_and_no_www_authenticate() {
    let env = common::Env::new().await;
    let (base, handle) = start_front(&env, None, default_http_limits()).await;
    let r = mcp_post(&http_client(), &base, &[], INIT).await;
    assert_eq!(r.status, 401);
    assert!(r.h("www-authenticate").is_none());
    assert_eq!(
        r.body,
        r#"{"error":"Missing Paperless token (Authorization: Bearer <token>)"}"#
    );
    handle.abort();
}

#[tokio::test]
async fn keeps_the_same_cors_headers() {
    let env = common::Env::new().await;
    let (base, handle) = start_front(&env, None, default_http_limits()).await;
    let r = send(http_client().request(reqwest::Method::OPTIONS, format!("{base}/mcp"))).await;
    assert_eq!(r.status, 204);
    assert_eq!(
        r.h("access-control-allow-methods"),
        Some("GET, POST, DELETE, OPTIONS")
    );
    assert_eq!(
        r.h("access-control-allow-headers"),
        Some("Content-Type, Authorization, X-Paperless-Token, mcp-session-id")
    );
    assert_eq!(r.h("access-control-expose-headers"), Some("mcp-session-id"));
    handle.abort();
}

#[tokio::test]
async fn accepts_raw_bearer_and_x_paperless_token_tokens_and_binds_sessions_to_them() {
    let env = common::Env::new().await;
    env.mock_json("GET", "/api/profile/", 200, json!({})).await;
    let (base, handle) = start_front(&env, None, default_http_limits()).await;
    let http = http_client();
    let r = initialize(&http, &base, "raw-tok", &[]).await;
    assert_eq!(r.status, 200, "{}", r.body);
    let sid = r.h("mcp-session-id").unwrap().to_string();
    let other = initialize(&http, &base, "other", &[("mcp-session-id", &sid)]).await;
    assert_eq!(other.status, 404);
    assert_eq!(other.body, r#"{"error":"Unknown or expired session"}"#);

    let x = mcp_post(&http, &base, &[("X-Paperless-Token", "raw-tok")], INIT).await;
    assert_eq!(x.status, 200, "{}", x.body);
    handle.abort();
}

struct Limited {
    env: common::Env,
    base: String,
    handle: JoinHandle<()>,
    http: reqwest::Client,
}

impl Drop for Limited {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl Limited {
    async fn start(max_sessions: usize, session_idle_ms: u64) -> Self {
        let env = common::Env::new().await;
        let (base, handle) = start_front(
            &env,
            None,
            HttpLimits {
                max_body_bytes: 4096,
                max_sessions,
                session_idle_ms,
            },
        )
        .await;
        Self {
            env,
            base,
            handle,
            http: http_client(),
        }
    }

    async fn session(&self, token: &str) -> String {
        let r = initialize(&self.http, &self.base, token, &[]).await;
        assert_eq!(r.status, 200, "{}", r.body);
        r.h("mcp-session-id").unwrap().to_string()
    }

    async fn alive(&self, sid: &str, token: &str) -> bool {
        let r = initialize(&self.http, &self.base, token, &[("mcp-session-id", sid)]).await;
        r.status != 404
    }
}

#[tokio::test]
async fn rejects_a_token_paperless_does_not_accept_without_opening_a_session() {
    let l = Limited::start(2, 60_000).await;
    l.env
        .mock_json(
            "GET",
            "/api/profile/",
            401,
            json!({"detail": "Invalid token."}),
        )
        .await;
    let r = initialize(&l.http, &l.base, "bogus", &[]).await;
    assert_eq!(r.status, 401);
    assert!(r.h("mcp-session-id").is_none());
    assert_eq!(r.json(), json!({"error": "Paperless rejected the token"}));
}

#[tokio::test]
async fn answers_502_without_leaking_details_when_paperless_cannot_be_reached() {
    let l = Limited::start(2, 60_000).await;
    l.env
        .mock_text("GET", "/api/profile/", 500, "upstream secret")
        .await;
    let r = initialize(&l.http, &l.base, "tok", &[]).await;
    assert_eq!(r.status, 502);
    assert!(!r.body.contains("secret"));
}

#[tokio::test]
async fn rejects_oversized_and_malformed_bodies() {
    let l = Limited::start(2, 60_000).await;
    l.env
        .mock_json("GET", "/api/profile/", 200, json!({}))
        .await;
    let big = mcp_post(
        &l.http,
        &l.base,
        &[("Authorization", "Bearer tok")],
        &json!({"pad": "x".repeat(5000)}).to_string(),
    )
    .await;
    assert_eq!(big.status, 413);
    let bad = mcp_post(
        &l.http,
        &l.base,
        &[("Authorization", "Bearer tok")],
        "{not json",
    )
    .await;
    assert_eq!(bad.status, 400);
    assert_eq!(
        bad.json(),
        json!({"error": "Request body is not valid JSON"})
    );
}

#[tokio::test]
async fn evicts_the_least_recently_used_session_once_the_cap_is_reached() {
    let l = Limited::start(2, 60_000).await;
    l.env
        .mock_json("GET", "/api/profile/", 200, json!({}))
        .await;
    let a = l.session("a").await;
    let b = l.session("b").await;
    assert!(l.alive(&a, "a").await);
    let c = l.session("c").await;
    assert!(!l.alive(&b, "b").await);
    assert!(l.alive(&a, "a").await);
    assert!(l.alive(&c, "c").await);
}

#[tokio::test]
async fn drops_idle_sessions_when_a_new_one_is_opened() {
    let l = Limited::start(10, 30).await;
    l.env
        .mock_json("GET", "/api/profile/", 200, json!({}))
        .await;
    let a = l.session("a").await;
    tokio::time::sleep(Duration::from_millis(60)).await;
    l.session("b").await;
    assert!(!l.alive(&a, "a").await);
}

#[test]
fn lists_missing_required_variables() {
    let err = settings_from_lookup(lookup(&[("MCP_OAUTH_ISSUER", "https://idp")])).unwrap_err();
    assert!(
        err.contains("MCP_OAUTH_CLIENT_ID, MCP_OAUTH_PAPERLESS_PROVIDER, MCP_PUBLIC_URL"),
        "{err}"
    );
}

#[test]
fn applies_defaults() {
    let s = settings_from_lookup(lookup(&[
        ("MCP_OAUTH_ISSUER", "https://idp.example.com/"),
        ("MCP_OAUTH_CLIENT_ID", "cid"),
        ("MCP_OAUTH_PAPERLESS_PROVIDER", "authentik"),
        ("MCP_PUBLIC_URL", "https://mcp.example.com/"),
    ]))
    .unwrap();
    assert_eq!(s.issuer, "https://idp.example.com");
    assert_eq!(s.public_url, "https://mcp.example.com");
    assert_eq!(s.client_secret, "");
    assert_eq!(s.scopes, "openid email profile");
    assert_eq!(s.access_token_ttl, 3600);
    assert_eq!(s.refresh_token_ttl, 2592000);
}

fn public_url_env(url: &str) -> impl Fn(&str) -> Option<String> {
    lookup(&[
        ("MCP_OAUTH_ISSUER", "https://idp.example.com"),
        ("MCP_OAUTH_CLIENT_ID", "cid"),
        ("MCP_OAUTH_PAPERLESS_PROVIDER", "authentik"),
        ("MCP_PUBLIC_URL", url),
    ])
}

#[test]
fn rejects_a_path_query_or_invalid_url() {
    for url in [
        "https://mcp.example.com/paperless",
        "https://mcp.example.com/?x=1",
    ] {
        let err = settings_from_lookup(public_url_env(url)).unwrap_err();
        assert!(err.contains("must be an origin without a path"), "{err}");
    }
    let err = settings_from_lookup(public_url_env("not a url")).unwrap_err();
    assert!(err.contains("not a valid URL"), "{err}");
}

#[test]
fn warns_about_plain_http_except_on_localhost() {
    const NEEDLE: &str = "MCP_PUBLIC_URL is not https";
    for url in [
        "http://localhost:3001",
        "http://127.0.0.1:3001",
        "https://mcp.example.com",
    ] {
        let out = probe("public_url", &[("PROBE_URL", url)]);
        assert!(!out.contains(NEEDLE), "{url}: {out}");
    }
    assert_eq!(
        settings_from_lookup(public_url_env("http://mcp.lan:3001"))
            .unwrap()
            .public_url,
        "http://mcp.lan:3001"
    );
    let out = probe("public_url", &[("PROBE_URL", "http://mcp.lan:3001")]);
    assert_eq!(out.matches(NEEDLE).count(), 1, "{out}");
}

#[test]
fn accepts_a_verifier_matching_its_s256_challenge() {
    let v = "dBjftJeZ4CVP-mJ92K1QDuNnknC4XEQZvTmZrjo-jXk";
    assert!(verify_pkce(v, &challenge_for(v)));
}

#[test]
fn rejects_a_wrong_or_malformed_verifier() {
    let v = "dBjftJeZ4CVP-mJ92K1QDuNnknC4XEQZvTmZrjo-jXk";
    let wrong = format!("{}X", &v[..v.len() - 1]);
    assert!(!verify_pkce(&wrong, &challenge_for(v)));
    assert!(!verify_pkce(v, v));
    assert!(!verify_pkce("short", &challenge_for("short")));
}

#[test]
fn decodes_jwt_payloads_without_verifying() {
    assert_eq!(
        decode_jwt_payload(&jwt(json!({"nonce": "n"}))),
        Some(json!({"nonce": "n"}))
    );
    assert_eq!(decode_jwt_payload("garbage"), None);
}

#[tokio::test]
async fn serves_protected_resource_and_authorization_server_metadata() {
    let ctx = Ctx::new().await;
    for p in [
        "/.well-known/oauth-protected-resource",
        "/.well-known/oauth-protected-resource/mcp",
    ] {
        assert_eq!(
            ctx.get(p).await.json(),
            json!({
                "resource": "https://mcp.example.com/mcp",
                "authorization_servers": ["https://mcp.example.com"],
                "bearer_methods_supported": ["header"],
            })
        );
    }
    let a = ctx
        .get("/.well-known/oauth-authorization-server")
        .await
        .json();
    assert_eq!(a["issuer"], "https://mcp.example.com");
    assert_eq!(
        a["authorization_endpoint"],
        "https://mcp.example.com/authorize"
    );
    assert_eq!(a["token_endpoint"], "https://mcp.example.com/token");
    assert_eq!(
        a["registration_endpoint"],
        "https://mcp.example.com/register"
    );
    assert_eq!(a["code_challenge_methods_supported"], json!(["S256"]));
}

#[tokio::test]
async fn answers_mcp_without_a_token_with_a_resource_metadata_challenge() {
    let ctx = Ctx::new().await;
    let r = ctx.mcp(&[]).await;
    assert_eq!(r.status, 401);
    assert_eq!(
        r.h("www-authenticate"),
        Some(
            r#"Bearer resource_metadata="https://mcp.example.com/.well-known/oauth-protected-resource/mcp""#
        )
    );
    assert_eq!(
        r.h("access-control-expose-headers"),
        Some("mcp-session-id, WWW-Authenticate")
    );
}

#[tokio::test]
async fn rejects_unknown_bearer_tokens_including_raw_paperless_tokens() {
    let ctx = Ctx::new().await;
    let r = ctx
        .mcp(&[("Authorization", "Bearer raw-paperless-token")])
        .await;
    assert_eq!(r.status, 401);
    assert!(r
        .h("www-authenticate")
        .unwrap()
        .contains(r#"error="invalid_token""#));
}

#[tokio::test]
async fn still_accepts_raw_paperless_tokens_via_x_paperless_token() {
    let ctx = Ctx::new().await;
    let r = ctx.mcp(&[("X-Paperless-Token", "service-tok")]).await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(
        ctx.oauth
            .resolve(&hm(&[("x-paperless-token", "service-tok")]))
            .map(|c| c.token),
        Some("service-tok".to_string())
    );
}

#[tokio::test]
async fn shows_a_consent_page_bound_to_a_browser_cookie() {
    let ctx = Ctx::new().await;
    let client_id = ctx
        .register_client(json!({"client_name": "<b>Evil</b>"}))
        .await["client_id"]
        .as_str()
        .unwrap()
        .to_string();
    let r = ctx.authorize(&client_id, &[]).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.h("x-frame-options"), Some("DENY"));
    let cookie = r.h("set-cookie").unwrap();
    let prefix = "paperless_mcp_oauth_";
    assert!(cookie.starts_with(prefix), "{cookie}");
    let name = cookie[prefix.len()..].split('=').next().unwrap();
    assert_eq!(name.len(), 16);
    assert!(name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'));
    let value = cookie.split('=').nth(1).unwrap().split(';').next().unwrap();
    assert!(!value.is_empty());
    assert!(
        cookie.contains("; Path=/oauth; HttpOnly; SameSite=Lax; Secure"),
        "{cookie}"
    );
    assert!(r
        .body
        .contains(r#"<form method="post" action="/oauth/consent">"#));
    assert!(r.body.contains("&lt;b&gt;Evil&lt;/b&gt;"));
    assert!(!r.body.contains("<b>Evil</b>"));
    assert!(r.body.contains(REDIRECT_URI));
}

#[tokio::test]
async fn refuses_consent_and_callback_from_a_browser_without_the_flow_cookie() {
    let ctx = Ctx::new().await;
    let client_id = ctx.client_id().await;
    let (_, id) = ctx.start_consent(&client_id).await;
    let consent = ctx
        .post_consent(&id, "approve", "paperless_mcp_oauth_x=other", None)
        .await;
    assert_eq!(consent.status, 400);
    let via_get = ctx
        .get(&format!("/oauth/consent?id={id}&action=approve"))
        .await;
    assert_eq!(via_get.status, 404);

    let (_, idp) = ctx.approve(&client_id).await;
    let cb = ctx.callback(None, &idp, "idp-code").await;
    assert_eq!(cb.status, 400);
    assert!(ctx.requests_to("/idp/token").await.is_empty());
}

#[tokio::test]
async fn returns_access_denied_when_the_user_denies_consent() {
    let ctx = Ctx::new().await;
    let client_id = ctx.client_id().await;
    let (cookie, id) = ctx.start_consent(&client_id).await;
    let r = ctx.post_consent(&id, "deny", &cookie, None).await;
    assert_eq!(r.status, 303);
    assert!(r.h("set-cookie").unwrap().contains("Max-Age=0"));
    let back = r.location();
    assert_eq!(origin_path(&back), REDIRECT_URI);
    assert_eq!(q(&back, "error").as_deref(), Some("access_denied"));
    assert_eq!(q(&back, "state").as_deref(), Some("client-state"));
}

#[tokio::test]
async fn redirects_to_the_idp_with_its_own_state_nonce_and_pkce_after_consent() {
    let ctx = Ctx::new().await;
    let client_id = ctx.client_id().await;
    let (_, loc) = ctx.approve(&client_id).await;
    assert_eq!(origin_path(&loc), "https://idp.example.com/auth");
    assert_eq!(q(&loc, "client_id").as_deref(), Some("paperless-client"));
    assert_eq!(
        q(&loc, "redirect_uri").as_deref(),
        Some("https://mcp.example.com/oauth/callback")
    );
    assert_eq!(q(&loc, "scope").as_deref(), Some("openid email profile"));
    assert_eq!(q(&loc, "code_challenge_method").as_deref(), Some("S256"));
    assert_ne!(q(&loc, "state").as_deref(), Some("client-state"));
    assert!(!q(&loc, "nonce").unwrap().is_empty());
    assert_ne!(
        q(&loc, "code_challenge").unwrap(),
        challenge_for(&verifier())
    );
}

#[tokio::test]
async fn rejects_invalid_authorize_requests_with_an_error_page_never_a_redirect() {
    let ctx = Ctx::new().await;
    let client_id = ctx.client_id().await;
    let long_state = "s".repeat(1001);
    let cases: Vec<(&str, Vec<(&str, &str)>)> = vec![
        ("nope", vec![]),
        (
            &client_id,
            vec![("redirect_uri", "https://evil.example.com/cb")],
        ),
        (&client_id, vec![("response_type", "token")]),
        (&client_id, vec![("code_challenge_method", "plain")]),
        (&client_id, vec![("code_challenge", "short")]),
        (
            &client_id,
            vec![("resource", "https://other.example.com/mcp")],
        ),
        (&client_id, vec![("state", &long_state)]),
    ];
    for (id, extra) in cases {
        let r = ctx.authorize(id, &extra).await;
        assert_eq!(r.status, 400, "{extra:?}");
        assert!(r.h("location").is_none());
        assert!(r.h("content-type").unwrap().contains("text/plain"));
    }
}

#[tokio::test]
async fn allows_the_consent_post_from_its_own_origin_only() {
    let ctx = Ctx::new().await;
    let client_id = ctx.client_id().await;
    let own = ctx.start_consent(&client_id).await;
    assert_eq!(
        ctx.post_consent(&own.1, "approve", &own.0, Some("https://mcp.example.com"))
            .await
            .status,
        303
    );
    let other = ctx.start_consent(&client_id).await;
    assert_eq!(
        ctx.post_consent(
            &other.1,
            "approve",
            &other.0,
            Some("https://evil.example.com")
        )
        .await
        .status,
        403
    );
    let r = send(
        ctx.http
            .post(ctx.url("/token"))
            .header("Origin", "https://mcp.example.com"),
    )
    .await;
    assert_eq!(r.status, 403);
}

#[tokio::test]
async fn supports_parallel_authorizations_in_one_browser() {
    let ctx = Ctx::new().await;
    let client_id = ctx.client_id().await;
    let a = ctx.start_consent(&client_id).await;
    let b = ctx.start_consent(&client_id).await;
    assert_ne!(a.0.split('=').next(), b.0.split('=').next());
    let jar = format!("{}; {}", a.0, b.0);
    let ra = ctx.post_consent(&a.1, "approve", &jar, None).await;
    let rb = ctx.post_consent(&b.1, "approve", &jar, None).await;
    let idp_a = ra.location();
    let idp_b = rb.location();
    let back_b = ctx.finish_with(&jar, &idp_b, "code-b").await;
    let back_a = ctx.finish_with(&jar, &idp_a, "code-a").await;
    assert!(q(&back_a, "code").is_some());
    assert!(q(&back_b, "code").is_some());
}

#[tokio::test]
async fn runs_authorize_callback_token_and_resolves_to_the_paperless_token() {
    let ctx = Ctx::new().await;
    let client_id = ctx.client_id().await;
    let back = ctx.sign_in(&client_id).await;
    assert_eq!(origin_path(&back), REDIRECT_URI);
    assert_eq!(q(&back, "state").as_deref(), Some("client-state"));

    let idp_token = ctx.requests_to("/idp/token").await;
    let idp_req = &idp_token[0];
    let param = |k: &str| {
        url::form_urlencoded::parse(idp_req.body.as_bytes())
            .find(|(pk, _)| pk == k)
            .map(|(_, v)| v.into_owned())
    };
    assert_eq!(param("grant_type").as_deref(), Some("authorization_code"));
    assert_eq!(param("code").as_deref(), Some("idp-code"));
    assert_eq!(
        param("redirect_uri").as_deref(),
        Some("https://mcp.example.com/oauth/callback")
    );
    assert_eq!(param("client_id").as_deref(), Some("paperless-client"));
    assert_eq!(param("client_secret").as_deref(), Some("idp-secret"));
    let cv = param("code_verifier").unwrap();
    assert_eq!(cv.len(), 43);
    assert!(cv
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'));

    let headless = ctx
        .requests_to("/api/auth/headless/app/v1/auth/provider/token")
        .await;
    assert_eq!(headless[0].method, "POST");
    let body = headless[0].json();
    assert_eq!(body["provider"], "authentik");
    assert_eq!(body["process"], "login");
    assert_eq!(body["token"]["client_id"], "paperless-client");
    assert!(body["token"]["id_token"].is_string());

    let code = q(&back, "code").unwrap();
    let v = verifier();
    let r = ctx
        .exchange(&[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("code_verifier", &v),
            ("client_id", &client_id),
            ("redirect_uri", REDIRECT_URI),
        ])
        .await;
    assert_eq!(r.status, 200);
    assert_eq!(r.h("cache-control"), Some("no-store"));
    let tokens = r.json();
    assert_eq!(tokens["token_type"], "Bearer");
    assert_eq!(tokens["expires_in"], 3600);
    assert_ne!(tokens["access_token"], "user-tok");
    let access = tok(&tokens, "access_token");
    assert_eq!(ctx.resolve_token(&access), Some("user-tok".to_string()));

    let mcp = ctx
        .mcp(&[("Authorization", &format!("Bearer {access}"))])
        .await;
    assert_eq!(mcp.status, 200, "{}", mcp.body);
    assert!(mcp.h("mcp-session-id").is_some());
}

#[tokio::test]
async fn revokes_tokens_issued_from_a_reused_authorization_code() {
    let ctx = Ctx::new().await;
    let client_id = ctx.client_id().await;
    let back = ctx.sign_in(&client_id).await;
    let code = q(&back, "code").unwrap();
    let v = verifier();
    let params = [
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("code_verifier", v.as_str()),
        ("client_id", client_id.as_str()),
    ];
    let first = ctx.exchange(&params).await.json();
    let access = tok(&first, "access_token");
    assert!(ctx.resolve_token(&access).is_some());
    let again = ctx.exchange(&params).await;
    assert_eq!(again.json()["error"], "invalid_grant");
    assert!(ctx.resolve_token(&access).is_none());
    let refreshed = ctx
        .refresh_with(&client_id, &tok(&first, "refresh_token"))
        .await;
    assert_eq!(refreshed.status, 400);
}

#[tokio::test]
async fn rejects_a_wrong_code_verifier_and_code_reuse() {
    let ctx = Ctx::new().await;
    let client_id = ctx.client_id().await;
    let back = ctx.sign_in(&client_id).await;
    let code = q(&back, "code").unwrap();
    let wrong = "w".repeat(50);
    let bad = ctx
        .exchange(&[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("code_verifier", &wrong),
            ("client_id", &client_id),
        ])
        .await;
    assert_eq!(bad.status, 400);
    assert_eq!(bad.json()["error"], "invalid_grant");
    let v = verifier();
    let good = [
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("code_verifier", v.as_str()),
        ("client_id", client_id.as_str()),
    ];
    assert_eq!(ctx.exchange(&good).await.status, 200);
    assert_eq!(ctx.exchange(&good).await.json()["error"], "invalid_grant");
}

#[tokio::test]
async fn requires_the_client_secret_for_confidential_clients() {
    let ctx = Ctx::new().await;
    let reg = ctx
        .register_client(json!({"token_endpoint_auth_method": "client_secret_basic"}))
        .await;
    let client_id = tok(&reg, "client_id");
    let client_secret = tok(&reg, "client_secret");
    assert!(!client_secret.is_empty());
    let back = ctx.sign_in(&client_id).await;
    let code = q(&back, "code").unwrap();
    let v = verifier();
    let params = [
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("code_verifier", v.as_str()),
        ("client_id", client_id.as_str()),
    ];
    let mut wrong = params.to_vec();
    wrong.push(("client_secret", "wrong"));
    assert_eq!(ctx.exchange(&wrong).await.status, 401);
    let ok = send(form(
        ctx.http.post(ctx.url("/token")).header(
            "Authorization",
            format!(
                "Basic {}",
                STANDARD.encode(format!("{client_id}:{client_secret}"))
            ),
        ),
        &params,
    ))
    .await;
    assert_eq!(ok.status, 200, "{}", ok.body);
}

#[tokio::test]
async fn rejects_a_mismatched_nonce() {
    let ctx = Ctx::new().await;
    ctx.idp.lock().unwrap().nonce_override = Some("other".into());
    let client_id = ctx.client_id().await;
    let back = ctx.sign_in(&client_id).await;
    assert_eq!(q(&back, "error").as_deref(), Some("access_denied"));
    assert!(q(&back, "code").is_none());
    assert!(ctx
        .requests_to("/api/auth/headless/app/v1/auth/provider/token")
        .await
        .is_empty());
}

#[tokio::test]
async fn reports_paperless_refusing_the_sign_in() {
    let ctx = Ctx::new().await;
    {
        let mut idp = ctx.idp.lock().unwrap();
        idp.login_status = 403;
        idp.login_body = json!({"status": 403});
    }
    let client_id = ctx.client_id().await;
    let back = ctx.sign_in(&client_id).await;
    assert_eq!(q(&back, "error").as_deref(), Some("access_denied"));
    assert!(q(&back, "error_description")
        .unwrap()
        .contains("signups closed"));
}

#[tokio::test]
async fn accepts_the_bearer_scheme_case_insensitively_in_oauth_mode() {
    let ctx = Ctx::new().await;
    let (_, tokens) = ctx.login().await;
    let access = tok(&tokens, "access_token");
    assert_eq!(
        ctx.oauth
            .resolve(&hm(&[("authorization", &format!("bearer {access}"))]))
            .map(|c| c.token),
        Some("user-tok".to_string())
    );
    assert_eq!(
        ctx.oauth
            .resolve(&hm(&[("authorization", &format!("BEARER  {access}"))]))
            .map(|c| c.token),
        Some("user-tok".to_string())
    );
}

#[tokio::test]
async fn form_urlencodes_client_credentials_for_idp_basic_auth() {
    let mut ctx = Ctx::new().await;
    ctx.restart(
        DEFAULT_LIMITS,
        |s| {
            s.client_id = "paperless client".into();
            s.client_secret = "s:e+c/r%t".into();
            s.token_auth_method = "client_secret_basic".into();
        },
        None,
    )
    .await;
    let client_id = ctx.client_id().await;
    ctx.sign_in(&client_id).await;
    let req = &ctx.requests_to("/idp/token").await[0];
    let auth = req.headers.get("authorization").unwrap();
    let decoded = String::from_utf8(STANDARD.decode(auth.replace("Basic ", "")).unwrap()).unwrap();
    assert_eq!(decoded, "paperless+client:s%3Ae%2Bc%2Fr%25t");
    assert!(url::form_urlencoded::parse(req.body.as_bytes()).all(|(k, _)| k != "client_secret"));
}

#[tokio::test]
async fn limits_grants_to_an_absolute_lifetime_that_refreshing_cannot_extend() {
    let mut ctx = Ctx::new().await;
    ctx.restart(
        DEFAULT_LIMITS,
        |s| {
            s.access_token_ttl = 3600;
            s.refresh_token_ttl = 5400;
        },
        None,
    )
    .await;
    let (client_id, tokens) = ctx.login().await;
    ctx.advance(3000 * 1000);
    let r = ctx
        .refresh_with(&client_id, &tok(&tokens, "refresh_token"))
        .await;
    let next = r.json();
    let expires_in = next["expires_in"].as_i64().unwrap();
    assert!(expires_in <= 2400, "{expires_in}");
    assert!(expires_in > 2390, "{expires_in}");
    ctx.advance(2401 * 1000);
    assert!(ctx.resolve_token(&tok(&next, "access_token")).is_none());
    let late = ctx
        .refresh_with(&client_id, &tok(&next, "refresh_token"))
        .await;
    assert_eq!(late.json()["error"], "invalid_grant");
}

#[tokio::test]
async fn rejects_expired_access_tokens() {
    let ctx = Ctx::new().await;
    let (_, tokens) = ctx.login().await;
    let access = tok(&tokens, "access_token");
    assert!(ctx.resolve_token(&access).is_some());
    ctx.advance(3601 * 1000);
    assert!(ctx.resolve_token(&access).is_none());
}

#[tokio::test]
async fn rotates_refresh_tokens_and_keeps_the_session_bound_to_the_grant() {
    let ctx = Ctx::new().await;
    let (client_id, tokens) = ctx.login().await;
    let access = tok(&tokens, "access_token");
    let init = ctx
        .mcp(&[("Authorization", &format!("Bearer {access}"))])
        .await;
    assert_eq!(init.status, 200, "{}", init.body);
    let sid = init.h("mcp-session-id").unwrap().to_string();

    let r = ctx
        .refresh_with(&client_id, &tok(&tokens, "refresh_token"))
        .await;
    assert_eq!(r.status, 200);
    let next = r.json();
    let next_access = tok(&next, "access_token");
    assert_ne!(next_access, access);
    assert_eq!(
        ctx.resolve_token(&next_access),
        Some("user-tok".to_string())
    );
    assert!(ctx.resolve_token(&access).is_none());
    let reuse = ctx
        .refresh_with(&client_id, &tok(&tokens, "refresh_token"))
        .await;
    assert_eq!(reuse.json()["error"], "invalid_grant");

    let same = mcp_post(
        &ctx.http,
        &ctx.base,
        &[
            ("Authorization", &format!("Bearer {next_access}")),
            ("mcp-session-id", &sid),
        ],
        r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
    )
    .await;
    assert_eq!(same.status, 200, "{}", same.body);
}

#[tokio::test]
async fn revokes_grants_when_paperless_rejects_the_token() {
    let ctx = Ctx::new().await;
    let (_, tokens) = ctx.login().await;
    let access = tok(&tokens, "access_token");
    let bearer = format!("Bearer {access}");
    let init = ctx.mcp(&[("Authorization", &bearer)]).await;
    assert_eq!(init.status, 200, "{}", init.body);
    ctx.env
        .mock_json(
            "GET",
            "/api/tags/",
            401,
            json!({"detail": "Invalid token."}),
        )
        .await;
    let client = ctx.env.shared.pool.client_for("user-tok");
    assert!(client.get("/api/tags/").await.is_err());
    assert!(ctx.resolve_token(&access).is_none());
    let after = ctx.mcp(&[("Authorization", &bearer)]).await;
    assert_eq!(after.status, 401);
    assert!(after
        .h("www-authenticate")
        .unwrap()
        .contains("resource_metadata="));
}

#[tokio::test]
async fn bounds_register_input() {
    let ctx = Ctx::new().await;
    let big = ctx
        .raw_register(json!({"client_name": "x".repeat(9000)}))
        .await;
    assert_eq!(big.status, 400);
    assert_eq!(big.json()["error"], "invalid_client_metadata");
    let uris: Vec<String> = (0..11).map(|i| format!("http://localhost/{i}")).collect();
    let many = ctx.raw_register(json!({"redirect_uris": uris})).await;
    assert_eq!(many.status, 400);
    let long_uri = ctx
        .raw_register(json!({"redirect_uris": [format!("http://localhost/{}", "a".repeat(2001))]}))
        .await;
    assert_eq!(long_uri.status, 400);
    let long_name = ctx
        .raw_register(json!({"client_name": "n".repeat(201)}))
        .await;
    assert_eq!(long_name.status, 400);
}

#[tokio::test]
async fn rejects_registrations_when_full_instead_of_evicting_live_clients() {
    let mut ctx = Ctx::new().await;
    ctx.restart(
        OAuthLimits {
            max_clients: 2,
            ..DEFAULT_LIMITS
        },
        |_| {},
        None,
    )
    .await;
    let (client_id, tokens) = ctx.login().await;
    ctx.register_client(json!({})).await;
    let full = ctx.raw_register(json!({})).await;
    assert_eq!(full.status, 503);
    assert_eq!(full.json()["error"], "temporarily_unavailable");

    ctx.advance(601 * 1000);
    ctx.register_client(json!({})).await;
    assert_eq!(ctx.raw_register(json!({})).await.status, 503);
    let r = ctx
        .refresh_with(&client_id, &tok(&tokens, "refresh_token"))
        .await;
    assert_eq!(r.status, 200);
}

#[tokio::test]
async fn evicts_the_oldest_sign_ins_instead_of_rejecting_when_pending_is_full() {
    let mut ctx = Ctx::new().await;
    ctx.restart(
        OAuthLimits {
            max_pending: 3,
            ..DEFAULT_LIMITS
        },
        |_| {},
        None,
    )
    .await;
    let attacker = ctx.client_id().await;
    for _ in 0..5 {
        ctx.start_consent(&attacker).await;
    }
    let client_id = ctx.client_id().await;
    let back = ctx.sign_in(&client_id).await;
    assert!(q(&back, "code").is_some());
}

#[tokio::test]
async fn evicts_the_oldest_sign_in_regardless_of_consent_state() {
    let mut ctx = Ctx::new().await;
    ctx.restart(
        OAuthLimits {
            max_pending: 2,
            ..DEFAULT_LIMITS
        },
        |_| {},
        None,
    )
    .await;
    let client_id = ctx.client_id().await;
    let oldest = ctx.approve(&client_id).await;
    let unapproved = ctx.start_consent(&client_id).await;
    let newer = ctx.approve(&client_id).await;
    let cb = ctx.callback(Some(&oldest.0), &oldest.1, "idp-code").await;
    assert_eq!(cb.status, 400);
    let back = ctx.finish(&newer.0, &newer.1).await;
    assert!(q(&back, "code").is_some());
    assert_eq!(
        ctx.post_consent(&unapproved.1, "approve", &unapproved.0, None)
            .await
            .status,
        303
    );
}

#[tokio::test]
async fn refreshes_even_when_the_token_stores_are_full() {
    let mut ctx = Ctx::new().await;
    ctx.restart(
        OAuthLimits {
            max_tokens: 1,
            ..DEFAULT_LIMITS
        },
        |_| {},
        None,
    )
    .await;
    let (client_id, tokens) = ctx.login().await;
    let r = ctx
        .refresh_with(&client_id, &tok(&tokens, "refresh_token"))
        .await;
    assert_eq!(r.status, 200);
}

#[tokio::test]
async fn expires_unconsented_sign_ins_after_a_few_minutes_but_keeps_approved_ones_longer() {
    let ctx = Ctx::new().await;
    let client_id = ctx.client_id().await;
    let idle = ctx.start_consent(&client_id).await;
    let (cookie, idp) = ctx.approve(&client_id).await;
    ctx.advance(181 * 1000);
    assert_eq!(
        ctx.post_consent(&idle.1, "approve", &idle.0, None)
            .await
            .status,
        400
    );
    let back = ctx.finish(&cookie, &idp).await;
    assert!(q(&back, "code").is_some());
}

#[tokio::test]
async fn does_not_count_unconsented_sign_ins_as_client_activity() {
    let mut ctx = Ctx::new().await;
    ctx.restart(
        OAuthLimits {
            max_clients: 1,
            ..DEFAULT_LIMITS
        },
        |_| {},
        None,
    )
    .await;
    let client_id = ctx.client_id().await;
    ctx.advance(601 * 1000);
    ctx.start_consent(&client_id).await;
    assert_eq!(ctx.raw_register(json!({})).await.status, 201);
}

#[tokio::test]
async fn keeps_one_access_and_one_refresh_token_per_grant() {
    let mut ctx = Ctx::new().await;
    ctx.restart(
        OAuthLimits {
            max_tokens: 2,
            ..DEFAULT_LIMITS
        },
        |_| {},
        None,
    )
    .await;
    let (client_id, tokens) = ctx.login().await;
    let mut refresh_token = tok(&tokens, "refresh_token");
    for _ in 0..5 {
        let r = ctx.refresh_with(&client_id, &refresh_token).await;
        assert_eq!(r.status, 200, "{}", r.body);
        refresh_token = tok(&r.json(), "refresh_token");
    }
}

#[tokio::test]
async fn does_not_burn_a_code_on_a_request_from_the_wrong_client_or_redirect_uri() {
    let ctx = Ctx::new().await;
    let client_id = ctx.client_id().await;
    let other = ctx.client_id().await;
    let back = ctx.sign_in(&client_id).await;
    let code = q(&back, "code").unwrap();
    let v = verifier();
    let params = [
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("code_verifier", v.as_str()),
        ("client_id", client_id.as_str()),
    ];
    let mut wrong_client = params.to_vec();
    wrong_client[3] = ("client_id", other.as_str());
    assert_eq!(ctx.exchange(&wrong_client).await.status, 400);
    let mut wrong_uri = params.to_vec();
    wrong_uri.push(("redirect_uri", "http://localhost:9999/other"));
    assert_eq!(ctx.exchange(&wrong_uri).await.status, 400);
    let w = "w".repeat(50);
    let mut wrong_verifier = params.to_vec();
    wrong_verifier[2] = ("code_verifier", w.as_str());
    assert_eq!(ctx.exchange(&wrong_verifier).await.status, 400);
    assert_eq!(ctx.exchange(&params).await.status, 200);
}

const KEY: &str = "correct horse battery staple";

#[derive(Clone)]
struct Shim {
    inner: Arc<FileStore>,
    writes: Arc<AtomicUsize>,
    fail: Arc<AtomicBool>,
}

impl Shim {
    fn new(dir: &Path, key: &str) -> Self {
        Self {
            inner: Arc::new(create_state_store(dir.to_path_buf(), key).unwrap()),
            writes: Arc::new(AtomicUsize::new(0)),
            fail: Arc::new(AtomicBool::new(false)),
        }
    }

    fn boxed(&self) -> Option<Box<dyn StateStore>> {
        Some(Box::new(self.clone()))
    }

    fn read_state(&self) -> Option<Value> {
        self.inner.read().unwrap()
    }
}

impl StateStore for Shim {
    fn path(&self) -> String {
        self.inner.path()
    }

    fn read(&self) -> Result<Option<Value>, String> {
        self.inner.read()
    }

    fn write(&self, state: &Value) -> Result<(), String> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        if self.fail.load(Ordering::SeqCst) {
            return Err("disk full".into());
        }
        self.inner.write(state)
    }
}

struct Persist {
    root: tempfile::TempDir,
    dir: PathBuf,
}

impl Persist {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("data");
        Self { root, dir }
    }

    fn file(&self) -> PathBuf {
        self.dir.join("oauth-state.json")
    }

    fn backups(&self) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = std::fs::read_dir(&self.dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("oauth-state.json.bak-")
            })
            .collect();
        found.sort();
        found
    }
}

fn mode(p: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).unwrap().permissions().mode() & 0o777
}

#[tokio::test]
async fn restores_clients_and_grants_after_a_restart() {
    let p = Persist::new();
    let s = Shim::new(&p.dir, KEY);
    let mut ctx = Ctx::new().await;
    ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
    let (client_id, tokens) = ctx.login().await;
    ctx.oauth.flush();
    ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
    assert_eq!(
        ctx.resolve_token(&tok(&tokens, "access_token")),
        Some("user-tok".to_string())
    );
    assert_eq!(ctx.authorize(&client_id, &[]).await.status, 200);
    let r = ctx
        .refresh_with(&client_id, &tok(&tokens, "refresh_token"))
        .await;
    assert_eq!(r.status, 200);
    assert_eq!(
        ctx.resolve_token(&tok(&r.json(), "access_token")),
        Some("user-tok".to_string())
    );
}

#[tokio::test]
async fn writes_an_encrypted_0600_file_without_plaintext_tokens() {
    let p = Persist::new();
    let s = Shim::new(&p.dir, KEY);
    let mut ctx = Ctx::new().await;
    ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
    let (_, tokens) = ctx.login().await;
    ctx.oauth.flush();
    assert_eq!(mode(&p.dir), 0o700);
    assert_eq!(mode(&p.file()), 0o600);
    let names: Vec<String> = std::fs::read_dir(&p.dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["oauth-state.json".to_string()]);
    let raw = std::fs::read_to_string(p.file()).unwrap();
    let parsed: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(parsed["v"], 1);
    assert_eq!(parsed["alg"], "aes-256-gcm");
    assert_eq!(parsed["kdf"], "scrypt");
    for secret in [
        "user-tok".to_string(),
        tok(&tokens, "access_token"),
        tok(&tokens, "refresh_token"),
    ] {
        assert!(!raw.contains(&secret));
    }
    let plain = serde_json::to_string(&s.read_state().unwrap()).unwrap();
    assert!(plain.contains("user-tok"));
    assert!(!plain.contains(&tok(&tokens, "access_token")));
    assert!(!plain.contains(&tok(&tokens, "refresh_token")));
}

#[tokio::test]
async fn coalesces_writes() {
    let p = Persist::new();
    let s = Shim::new(&p.dir, KEY);
    let mut ctx = Ctx::new().await;
    ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
    ctx.register_client(json!({})).await;
    ctx.register_client(json!({})).await;
    assert_eq!(s.writes.load(Ordering::SeqCst), 0);
    let start = std::time::Instant::now();
    while s.writes.load(Ordering::SeqCst) == 0 {
        assert!(start.elapsed() < Duration::from_secs(3), "no write");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(s.writes.load(Ordering::SeqCst), 1);
    ctx.oauth.flush();
    assert_eq!(s.writes.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn moves_the_file_aside_and_starts_empty_with_a_wrong_key() {
    let p = Persist::new();
    let s = Shim::new(&p.dir, KEY);
    let mut ctx = Ctx::new().await;
    ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
    let (_, tokens) = ctx.login().await;
    ctx.oauth.flush();
    let original = std::fs::read_to_string(p.file()).unwrap();

    let probe_dir = p.root.path().join("probe");
    std::fs::create_dir_all(&probe_dir).unwrap();
    std::fs::write(probe_dir.join("oauth-state.json"), &original).unwrap();
    let out = probe(
        "wrong_key",
        &[
            ("PROBE_DIR", probe_dir.to_str().unwrap()),
            ("PROBE_KEY", "another sufficiently long key"),
        ],
    );
    assert!(out.contains("wrong MCP_OAUTH_STATE_KEY"), "{out}");

    let wrong = Shim::new(&p.dir, "another sufficiently long key");
    ctx.restart(DEFAULT_LIMITS, |_| {}, wrong.boxed()).await;
    assert!(ctx.resolve_token(&tok(&tokens, "access_token")).is_none());
    assert!(!p.file().exists());
    assert_eq!(p.backups().len(), 1);
    ctx.register_client(json!({})).await;
    ctx.oauth.flush();
    assert_eq!(std::fs::read_to_string(&p.backups()[0]).unwrap(), original);
}

#[tokio::test]
async fn moves_corrupt_or_tampered_files_aside() {
    let p = Persist::new();
    let s = Shim::new(&p.dir, KEY);
    let mut ctx = Ctx::new().await;
    ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
    ctx.register_client(json!({})).await;
    ctx.oauth.flush();
    let valid: Value = serde_json::from_str(&std::fs::read_to_string(p.file()).unwrap()).unwrap();
    let mut data = STANDARD.decode(valid["data"].as_str().unwrap()).unwrap();
    data[0] ^= 1;
    let mut tampered = valid.clone();
    tampered["data"] = json!(STANDARD.encode(&data));
    let mut wrong_version = valid.clone();
    wrong_version["v"] = json!(2);
    for content in [
        "{not json".to_string(),
        tampered.to_string(),
        wrong_version.to_string(),
    ] {
        std::fs::remove_dir_all(&p.dir).unwrap();
        std::fs::create_dir(&p.dir).unwrap();
        std::fs::write(p.file(), &content).unwrap();
        assert!(s.inner.read().unwrap().is_none());
        assert!(!p.file().exists());
        assert_eq!(std::fs::read_to_string(&p.backups()[0]).unwrap(), content);
    }
}

#[tokio::test]
async fn drops_expired_tokens_and_grants_on_load() {
    let p = Persist::new();
    let s = Shim::new(&p.dir, KEY);
    let mut ctx = Ctx::new().await;
    ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
    let (client_id, tokens) = ctx.login().await;
    ctx.oauth.flush();
    ctx.advance(3601 * 1000);
    ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
    assert!(ctx.resolve_token(&tok(&tokens, "access_token")).is_none());
    let r = ctx
        .refresh_with(&client_id, &tok(&tokens, "refresh_token"))
        .await;
    assert_eq!(r.status, 200);
    let next = r.json();
    ctx.advance(86400 * 1000);
    ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
    assert!(ctx.resolve_token(&tok(&next, "access_token")).is_none());
    assert_eq!(
        ctx.refresh_with(&client_id, &tok(&next, "refresh_token"))
            .await
            .json()["error"],
        "invalid_grant"
    );
    ctx.register_client(json!({})).await;
    ctx.oauth.flush();
    assert_eq!(s.read_state().unwrap()["grants"], json!([]));
}

#[tokio::test]
async fn persists_revocations_immediately() {
    let p = Persist::new();
    let s = Shim::new(&p.dir, KEY);
    let mut ctx = Ctx::new().await;
    ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
    let (client_id, tokens) = ctx.login().await;
    ctx.oauth.revoke_paperless_token("user-tok");
    ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
    assert!(ctx.resolve_token(&tok(&tokens, "access_token")).is_none());
    assert_eq!(
        ctx.refresh_with(&client_id, &tok(&tokens, "refresh_token"))
            .await
            .status,
        400
    );
    assert_eq!(ctx.authorize(&client_id, &[]).await.status, 200);
}

#[tokio::test]
async fn persists_revocation_after_authorization_code_reuse() {
    let p = Persist::new();
    let s = Shim::new(&p.dir, KEY);
    let mut ctx = Ctx::new().await;
    ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
    let client_id = ctx.client_id().await;
    let back = ctx.sign_in(&client_id).await;
    let code = q(&back, "code").unwrap();
    let v = verifier();
    let params = [
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("code_verifier", v.as_str()),
        ("client_id", client_id.as_str()),
    ];
    let first = ctx.exchange(&params).await.json();
    assert_eq!(ctx.exchange(&params).await.status, 400);
    ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
    assert!(ctx.resolve_token(&tok(&first, "access_token")).is_none());
}

#[tokio::test]
async fn persists_refresh_token_rotation_immediately() {
    let p = Persist::new();
    let s = Shim::new(&p.dir, KEY);
    let mut ctx = Ctx::new().await;
    ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
    let (client_id, tokens) = ctx.login().await;
    let next = ctx
        .refresh_with(&client_id, &tok(&tokens, "refresh_token"))
        .await
        .json();
    ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
    assert!(ctx.resolve_token(&tok(&tokens, "access_token")).is_none());
    assert_eq!(
        ctx.refresh_with(&client_id, &tok(&tokens, "refresh_token"))
            .await
            .status,
        400
    );
    assert_eq!(
        ctx.resolve_token(&tok(&next, "access_token")),
        Some("user-tok".to_string())
    );
    assert_eq!(
        ctx.refresh_with(&client_id, &tok(&next, "refresh_token"))
            .await
            .status,
        200
    );
}

#[tokio::test]
async fn respects_limits_on_load_keeping_clients_with_grants_and_the_newest_grants() {
    let p = Persist::new();
    let s = Shim::new(&p.dir, KEY);
    let mut ctx = Ctx::new().await;
    ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
    ctx.register_client(json!({})).await;
    let older = ctx.login().await;
    ctx.advance(1000);
    let newer = ctx.login().await;
    ctx.oauth.flush();
    ctx.restart(
        OAuthLimits {
            max_clients: 1,
            ..DEFAULT_LIMITS
        },
        |_| {},
        s.boxed(),
    )
    .await;
    assert_eq!(
        ctx.resolve_token(&tok(&newer.1, "access_token")),
        Some("user-tok".to_string())
    );
    assert!(ctx.resolve_token(&tok(&older.1, "access_token")).is_none());
    assert_eq!(ctx.authorize(&older.0, &[]).await.status, 400);
    assert_eq!(ctx.raw_register(json!({})).await.status, 503);
}

#[tokio::test]
async fn rolls_back_a_refresh_and_answers_503_when_saving_fails() {
    let p = Persist::new();
    let s = Shim::new(&p.dir, KEY);
    let mut ctx = Ctx::new().await;
    ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
    let (client_id, tokens) = ctx.login().await;
    ctx.oauth.flush();
    s.fail.store(true, Ordering::SeqCst);
    let failed = ctx
        .refresh_with(&client_id, &tok(&tokens, "refresh_token"))
        .await;
    assert_eq!(failed.status, 503);
    assert_eq!(failed.json()["error"], "temporarily_unavailable");
    assert_eq!(
        ctx.resolve_token(&tok(&tokens, "access_token")),
        Some("user-tok".to_string())
    );
    s.fail.store(false, Ordering::SeqCst);
    let r = ctx
        .refresh_with(&client_id, &tok(&tokens, "refresh_token"))
        .await;
    assert_eq!(r.status, 200);
    let next = r.json();
    ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
    assert_eq!(
        ctx.resolve_token(&tok(&next, "access_token")),
        Some("user-tok".to_string())
    );
    assert_eq!(
        ctx.refresh_with(&client_id, &tok(&tokens, "refresh_token"))
            .await
            .status,
        400
    );
}

#[tokio::test]
async fn revokes_in_memory_and_retries_saving_when_a_revocation_write_fails() {
    let p = Persist::new();
    let s = Shim::new(&p.dir, KEY);
    let mut ctx = Ctx::new().await;
    ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
    let (client_id, tokens) = ctx.login().await;
    ctx.oauth.flush();
    s.fail.store(true, Ordering::SeqCst);
    let before = s.writes.load(Ordering::SeqCst);
    ctx.oauth.revoke_paperless_token("user-tok");
    assert_eq!(s.writes.load(Ordering::SeqCst), before + 1);
    assert!(ctx.resolve_token(&tok(&tokens, "access_token")).is_none());
    s.fail.store(false, Ordering::SeqCst);
    assert!(ctx.oauth.flush());
    ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
    assert!(ctx.resolve_token(&tok(&tokens, "access_token")).is_none());
    assert_eq!(
        ctx.refresh_with(&client_id, &tok(&tokens, "refresh_token"))
            .await
            .status,
        400
    );
}

#[tokio::test]
async fn drops_malformed_entries_on_load() {
    let p = Persist::new();
    let s = Shim::new(&p.dir, KEY);
    let mut ctx = Ctx::new().await;
    let now = ctx.now();
    let client = json!({"name": "ok", "redirectUris": [REDIRECT_URI], "created": now});
    let grant = json!({
        "id": "g",
        "clientId": "good",
        "paperlessToken": "user-tok",
        "expires": now + 86_400_000,
        "accessKey": challenge_for("tok-a"),
        "accessExpires": now + 3_600_000,
        "refreshKey": challenge_for("tok-r"),
    });
    for state in [
        Value::Null,
        json!("x"),
        json!({"clients": "x", "grants": "y"}),
        json!({"clients": [], "grants": {}}),
    ] {
        s.write(&state).unwrap();
        ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
        assert!(ctx.resolve_token("tok-a").is_none());
    }
    let with = |patch: Value| {
        let mut g = grant.clone();
        for (k, v) in patch.as_object().unwrap() {
            g[k] = v.clone();
        }
        g
    };
    s.write(&json!({
        "clients": {
            "c": null,
            "d": {"name": 1, "redirectUris": [], "created": now},
            "e": {"name": "ok", "redirectUris": "x", "created": now},
            "good": client,
        },
        "grants": [
            null,
            5,
            {"id": "x"},
            with(json!({"clientId": "c"})),
            with(json!({"expires": "x"})),
            grant,
        ],
    }))
    .unwrap();
    ctx.restart(DEFAULT_LIMITS, |_| {}, s.boxed()).await;
    assert_eq!(ctx.resolve_token("tok-a"), Some("user-tok".to_string()));
    assert_eq!(ctx.authorize("good", &[]).await.status, 200);
    for id in ["c", "d", "e"] {
        assert_eq!(ctx.authorize(id, &[]).await.status, 400, "{id}");
    }
    assert_eq!(ctx.refresh_with("good", "tok-r").await.status, 200);
}

#[test]
fn tightens_an_existing_data_directory_to_0700() {
    use std::os::unix::fs::DirBuilderExt;
    let p = Persist::new();
    std::fs::DirBuilder::new()
        .mode(0o755)
        .create(&p.dir)
        .unwrap();
    assert_eq!(mode(&p.dir), 0o755);
    Shim::new(&p.dir, KEY).write(&json!({})).unwrap();
    assert_eq!(mode(&p.dir), 0o700);
}

#[tokio::test]
async fn keeps_state_in_memory_without_mcp_oauth_state_key() {
    let p = Persist::new();
    let dir = p.dir.to_str().unwrap().to_string();
    let out = probe("state_key_missing", &[("PROBE_DIR", &dir)]);
    assert_eq!(out.matches("MCP_OAUTH_STATE_KEY").count(), 1, "{out}");
    assert!(matches!(
        state_store_from_lookup(lookup(&[("PAPERLESS_MCP_DATA", &dir)])),
        Ok(None)
    ));
    let mut ctx = Ctx::new().await;
    ctx.restart(DEFAULT_LIMITS, |_| {}, None).await;
    ctx.login().await;
    ctx.oauth.flush();
    assert_eq!(std::fs::read_dir(p.root.path()).unwrap().count(), 0);
}

#[test]
fn reads_the_key_and_data_directory_from_the_environment() {
    let p = Persist::new();
    let dir = p.dir.to_str().unwrap();
    let store = state_store_from_lookup(lookup(&[
        ("PAPERLESS_MCP_DATA", dir),
        ("MCP_OAUTH_STATE_KEY", KEY),
    ]))
    .unwrap()
    .unwrap();
    assert_eq!(store.path(), p.file().to_str().unwrap());
    let err = state_store_from_lookup(lookup(&[
        ("PAPERLESS_MCP_DATA", dir),
        ("MCP_OAUTH_STATE_KEY", "short"),
    ]))
    .err()
    .unwrap();
    assert!(err.contains("at least 16"), "{err}");
}
