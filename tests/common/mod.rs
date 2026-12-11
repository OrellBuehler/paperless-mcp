#![allow(dead_code)]

use paperless_mcp::config::Config;
use paperless_mcp::paperless::client::{ClientOptions, ClientPool, PaperlessClient};
use paperless_mcp::registry::{Ctx, Outcome, Registry};
use paperless_mcp::server::{build_registry, Shared};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::sync::Arc;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

pub struct Env {
    pub server: MockServer,
    pub config: Arc<Config>,
    pub shared: Arc<Shared>,
}

pub fn lookup_from(pairs: Vec<(String, String)>) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<String, String> = pairs.into_iter().collect();
    move |k| map.get(k).cloned()
}

impl Env {
    pub async fn new() -> Self {
        Self::with(&[]).await
    }

    pub async fn with(extra: &[(&str, &str)]) -> Self {
        let server = MockServer::start().await;
        let mut pairs = vec![
            ("PAPERLESS_URL".to_string(), server.uri()),
            ("PAPERLESS_TOKEN".to_string(), "admin".to_string()),
            ("PAPERLESS_MAX_RETRIES".to_string(), "0".to_string()),
        ];
        for (k, v) in extra {
            pairs.retain(|(key, _)| key != k);
            pairs.push((k.to_string(), v.to_string()));
        }
        let config = Arc::new(Config::from_lookup(lookup_from(pairs)).expect("config"));
        let pool = Arc::new(ClientPool::new(
            &config.base_url,
            &config.admin_token,
            &config.api_version,
            ClientOptions {
                timeout_ms: config.timeout_ms,
                max_retries: config.max_retries,
                base_delay_ms: 1,
            },
        ));
        let shared = Arc::new(Shared {
            config: config.clone(),
            pool,
            embeddings: None,
        });
        Self {
            server,
            config,
            shared,
        }
    }

    pub fn ctx(&self) -> Ctx {
        self.shared.ctx_for(&self.config.admin_token)
    }

    pub fn ctx_for(&self, token: &str) -> Ctx {
        self.shared.ctx_for(token)
    }

    pub fn client(&self) -> PaperlessClient {
        self.ctx().client.clone()
    }

    pub fn registry(&self) -> Registry {
        build_registry(self.ctx())
    }

    pub async fn call(&self, name: &str, args: Value) -> Outcome {
        let args: Option<Map<String, Value>> = match args {
            Value::Object(map) => Some(map),
            _ => None,
        };
        self.logged(name, self.registry().call(name, args)).await
    }

    pub async fn logged(
        &self,
        name: &str,
        call: impl std::future::Future<Output = Outcome>,
    ) -> Outcome {
        let Some(log) = std::env::var_os("PAPERLESS_ENDPOINT_LOG") else {
            return call.await;
        };
        let before = self.requests().await.len();
        let outcome = call.await;
        let mut lines = String::new();
        for r in &self.requests().await[before..] {
            lines += &format!("{name}\t{}\t{}\t{}\n", r.method, r.path, r.raw_query);
        }
        append(&log, &lines);
        outcome
    }

    pub async fn mock_json(&self, verb: &str, route: &str, status: u16, body: Value) {
        Mock::given(method(verb))
            .and(path(route))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(&self.server)
            .await;
    }

    pub async fn mock_text(&self, verb: &str, route: &str, status: u16, body: &str) {
        Mock::given(method(verb))
            .and(path(route))
            .respond_with(ResponseTemplate::new(status).set_body_string(body))
            .mount(&self.server)
            .await;
    }

    pub async fn requests(&self) -> Vec<Request> {
        self.server
            .received_requests()
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|r| Request {
                method: r.method.to_string(),
                path: r.url.path().to_string(),
                query: r
                    .url
                    .query_pairs()
                    .map(|(k, v)| (k.into_owned(), v.into_owned()))
                    .collect(),
                raw_query: r.url.query().unwrap_or_default().to_string(),
                headers: r
                    .headers
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or_default().to_string()))
                    .collect(),
                body: String::from_utf8_lossy(&r.body).into_owned(),
            })
            .collect()
    }
}

#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub raw_query: String,
    pub headers: HashMap<String, String>,
    pub body: String,
}

impl Request {
    pub fn param(&self, key: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }
}

fn append(log: &std::ffi::OsStr, lines: &str) {
    use std::io::Write;
    if let Some(dir) = std::path::Path::new(log).parent() {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .unwrap()
        .write_all(lines.as_bytes())
        .unwrap();
}

pub fn log_tools(names: &[String]) {
    if let Some(log) = std::env::var_os("PAPERLESS_ENDPOINT_LOG") {
        let lines: String = names.iter().map(|n| format!("{n}\t\t\t\n")).collect();
        append(&log, &lines);
    }
}

pub fn page(results: Vec<Value>) -> Value {
    serde_json::json!({"count": results.len(), "next": null, "previous": null, "results": results})
}

pub fn parse(text: &str) -> Value {
    serde_json::from_str(text).expect("json output")
}

pub async fn mock_any(env: &Env, template: ResponseTemplate) {
    Mock::given(wiremock::matchers::any())
        .respond_with(template)
        .mount(&env.server)
        .await;
}

pub async fn mock_once(env: &Env, template: ResponseTemplate) {
    Mock::given(wiremock::matchers::any())
        .respond_with(template)
        .up_to_n_times(1)
        .mount(&env.server)
        .await;
}

pub async fn mock_bytes(env: &Env, route: &str, content_type: Option<&str>, body: Vec<u8>) {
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

pub fn build(objs: &[(u32, Vec<u8>)]) -> Vec<u8> {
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

pub fn stream(text: &str) -> Vec<u8> {
    let content = format!("BT /F1 18 Tf 72 700 Td ({text}) Tj ET");
    format!(
        "<< /Length {} >>\nstream\n{content}\nendstream",
        content.len()
    )
    .into_bytes()
}
