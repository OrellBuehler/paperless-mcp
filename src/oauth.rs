use crate::js;
use crate::oauth_state::StateStore;
use crate::paperless::client::Http;
use axum::body::Body;
use axum::http::{header, HeaderMap, HeaderValue, Method, Response, StatusCode};
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, URL_SAFE_NO_PAD};
use base64::engine::DecodePaddingMode;
use base64::Engine;
use indexmap::IndexMap;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PENDING_TTL: i64 = 600_000;
const CONSENT_TTL: i64 = 180_000;
const CODE_TTL: i64 = 60_000;
const MAX_BODY: usize = 8 * 1024;
const MAX_REDIRECT_URIS: usize = 10;
const MAX_URI_LENGTH: usize = 2000;
const MAX_NAME_LENGTH: usize = 200;
const MAX_PARAM_LENGTH: usize = 1000;
const WRITE_DELAY: u64 = 1000;
const RETRY_DELAY: u64 = 10_000;
const COOKIE_PREFIX: &str = "paperless_mcp_oauth_";
const LOCAL_HOSTS: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];

#[derive(Clone, Debug)]
pub struct OAuthSettings {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    pub provider: String,
    pub public_url: String,
    pub scopes: String,
    pub token_auth_method: String,
    pub access_token_ttl: i64,
    pub refresh_token_ttl: i64,
}

#[derive(Clone, Copy, Debug)]
pub struct OAuthLimits {
    pub max_clients: usize,
    pub max_pending: usize,
    pub max_codes: usize,
    pub max_tokens: usize,
}

pub const DEFAULT_LIMITS: OAuthLimits = OAuthLimits {
    max_clients: 1000,
    max_pending: 10_000,
    max_codes: 1000,
    max_tokens: 10_000,
};

#[derive(Clone, Debug, PartialEq)]
pub struct Credential {
    pub key: String,
    pub token: String,
    pub oauth: bool,
}

fn positive_int(value: &str, fallback: i64) -> i64 {
    match crate::config::parse_int(value) {
        Some(n) if n > 0 => n,
        _ => fallback,
    }
}

fn parse_public_url(value: &str) -> Result<String, String> {
    let url = url::Url::parse(value)
        .map_err(|_| format!("MCP_PUBLIC_URL is not a valid URL: {value}"))?;
    if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
        return Err(format!(
            "MCP_PUBLIC_URL must be an origin without a path (e.g. https://mcp.example.com), got {value}"
        ));
    }
    let host = match url.host() {
        Some(url::Host::Ipv6(a)) => format!("[{a}]"),
        Some(h) => h.to_string(),
        None => String::new(),
    };
    if url.scheme() != "https" && !LOCAL_HOSTS.contains(&host.as_str()) {
        eprintln!(
            "Warning: MCP_PUBLIC_URL is not https ({}); OAuth tokens travel in clear text",
            url.origin().ascii_serialization()
        );
    }
    Ok(url.origin().ascii_serialization())
}

pub fn settings_from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<OAuthSettings, String> {
    let val = |k: &str| get(k).unwrap_or_default().trim().to_string();
    let missing: Vec<&str> = [
        "MCP_OAUTH_ISSUER",
        "MCP_OAUTH_CLIENT_ID",
        "MCP_OAUTH_PAPERLESS_PROVIDER",
        "MCP_PUBLIC_URL",
    ]
    .into_iter()
    .filter(|k| val(k).is_empty())
    .collect();
    if !missing.is_empty() {
        return Err(format!("OAuth mode requires {}", missing.join(", ")));
    }
    let scopes = val("MCP_OAUTH_SCOPES");
    Ok(OAuthSettings {
        issuer: val("MCP_OAUTH_ISSUER").trim_end_matches('/').to_string(),
        client_id: val("MCP_OAUTH_CLIENT_ID"),
        client_secret: val("MCP_OAUTH_CLIENT_SECRET"),
        provider: val("MCP_OAUTH_PAPERLESS_PROVIDER"),
        public_url: parse_public_url(&val("MCP_PUBLIC_URL"))?,
        scopes: if scopes.is_empty() {
            "openid email profile".into()
        } else {
            scopes
        },
        token_auth_method: val("MCP_OAUTH_TOKEN_AUTH_METHOD"),
        access_token_ttl: positive_int(&val("MCP_OAUTH_ACCESS_TOKEN_TTL"), 3600),
        refresh_token_ttl: positive_int(&val("MCP_OAUTH_REFRESH_TOKEN_TTL"), 30 * 86400),
    })
}

fn random() -> String {
    let bytes: [u8; 32] = rand::random();
    URL_SAFE_NO_PAD.encode(bytes)
}

fn sha256(value: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(value.as_bytes()))
}

fn safe_equal(a: &str, b: &str) -> bool {
    let (x, y) = (a.as_bytes(), b.as_bytes());
    if x.len() != y.len() {
        return false;
    }
    x.iter().zip(y).fold(0u8, |acc, (p, q)| acc | (p ^ q)) == 0
}

fn form_encode(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}

fn form_decode(value: &str) -> Option<String> {
    let replaced = value.replace('+', " ");
    let bytes = replaced.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3)?;
            let hex = std::str::from_utf8(hex).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub fn verify_pkce(verifier: &str, challenge: &str) -> bool {
    let len = verifier.len();
    if !(43..=128).contains(&len)
        || !verifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'))
    {
        return false;
    }
    safe_equal(&sha256(verifier), challenge)
}

pub fn decode_jwt_payload(jwt: &str) -> Option<Value> {
    let part = jwt.split('.').nth(1).filter(|p| !p.is_empty())?;
    let engine = GeneralPurpose::new(
        &base64::alphabet::URL_SAFE,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );
    let bytes = engine.decode(part).ok()?;
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    v.is_object().then_some(v)
}

fn bearer_token(headers: &HeaderMap) -> Option<String> {
    let auth = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    let lower = auth.to_ascii_lowercase();
    if lower == "bearer" {
        return Some(String::new());
    }
    if lower.starts_with("bearer") {
        let rest = &auth[6..];
        if rest.starts_with(|c: char| c.is_whitespace()) {
            return Some(rest.trim().to_string());
        }
    }
    None
}

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

