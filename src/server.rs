use crate::annotations;
use crate::config::Config;
use crate::embeddings::Embeddings;
use crate::oauth::Credential;
use crate::paperless::client::ClientPool;
use crate::registry::{Ctx, CtxInner, Item, ReadError, Registry};
use crate::tools;
#[allow(deprecated)]
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, CompleteRequestParams, CompleteResult,
    ContentBlock, CustomRequest, CustomResult, ErrorCode, GetPromptRequestParams,
    GetPromptResponse, GetPromptResult, Implementation, ListPromptsResult,
    ListResourceTemplatesResult, ListResourcesResult, ListToolsResult, PaginatedRequestParams,
    Prompt, PromptArgument, PromptMessage, ProtocolVersion, ReadResourceRequestParams,
    ReadResourceResponse, ReadResourceResult, Resource, ResourceContents, ResourceTemplate, Role,
    ServerCapabilities, ServerConfig, SetLevelRequestParams, SubscribeRequestParams, Tool,
    UnsubscribeRequestParams,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData, ServerHandler};
use serde_json::{json, Map, Value};
use std::borrow::Cow;
use std::sync::{Arc, OnceLock};

pub const NAME: &str = "paperless-mcp";

pub type Register = fn(&mut Registry);

pub const TOOLSETS: [(&str, Register); 9] = [
    ("core", tools::core::register),
    ("workflow", tools::workflow::register),
    ("helpers", tools::helpers::register),
    ("users", tools::users::register),
    ("automation", tools::automation::register),
    ("documents", tools::documents::register),
    ("mail", tools::mail::register),
    ("sharing", tools::sharing::register),
    ("system", tools::system::register),
];

pub fn register_tools(r: &mut Registry) {
    let config = r.ctx.config.clone();
    for (name, register) in TOOLSETS {
        if config.has_toolset(name) {
            register(r);
        }
    }
    if config.embeddings_enabled && config.has_toolset("search") {
        tools::search::register(r);
    }
}

pub fn build_registry(ctx: Ctx) -> Registry {
    let mut r = Registry::new(ctx);
    register_tools(&mut r);
    tools::prompts::register(&mut r);
    tools::resources::register(&mut r);
    r
}

pub fn unknown_disabled_tools(config: &Config) -> Vec<String> {
    config
        .disabled_tools
        .iter()
        .filter(|n| !annotations::known_names().any(|k| k == n.as_str()))
        .cloned()
        .collect()
}

pub fn check_tool_selection(ctx: Ctx) -> Result<(), String> {
    let unknown = unknown_disabled_tools(&ctx.config);
    if !unknown.is_empty() {
        eprintln!(
            "Ignoring unknown tools in PAPERLESS_DISABLED_TOOLS: {}",
            unknown.join(", ")
        );
    }
    let mut r = Registry::new(ctx);
    register_tools(&mut r);
    if r.names().is_empty() {
        return Err("No tools left to register: check PAPERLESS_TOOLSETS, PAPERLESS_READ_ONLY, PAPERLESS_DISABLED_TOOLS and EMBEDDINGS_ENABLED".into());
    }
    Ok(())
}

pub struct Shared {
    pub config: Arc<Config>,
    pub pool: Arc<ClientPool>,
    pub embeddings: Option<Arc<Embeddings>>,
}

impl Shared {
    pub fn ctx_for(&self, token: &str) -> Ctx {
        Ctx::new(CtxInner {
            client: self.pool.client_for(token),
            admin: self.pool.admin.clone(),
            config: self.config.clone(),
            embeddings: self.embeddings.clone(),
        })
    }
}

pub struct Built {
    pub registry: Registry,
    pub tools: Vec<Tool>,
    pub prompts: Vec<Prompt>,
    resources: Vec<Resource>,
    templates: Vec<ResourceTemplate>,
}

