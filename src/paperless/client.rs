use crate::error::{Error, Result};
use crate::js;
use crate::paperless::fsutil;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use reqwest::Method;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::future::Future;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const RETRY_STATUSES: [u16; 4] = [429, 502, 503, 504];
const MAX_DELAY_MS: u64 = 10_000;
const MAX_CACHE: usize = 100;

#[derive(Default)]
pub struct Http(OnceLock<reqwest::Client>);

impl Http {
    pub fn client(&self) -> &reqwest::Client {
        self.0.get_or_init(|| {
            #[allow(deprecated)]
            let _ = rustls::crypto::ring::default_provider().install_default();
            reqwest::Client::builder().build().expect("http client")
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ClientOptions {
    pub timeout_ms: u64,
    pub max_retries: u32,
    pub base_delay_ms: u64,
}

impl Default for ClientOptions {
    fn default() -> Self {
        Self {
            timeout_ms: 60000,
            max_retries: 2,
            base_delay_ms: 500,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Init {
    method: Option<Method>,
    body: Option<String>,
    headers: Vec<(String, String)>,
}

impl Init {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn method(mut self, method: &str) -> Self {
        self.method = Method::from_bytes(method.as_bytes()).ok();
        self
    }

    pub fn json(mut self, body: &Value) -> Self {
        self.body = Some(js::stringify(body));
        self
    }

    pub fn text(mut self, body: impl Into<String>) -> Self {
        self.body = Some(body.into());
        self
    }

    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    fn method_name(&self) -> Method {
        self.method.clone().unwrap_or(Method::GET)
    }
}

pub enum Part {
    Text(String),
    Bytes {
        data: Vec<u8>,
        filename: String,
        mime: String,
    },
    File {
        path: String,
        filename: String,
    },
}

#[derive(Default)]
pub struct Form(pub Vec<(String, Part)>);

impl Form {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn text(mut self, name: &str, value: impl Into<String>) -> Self {
        self.0.push((name.to_string(), Part::Text(value.into())));
        self
    }

    pub fn bytes(mut self, name: &str, data: Vec<u8>, filename: &str, mime: &str) -> Self {
        self.0.push((
            name.to_string(),
            Part::Bytes {
                data,
                filename: filename.to_string(),
                mime: mime.to_string(),
            },
        ));
        self
    }

    pub fn file(mut self, name: &str, path: &str, filename: &str) -> Self {
        self.0.push((
            name.to_string(),
            Part::File {
                path: path.to_string(),
                filename: filename.to_string(),
            },
        ));
        self
    }

    async fn build(self) -> Result<reqwest::multipart::Form> {
        let mut form = reqwest::multipart::Form::new();
        for (name, part) in self.0 {
            form = match part {
                Part::Text(v) => form.text(name, v),
                Part::Bytes {
                    data,
                    filename,
                    mime,
                } => {
                    let mut p = reqwest::multipart::Part::bytes(data).file_name(filename);
                    p = p.mime_str(&mime).unwrap_or_else(|_| {
                        reqwest::multipart::Part::bytes(Vec::new())
                            .mime_str("application/octet-stream")
                            .unwrap()
                    });
                    form.part(name, p)
                }
                Part::File { path, filename } => {
                    let (file, len) = fsutil::open_for_upload(&path).await?;
                    let stream = tokio_util::io::ReaderStream::new(file);
                    let p = reqwest::multipart::Part::stream_with_length(
                        reqwest::Body::wrap_stream(stream),
                        len,
                    )
                    .file_name(filename)
                    .mime_str("application/octet-stream")
                    .expect("mime");
                    form.part(name, p)
                }
            };
        }
        Ok(form)
    }
}

type Unauthorized = Arc<dyn Fn() + Send + Sync>;

struct Inner {
    base_url: String,
    token: String,
    api_version: String,
    options: ClientOptions,
    http: Arc<Http>,
    detected: AtomicU32,
    on_unauthorized: Mutex<Option<Unauthorized>>,
}

#[derive(Clone)]
pub struct PaperlessClient(Arc<Inner>);

pub struct Download {
    res: reqwest::Response,
}

fn timeout_error(timeout_ms: u64, method: &Method, path: &str) -> Error {
    Error::new(format!(
        "Paperless request timed out after {timeout_ms}ms: {method} {path}"
    ))
}

fn net_error(e: &reqwest::Error) -> Error {
    let _ = e;
    Error::named("TypeError", "fetch failed")
}

fn retry_after_ms(headers: &HeaderMap) -> Option<u64> {
    let value = headers
        .get("retry-after")?
        .to_str()
        .ok()?
        .trim()
        .to_string();
    if value.is_empty() {
        return None;
    }
    let ms: f64 = if value.bytes().all(|b| b.is_ascii_digit()) {
        value.parse::<f64>().ok()? * 1000.0
    } else {
        let date = httpdate_ms(&value)?;
        date - now_ms()
    };
    Some(ms.clamp(0.0, MAX_DELAY_MS as f64) as u64)
}

fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0)
}

fn httpdate_ms(value: &str) -> Option<f64> {
    let parts: Vec<&str> = value.split_whitespace().collect();
    if parts.len() != 6 || !parts[0].ends_with(',') || parts[5] != "GMT" {
        return None;
    }
    let day: i64 = parts[1].parse().ok()?;
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ]
    .iter()
    .position(|m| *m == parts[2])? as i64
        + 1;
    let year: i64 = parts[3].parse().ok()?;
    let hms: Vec<i64> = parts[4].split(':').filter_map(|p| p.parse().ok()).collect();
    if hms.len() != 3 {
        return None;
    }
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(((days * 86400 + hms[0] * 3600 + hms[1] * 60 + hms[2]) * 1000) as f64)
}

enum Step<T> {
    Done(T),
    Retry(u64),
    NetFail(Error),
    Hard(Error),
}

impl PaperlessClient {
    pub fn new(
        base_url: &str,
        token: &str,
        api_version: &str,
        options: ClientOptions,
        http: Arc<Http>,
    ) -> Self {
        Self(Arc::new(Inner {
            base_url: base_url.trim_end_matches('/').to_string(),
            token: token.to_string(),
            api_version: api_version.to_string(),
            options,
            http,
            detected: AtomicU32::new(0),
            on_unauthorized: Mutex::new(None),
        }))
    }

    pub fn token(&self) -> &str {
        &self.0.token
    }

    pub fn base_url(&self) -> &str {
        &self.0.base_url
    }

    pub fn api_version(&self) -> &str {
        &self.0.api_version
    }

    pub fn timeout_ms(&self) -> u64 {
        self.0.options.timeout_ms
    }

    pub fn max_retries(&self) -> u32 {
        self.0.options.max_retries
    }

    pub fn set_on_unauthorized(&self, f: Option<Unauthorized>) {
        *self.0.on_unauthorized.lock().unwrap() = f;
    }

    fn headers(&self, init: &Init, json_body: bool) -> HeaderMap {
        let mut h = HeaderMap::new();
        if let Ok(v) = HeaderValue::from_str(&format!("Token {}", self.0.token)) {
            h.insert(AUTHORIZATION, v);
        }
        if !self.0.api_version.is_empty() {
            if let Ok(v) =
                HeaderValue::from_str(&format!("application/json; version={}", self.0.api_version))
            {
                h.insert(ACCEPT, v);
            }
        }
        if json_body {
            h.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        }
        for (k, v) in &init.headers {
            if let (Ok(name), Ok(value)) = (
                HeaderName::from_bytes(k.as_bytes()),
                HeaderValue::from_str(v),
            ) {
                h.insert(name, value);
            }
        }
        h
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.0.base_url, path)
    }

    fn backoff_ms(&self, attempt: u32) -> u64 {
        let jitter = 0.5 + rand::random::<f64>();
        let ms = self.0.options.base_delay_ms as f64 * 2f64.powi(attempt as i32) * jitter;
        ms.min(MAX_DELAY_MS as f64) as u64
    }

    async fn request<T, F, Fut>(
        &self,
        path: &str,
        init: &Init,
        retry: bool,
        timed: bool,
        handle: F,
    ) -> Result<T>
    where
        F: Fn(reqwest::Response) -> Fut,
        Fut: Future<Output = Result<T>>,
    {
        let method = init.method_name();
        let idempotent = method == Method::GET || method == Method::HEAD;
        let retries = if retry && idempotent {
            self.0.options.max_retries
        } else {
            0
        };
        let timeout_ms = if timed { self.0.options.timeout_ms } else { 0 };
        let mut attempt = 0u32;
        loop {
            let in_handle = AtomicBool::new(false);
            let work = async {
                let mut req = self
                    .0
                    .http
                    .client()
                    .request(method.clone(), self.url(path))
                    .headers(self.headers(init, init.body.is_some()));
                if let Some(body) = &init.body {
                    req = req.body(body.clone());
                }
                let res = match req.send().await {
                    Ok(r) => r,
                    Err(e) => return Step::NetFail(net_error(&e)),
                };
                if attempt < retries && RETRY_STATUSES.contains(&res.status().as_u16()) {
                    let delay =
                        retry_after_ms(res.headers()).unwrap_or_else(|| self.backoff_ms(attempt));
                    return Step::Retry(delay);
                }
                in_handle.store(true, Ordering::SeqCst);
                match handle(res).await {
                    Ok(v) => Step::Done(v),
                    Err(e) => Step::Hard(e),
                }
            };
            let step = if timeout_ms > 0 {
                match tokio::time::timeout(Duration::from_millis(timeout_ms), work).await {
                    Ok(step) => step,
                    Err(_) => {
                        let e = timeout_error(timeout_ms, &method, path);
                        if in_handle.load(Ordering::SeqCst) {
                            Step::Hard(e)
                        } else {
                            Step::NetFail(e)
                        }
                    }
                }
            } else {
                work.await
            };
            let delay = match step {
                Step::Done(v) => return Ok(v),
                Step::Hard(e) => return Err(e),
                Step::NetFail(e) => {
                    if attempt >= retries {
                        return Err(e);
                    }
                    self.backoff_ms(attempt)
                }
                Step::Retry(ms) => ms,
            };
            tokio::time::sleep(Duration::from_millis(delay)).await;
            attempt += 1;
        }
    }

    fn record_api_version(&self, headers: &HeaderMap) {
        if !self.0.api_version.is_empty() {
            return;
        }
        let advertised = headers
            .get("x-api-version")
            .and_then(|v| v.to_str().ok())
            .and_then(crate::config::parse_int)
            .unwrap_or(0);
        if advertised > 0 {
            self.0.detected.store(advertised as u32, Ordering::SeqCst);
        }
    }

    pub async fn fetch(&self, path: &str, init: Init) -> Result<Value> {
        self.request(path, &init, true, true, |res| async move {
            self.record_api_version(res.headers());
            let status = res.status();
            if !status.is_success() {
                if status.as_u16() == 401 {
                    let cb = self.0.on_unauthorized.lock().unwrap().clone();
                    if let Some(cb) = cb {
                        cb();
                    }
                }
                let body = res
                    .text()
                    .await
                    .map_err(|_| Error::named("TypeError", "terminated"))?;
                return Err(Error::new(format!(
                    "{} {}: {}",
                    status.as_u16(),
                    status.canonical_reason().unwrap_or(""),
                    body
                )));
            }
            if status.as_u16() == 204 {
                return Ok(json!({"success": true}));
            }
            let text = res
                .text()
                .await
                .map_err(|_| Error::named("TypeError", "terminated"))?;
            js::parse(&text).map_err(|m| Error::named("SyntaxError", m))
        })
        .await
    }

    pub async fn get(&self, path: &str) -> Result<Value> {
        self.fetch(path, Init::new()).await
    }

    pub async fn post(&self, path: &str, body: &Value) -> Result<Value> {
        self.fetch(path, Init::new().method("POST").json(body))
            .await
    }

    pub async fn patch(&self, path: &str, body: &Value) -> Result<Value> {
        self.fetch(path, Init::new().method("PATCH").json(body))
            .await
    }

    pub async fn put(&self, path: &str, body: &Value) -> Result<Value> {
        self.fetch(path, Init::new().method("PUT").json(body)).await
    }

    pub async fn delete(&self, path: &str) -> Result<Value> {
        self.fetch(path, Init::new().method("DELETE")).await
    }

    pub async fn resolve_api_version(&self) -> Result<i64> {
        if let Some(pinned) = crate::config::parse_int(&self.0.api_version).filter(|n| *n > 0) {
            return Ok(pinned);
        }
        if self.0.detected.load(Ordering::SeqCst) == 0 {
            self.get("/api/profile/").await?;
        }
        let detected = self.0.detected.load(Ordering::SeqCst);
        Ok(if detected == 0 { 9 } else { detected as i64 })
    }

    pub async fn fetch_all_pages(&self, path: &str) -> Result<Vec<Value>> {
        let mut all = Vec::new();
        let mut page = 1;
        loop {
            let sep = if path.contains('?') { "&" } else { "?" };
            let data = self
                .get(&format!("{path}{sep}page={page}&page_size=100"))
                .await?;
            match data.get("results") {
                Some(Value::Array(items)) => all.extend(items.iter().cloned()),
                Some(Value::String(text)) => {
                    all.extend(text.chars().map(|c| Value::String(c.to_string())))
                }
                _ => return Err(results_error(&data)),
            }
            let has_next = crate::js::truthy(data.get("next"));
            if !has_next {
                break;
            }
            page += 1;
        }
        Ok(all)
    }

    pub async fn get_document_content(&self, id: &str) -> Result<String> {
        let doc = self.get(&format!("/api/documents/{id}/")).await?;
        Ok(match doc.get("content") {
            Some(Value::String(s)) => s.clone(),
            _ => String::new(),
        })
    }

    pub async fn download(&self, path: &str, init: Init) -> Result<Download> {
        let method = init.method_name();
        let timed = method == Method::GET || method == Method::HEAD;
        self.request(path, &init, true, timed, |res| async move {
            Ok(Download { res })
        })
        .await
    }

    pub async fn upload(&self, path: &str, form: Form, method: &str) -> Result<Download> {
        let form = form.build().await?;
        let init = Init::new().method(method);
        let method = init.method_name();
        let res = self
            .0
            .http
            .client()
            .request(method, self.url(path))
            .headers(self.headers(&init, false))
            .multipart(form)
            .send()
            .await
            .map_err(|e| net_error(&e))?;
        Ok(Download { res })
    }
}

impl Download {
    pub fn status(&self) -> u16 {
        self.res.status().as_u16()
    }

    pub fn status_text(&self) -> &'static str {
        self.res.status().canonical_reason().unwrap_or("")
    }

    pub fn ok(&self) -> bool {
        self.res.status().is_success()
    }

    pub fn header(&self, name: &str) -> Option<String> {
        self.res
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    }

    pub fn content_length_header(&self) -> f64 {
        self.header("content-length")
            .and_then(|v| v.trim().parse::<f64>().ok())
            .unwrap_or(0.0)
    }

    pub async fn text(self) -> Result<String> {
        let bytes = self
            .res
            .bytes()
            .await
            .map_err(|_| Error::named("TypeError", "terminated"))?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub async fn bytes(self) -> Result<Vec<u8>> {
        self.res
            .bytes()
            .await
            .map(|b| b.to_vec())
            .map_err(|_| Error::named("TypeError", "terminated"))
    }

    pub async fn json(self) -> Result<Value> {
        let text = self.text().await?;
        js::parse(&text).map_err(|m| Error::named("SyntaxError", m))
    }

    pub async fn read_capped(mut self, max: usize) -> Result<(usize, Option<Vec<u8>>)> {
        let mut total = 0usize;
        let mut buf = Vec::new();
        while let Some(chunk) = self
            .res
            .chunk()
            .await
            .map_err(|_| Error::named("TypeError", "terminated"))?
        {
            total += chunk.len();
            if total <= max {
                buf.extend_from_slice(&chunk);
            }
        }
        Ok((total, (total <= max).then_some(buf)))
    }

    pub async fn save_to(mut self, path: &Path) -> Result<u64> {
        use tokio::io::AsyncWriteExt;
        let mut file = tokio::fs::File::create(path)
            .await
            .map_err(|e| fsutil::node_error(&e, "open", path))?;
        let mut total = 0u64;
        while let Some(chunk) = self
            .res
            .chunk()
            .await
            .map_err(|_| Error::named("TypeError", "terminated"))?
        {
            total += chunk.len() as u64;
            file.write_all(&chunk)
                .await
                .map_err(|e| fsutil::node_error(&e, "write", path))?;
        }
        file.flush()
            .await
            .map_err(|e| fsutil::node_error(&e, "write", path))?;
        Ok(total)
    }
}

pub struct ClientPool {
    base_url: String,
    api_version: String,
    options: ClientOptions,
    http: Arc<Http>,
    pub admin: PaperlessClient,
    cache: Mutex<VecDeque<(String, PaperlessClient)>>,
}

impl ClientPool {
    pub fn new(
        base_url: &str,
        admin_token: &str,
        api_version: &str,
        options: ClientOptions,
    ) -> Self {
        let http = Arc::new(Http::default());
        Self {
            base_url: base_url.to_string(),
            api_version: api_version.to_string(),
            options,
            admin: PaperlessClient::new(base_url, admin_token, api_version, options, http.clone()),
            http,
            cache: Mutex::new(VecDeque::new()),
        }
    }

    pub fn client_for(&self, token: &str) -> PaperlessClient {
        if token == self.admin.token() {
            return self.admin.clone();
        }
        let mut cache = self.cache.lock().unwrap();
        if let Some(i) = cache.iter().position(|(t, _)| t == token) {
            let entry = cache.remove(i).unwrap();
            let client = entry.1.clone();
            cache.push_back(entry);
            return client;
        }
        let client = PaperlessClient::new(
            &self.base_url,
            token,
            &self.api_version,
            self.options,
            self.http.clone(),
        );
        if cache.len() >= MAX_CACHE {
            cache.pop_front();
        }
        cache.push_back((token.to_string(), client.clone()));
        client
    }

    pub fn cached(&self) -> usize {
        self.cache.lock().unwrap().len()
    }
}

fn results_error(data: &Value) -> Error {
    if data.is_null() {
        return Error::null_read("results");
    }
    match data.get("results") {
        None => Error::named(
            "TypeError",
            "data.results is not iterable (cannot read property undefined)",
        ),
        Some(Value::Null) => Error::named(
            "TypeError",
            "data.results is not iterable (cannot read property null)",
        ),
        Some(_) => Error::named(
            "TypeError",
            "Spread syntax requires ...iterable[Symbol.iterator] to be a function",
        ),
    }
}
