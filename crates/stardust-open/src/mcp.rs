use std::env;
use std::fmt;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ErrorData, Implementation,
    InitializeResult, ListToolsResult, PaginatedRequestParams, ServerCapabilities,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::transport::stdio_pipes;
use rmcp::{ServerHandler, ServiceExt};
use serde_json::{Map, Value, json};
use thiserror::Error;
use url::{Host, Url};

use crate::local;
use crate::payload::{
    ENDPOINT_TOOL, canonical_bytes, initialize_payload, initialized_notification, tool_call_payload,
};
pub use crate::payload::{TOOL_NAMES, is_tool_name};

pub const URL_ENV: &str = "HELLOORBIT_MCP_URL";
pub const TOKEN_ENV: &str = "HELLOORBIT_MCP_TOKEN";
pub const MAX_ARGUMENTS_BYTES: usize = 8 * 1024;
const MAX_URL_BYTES: usize = 2048;
const MAX_TOKEN_BYTES: usize = 16 * 1024;
const MAX_REMOTE_RESPONSE_BYTES: usize = 1024 * 1024;
const PROTOCOL_VERSION: &str = "2025-06-18";

#[derive(Debug, Error)]
pub enum ClientError {
    #[error("invalid client configuration: {0}")]
    Configuration(&'static str),
    #[error("invalid tool call: {0}")]
    InvalidToolCall(&'static str),
    #[error("{0}")]
    Remote(&'static str),
    #[error("remote MCP rate limit reached")]
    RateLimited { retry_after_seconds: Option<u64> },
    #[error("remote MCP request was rejected with code {code}")]
    Rpc { code: i64 },
    #[error("could not encode the MCP result")]
    Encode,
}

impl ClientError {
    #[must_use]
    pub fn is_quota_exceeded(&self) -> bool {
        matches!(self, Self::RateLimited { .. } | Self::Rpc { code: -32002 })
    }
}

pub type ClientResult<T> = Result<T, ClientError>;

#[derive(Clone)]
pub struct RemoteConfig {
    url: String,
    token: String,
}

impl fmt::Debug for RemoteConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RemoteConfig")
            .field("url", &self.url)
            .field("token", &"[redacted]")
            .finish()
    }
}

impl RemoteConfig {
    pub fn new(url: impl Into<String>, token: impl Into<String>) -> ClientResult<Self> {
        let url = url.into();
        let token = token.into();
        validate_remote_url(&url)?;
        validate_token(&token)?;
        Ok(Self { url, token })
    }

    pub fn from_env() -> ClientResult<Self> {
        Self::from_env_with_url(None)
    }

    pub fn from_env_with_url(url: Option<String>) -> ClientResult<Self> {
        let token = env::var(TOKEN_ENV)
            .ok()
            .filter(|value| !value.is_empty())
            .ok_or(ClientError::Configuration("set HELLOORBIT_MCP_TOKEN"))?;
        let url = match url {
            Some(url) => url,
            None => endpoint_from_env(None)
                .ok_or(ClientError::Configuration("set HELLOORBIT_MCP_URL"))?,
        };
        Self::new(url, token)
    }

    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    #[must_use]
    pub fn token(&self) -> &str {
        &self.token
    }
}

#[derive(Debug, Clone)]
pub struct RpcReply {
    pub result: Value,
    pub payload: Value,
}

pub struct RemoteClient {
    http: reqwest::Client,
    url: Url,
    token: String,
    session_id: Option<String>,
    protocol_version: String,
    next_id: AtomicU64,
}

impl RemoteClient {
    pub async fn connect(config: &RemoteConfig) -> ClientResult<Self> {
        let url = Url::parse(&config.url)
            .map_err(|_| ClientError::Configuration("MCP URL is invalid"))?;
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| ClientError::Remote("could not build the remote MCP client"))?;
        let mut client = Self {
            http,
            url,
            token: config.token.clone(),
            session_id: None,
            protocol_version: PROTOCOL_VERSION.to_owned(),
            next_id: AtomicU64::new(1),
        };
        let initialize = initialize_payload(1, PROTOCOL_VERSION);
        let (reply, session_id) = client.post(&initialize, None).await?;
        if let Some(version) = reply
            .result
            .get("protocolVersion")
            .and_then(Value::as_str)
            .filter(|version| !version.is_empty() && version.len() <= 64)
        {
            client.protocol_version = version.to_owned();
        }
        client.session_id = session_id;
        client.next_id.store(2, Ordering::SeqCst);
        let initialized = initialized_notification();
        let _ = client
            .post(&initialized, client.session_id.as_deref())
            .await?;
        Ok(client)
    }