fn escape_html(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

fn read_cookie(headers: &HeaderMap, name: &str) -> String {
    for part in header_str(headers, "cookie").unwrap_or("").split(';') {
        if let Some(i) = part.find('=') {
            if i > 0 && part[..i].trim() == name {
                return part[i + 1..].trim().to_string();
            }
        }
    }
    String::new()
}

fn with_params(base: &str, params: &[(&str, Option<&str>)]) -> String {
    match url::Url::parse(base) {
        Ok(mut url) => {
            {
                let existing: Vec<(String, String)> = url
                    .query_pairs()
                    .map(|(k, v)| (k.into_owned(), v.into_owned()))
                    .collect();
                let mut pairs = url.query_pairs_mut();
                pairs.clear();
                let mut state: Vec<(String, String)> = existing;
                for (k, v) in params {
                    if let Some(v) = v {
                        if let Some(slot) = state.iter_mut().find(|(ek, _)| ek == k) {
                            slot.1 = v.to_string();
                        } else {
                            state.push((k.to_string(), v.to_string()));
                        }
                    }
                }
                for (k, v) in &state {
                    pairs.append_pair(k, v);
                }
            }
            if url.query() == Some("") {
                url.set_query(None);
            }
            url.to_string()
        }
        Err(_) => base.to_string(),
    }
}

fn payment_error(status: u16) -> String {
    match status {
        403 => "Paperless refused the sign-in (account not linked and signups closed)".into(),
        401 => "Paperless requires an additional sign-in step (e.g. MFA)".into(),
        400 => "Paperless rejected the identity token".into(),
        other => format!("Paperless sign-in failed ({other})"),
    }
}

type Resp = Response<Body>;

fn respond(status: u16, headers: &[(&str, String)], body: Body) -> Resp {
    let mut r = Response::new(body);
    *r.status_mut() = StatusCode::from_u16(status).unwrap_or(StatusCode::OK);
    for (k, v) in headers {
        if let (Ok(name), Ok(value)) = (
            header::HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(v),
        ) {
            r.headers_mut().append(name, value);
        }
    }
    r
}

pub fn json_response(status: u16, body: &Value, extra: &[(&str, String)]) -> Resp {
    let mut headers = vec![
        ("Content-Type", "application/json".to_string()),
        ("Cache-Control", "no-store".to_string()),
    ];
    headers.extend(extra.iter().map(|(k, v)| (*k, v.clone())));
    respond(status, &headers, Body::from(js::stringify(body)))
}

fn text_response(status: u16, message: &str) -> Resp {
    respond(
        status,
        &[
            ("Content-Type", "text/plain; charset=utf-8".into()),
            ("Cache-Control", "no-store".into()),
        ],
        Body::from(message.to_string()),
    )
}

fn redirect_response(location: &str, extra: &[(&str, String)], status: u16) -> Resp {
    let mut headers = vec![
        ("Location", location.to_string()),
        ("Cache-Control", "no-store".to_string()),
    ];
    headers.extend(extra.iter().map(|(k, v)| (*k, v.clone())));
    respond(status, &headers, Body::empty())
}

#[derive(Clone, Debug)]
struct Client {
    name: String,
    redirect_uris: Vec<String>,
    secret_hash: Option<String>,
    created: i64,
}

#[derive(Clone, Debug)]
struct Pending {
    client_id: String,
    redirect_uri: String,
    code_challenge: String,
    state: Option<String>,
    scope: Option<String>,
    nonce: String,
    verifier: String,
    binding: String,
    approved: bool,
    expires: i64,
}

#[derive(Clone, Debug)]
struct Grant {
    id: String,
    client_id: String,
    paperless_token: String,
    scope: Option<String>,
    expires: i64,
    access_key: Option<String>,
    refresh_key: Option<String>,
}

type GrantRef = Arc<Mutex<Grant>>;

struct Code {
    grant: GrantRef,
    redirect_uri: String,
    code_challenge: String,
    used: bool,
    expires: i64,
}

struct Issued {
    grant: GrantRef,
    expires: i64,
}

trait Expires {
    fn expires(&self) -> i64;
}
impl Expires for Pending {
    fn expires(&self) -> i64 {
        self.expires
    }
}
impl Expires for Code {
    fn expires(&self) -> i64 {
        self.expires
    }
}
impl Expires for Issued {
    fn expires(&self) -> i64 {
        self.expires
    }
}

fn sweep<T: Expires>(map: &mut IndexMap<String, T>, now: i64) {
    map.retain(|_, v| v.expires() > now);
}

fn has_room<T: Expires>(map: &mut IndexMap<String, T>, max: usize, now: i64) -> bool {
    if map.len() < max {
        return true;
    }
    sweep(map, now);
    map.len() < max
}

#[derive(Clone, Debug)]
struct Discovery {
    issuer: Option<String>,
    authorization_endpoint: String,
    token_endpoint: String,
    token_endpoint_auth_methods_supported: Vec<String>,
}

#[derive(Default)]
struct State {
    clients: IndexMap<String, Client>,
    pending: IndexMap<String, Pending>,
    codes: IndexMap<String, Code>,
    access: IndexMap<String, Issued>,
    refresh: IndexMap<String, Issued>,
    dirty: bool,
    timer: Option<tokio::task::JoinHandle<()>>,
}

pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

pub fn system_clock() -> Clock {
    Arc::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    })
}

struct Inner {
    settings: OAuthSettings,
    paperless_url: String,
    limits: OAuthLimits,
    store: Option<Box<dyn StateStore>>,
    clock: Clock,
    http: Http,
    state: Mutex<State>,
    discovery: tokio::sync::Mutex<Option<Discovery>>,
    resource_metadata_url: String,
    callback_url: String,
    cookie_attrs: String,
}

#[derive(Clone)]
pub struct OAuth(Arc<Inner>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    ProtectedResource,
    AuthorizationServer,
    Register,
    Authorize,
    Consent,
    Callback,
    Token,
}

fn is_finite(v: Option<&Value>) -> bool {
    v.map(|v| v.is_number()).unwrap_or(false)
}

fn is_str_or_none(v: Option<&Value>) -> bool {
    matches!(v, None | Some(Value::Null) | Some(Value::String(_)))
}

fn is_num_or_none(v: Option<&Value>) -> bool {
    matches!(v, None | Some(Value::Null)) || is_finite(v)
}

fn valid_client(v: &Value) -> Option<Client> {
    let o = v.as_object()?;
    let name = o.get("name")?.as_str()?.to_string();
    let uris = o.get("redirectUris")?.as_array()?;
    let redirect_uris: Option<Vec<String>> = uris
        .iter()
        .map(|u| u.as_str().map(str::to_string))
        .collect();
    if !is_finite(o.get("created")) || !is_str_or_none(o.get("secretHash")) {
        return None;
    }
    Some(Client {
        name,
        redirect_uris: redirect_uris?,
        secret_hash: o
            .get("secretHash")
            .and_then(Value::as_str)
            .map(str::to_string),
        created: o.get("created")?.as_f64()? as i64,
    })
}

struct SavedGrant {
    grant: Grant,
    access_expires: Option<i64>,
}

fn valid_grant(v: &Value) -> Option<SavedGrant> {
    let o = v.as_object()?;
    let s = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_string);
    if !is_finite(o.get("expires"))
        || !is_str_or_none(o.get("scope"))
        || !is_str_or_none(o.get("accessKey"))
        || !is_num_or_none(o.get("accessExpires"))
    {
        return None;
    }
    Some(SavedGrant {
        grant: Grant {
            id: s("id")?,
            client_id: s("clientId")?,
            paperless_token: s("paperlessToken")?,
            scope: s("scope"),
            expires: o.get("expires")?.as_f64()? as i64,
            access_key: s("accessKey"),
            refresh_key: Some(s("refreshKey")?),
        },
        access_expires: o
            .get("accessExpires")
            .and_then(Value::as_f64)
            .map(|f| f as i64),
    })
}

fn can_parse_url(s: &str) -> bool {
    url::Url::parse(s).is_ok()
}

struct Issues(Vec<Value>);

impl Issues {
    fn invalid_type(&mut self, expected: &str, path: &[Value], value: Option<&Value>) {
        let received = match value {
            None => "undefined",
            Some(Value::Null) => "null",
            Some(Value::Bool(_)) => "boolean",
            Some(Value::Number(_)) => "number",
            Some(Value::String(_)) => "string",
            Some(Value::Array(_)) => "array",
            Some(Value::Object(_)) => "object",
        };
        self.0.push(json!({
            "expected": expected,
            "code": "invalid_type",
            "path": path,
            "message": format!("Invalid input: expected {expected}, received {received}"),
        }));
    }
}

