use crate::annotations::{self, Annotation, LOCAL_FILE_TOOLS};
use crate::config::Config;
use crate::embeddings::Embeddings;
use crate::error::{Error, Result};
use crate::js;
use crate::paperless::client::PaperlessClient;
use crate::schema::S;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::future::Future;
use std::ops::Deref;
use std::pin::Pin;
use std::sync::Arc;

pub struct CtxInner {
    pub client: PaperlessClient,
    pub admin: PaperlessClient,
    pub config: Arc<Config>,
    pub embeddings: Option<Arc<Embeddings>>,
}

#[derive(Clone)]
pub struct Ctx(Arc<CtxInner>);

impl Ctx {
    pub fn new(inner: CtxInner) -> Self {
        Self(Arc::new(inner))
    }

    pub fn is_admin(&self) -> bool {
        self.client.token() == self.config.admin_token
    }
}

impl Deref for Ctx {
    type Target = CtxInner;
    fn deref(&self) -> &CtxInner {
        &self.0
    }
}

#[derive(Clone, Debug, Default)]
pub struct Args(pub Map<String, Value>);

impl Args {
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }

    pub fn has(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    pub fn is_null(&self, key: &str) -> bool {
        matches!(self.0.get(key), Some(Value::Null))
    }

    pub fn str(&self, key: &str) -> Option<&str> {
        self.0.get(key).and_then(Value::as_str)
    }

    pub fn req(&self, key: &str) -> &str {
        self.str(key).unwrap_or("")
    }

    pub fn bool(&self, key: &str) -> Option<bool> {
        self.0.get(key).and_then(Value::as_bool)
    }

    pub fn f64(&self, key: &str) -> Option<f64> {
        self.0.get(key).and_then(Value::as_f64)
    }

    pub fn i64(&self, key: &str) -> Option<i64> {
        self.0.get(key).and_then(Value::as_i64)
    }

    pub fn num(&self, key: &str) -> f64 {
        self.f64(key).unwrap_or(0.0)
    }

    pub fn num_str(&self, key: &str) -> String {
        self.0.get(key).map(js::to_js_string).unwrap_or_default()
    }

    pub fn array(&self, key: &str) -> Option<&Vec<Value>> {
        self.0.get(key).and_then(Value::as_array)
    }

    pub fn strings(&self, key: &str) -> Option<Vec<String>> {
        self.0.get(key).and_then(Value::as_array).map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
    }

    pub fn rest(&self, keys: &[&str]) -> Map<String, Value> {
        self.0
            .iter()
            .filter(|(k, _)| !keys.contains(&k.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    pub fn map(&self) -> &Map<String, Value> {
        &self.0
    }

    pub fn to_value(&self) -> Value {
        Value::Object(self.0.clone())
    }

    pub fn parse<T: DeserializeOwned>(&self) -> Result<T> {
        serde_json::from_value(Value::Object(self.0.clone()))
            .map_err(|e| Error::named("TypeError", e.to_string()))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Text(String),
    Image {
        data: String,
        mime: String,
    },
    Resource {
        uri: String,
        mime: String,
        blob: String,
    },
}

#[derive(Clone, Debug)]
pub enum Reply {
    Json(Value),
    Content(Vec<Item>),
}

impl From<Value> for Reply {
    fn from(v: Value) -> Self {
        Reply::Json(v)
    }
}

impl Reply {
    pub fn into_items(self) -> Vec<Item> {
        match self {
            Reply::Json(v) => vec![Item::Text(js::stringify(&v))],
            Reply::Content(items) => items,
        }
    }
}

pub type Handler =
    Arc<dyn Fn(Ctx, Args) -> Pin<Box<dyn Future<Output = Result<Reply>> + Send>> + Send + Sync>;

pub struct Entry {
    pub name: &'static str,
    pub description: String,
    pub schema: S,
    pub annotation: Option<Annotation>,
    pub handler: Handler,
}

#[derive(Clone, Debug)]
pub struct Outcome {
    pub text: String,
    pub items: Vec<Item>,
    pub is_error: bool,
}

impl Outcome {
    pub fn text_of(text: String, is_error: bool) -> Self {
        Self {
            items: vec![Item::Text(text.clone())],
            text,
            is_error,
        }
    }
}

pub type PromptHandler = Arc<dyn Fn(Args) -> String + Send + Sync>;

pub struct PromptEntry {
    pub name: &'static str,
    pub description: String,
    pub args: Option<S>,
    pub handler: PromptHandler,
}

pub type ResourceFuture = Pin<Box<dyn Future<Output = Result<Value>> + Send>>;
pub type ResourceHandler = Arc<dyn Fn(Ctx, ResourceCall) -> ResourceFuture + Send + Sync>;

#[derive(Clone, Debug, Default)]
pub struct ResourceCall {
    pub uri: String,
    pub vars: HashMap<String, String>,
}

pub struct ResourceEntry {
    pub name: &'static str,
    pub uri: String,
    pub description: String,
    pub mime: &'static str,
    pub template: bool,
    pub handler: ResourceHandler,
}

pub struct Registry {
    pub ctx: Ctx,
    entries: Vec<Entry>,
    index: HashMap<&'static str, usize>,
    prompts: Vec<PromptEntry>,
    resources: Vec<ResourceEntry>,
}

pub enum ReadError {
    NotFound(String),
    Failed(String),
}

fn match_template(template: &str, uri: &str) -> Option<HashMap<String, String>> {
    let mut vars = HashMap::new();
    let mut rest = uri;
    let mut t = template;
    loop {
        match t.find('{') {
            None => {
                return (rest == t).then_some(vars);
            }
            Some(open) => {
                let literal = &t[..open];
                rest = rest.strip_prefix(literal)?;
                let close = t[open..].find('}')? + open;
                let name = &t[open + 1..close];
                let after = &t[close + 1..];
                let end = if let Some(next) = after.chars().next().filter(|c| *c != '{') {
                    rest.find(next).unwrap_or(rest.len())
                } else {
                    rest.len()
                };
                let value = &rest[..end];
                if value.is_empty() || value.contains('/') || value.contains(',') {
                    return None;
                }
                vars.insert(name.to_string(), value.to_string());
                rest = &rest[end..];
                t = after;
            }
        }
    }
}

impl Registry {
    pub fn new(ctx: Ctx) -> Self {
        Self {
            ctx,
            entries: Vec::new(),
            index: HashMap::new(),
            prompts: Vec::new(),
            resources: Vec::new(),
        }
    }

    pub fn tool<F, Fut, R>(
        &mut self,
        name: &'static str,
        description: impl Into<String>,
        schema: S,
        handler: F,
    ) where
        F: Fn(Ctx, Args) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<R>> + Send + 'static,
        R: Into<Reply> + 'static,
    {
        let annotation = annotations::lookup(name);
        let config = &self.ctx.config;
        if config.disabled_tools.iter().any(|d| d == name) {
            return;
        }
        if config.read_only && !annotation.as_ref().map(|a| a.read_only).unwrap_or(false) {
            return;
        }
        if config.is_http() && LOCAL_FILE_TOOLS.contains(&name) {
            return;
        }
        let handler: Handler = Arc::new(move |c, a| {
            let fut = handler(c, a);
            Box::pin(async move { fut.await.map(Into::into) })
        });
        self.index.insert(name, self.entries.len());
        self.entries.push(Entry {
            name,
            description: description.into(),
            schema,
            annotation,
            handler,
        });
    }

    pub fn prompt<F>(
        &mut self,
        name: &'static str,
        description: impl Into<String>,
        args: Option<S>,
        handler: F,
    ) where
        F: Fn(Args) -> String + Send + Sync + 'static,
    {
        self.prompts.push(PromptEntry {
            name,
            description: description.into(),
            args,
            handler: Arc::new(handler),
        });
    }

    pub fn resource<F, Fut>(
        &mut self,
        name: &'static str,
        uri: &str,
        description: impl Into<String>,
        mime: &'static str,
        template: bool,
        handler: F,
    ) where
        F: Fn(Ctx, ResourceCall) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Value>> + Send + 'static,
    {
        self.resources.push(ResourceEntry {
            name,
            uri: uri.to_string(),
            description: description.into(),
            mime,
            template,
            handler: Arc::new(move |c, call| Box::pin(handler(c, call))),
        });
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn names(&self) -> Vec<&'static str> {
        self.entries.iter().map(|e| e.name).collect()
    }

    pub fn entry(&self, name: &str) -> Option<&Entry> {
        self.index.get(name).map(|i| &self.entries[*i])
    }

    pub fn prompts(&self) -> &[PromptEntry] {
        &self.prompts
    }

    pub fn resources(&self) -> &[ResourceEntry] {
        &self.resources
    }

    pub async fn call(&self, name: &str, arguments: Option<Map<String, Value>>) -> Outcome {
        let Some(entry) = self.entry(name) else {
            return Outcome::text_of(format!("MCP error -32602: Tool {name} not found"), true);
        };
        let raw = Value::Object(arguments.unwrap_or_default());
        let parsed = match entry.schema.parse(Some(&raw)) {
            Ok(Value::Object(m)) => Args(m),
            Ok(_) => Args::default(),
            Err(msg) => {
                return Outcome::text_of(
                    format!(
                        "MCP error -32602: Input validation error: Invalid arguments for tool {name}: {msg}"
                    ),
                    true,
                )
            }
        };
        match (entry.handler)(self.ctx.clone(), parsed).await {
            Ok(reply) => {
                let items = reply.into_items();
                let text = match items.first() {
                    Some(Item::Text(t)) => t.clone(),
                    _ => String::new(),
                };
                Outcome {
                    text,
                    items,
                    is_error: false,
                }
            }
            Err(e) => Outcome::text_of(e.to_string(), true),
        }
    }

    pub fn get_prompt(&self, name: &str, arguments: Option<Map<String, Value>>) -> Result<String> {
        let Some(entry) = self.prompts.iter().find(|p| p.name == name) else {
            return Err(Error::new(format!(
                "MCP error -32602: Prompt {name} not found"
            )));
        };
        let args = match &entry.args {
            None => Args::default(),
            Some(schema) => {
                let raw = Some(Value::Object(arguments.unwrap_or_default()));
                match schema.parse(raw.as_ref()) {
                    Ok(Value::Object(m)) => Args(m),
                    Ok(_) => Args::default(),
                    Err(msg) => {
                        return Err(Error::new(format!(
                            "MCP error -32602: Invalid arguments for prompt {name}: {msg}"
                        )))
                    }
                }
            }
        };
        Ok((entry.handler)(args))
    }

    pub async fn read_resource(
        &self,
        uri: &str,
    ) -> std::result::Result<(String, Value, &'static str), ReadError> {
        let href = url::Url::parse(uri)
            .map(|u| u.to_string())
            .map_err(|_| ReadError::Failed("Invalid URL".into()))?;
        let found = self
            .resources
            .iter()
            .find(|r| !r.template && r.uri == href)
            .map(|r| (r, ResourceCall::default()))
            .or_else(|| {
                self.resources.iter().filter(|r| r.template).find_map(|r| {
                    match_template(&r.uri, &href).map(|vars| {
                        (
                            r,
                            ResourceCall {
                                uri: String::new(),
                                vars,
                            },
                        )
                    })
                })
            });
        let Some((entry, mut call)) = found else {
            return Err(ReadError::NotFound(format!(
                "MCP error -32602: Resource {href} not found"
            )));
        };
        call.uri = href.clone();
        match (entry.handler)(self.ctx.clone(), call).await {
            Ok(data) => Ok((href, data, entry.mime)),
            Err(e) => Err(ReadError::Failed(e.message)),
        }
    }
}