impl Built {
    pub fn new(ctx: Ctx) -> Self {
        let registry = build_registry(ctx);
        let tools = registry
            .entries()
            .iter()
            .map(|e| {
                let tool = Tool::new(e.name, e.description.clone(), e.schema.input_schema());
                match &e.annotation {
                    Some(a) => tool.with_annotations(a.to_tool()),
                    None => tool,
                }
            })
            .collect();
        let prompts = registry
            .prompts()
            .iter()
            .map(|p| {
                let args = p.args.as_ref().map(|schema| {
                    schema
                        .fields()
                        .iter()
                        .map(|(name, field)| {
                            let mut a = PromptArgument::new(*name);
                            if let Some(d) = field.description_text() {
                                a = a.with_description(d);
                            }
                            a.with_required(field.is_required())
                        })
                        .collect::<Vec<_>>()
                });
                Prompt::new(p.name, Some(p.description.clone()), args)
            })
            .collect();
        let mut resources = Vec::new();
        let mut templates = Vec::new();
        for r in registry.resources() {
            if r.template {
                templates.push(
                    ResourceTemplate::new(r.uri.clone(), r.name)
                        .with_description(r.description.clone())
                        .with_mime_type(r.mime),
                );
            } else {
                resources.push(
                    Resource::new(r.uri.clone(), r.name)
                        .with_description(r.description.clone())
                        .with_mime_type(r.mime),
                );
            }
        }
        Self {
            registry,
            tools,
            prompts,
            resources,
            templates,
        }
    }
}

enum Source {
    Fixed(Arc<Built>),
    PerSession {
        shared: Arc<Shared>,
        cell: OnceLock<Arc<Built>>,
    },
}

pub struct PaperlessServer {
    source: Source,
}

impl PaperlessServer {
    pub fn fixed(built: Built) -> Self {
        Self {
            source: Source::Fixed(Arc::new(built)),
        }
    }

    pub fn per_session(shared: Arc<Shared>) -> Self {
        Self {
            source: Source::PerSession {
                shared,
                cell: OnceLock::new(),
            },
        }
    }

    fn built(&self, context: &RequestContext<RoleServer>) -> Result<Arc<Built>, ErrorData> {
        match &self.source {
            Source::Fixed(b) => Ok(b.clone()),
            Source::PerSession { shared, cell } => {
                if let Some(b) = cell.get() {
                    return Ok(b.clone());
                }
                let credential = context
                    .extensions
                    .get::<http::request::Parts>()
                    .and_then(|p| p.extensions.get::<Credential>())
                    .cloned()
                    .ok_or_else(|| ErrorData::internal_error("Missing session credential", None))?;
                let built = Arc::new(Built::new(shared.ctx_for(&credential.token)));
                Ok(cell.get_or_init(|| built).clone())
            }
        }
    }
}

fn protocol_error(code: i32, message: String) -> ErrorData {
    ErrorData::new(rmcp::model::ErrorCode(code), message, None)
}

fn content_block(item: Item) -> ContentBlock {
    match item {
        Item::Text(t) => ContentBlock::text(t),
        Item::Image { data, mime } => ContentBlock::image(data, mime),
        Item::Resource { uri, mime, blob } => {
            ContentBlock::resource(ResourceContents::blob(blob, uri).with_mime_type(mime))
        }
    }
}

fn issue(expected: &str, path: &[&str], received: &str) -> Value {
    json!({
        "expected": expected,
        "code": "invalid_type",
        "path": path,
        "message": format!("Invalid input: expected {expected}, received {received}"),
    })
}

fn received(value: Option<&Value>) -> &'static str {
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

fn sdk_issues(issues: Vec<Value>) -> Option<ErrorData> {
    if issues.is_empty() {
        return None;
    }
    let text = serde_json::to_string_pretty(&issues).ok()?;
    Some(protocol_error(-32603, text))
}

fn sdk_request_error(method: &str, params: Option<&Value>) -> Option<ErrorData> {
    let key = match method {
        "tools/call" | "prompts/get" => "name",
        "resources/read" => "uri",
        _ => return None,
    };
    let Some(Value::Object(map)) = params else {
        return sdk_issues(vec![issue("object", &["params"], received(params))]);
    };
    let mut issues = Vec::new();
    if !matches!(map.get(key), Some(Value::String(_))) {
        issues.push(issue("string", &["params", key], received(map.get(key))));
    }
    if method == "tools/call" || method == "prompts/get" {
        if let Some(args) = map.get("arguments") {
            if !args.is_object() {
                issues.push(issue(
                    "record",
                    &["params", "arguments"],
                    received(Some(args)),
                ));
            }
        }
    }
    sdk_issues(issues)
}

fn sdk_prompt_arguments_error(arguments: Option<&Map<String, Value>>) -> Option<ErrorData> {
    let issues = arguments?
        .iter()
        .filter(|(_, v)| !v.is_string())
        .map(|(k, v)| issue("string", &["params", "arguments", k], received(Some(v))))
        .collect();
    sdk_issues(issues)
}

fn method_not_found() -> ErrorData {
    ErrorData::new(ErrorCode::METHOD_NOT_FOUND, "Method not found", None)
}