fn path_of(parts: &[Value]) -> Vec<Value> {
    parts.to_vec()
}

fn safe_url_issues(value: &str, path: &[Value]) -> Vec<Value> {
    let trimmed = value.trim();
    let mut issues = Vec::new();
    if !can_parse_url(trimmed) {
        issues.push(json!({
            "code": "invalid_format",
            "format": "url",
            "path": path_of(path),
            "message": "Invalid URL",
        }));
        issues.push(json!({
            "code": "custom",
            "message": "URL must be parseable",
            "fatal": true,
            "path": path_of(path),
        }));
        return issues;
    }
    let scheme = url::Url::parse(trimmed)
        .map(|u| u.scheme().to_string())
        .unwrap_or_default();
    if matches!(scheme.as_str(), "javascript" | "data" | "vbscript") {
        issues.push(json!({
            "code": "custom",
            "path": path_of(path),
            "message": "URL cannot use javascript:, data:, or vbscript: scheme",
        }));
    }
    issues
}

fn validate_metadata(body: &Value) -> Result<Map<String, Value>, String> {
    let mut issues = Issues(Vec::new());
    let Some(obj) = body.as_object() else {
        issues.invalid_type("object", &[], Some(body));
        return Err(serde_json::to_string_pretty(&issues.0).unwrap_or_default());
    };
    let mut out = Map::new();
    let str_field =
        |name: &str, issues: &mut Issues, out: &mut Map<String, Value>| match obj.get(name) {
            None => {}
            Some(Value::String(s)) => {
                out.insert(name.into(), Value::String(s.clone()));
            }
            other => issues.invalid_type("string", &[json!(name)], other),
        };
    let str_array =
        |name: &str, issues: &mut Issues, out: &mut Map<String, Value>| match obj.get(name) {
            None => {}
            Some(Value::Array(items)) => {
                let mut ok = true;
                for (i, item) in items.iter().enumerate() {
                    if !item.is_string() {
                        ok = false;
                        issues.invalid_type("string", &[json!(name), json!(i)], Some(item));
                    }
                }
                if ok {
                    out.insert(name.into(), Value::Array(items.clone()));
                }
            }
            other => issues.invalid_type("array", &[json!(name)], other),
        };
    let safe_url =
        |name: &str, issues: &mut Issues, out: &mut Map<String, Value>| match obj.get(name) {
            None => {}
            Some(Value::String(s)) => {
                let found = safe_url_issues(s, &[json!(name)]);
                if found.is_empty() {
                    out.insert(name.into(), Value::String(s.trim().to_string()));
                }
                issues.0.extend(found);
            }
            other => issues.invalid_type("string", &[json!(name)], other),
        };
    let optional_safe_url = |name: &str, issues: &mut Issues, out: &mut Map<String, Value>| {
        match obj.get(name) {
            None => {}
            Some(Value::String(s)) if s.is_empty() => {
                out.insert(name.into(), Value::String(String::new()));
            }
            Some(Value::String(s)) => {
                let found = safe_url_issues(s, &[]);
                if found.is_empty() {
                    out.insert(name.into(), Value::String(s.trim().to_string()));
                } else {
                    issues.0.push(json!({
                        "code": "invalid_union",
                        "errors": [
                            found,
                            [{
                                "code": "invalid_value",
                                "values": [""],
                                "path": [],
                                "message": "Invalid input: expected \"\"",
                            }],
                        ],
                        "path": [name],
                        "message": "Invalid input",
                    }));
                }
            }
            other => {
                issues.0.push(json!({
                "code": "invalid_union",
                "errors": [
                    [{
                        "expected": "string",
                        "code": "invalid_type",
                        "path": [],
                        "message": format!("Invalid input: expected string, received {}", received_name(other)),
                    }],
                    [{
                        "code": "invalid_value",
                        "values": [""],
                        "path": [],
                        "message": "Invalid input: expected \"\"",
                    }],
                ],
                "path": [name],
                "message": "Invalid input",
            }));
            }
        }
    };

    match obj.get("redirect_uris") {
        Some(Value::Array(items)) => {
            let mut ok = true;
            let mut cleaned = Vec::new();
            for (i, item) in items.iter().enumerate() {
                match item {
                    Value::String(s) => {
                        let found = safe_url_issues(s, &[json!("redirect_uris"), json!(i)]);
                        if found.is_empty() {
                            cleaned.push(Value::String(s.trim().to_string()));
                        } else {
                            ok = false;
                            issues.0.extend(found);
                        }
                    }
                    other => {
                        ok = false;
                        issues.invalid_type(
                            "string",
                            &[json!("redirect_uris"), json!(i)],
                            Some(other),
                        );
                    }
                }
            }
            if ok {
                out.insert("redirect_uris".into(), Value::Array(cleaned));
            }
        }
        other => issues.invalid_type("array", &[json!("redirect_uris")], other),
    }
    str_field("token_endpoint_auth_method", &mut issues, &mut out);
    str_array("grant_types", &mut issues, &mut out);
    str_array("response_types", &mut issues, &mut out);
    str_field("client_name", &mut issues, &mut out);
    safe_url("client_uri", &mut issues, &mut out);
    optional_safe_url("logo_uri", &mut issues, &mut out);
    str_field("scope", &mut issues, &mut out);
    str_array("contacts", &mut issues, &mut out);
    optional_safe_url("tos_uri", &mut issues, &mut out);
    str_field("policy_uri", &mut issues, &mut out);
    safe_url("jwks_uri", &mut issues, &mut out);
    if let Some(v) = obj.get("jwks") {
        out.insert("jwks".into(), v.clone());
    }
    str_field("software_id", &mut issues, &mut out);
    str_field("software_version", &mut issues, &mut out);
    str_field("software_statement", &mut issues, &mut out);
    if issues.0.is_empty() {
        Ok(out)
    } else {
        Err(serde_json::to_string_pretty(&issues.0).unwrap_or_default())
    }
}

fn received_name(value: Option<&Value>) -> &'static str {
    match value {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}

struct Params(Vec<(String, String)>);