    #[must_use]
    pub fn next_request_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::SeqCst)
    }

    #[must_use]
    pub fn tool_call_payload(&self, name: &str, arguments: Option<Map<String, Value>>) -> Value {
        tool_call_payload(self.next_request_id(), name, arguments)
    }

    pub async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
    ) -> ClientResult<ListToolsResult> {
        let payload = crate::payload::list_tools_payload(self.next_request_id());
        let reply = self.send_payload(&payload).await?;
        serde_json::from_value(reply.result).map_err(|_| ClientError::Encode)
    }

    pub async fn call_tool(
        &self,
        name: &str,
        arguments: Option<Map<String, Value>>,
    ) -> ClientResult<CallToolResult> {
        ensure_remote_tool(name)?;
        let arguments = normalize_remote_call_arguments(name, arguments)?;
        let payload = tool_call_payload(self.next_request_id(), name, arguments);
        let reply = self.send_payload(&payload).await?;
        serde_json::from_value(reply.result).map_err(|_| ClientError::Encode)
    }

    async fn send_payload(&self, payload: &Value) -> ClientResult<RpcReply> {
        let (reply, _) = self.post(payload, self.session_id.as_deref()).await?;
        Ok(RpcReply {
            result: reply.result,
            payload: payload.clone(),
        })
    }

    async fn post(
        &self,
        payload: &Value,
        session_id: Option<&str>,
    ) -> ClientResult<(RpcReply, Option<String>)> {
        let body = canonical_bytes(payload);
        let mut request = self
            .http
            .post(self.url.clone())
            .bearer_auth(&self.token)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(
                reqwest::header::ACCEPT,
                "application/json, text/event-stream",
            )
            .body(body);
        if let Some(session_id) = session_id {
            request = request
                .header("mcp-session-id", session_id)
                .header("mcp-protocol-version", &self.protocol_version);
        }
        let response = request
            .send()
            .await
            .map_err(|_| ClientError::Remote("could not reach the remote MCP service"))?;
        let status = response.status();
        let retry_after_seconds = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok());
        let session_id = response
            .headers()
            .get("mcp-session-id")
            .and_then(|value| value.to_str().ok())
            .filter(|value| {
                !value.is_empty()
                    && value.len() <= 256
                    && value.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
            })
            .map(str::to_owned);
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(ClientError::RateLimited {
                retry_after_seconds,
            });
        }
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            return Err(ClientError::Remote("remote MCP authentication failed"));
        }
        if !status.is_success() {
            return Err(ClientError::Remote("remote MCP request failed"));
        }
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        if response
            .content_length()
            .is_some_and(|length| length > MAX_REMOTE_RESPONSE_BYTES as u64)
        {
            return Err(ClientError::Remote("remote MCP response is too large"));
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|_| ClientError::Remote("could not read the remote MCP response"))?;
        if bytes.len() > MAX_REMOTE_RESPONSE_BYTES {
            return Err(ClientError::Remote("remote MCP response is too large"));
        }
        if bytes.is_empty() {
            return Ok((
                RpcReply {
                    result: Value::Null,
                    payload: payload.clone(),
                },
                session_id,
            ));
        }
        let value = parse_response_body(&content_type, &bytes)?;
        if let Some(error) = value.get("error") {
            let code = error
                .get("code")
                .and_then(Value::as_i64)
                .unwrap_or_default();
            if code == -32002 {
                return Err(ClientError::RateLimited {
                    retry_after_seconds,
                });
            }
            return Err(ClientError::Rpc { code });
        }
        let result = value
            .get("result")
            .cloned()
            .ok_or(ClientError::Remote("remote MCP response has no result"))?;
        Ok((
            RpcReply {
                result,
                payload: payload.clone(),
            },
            session_id,
        ))
    }
}

fn parse_response_body(content_type: &str, bytes: &[u8]) -> ClientResult<Value> {
    if content_type.starts_with("text/event-stream") {
        let text = std::str::from_utf8(bytes)
            .map_err(|_| ClientError::Remote("remote MCP event stream is invalid"))?;
        let mut last = None;
        for line in text.lines() {
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            let data = data.trim();
            if data.is_empty() {
                continue;
            }
            last = Some(
                serde_json::from_str::<Value>(data)
                    .map_err(|_| ClientError::Remote("remote MCP event stream is invalid"))?,
            );
        }
        return last.ok_or(ClientError::Remote("remote MCP event stream is empty"));
    }
    serde_json::from_slice(bytes).map_err(|_| ClientError::Remote("remote MCP response is invalid"))
}

#[derive(Clone)]
pub struct McpProxy {
    remote: Option<std::sync::Arc<RemoteClient>>,
}

impl McpProxy {
    #[must_use]
    pub fn new(remote: RemoteClient) -> Self {
        Self {
            remote: Some(std::sync::Arc::new(remote)),
        }
    }