#[allow(deprecated)]
impl ServerHandler for PaperlessServer {
    async fn complete(
        &self,
        _request: CompleteRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CompleteResult, ErrorData> {
        Err(method_not_found())
    }

    #[allow(deprecated)]
    async fn set_level(
        &self,
        _request: SetLevelRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<(), ErrorData> {
        Err(method_not_found())
    }

    async fn subscribe(
        &self,
        _request: SubscribeRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<(), ErrorData> {
        Err(method_not_found())
    }

    async fn unsubscribe(
        &self,
        _request: UnsubscribeRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<(), ErrorData> {
        Err(method_not_found())
    }

    async fn on_custom_request(
        &self,
        request: CustomRequest,
        _context: RequestContext<RoleServer>,
    ) -> Result<CustomResult, ErrorData> {
        Err(sdk_request_error(&request.method, request.params.as_ref())
            .unwrap_or_else(method_not_found))
    }

    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_tool_list_changed()
                .enable_prompts()
                .enable_prompts_list_changed()
                .enable_resources()
                .enable_resources_list_changed()
                .build(),
        )
        .with_server_info(Implementation::new(NAME, env!("CARGO_PKG_VERSION")))
    }

    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        Cow::Borrowed(ProtocolVersion::known_up_to(&ProtocolVersion::V_2025_11_25))
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(
            self.built(&context)?.tools.clone(),
        ))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let built = self.built(&context)?;
        let outcome = built.registry.call(&request.name, request.arguments).await;
        let mut result = CallToolResult::default();
        result.content = outcome.items.into_iter().map(content_block).collect();
        if outcome.is_error {
            result.is_error = Some(true);
        }
        Ok(result.into())
    }

    async fn list_prompts(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, ErrorData> {
        Ok(ListPromptsResult::with_all_items(
            self.built(&context)?.prompts.clone(),
        ))
    }

    async fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, ErrorData> {
        if let Some(e) = sdk_prompt_arguments_error(request.arguments.as_ref()) {
            return Err(e);
        }
        let built = self.built(&context)?;
        match built.registry.get_prompt(&request.name, request.arguments) {
            Ok(text) => {
                Ok(GetPromptResult::new(vec![PromptMessage::new_text(Role::User, text)]).into())
            }
            Err(e) => Err(protocol_error(-32602, e.message)),
        }
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        Ok(ListResourcesResult::with_all_items(
            self.built(&context)?.resources.clone(),
        ))
    }

    async fn list_resource_templates(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, ErrorData> {
        Ok(ListResourceTemplatesResult::with_all_items(
            self.built(&context)?.templates.clone(),
        ))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        let built = self.built(&context)?;
        match built.registry.read_resource(&request.uri).await {
            Ok((href, data, mime)) => Ok(ReadResourceResult::new(vec![ResourceContents::text(
                crate::js::stringify(&data),
                href,
            )
            .with_mime_type(mime)])
            .into()),
            Err(ReadError::NotFound(m)) => Err(protocol_error(-32602, m)),
            Err(ReadError::Failed(m)) => Err(protocol_error(-32603, m)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(e: Option<ErrorData>) -> Value {
        serde_json::from_str(&e.unwrap().message).unwrap()
    }

    #[test]
    fn reports_malformed_request_params_like_the_typescript_sdk() {
        let e = sdk_request_error("tools/call", Some(&json!({"name": 5, "arguments": []})));
        assert_eq!(
            message(e),
            json!([
                {"expected": "string", "code": "invalid_type", "path": ["params", "name"], "message": "Invalid input: expected string, received number"},
                {"expected": "record", "code": "invalid_type", "path": ["params", "arguments"], "message": "Invalid input: expected record, received array"},
            ])
        );
        let e = sdk_request_error("resources/read", None);
        assert_eq!(
            message(e),
            json!([{"expected": "object", "code": "invalid_type", "path": ["params"], "message": "Invalid input: expected object, received undefined"}])
        );
        assert!(sdk_request_error("tools/call", Some(&json!({"name": "x"}))).is_none());
        assert!(sdk_request_error("resources/subscribe", None).is_none());
        let args = json!({"a": "x", "b": 1, "c": null});
        let e = sdk_prompt_arguments_error(args.as_object());
        assert_eq!(e.as_ref().unwrap().code, ErrorCode::INTERNAL_ERROR);
        assert_eq!(message(e).as_array().unwrap().len(), 2);
    }
}
