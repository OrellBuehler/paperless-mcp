use crate::config::{non_negative_int, parse_int};
use crate::error::{Error, Result};
use crate::paperless::client::Http;
use crate::vectordb::VectorStore;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

pub const OPENAI_URL: &str = "https://api.openai.com/v1/embeddings";

#[derive(Clone, Debug)]
pub struct EmbeddingConfig {
    pub provider: String,
    pub model: String,
    pub dimensions: i64,
    pub openai_api_key: Option<String>,
    pub openai_url: String,
    pub ollama_url: String,
    pub timeout_ms: u64,
}

impl EmbeddingConfig {
    pub fn from_env() -> std::result::Result<Self, String> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> std::result::Result<Self, String> {
        let non_empty = |k: &str| get(k).filter(|v| !v.is_empty());
        let provider = non_empty("EMBEDDING_PROVIDER").unwrap_or_else(|| "openai".into());
        let openai = provider == "openai";
        let model = non_empty("EMBEDDING_MODEL").unwrap_or_else(|| {
            if openai {
                "text-embedding-3-small".into()
            } else {
                "nomic-embed-text".into()
            }
        });
        let dims_raw = non_empty("EMBEDDING_DIMENSIONS").unwrap_or_else(|| {
            if openai {
                "1536".into()
            } else {
                "768".into()
            }
        });
        let dimensions = match parse_int(&dims_raw) {
            Some(d) if d > 0 => d,
            _ => return Err("EMBEDDING_DIMENSIONS must be a positive integer".into()),
        };
        let timeout = non_negative_int(get("EMBEDDING_TIMEOUT_MS").as_deref(), 60000.0);
        Ok(Self {
            provider,
            model,
            dimensions,
            openai_api_key: non_empty("OPENAI_API_KEY"),
            openai_url: OPENAI_URL.into(),
            ollama_url: non_empty("OLLAMA_URL")
                .unwrap_or_else(|| "http://localhost:11434".into())
                .trim_end_matches('/')
                .to_string(),
            timeout_ms: if timeout <= 2147483647.0 {
                timeout as u64
            } else {
                0
            },
        })
    }
}

pub struct Embeddings {
    pub config: EmbeddingConfig,
    pub store: VectorStore,
    http: Arc<Http>,
}

impl Embeddings {
    pub fn new(config: EmbeddingConfig, data_dir: PathBuf) -> Self {
        let store = VectorStore::new(data_dir, config.dimensions);
        Self {
            config,
            store,
            http: Arc::new(Http::default()),
        }
    }

    pub fn dimensions(&self) -> i64 {
        self.config.dimensions
    }

    pub fn provider_info(&self) -> Value {
        json!({
            "provider": self.config.provider,
            "model": self.config.model,
            "dimensions": self.config.dimensions,
        })
    }

    async fn post(
        &self,
        name: &str,
        url: &str,
        headers: &[(&str, String)],
        body: Value,
    ) -> Result<(u16, String)> {
        let timeout = self.config.timeout_ms;
        let work = async {
            let mut req = self
                .http
                .client()
                .post(url)
                .header("Content-Type", "application/json");
            for (k, v) in headers {
                req = req.header(*k, v);
            }
            let res = req
                .body(crate::js::stringify(&body))
                .send()
                .await
                .map_err(|_| Error::named("TypeError", "fetch failed"))?;
            let status = res.status().as_u16();
            let text = res
                .text()
                .await
                .map_err(|_| Error::named("TypeError", "terminated"))?;
            Ok::<_, Error>((status, text))
        };
        if timeout == 0 {
            return work.await;
        }
        match tokio::time::timeout(Duration::from_millis(timeout), work).await {
            Ok(r) => r,
            Err(_) => Err(Error::new(format!(
                "{name} embedding request timed out after {timeout}ms"
            ))),
        }
    }

    async fn embed_openai(&self, texts: &[String]) -> Result<Vec<Vec<f64>>> {
        let Some(key) = &self.config.openai_api_key else {
            return Err(Error::new(
                "OPENAI_API_KEY is required when using OpenAI embeddings",
            ));
        };
        let (status, text) = self
            .post(
                "OpenAI",
                &self.config.openai_url,
                &[("Authorization", format!("Bearer {key}"))],
                json!({
                    "model": self.config.model,
                    "input": texts,
                    "dimensions": self.config.dimensions,
                }),
            )
            .await?;
        if !(200..300).contains(&status) {
            return Err(Error::new(format!(
                "OpenAI embedding error: {status} {text}"
            )));
        }
        let data = crate::js::parse(&text).map_err(|m| Error::named("SyntaxError", m))?;
        let mut rows: Vec<(f64, Vec<f64>)> = data
            .get("data")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                Error::named(
                    "TypeError",
                    "Cannot read properties of undefined (reading 'sort')",
                )
            })?
            .iter()
            .map(|d| {
                (
                    d.get("index").and_then(Value::as_f64).unwrap_or(f64::NAN),
                    floats(d.get("embedding")),
                )
            })
            .collect();
        rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        Ok(rows.into_iter().map(|(_, e)| e).collect())
    }

    async fn embed_ollama(&self, texts: &[String]) -> Result<Vec<Vec<f64>>> {
        let (status, text) = self
            .post(
                "Ollama",
                &format!("{}/api/embed", self.config.ollama_url),
                &[],
                json!({"model": self.config.model, "input": texts}),
            )
            .await?;
        if !(200..300).contains(&status) {
            return Err(Error::new(format!(
                "Ollama embedding error: {status} {text}"
            )));
        }
        let data = crate::js::parse(&text).map_err(|m| Error::named("SyntaxError", m))?;
        Ok(data
            .get("embeddings")
            .and_then(Value::as_array)
            .map(|rows| rows.iter().map(|r| floats(Some(r))).collect())
            .unwrap_or_default())
    }

    pub async fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f64>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        if self.config.provider == "ollama" {
            return self.embed_ollama(texts).await;
        }
        self.embed_openai(texts).await
    }

    pub async fn embed_single(&self, text: &str) -> Result<Vec<f64>> {
        let mut out = self.embed(&[text.to_string()]).await?;
        Ok(if out.is_empty() {
            Vec::new()
        } else {
            out.swap_remove(0)
        })
    }
}

fn floats(value: Option<&Value>) -> Vec<f64> {
    value
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default()
}