    #[must_use]
    pub fn local_only() -> Self {
        Self { remote: None }
    }
}

impl ServerHandler for McpProxy {
    fn get_info(&self) -> InitializeResult {
        InitializeResult::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                "helloorbit-mcp",
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(
                "Read-only HelloOrbit MCP tools for a customer-provided model. \n\
                 Inputs and results are claims, not independently observed facts.",
            )
    }

    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let mut tools = local::tools();
        if let Some(remote) = &self.remote {
            let remote_tools = remote.list_tools(request).await.map_err(proxy_error)?;
            for tool in filter_tools(remote_tools).tools {
                if tool.name == ENDPOINT_TOOL && !tools.iter().any(|known| known.name == tool.name)
                {
                    tools.push(tool);
                }
            }
        }
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        ensure_tool(request.name.as_ref())
            .map_err(|_| ErrorData::invalid_params("unknown or unavailable tool", None))?;
        validate_arguments(request.arguments.as_ref())
            .map_err(|_| ErrorData::invalid_params("arguments_invalid", None))?;
        if local::is_local_tool(request.name.as_ref()) {
            let arguments = request.arguments.unwrap_or_default();
            let value = local::call_tool(request.name.as_ref(), &arguments)
                .ok_or_else(|| ErrorData::invalid_params("unknown or unavailable tool", None))?
                .map_err(|_| ErrorData::invalid_params("arguments_invalid", None))?;
            let mut result = CallToolResult::structured(value);
            result.meta = Some(local::result_meta());
            return Ok(CallToolResponse::Complete(result));
        }
        let Some(remote) = &self.remote else {
            return Err(ErrorData::invalid_params(
                "remote HelloOrbit server is not configured",
                None,
            ));
        };
        let result = remote
            .call_tool(request.name.as_ref(), request.arguments)
            .await
            .map_err(proxy_error)?;
        Ok(CallToolResponse::Complete(result))
    }
}

pub async fn serve_stdio(config: RemoteConfig) -> ClientResult<()> {
    let remote = RemoteClient::connect(&config).await?;
    serve_proxy(McpProxy::new(remote)).await
}

pub async fn serve_stdio_local() -> ClientResult<()> {
    serve_proxy(McpProxy::local_only()).await
}

async fn serve_proxy(proxy: McpProxy) -> ClientResult<()> {
    let local = proxy
        .serve(stdio_pipes())
        .await
        .map_err(|_| ClientError::Remote("could not start the local MCP stdio server"))?;
    local
        .waiting()
        .await
        .map_err(|_| ClientError::Remote("the local MCP stdio server stopped unexpectedly"))?;
    Ok(())
}

#[must_use]
pub fn filter_tools(mut result: ListToolsResult) -> ListToolsResult {
    result.tools.retain(|tool| is_tool_name(tool.name.as_ref()));
    result
}

pub fn parse_arguments(input: &str) -> ClientResult<Option<Map<String, Value>>> {
    if input.len() > MAX_ARGUMENTS_BYTES {
        return Err(ClientError::InvalidToolCall(
            "arguments exceed the 8 KiB limit",
        ));
    }
    let value: Value = serde_json::from_str(input)
        .map_err(|_| ClientError::InvalidToolCall("arguments must be one JSON object"))?;
    match value {
        Value::Object(arguments) => Ok(Some(arguments)),
        _ => Err(ClientError::InvalidToolCall(
            "arguments must be one JSON object",
        )),
    }
}

fn ensure_tool(name: &str) -> ClientResult<()> {
    if !is_tool_name(name) {
        return Err(ClientError::InvalidToolCall(
            "tool is not in the reviewed HelloOrbit manifest",
        ));
    }
    Ok(())
}

fn ensure_remote_tool(name: &str) -> ClientResult<()> {
    if name != ENDPOINT_TOOL {
        return Err(ClientError::InvalidToolCall(
            "only the public endpoint tool can run remotely",
        ));
    }
    Ok(())
}

fn validate_arguments(arguments: Option<&Map<String, Value>>) -> ClientResult<()> {
    let Some(arguments) = arguments else {
        return Ok(());
    };
    let encoded = serde_json::to_vec(arguments).map_err(|_| ClientError::Encode)?;
    if encoded.len() > MAX_ARGUMENTS_BYTES {
        return Err(ClientError::InvalidToolCall(
            "arguments exceed the 8 KiB limit",
        ));
    }
    Ok(())
}