impl Params {
    fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

async fn read_text(body: Body) -> Result<String, String> {
    match axum::body::to_bytes(body, MAX_BODY).await {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(_) => Err("Request body too large".into()),
    }
}

async fn read_params(headers: &HeaderMap, body: Body) -> Result<Params, String> {
    let text = read_text(body).await?;
    if header_str(headers, "content-type")
        .unwrap_or("")
        .contains("application/json")
    {
        let parsed: Value = if text.is_empty() {
            json!({})
        } else {
            serde_json::from_str(&text).map_err(|e| e.to_string())?
        };
        let pairs = match parsed {
            Value::Object(map) => map
                .into_iter()
                .filter_map(|(k, v)| match v {
                    Value::String(s) => Some((k, s)),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        return Ok(Params(pairs));
    }
    Ok(Params(
        url::form_urlencoded::parse(text.as_bytes())
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect(),
    ))
}

fn resource_allowed(requested: &str, configured: &str) -> bool {
    let (Ok(r), Ok(c)) = (url::Url::parse(requested), url::Url::parse(configured)) else {
        return false;
    };
    if r.origin().ascii_serialization() != c.origin().ascii_serialization() {
        return false;
    }
    if r.path().len() < c.path().len() {
        return false;
    }
    let slash = |p: &str| {
        if p.ends_with('/') {
            p.to_string()
        } else {
            format!("{p}/")
        }
    };
    slash(r.path()).starts_with(&slash(c.path()))
}

impl OAuth {
    pub fn try_new(
        settings: OAuthSettings,
        paperless_url: &str,
        limits: OAuthLimits,
        store: Option<Box<dyn StateStore>>,
        clock: Clock,
    ) -> Result<Self, String> {
        let public = settings.public_url.clone();
        let secure = if public.starts_with("https:") {
            "; Secure"
        } else {
            ""
        };
        let saved = match &store {
            Some(s) => s.read()?,
            None => None,
        };
        let inner = Inner {
            paperless_url: paperless_url.to_string(),
            resource_metadata_url: format!("{public}/.well-known/oauth-protected-resource/mcp"),
            callback_url: format!("{public}/oauth/callback"),
            cookie_attrs: format!("Path=/oauth; HttpOnly; SameSite=Lax{secure}"),
            settings,
            limits,
            store,
            clock,
            http: Http::default(),
            state: Mutex::new(State::default()),
            discovery: tokio::sync::Mutex::new(None),
        };
        let oauth = Self(Arc::new(inner));
        if let Some(saved) = saved {
            oauth.restore(&saved);
        }
        Ok(oauth)
    }

    fn now(&self) -> i64 {
        (self.0.clock)()
    }

    pub fn resource_metadata_url(&self) -> &str {
        &self.0.resource_metadata_url
    }

    fn cookie_name(&self, key: &str) -> String {
        format!("{COOKIE_PREFIX}{}", &sha256(key)[..16])
    }

    fn clear_cookie(&self, key: &str) -> (&'static str, String) {
        (
            "Set-Cookie",
            format!(
                "{}=; {}; Max-Age=0",
                self.cookie_name(key),
                self.0.cookie_attrs
            ),
        )
    }

    fn snapshot(&self, st: &State) -> Value {
        let now = self.now();
        let mut grants = Vec::new();
        for issued in st.refresh.values() {
            if issued.expires <= now {
                continue;
            }
            let grant = issued.grant.lock().unwrap().clone();
            let access_expires = grant
                .access_key
                .as_ref()
                .and_then(|k| st.access.get(k))
                .filter(|a| a.expires > now)
                .map(|a| a.expires);
            let mut g = Map::new();
            g.insert("id".into(), json!(grant.id));
            g.insert("clientId".into(), json!(grant.client_id));
            g.insert("paperlessToken".into(), json!(grant.paperless_token));
            if let Some(s) = &grant.scope {
                g.insert("scope".into(), json!(s));
            }
            g.insert("expires".into(), json!(grant.expires));
            if let Some(k) = &grant.access_key {
                g.insert("accessKey".into(), json!(k));
            }
            if let Some(k) = &grant.refresh_key {
                g.insert("refreshKey".into(), json!(k));
            }
            if let Some(e) = access_expires {
                g.insert("accessExpires".into(), json!(e));
            }
            grants.push(Value::Object(g));
        }
        let mut clients = Map::new();
        for (id, c) in &st.clients {
            let mut o = Map::new();
            o.insert("name".into(), json!(c.name));
            o.insert("redirectUris".into(), json!(c.redirect_uris));
            if let Some(h) = &c.secret_hash {
                o.insert("secretHash".into(), json!(h));
            }
            o.insert("created".into(), json!(c.created));
            clients.insert(id.clone(), Value::Object(o));
        }
        json!({"clients": clients, "grants": grants})
    }

    fn restore(&self, saved: &Value) {
        let Some(obj) = saved.as_object() else { return };
        let obj = match js::order_keys(Value::Object(obj.clone())) {
            Value::Object(o) => o,
            _ => return,
        };
        let now = self.now();
        let limits = self.0.limits;
        let mut grants: Vec<SavedGrant> = obj
            .get("grants")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(valid_grant).collect())
            .unwrap_or_default();
        grants.retain(|g| g.grant.expires > now);
        grants.sort_by_key(|g| std::cmp::Reverse(g.grant.expires));
        grants.truncate(limits.max_tokens);
        let saved_clients = obj.get("clients").and_then(Value::as_object);
        let mut st = self.0.state.lock().unwrap();
        let mut ids: Vec<String> = grants.iter().map(|g| g.grant.client_id.clone()).collect();
        if let Some(sc) = saved_clients {
            ids.extend(sc.keys().cloned());
        }
        for id in ids {
            if st.clients.len() >= limits.max_clients {
                break;
            }
            let c = saved_clients.and_then(|sc| sc.get(&id));
            if !st.clients.contains_key(&id) {
                if let Some(client) = c.and_then(valid_client) {
                    st.clients.insert(id, client);
                }
            }
        }
        for g in grants {
            if !st.clients.contains_key(&g.grant.client_id) {
                continue;
            }
            let refresh_key = g.grant.refresh_key.clone().unwrap_or_default();
            let access_key = g.grant.access_key.clone();
            let mut grant = g.grant;
            grant.access_key = None;
            let expires = grant.expires;
            let grant = Arc::new(Mutex::new(grant));
            st.refresh.insert(
                refresh_key,
                Issued {
                    grant: grant.clone(),
                    expires,
                },
            );
            if let (Some(key), Some(ae)) = (access_key, g.access_expires) {
                if ae > now {
                    grant.lock().unwrap().access_key = Some(key.clone());
                    st.access.insert(
                        key,
                        Issued {
                            grant: grant.clone(),
                            expires: ae,
                        },
                    );
                }
            }
        }
    }

    fn schedule(&self, st: &mut State, delay: u64) {
        if st.timer.is_some() {
            return;
        }
        let me = self.clone();
        st.timer = Some(tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            let mut st = me.0.state.lock().unwrap();
            st.timer = None;
            me.flush_locked(&mut st);
        }));
    }

    fn flush_locked(&self, st: &mut State) -> bool {
        if let Some(t) = st.timer.take() {
            t.abort();
        }
        let Some(store) = &self.0.store else {
            return true;
        };
        if !st.dirty {
            return true;
        }
        st.dirty = false;
        match store.write(&self.snapshot(st)) {
            Ok(()) => true,
            Err(e) => {
                st.dirty = true;
                self.schedule(st, RETRY_DELAY);
                eprintln!("paperless-mcp could not save OAuth state: {e}");
                false
            }
        }
    }

    pub fn flush(&self) -> bool {
        let mut st = self.0.state.lock().unwrap();
        self.flush_locked(&mut st)
    }

    fn persist(&self, st: &mut State, now: bool) -> bool {
        if self.0.store.is_none() {
            return true;
        }
        st.dirty = true;
        if now {
            return self.flush_locked(st);
        }
        self.schedule(st, WRITE_DELAY);
        true
    }

    fn client_has_room(&self, st: &mut State) -> bool {
        let limits = self.0.limits;
        if st.clients.len() < limits.max_clients {
            return true;
        }
        let now = self.now();
        sweep(&mut st.pending, now);
        sweep(&mut st.codes, now);
        sweep(&mut st.access, now);
        sweep(&mut st.refresh, now);
        let mut active: std::collections::HashSet<String> = std::collections::HashSet::new();
        for p in st.pending.values() {
            if p.approved {
                active.insert(p.client_id.clone());
            }
        }
        for c in st.codes.values() {
            active.insert(c.grant.lock().unwrap().client_id.clone());
        }
        for map in [&st.access, &st.refresh] {
            for v in map.values() {
                active.insert(v.grant.lock().unwrap().client_id.clone());
            }
        }
        let cutoff = now - PENDING_TTL;
        let remove: Vec<String> = st
            .clients
            .iter()
            .filter(|(id, c)| !active.contains(*id) && c.created <= cutoff)
            .map(|(id, _)| id.clone())
            .collect();
        for id in remove {
            if st.clients.shift_remove(&id).is_some() {
                self.persist(st, false);
            }
        }
        st.clients.len() < limits.max_clients
    }

    fn issue(&self, st: &mut State, grant: &GrantRef) -> Value {
        let now = self.now();
        let mut g = grant.lock().unwrap();
        let access_expires = (now + self.0.settings.access_token_ttl * 1000).min(g.expires);
        let access_token = random();
        let refresh_token = random();
        if let Some(k) = &g.access_key {
            st.access.shift_remove(k);
        }
        if let Some(k) = &g.refresh_key {
            st.refresh.shift_remove(k);
        }
        let access_key = sha256(&access_token);
        let refresh_key = sha256(&refresh_token);
        g.access_key = Some(access_key.clone());
        g.refresh_key = Some(refresh_key.clone());
        st.access.insert(
            access_key,
            Issued {
                grant: grant.clone(),
                expires: access_expires,
            },
        );
        st.refresh.insert(
            refresh_key,
            Issued {
                grant: grant.clone(),
                expires: g.expires,
            },
        );
        let mut out = Map::new();
        out.insert("access_token".into(), json!(access_token));
        out.insert("token_type".into(), json!("Bearer"));
        out.insert(
            "expires_in".into(),
            json!(std::cmp::max(1, (access_expires - now).div_euclid(1000))),
        );
        out.insert("refresh_token".into(), json!(refresh_token));
        if let Some(scope) = g.scope.as_ref().filter(|s| !s.is_empty()) {
            out.insert("scope".into(), json!(scope));
        }
        Value::Object(out)
    }

    fn revoke(&self, st: &mut State, matches: impl Fn(&Grant) -> bool) {
        let mut revoked = false;
        for map in [&mut st.access, &mut st.refresh] {
            let before = map.len();
            map.retain(|_, v| !matches(&v.grant.lock().unwrap()));
            if map.len() != before {
                revoked = true;
            }
        }
        if revoked {
            self.persist(st, true);
        }
    }

    pub fn revoke_paperless_token(&self, token: &str) {
        let mut st = self.0.state.lock().unwrap();
        self.revoke(&mut st, |g| g.paperless_token == token);
    }

    pub fn resolve(&self, headers: &HeaderMap) -> Option<Credential> {
        if let Some(t) = bearer_token(headers) {
            if t.is_empty() {
                return None;
            }
            let st = self.0.state.lock().unwrap();
            let entry = st.access.get(&sha256(&t))?;
            if entry.expires <= self.now() {
                return None;
            }
            let g = entry.grant.lock().unwrap();
            return Some(Credential {
                key: format!("oauth:{}", g.id),
                token: g.paperless_token.clone(),
                oauth: true,
            });
        }
        let x = header_str(headers, "x-paperless-token")?.trim();
        if x.is_empty() {
            return None;
        }
        Some(Credential {
            key: format!("raw:{x}"),
            token: x.to_string(),
            oauth: false,
        })
    }

    pub fn challenge(&self, headers: &HeaderMap) -> Resp {
        let presented = bearer_token(headers).is_some();
        let mut params = vec![format!(
            "resource_metadata=\"{}\"",
            self.0.resource_metadata_url
        )];
        if presented {
            params.insert(0, "error=\"invalid_token\"".into());
        }
        json_response(
            401,
            &json!({
                "error": if presented { "invalid_token" } else { "unauthorized" },
                "error_description": if presented {
                    "Access token is invalid or expired"
                } else {
                    "Authorization required (OAuth bearer token or X-Paperless-Token)"
                },
            }),
            &[("WWW-Authenticate", format!("Bearer {}", params.join(", ")))],
        )
    }

    pub fn consent_origin(&self, method: &Method, raw_target: &str, origin: Option<&str>) -> bool {
        *method == Method::POST
            && raw_target.split('?').next() == Some("/oauth/consent")
            && origin == Some(self.0.settings.public_url.as_str())
    }

    pub fn route(method: &Method, path: &str) -> Option<Route> {
        match (method.as_str(), path) {
            ("GET", "/.well-known/oauth-protected-resource")
            | ("GET", "/.well-known/oauth-protected-resource/mcp") => {
                Some(Route::ProtectedResource)
            }
            ("GET", "/.well-known/oauth-authorization-server") => Some(Route::AuthorizationServer),
            ("POST", "/register") => Some(Route::Register),
            ("GET", "/authorize") => Some(Route::Authorize),
            ("POST", "/oauth/consent") => Some(Route::Consent),
            ("GET", "/oauth/callback") => Some(Route::Callback),
            ("POST", "/token") => Some(Route::Token),
            _ => None,
        }
    }

    pub async fn handle(
        &self,
        route: Route,
        headers: &HeaderMap,
        query: Vec<(String, String)>,
        body: Body,
    ) -> Resp {
        match route {
            Route::ProtectedResource => json_response(
                200,
                &json!({
                    "resource": format!("{}/mcp", self.0.settings.public_url),
                    "authorization_servers": [self.0.settings.public_url],
                    "bearer_methods_supported": ["header"],
                }),
                &[],
            ),
            Route::AuthorizationServer => {
                let p = &self.0.settings.public_url;
                json_response(
                    200,
                    &json!({
                        "issuer": p,
                        "authorization_endpoint": format!("{p}/authorize"),
                        "token_endpoint": format!("{p}/token"),
                        "registration_endpoint": format!("{p}/register"),
                        "response_types_supported": ["code"],
                        "grant_types_supported": ["authorization_code", "refresh_token"],
                        "code_challenge_methods_supported": ["S256"],
                        "token_endpoint_auth_methods_supported": ["none", "client_secret_post", "client_secret_basic"],
                    }),
                    &[],
                )
            }
            Route::Register => self.register(body).await,
            Route::Authorize => self.authorize(&Params(query)),
            Route::Consent => self.consent(headers, body).await,
            Route::Callback => self.callback(headers, &Params(query)).await,
            Route::Token => self.token(headers, body).await,
        }
    }

    async fn register(&self, body: Body) -> Resp {
        let invalid = |description: &str| {
            json_response(
                400,
                &json!({"error": "invalid_client_metadata", "error_description": description}),
                &[],
            )
        };
        let text = match read_text(body).await {
            Ok(t) => t,
            Err(e) => return invalid(&e),
        };
        let parsed: Value = match if text.is_empty() {
            Ok(json!({}))
        } else {
            serde_json::from_str(&text)
        } {
            Ok(v) => v,
            Err(_) => return invalid("Invalid JSON"),
        };
        let meta = match validate_metadata(&parsed) {
            Ok(m) => m,
            Err(message) => return invalid(&message),
        };
        let redirect_uris: Vec<String> = meta
            .get("redirect_uris")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        if redirect_uris.len() > MAX_REDIRECT_URIS {
            return invalid(&format!(
                "At most {MAX_REDIRECT_URIS} redirect_uris are allowed"
            ));
        }
        if redirect_uris
            .iter()
            .any(|u| js::utf16_len(u) > MAX_URI_LENGTH)
        {
            return invalid(&format!(
                "redirect_uris must be at most {MAX_URI_LENGTH} characters"
            ));
        }
        let name = meta
            .get("client_name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if js::utf16_len(&name) > MAX_NAME_LENGTH {
            return invalid(&format!(
                "client_name must be at most {MAX_NAME_LENGTH} characters"
            ));
        }
        let mut st = self.0.state.lock().unwrap();
        if !self.client_has_room(&mut st) {
            return json_response(
                503,
                &json!({
                    "error": "temporarily_unavailable",
                    "error_description": "Too many registered clients, try again later",
                }),
                &[],
            );
        }
        let method = match meta
            .get("token_endpoint_auth_method")
            .and_then(Value::as_str)
        {
            Some(m @ ("client_secret_post" | "client_secret_basic")) => m.to_string(),
            _ => "none".to_string(),
        };
        let client_id = random();
        let secret = (method != "none").then(random);
        let now = self.now();
        st.clients.insert(
            client_id.clone(),
            Client {
                name,
                redirect_uris,
                secret_hash: secret.as_deref().map(sha256),
                created: now,
            },
        );
        self.persist(&mut st, false);
        let mut out = meta.clone();
        out.insert("client_id".into(), json!(client_id));
        out.insert("client_id_issued_at".into(), json!(now.div_euclid(1000)));
        out.insert("token_endpoint_auth_method".into(), json!(method));
        out.insert(
            "grant_types".into(),
            json!(["authorization_code", "refresh_token"]),
        );
        out.insert("response_types".into(), json!(["code"]));
        if let Some(secret) = secret {
            out.insert("client_secret".into(), json!(secret));
            out.insert("client_secret_expires_at".into(), json!(0));
        }
        json_response(201, &Value::Object(out), &[])
    }

    fn bound_pending(&self, st: &State, headers: &HeaderMap, key: &str) -> Option<Pending> {
        let p = st.pending.get(key)?;
        if p.expires <= self.now() {
            return None;
        }
        let cookie = read_cookie(headers, &self.cookie_name(key));
        (!cookie.is_empty() && safe_equal(&sha256(&cookie), &p.binding)).then(|| p.clone())
    }

    fn consent_page(&self, key: &str, cookie: &str, client: &Client, redirect_uri: &str) -> Resp {
        let html = format!(
            "<!doctype html>\n<html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>Authorize Paperless access</title>\n<style>body{{font-family:system-ui,sans-serif;max-width:32rem;margin:4rem auto;padding:0 1rem;line-height:1.5}}code{{word-break:break-all}}button{{margin-right:1rem;padding:.5rem 1rem;font:inherit}}</style></head>\n<body><h1>Authorize Paperless access</h1>\n<p><strong>{}</strong> wants to access your Paperless documents through paperless-mcp. After you sign in, access is handed to:</p>\n<p><code>{}</code></p>\n<p>Only continue if you started this connection yourself.</p>\n<form method=\"post\" action=\"/oauth/consent\"><input type=\"hidden\" name=\"id\" value=\"{}\">\n<button type=\"submit\" name=\"action\" value=\"approve\">Continue to sign in</button><button type=\"submit\" name=\"action\" value=\"deny\">Deny</button></form>\n</body></html>",
            escape_html(if client.name.is_empty() { "An MCP client" } else { &client.name }),
            escape_html(redirect_uri),
            escape_html(key),
        );
        respond(
            200,
            &[
                ("Content-Type", "text/html; charset=utf-8".into()),
                ("Cache-Control", "no-store".into()),
                ("X-Frame-Options", "DENY".into()),
                (
                    "Content-Security-Policy",
                    "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'".into(),
                ),
                ("Referrer-Policy", "same-origin".into()),
                (
                    "Set-Cookie",
                    format!(
                        "{}={cookie}; {}; Max-Age={}",
                        self.cookie_name(key),
                        self.0.cookie_attrs,
                        PENDING_TTL / 1000
                    ),
                ),
            ],
            Body::from(html),
        )
    }

    async fn discover(&self) -> Result<Discovery, String> {
        let mut cached = self.0.discovery.lock().await;
        if let Some(d) = cached.as_ref() {
            return Ok(d.clone());
        }
        let issuer = &self.0.settings.issuer;
        let url = if issuer.contains("/.well-known/") {
            issuer.clone()
        } else {
            format!("{issuer}/.well-known/openid-configuration")
        };
        let res = self
            .0
            .http
            .client()
            .get(&url)
            .send()
            .await
            .map_err(|_| "fetch failed".to_string())?;
        if !res.status().is_success() {
            return Err(format!("OIDC discovery failed ({})", res.status().as_u16()));
        }
        let data: Value =
            serde_json::from_str(&res.text().await.map_err(|_| "fetch failed".to_string())?)
                .map_err(|e| format!("Unexpected token in JSON: {e}"))?;
        let s = |k: &str| data.get(k).and_then(Value::as_str).map(str::to_string);
        let d = Discovery {
            issuer: s("issuer"),
            authorization_endpoint: s("authorization_endpoint").unwrap_or_default(),
            token_endpoint: s("token_endpoint").unwrap_or_default(),
            token_endpoint_auth_methods_supported: data
                .get("token_endpoint_auth_methods_supported")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
        };
        *cached = Some(d.clone());
        Ok(d)
    }

    async fn consent(&self, headers: &HeaderMap, body: Body) -> Resp {
        let params = match read_params(headers, body).await {
            Ok(p) => p,
            Err(_) => return text_response(400, "Invalid request."),
        };
        let key = params.get("id").unwrap_or("").to_string();
        let p = {
            let st = self.0.state.lock().unwrap();
            self.bound_pending(&st, headers, &key)
        };
        let Some(p) = p.filter(|p| !p.approved) else {
            return text_response(
                400,
                "Authorization request expired or unknown. Start the sign-in again.",
            );
        };
        let fail = |error: &str, description: &str| {
            self.0.state.lock().unwrap().pending.shift_remove(&key);
            redirect_response(
                &with_params(
                    &p.redirect_uri,
                    &[
                        ("error", Some(error)),
                        ("error_description", Some(description)),
                        ("state", p.state.as_deref()),
                    ],
                ),
                &[self.clear_cookie(&key)],
                303,
            )
        };
        if params.get("action") != Some("approve") {
            return fail("access_denied", "The user denied the request");
        }
        let idp = match self.discover().await {
            Ok(d) => d,
            Err(_) => {
                return fail(
                    "temporarily_unavailable",
                    "Identity provider discovery failed",
                )
            }
        };
        {
            let mut st = self.0.state.lock().unwrap();
            if let Some(entry) = st.pending.get_mut(&key) {
                entry.approved = true;
                entry.expires = self.now() + PENDING_TTL;
            }
        }
        let settings = &self.0.settings;
        redirect_response(
            &with_params(
                &idp.authorization_endpoint,
                &[
                    ("response_type", Some("code")),
                    ("client_id", Some(&settings.client_id)),
                    ("redirect_uri", Some(&self.0.callback_url)),
                    ("scope", Some(&settings.scopes)),
                    ("state", Some(&key)),
                    ("nonce", Some(&p.nonce)),
                    ("code_challenge", Some(&sha256(&p.verifier))),
                    ("code_challenge_method", Some("S256")),
                ],
            ),
            &[],
            303,
        )
    }

    fn authorize(&self, q: &Params) -> Resp {
        let mut st = self.0.state.lock().unwrap();
        let client_id = q.get("client_id").unwrap_or("");
        let client = st.clients.get(client_id).cloned();
        let redirect_uri = q.get("redirect_uri").unwrap_or("").to_string();
        let state = q.get("state").filter(|s| !s.is_empty()).map(str::to_string);
        let scope = q.get("scope").filter(|s| !s.is_empty()).map(str::to_string);
        let code_challenge = q.get("code_challenge").unwrap_or("").to_string();
        let resource = q.get("resource").filter(|s| !s.is_empty());
        let challenge_ok = code_challenge.len() == 43
            && code_challenge
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        let error = match &client {
            None => Some("Unknown client_id. The server may have restarted; reconnect the server in your MCP client."),
            Some(c) if !c.redirect_uris.contains(&redirect_uri) => {
                Some("redirect_uri is not registered for this client.")
            }
            _ if q.get("response_type") != Some("code") => Some("response_type must be code."),
            _ if !challenge_ok || q.get("code_challenge_method") != Some("S256") => {
                Some("PKCE with code_challenge_method=S256 is required.")
            }
            _ if resource
                .map(|r| !resource_allowed(r, &self.0.settings.public_url))
                .unwrap_or(false) =>
            {
                Some("Unknown resource.")
            }
            _ if state.as_deref().map(js::utf16_len).unwrap_or(0) > MAX_PARAM_LENGTH
                || scope.as_deref().map(js::utf16_len).unwrap_or(0) > MAX_PARAM_LENGTH =>
            {
                Some("state or scope is too long.")
            }
            _ => None,
        };
        let (Some(client), None) = (client, error) else {
            return text_response(
                400,
                &format!("Invalid authorization request: {}", error.unwrap_or("null")),
            );
        };
        let now = self.now();
        let max = self.0.limits.max_pending;
        if !has_room(&mut st.pending, max, now) {
            while st.pending.len() >= max {
                if st.pending.shift_remove_index(0).is_none() {
                    break;
                }
            }
        }
        let key = random();
        let cookie = random();
        st.pending.insert(
            key.clone(),
            Pending {
                client_id: client_id.to_string(),
                redirect_uri: redirect_uri.clone(),
                code_challenge,
                state,
                scope,
                nonce: random(),
                verifier: random(),
                binding: sha256(&cookie),
                approved: false,
                expires: now + CONSENT_TTL,
            },
        );
        drop(st);
        self.consent_page(&key, &cookie, &client, &redirect_uri)
    }

    async fn exchange_code(
        &self,
        idp: &Discovery,
        code: &str,
        verifier: &str,
    ) -> Result<String, String> {
        let settings = &self.0.settings;
        let mut form: Vec<(String, String)> = vec![
            ("grant_type".into(), "authorization_code".into()),
            ("code".into(), code.into()),
            ("redirect_uri".into(), self.0.callback_url.clone()),
            ("code_verifier".into(), verifier.into()),
        ];
        let mut req_headers: Vec<(&str, String)> = vec![
            ("Content-Type", "application/x-www-form-urlencoded".into()),
            ("Accept", "application/json".into()),
        ];
        let methods = &idp.token_endpoint_auth_methods_supported;
        let basic = !settings.client_secret.is_empty()
            && if !settings.token_auth_method.is_empty() {
                settings.token_auth_method == "client_secret_basic"
            } else {
                !methods.iter().any(|m| m == "client_secret_post")
                    && methods.iter().any(|m| m == "client_secret_basic")
            };
        if basic {
            let credentials = format!(
                "{}:{}",
                form_encode(&settings.client_id),
                form_encode(&settings.client_secret)
            );
            req_headers.push((
                "Authorization",
                format!(
                    "Basic {}",
                    base64::engine::general_purpose::STANDARD.encode(credentials)
                ),
            ));
        } else {
            form.push(("client_id".into(), settings.client_id.clone()));
            if !settings.client_secret.is_empty() {
                form.push(("client_secret".into(), settings.client_secret.clone()));
            }
        }
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(form.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .finish();
        let mut req = self.0.http.client().post(&idp.token_endpoint);
        for (k, v) in &req_headers {
            req = req.header(*k, v);
        }
        let r = req
            .body(body)
            .send()
            .await
            .map_err(|_| "fetch failed".to_string())?;
        if !r.status().is_success() {
            return Err(format!(
                "Identity provider token exchange failed ({})",
                r.status().as_u16()
            ));
        }
        let data: Value = serde_json::from_str(&r.text().await.map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        match data.get("id_token") {
            Some(Value::String(s)) => Ok(s.clone()),
            _ => Err("Identity provider returned no id_token".into()),
        }
    }

    async fn paperless_login(&self, id_token: &str) -> Result<String, String> {
        let settings = &self.0.settings;
        let r = self
            .0
            .http
            .client()
            .post(format!(
                "{}/api/auth/headless/app/v1/auth/provider/token",
                self.0.paperless_url
            ))
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .body(js::stringify(&json!({
                "provider": settings.provider,
                "process": "login",
                "token": {"client_id": settings.client_id, "id_token": id_token},
            })))
            .send()
            .await
            .map_err(|_| "fetch failed".to_string())?;
        if !r.status().is_success() {
            return Err(payment_error(r.status().as_u16()));
        }
        let data: Value = serde_json::from_str(&r.text().await.map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        match data.pointer("/meta/access_token") {
            Some(Value::String(t)) if !t.is_empty() => Ok(t.clone()),
            _ => Err("Paperless returned no access token".into()),
        }
    }

    async fn callback(&self, headers: &HeaderMap, q: &Params) -> Resp {
        let key = q.get("state").unwrap_or("").to_string();
        let p = {
            let mut st = self.0.state.lock().unwrap();
            let p = self.bound_pending(&st, headers, &key);
            if p.is_some() {
                st.pending.shift_remove(&key);
            }
            p
        };
        let Some(p) = p.filter(|p| p.approved) else {
            return text_response(
                400,
                "Authorization request expired or unknown. Start the sign-in again.",
            );
        };
        let fail = |error: &str, description: &str| {
            redirect_response(
                &with_params(
                    &p.redirect_uri,
                    &[
                        ("error", Some(error)),
                        ("error_description", Some(description)),
                        ("state", p.state.as_deref()),
                    ],
                ),
                &[self.clear_cookie(&key)],
                302,
            )
        };
        if let Some(upstream) = q.get("error").filter(|e| !e.is_empty()) {
            return fail(
                upstream,
                q.get("error_description")
                    .filter(|d| !d.is_empty())
                    .unwrap_or("Sign-in at the identity provider failed"),
            );
        }
        let outcome: Result<String, String> = async {
            let idp = self.discover().await?;
            if let (Some(iss), Some(idp_iss)) =
                (q.get("iss").filter(|s| !s.is_empty()), &idp.issuer)
            {
                if iss != idp_iss {
                    return Err("Issuer mismatch".to_string());
                }
            }
            let id_token = self
                .exchange_code(&idp, q.get("code").unwrap_or(""), &p.verifier)
                .await?;
            let nonce_ok = decode_jwt_payload(&id_token)
                .and_then(|v| v.get("nonce").and_then(Value::as_str).map(str::to_string))
                .as_deref()
                == Some(p.nonce.as_str());
            if !nonce_ok {
                return Err("Nonce mismatch".to_string());
            }
            let paperless_token = self.paperless_login(&id_token).await?;
            let mut st = self.0.state.lock().unwrap();
            let now = self.now();
            sweep(&mut st.codes, now);
            if st.codes.len() >= self.0.limits.max_codes {
                return Err("Server busy, try again".to_string());
            }
            let code = random();
            st.codes.insert(
                sha256(&code),
                Code {
                    grant: Arc::new(Mutex::new(Grant {
                        id: random(),
                        client_id: p.client_id.clone(),
                        paperless_token,
                        scope: p.scope.clone(),
                        expires: now + self.0.settings.refresh_token_ttl * 1000,
                        access_key: None,
                        refresh_key: None,
                    })),
                    redirect_uri: p.redirect_uri.clone(),
                    code_challenge: p.code_challenge.clone(),
                    used: false,
                    expires: now + CODE_TTL,
                },
            );
            Ok(code)
        }
        .await;
        match outcome {
            Ok(code) => redirect_response(
                &with_params(
                    &p.redirect_uri,
                    &[("code", Some(&code)), ("state", p.state.as_deref())],
                ),
                &[self.clear_cookie(&key)],
                302,
            ),
            Err(message) => {
                eprintln!("paperless-mcp OAuth sign-in failed: {message}");
                fail("access_denied", &message)
            }
        }
    }

    fn authenticate_client(&self, headers: &HeaderMap, params: &Params) -> Option<String> {
        let mut id = params.get("client_id").unwrap_or("").to_string();
        let mut secret = params.get("client_secret").unwrap_or("").to_string();
        let auth = header_str(headers, "authorization").map(str::trim);
        if let Some(auth) = auth {
            let lower = auth.to_ascii_lowercase();
            if let Some(rest) = lower.strip_prefix("basic") {
                if rest.starts_with(char::is_whitespace) {
                    let token = auth[5..].trim_start();
                    if !token.is_empty() && !token.contains(char::is_whitespace) {
                        let engine = GeneralPurpose::new(
                            &base64::alphabet::STANDARD,
                            GeneralPurposeConfig::new()
                                .with_decode_padding_mode(DecodePaddingMode::Indifferent)
                                .with_decode_allow_trailing_bits(true),
                        );
                        let normalized = token.replace('-', "+").replace('_', "/");
                        let decoded = engine
                            .decode(normalized.trim_end_matches('='))
                            .map(|b| String::from_utf8_lossy(&b).into_owned())
                            .unwrap_or_default();
                        if let Some(i) = decoded.find(':') {
                            id = form_decode(&decoded[..i])?;
                            secret = form_decode(&decoded[i + 1..])?;
                        }
                    }
                }
            }
        }
        let st = self.0.state.lock().unwrap();
        let client = st.clients.get(&id)?;
        if let Some(hash) = &client.secret_hash {
            if !safe_equal(&sha256(&secret), hash) {
                return None;
            }
        }
        Some(id)
    }

    async fn token(&self, headers: &HeaderMap, body: Body) -> Resp {
        let params = match read_params(headers, body).await {
            Ok(p) => p,
            Err(_) => {
                return json_response(
                    400,
                    &json!({"error": "invalid_request", "error_description": "Invalid request body"}),
                    &[],
                )
            }
        };
        let Some(client_id) = self.authenticate_client(headers, &params) else {
            return json_response(
                401,
                &json!({
                    "error": "invalid_client",
                    "error_description": "Client authentication failed",
                }),
                &[],
            );
        };
        let invalid_grant = |d: &str| {
            json_response(
                400,
                &json!({"error": "invalid_grant", "error_description": d}),
                &[],
            )
        };
        let busy = || {
            json_response(
                503,
                &json!({
                    "error": "temporarily_unavailable",
                    "error_description": "Too many active tokens, try again later",
                }),
                &[],
            )
        };
        let grant_type = params.get("grant_type");
        let now = self.now();
        let max_tokens = self.0.limits.max_tokens;
        if grant_type == Some("authorization_code") {
            let mut st = self.0.state.lock().unwrap();
            sweep(&mut st.codes, now);
            let code_key = sha256(params.get("code").unwrap_or(""));
            let Some(code) = st.codes.get(&code_key) else {
                return invalid_grant("Invalid or expired authorization code");
            };
            let grant = code.grant.clone();
            let (grant_client, grant_id) = {
                let g = grant.lock().unwrap();
                (g.client_id.clone(), g.id.clone())
            };
            if grant_client != client_id {
                return invalid_grant("Invalid or expired authorization code");
            }
            if let Some(uri) = params.get("redirect_uri").filter(|u| !u.is_empty()) {
                if uri != code.redirect_uri {
                    return invalid_grant("redirect_uri mismatch");
                }
            }
            if !verify_pkce(
                params.get("code_verifier").unwrap_or(""),
                &code.code_challenge,
            ) {
                return invalid_grant("PKCE verification failed");
            }
            if code.used {
                self.revoke(&mut st, |g| g.id == grant_id);
                return invalid_grant("Authorization code was already used");
            }
            if !has_room(&mut st.access, max_tokens, now)
                || !has_room(&mut st.refresh, max_tokens, now)
            {
                return busy();
            }
            if let Some(code) = st.codes.get_mut(&code_key) {
                code.used = true;
            }
            let tokens = self.issue(&mut st, &grant);
            let response = json_response(200, &tokens, &[]);
            self.persist(&mut st, false);
            return response;
        }
        if grant_type == Some("refresh_token") {
            let mut st = self.0.state.lock().unwrap();
            let key = sha256(params.get("refresh_token").unwrap_or(""));
            let entry = st.refresh.get(&key);
            let Some(entry) =
                entry.filter(|e| e.expires > now && e.grant.lock().unwrap().client_id == client_id)
            else {
                return invalid_grant("Invalid or expired refresh token");
            };
            let grant = entry.grant.clone();
            let entry_expires = entry.expires;
            let previous_access = grant.lock().unwrap().access_key.clone();
            let access_entry = previous_access
                .as_ref()
                .and_then(|k| st.access.get(k))
                .map(|a| (a.grant.clone(), a.expires));
            let tokens = self.issue(&mut st, &grant);
            if !self.persist(&mut st, true) {
                let (new_access, new_refresh) = {
                    let g = grant.lock().unwrap();
                    (g.access_key.clone(), g.refresh_key.clone())
                };
                if let Some(k) = new_access {
                    st.access.shift_remove(&k);
                }
                if let Some(k) = new_refresh {
                    st.refresh.shift_remove(&k);
                }
                {
                    let mut g = grant.lock().unwrap();
                    g.access_key = previous_access.clone();
                    g.refresh_key = Some(key.clone());
                }
                if let (Some(k), Some((g, expires))) = (previous_access, access_entry) {
                    st.access.insert(k, Issued { grant: g, expires });
                }
                st.refresh.insert(
                    key,
                    Issued {
                        grant,
                        expires: entry_expires,
                    },
                );
                return json_response(
                    503,
                    &json!({
                        "error": "temporarily_unavailable",
                        "error_description": "Could not save the refreshed token, try again later",
                    }),
                    &[],
                );
            }
            return json_response(200, &tokens, &[]);
        }
        json_response(400, &json!({"error": "unsupported_grant_type"}), &[])
    }

    pub fn snapshot_value(&self) -> Value {
        let st = self.0.state.lock().unwrap();
        self.snapshot(&st)
    }

    pub fn counts(&self) -> (usize, usize, usize, usize, usize) {
        let st = self.0.state.lock().unwrap();
        (
            st.clients.len(),
            st.pending.len(),
            st.codes.len(),
            st.access.len(),
            st.refresh.len(),
        )
    }
}