fn normalize_remote_call_arguments(
    name: &str,
    arguments: Option<Map<String, Value>>,
) -> ClientResult<Option<Map<String, Value>>> {
    validate_arguments(arguments.as_ref())?;
    if name != ENDPOINT_TOOL {
        return Ok(arguments);
    }
    let mut arguments = arguments.ok_or_else(invalid_endpoint_arguments)?;
    if arguments.len() != 1 {
        return Err(invalid_endpoint_arguments());
    }
    let domain = match arguments.get("domain") {
        Some(Value::String(domain)) => domain,
        _ => return Err(invalid_endpoint_arguments()),
    };
    let domain = normalize_endpoint_domain(domain).ok_or_else(invalid_endpoint_arguments)?;
    arguments.insert("domain".to_owned(), Value::String(domain));
    Ok(Some(arguments))
}

fn invalid_endpoint_arguments() -> ClientError {
    ClientError::InvalidToolCall("endpoint observation accepts only one public domain")
}

fn normalize_endpoint_domain(domain: &str) -> Option<String> {
    if domain.is_empty()
        || domain.len() > 253
        || domain
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
        || domain.contains(['/', '?', '#', '@', '%', '\\'])
    {
        return None;
    }
    let host = match Host::parse(domain) {
        Ok(Host::Domain(host)) => host,
        _ => return None,
    };
    let host = host.strip_suffix('.').unwrap_or(&host).to_ascii_lowercase();
    if host.is_empty() || host.len() > 253 || !host.is_ascii() {
        return None;
    }
    if host.split('.').count() < 2
        || host.split('.').any(|label| !valid_domain_label(label))
        || is_blocked_endpoint_host(&host)
    {
        return None;
    }
    let suffix = psl::suffix(host.as_bytes())?;
    if !suffix.is_known() || suffix.as_bytes() == host.as_bytes() {
        return None;
    }
    Some(host)
}

fn valid_domain_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= 63
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn is_blocked_endpoint_host(host: &str) -> bool {
    const BLOCKED_HOSTS: &[&str] = &[
        "instance-data",
        "metadata",
        "metadata.google.internal",
        "metadata.azure.internal",
    ];
    const BLOCKED_SUFFIXES: &[&str] = &[
        "alt",
        "corp",
        "example",
        "home.arpa",
        "internal",
        "intranet",
        "invalid",
        "lan",
        "local",
        "localdomain",
        "localhost",
        "onion",
        "test",
    ];
    BLOCKED_HOSTS.contains(&host)
        || BLOCKED_SUFFIXES.iter().any(|suffix| {
            host == *suffix
                || host
                    .strip_suffix(suffix)
                    .is_some_and(|prefix| prefix.ends_with('.'))
        })
}

fn validate_remote_url(value: &str) -> ClientResult<()> {
    if value.is_empty() || value.len() > MAX_URL_BYTES {
        return Err(ClientError::Configuration("MCP URL is empty or too long"));
    }
    let url = Url::parse(value).map_err(|_| ClientError::Configuration("MCP URL is invalid"))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ClientError::Configuration(
            "MCP URL must not contain credentials",
        ));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(ClientError::Configuration(
            "MCP URL must not contain a query or fragment",
        ));
    }
    if url.host_str().is_none() {
        return Err(ClientError::Configuration("MCP URL must contain a host"));
    }
    match url.scheme() {
        "https" => Ok(()),
        "http" if is_loopback(&url) => Ok(()),
        _ => Err(ClientError::Configuration(
            "MCP URL must use https; http is allowed only for loopback tests",
        )),
    }
}

pub fn origin_for_url(value: &str) -> ClientResult<String> {
    validate_remote_url(value)?;
    let url = Url::parse(value).map_err(|_| ClientError::Configuration("MCP URL is invalid"))?;
    Ok(url.origin().ascii_serialization())
}

fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(address)) => IpAddr::V4(address).is_loopback(),
        Some(Host::Ipv6(address)) => IpAddr::V6(address).is_loopback(),
        None => false,
    }
}

fn validate_token(token: &str) -> ClientResult<()> {
    if token.is_empty() || token.len() > MAX_TOKEN_BYTES {
        return Err(ClientError::Configuration(
            "bearer token is empty or too long",
        ));
    }
    if token.chars().any(char::is_whitespace) {
        return Err(ClientError::Configuration(
            "bearer token must not contain whitespace",
        ));
    }
    Ok(())
}

#[must_use]
pub fn endpoint_from_env(override_url: Option<String>) -> Option<String> {
    override_url
        .filter(|value| !value.is_empty())
        .or_else(|| env::var(URL_ENV).ok().filter(|value| !value.is_empty()))
}

fn proxy_error(error: ClientError) -> ErrorData {
    match error {
        ClientError::RateLimited { .. } => {
            ErrorData::new(rmcp::model::ErrorCode(-32002), "rate limited", None)
        }
        _ => ErrorData::internal_error("remote MCP request failed", None),
    }
}

#[must_use]
pub fn error_document(error: &ClientError) -> Value {
    json!({
        "error": error.to_string(),
        "not_a_compliance_verdict": true
    })
}
