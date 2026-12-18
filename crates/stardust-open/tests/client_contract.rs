#![forbid(unsafe_code)]

mod support;

use serde_json::{Map, Value, json};
use stardust_open::mcp::{
    ClientError, MAX_ARGUMENTS_BYTES, McpProxy, RemoteClient, RemoteConfig, TOOL_NAMES,
    filter_tools, is_tool_name, parse_arguments,
};
use support::{json_response, serve};

fn fixture_response(request: &Value) -> (u16, String, String) {
    let method = request["method"].as_str();
    if method.is_none() {
        return (202, "application/json".to_owned(), String::new());
    }
    let Some(id) = request.get("id") else {
        return (202, "application/json".to_owned(), String::new());
    };
    let result = match method {
        Some("initialize") => json!({
            "protocolVersion": request["params"]["protocolVersion"],
            "capabilities": {"tools": {"listChanged": false}},
            "serverInfo": {"name": "fixture-helloorbit", "version": "1.0.0"}
        }),
        Some("tools/list") => json!({
            "tools": TOOL_NAMES
                .iter()
                .map(|name| json!({
                    "name": name,
                    "description": "reviewed read-only fixture",
                    "inputSchema": {"type": "object", "additionalProperties": false}
                }))
                .chain([json!({
                    "name": "unlisted_tool",
                    "description": "must be filtered",
                    "inputSchema": {"type": "object"}
                })])
                .collect::<Vec<_>>()
        }),
        Some("tools/call") => {
            if request["params"]["name"] == "unlisted_tool" {
                json!({"error": {"code": -32602, "message": "unknown tool"}})
            } else {
                json!({
                    "content": [{"type": "text", "text": "fixture result"}],
                    "structuredContent": {
                        "not_a_compliance_verdict": true,
                        "echo": request["params"]["arguments"]
                    },
                    "isError": false
                })
            }
        }
        _ => json!({"error": {"code": -32601, "message": "unknown method"}}),
    };
    let body = if let Some(error) = result.get("error") {
        json!({"jsonrpc": "2.0", "id": id, "error": error})
    } else {
        json!({"jsonrpc": "2.0", "id": id, "result": result})
    };
    json_response(body)
}

#[test]
fn config_is_https_only_except_loopback_and_redacts_tokens() {
    let config = RemoteConfig::new("https://example.com/mcp", "secret-token").unwrap();
    assert_eq!(config.url(), "https://example.com/mcp");
    let debug = format!("{config:?}");
    assert!(!debug.contains("secret-token"));
    assert!(debug.contains("[redacted]"));

    assert!(RemoteConfig::new("http://example.com/mcp", "token").is_err());
    assert!(RemoteConfig::new("http://127.0.0.1:9000/mcp", "token").is_ok());
    assert!(RemoteConfig::new("http://[::1]:9000/mcp", "token").is_ok());
    assert!(RemoteConfig::new("https://user:pass@example.com/mcp", "token").is_err());
    assert!(RemoteConfig::new("https://example.com/mcp?token=x", "token").is_err());
    assert!(RemoteConfig::new("https://example.com/mcp", "two words").is_err());
}

#[test]
fn argument_parsing_accepts_only_bounded_json_objects() {
    assert!(parse_arguments("{}").unwrap().is_some());
    assert!(parse_arguments("[]").is_err());
    assert!(parse_arguments("null").is_err());
    assert!(parse_arguments("{").is_err());
    let oversized = format!("{{\"x\":\"{}\"}}", "a".repeat(MAX_ARGUMENTS_BYTES));
    assert!(parse_arguments(&oversized).is_err());
}

#[test]
fn tool_allowlist_is_exact() {
    for name in TOOL_NAMES {
        assert!(is_tool_name(name));
    }
    assert!(!is_tool_name("unlisted_tool"));
    assert!(!is_tool_name("stardust_public_methodology "));
}

#[tokio::test]
async fn endpoint_tool_rejects_non_public_domains_before_transport() {
    let server = serve(|request| fixture_response(&request.json())).await;
    let config = RemoteConfig::new(format!("{}/mcp", server.url), "token").unwrap();
    let remote = RemoteClient::connect(&config).await.unwrap();

    for domain in [
        "127.0.0.1",
        "192.0.2.1",
        "127.1",
        "0x7f.0.0.1",
        "0177.0.0.1",
        "2130706433",
        "017700000001",
        "０１２７.0.0.1",
        "[::1]",
        "::1",
        "[::ffff:127.0.0.1]",
        "::ffff:7f00:1",
        "[2001:db8::1]",
        "localhost",
        "localhost.",
        "LOCALHOST",
        "printer.local",
        "printer.local.",
        "metadata",
        "intranet",
        "metadata.google.internal",
        "metadata.azure.internal.",
        "router.lan",
        "host.corp",
        "x.home.arpa",
        "host.localdomain",
        "foo.onion",
        "foo.test",
        "test.invalid",
        "foo.example",
        "example.123",
        "example.zz",
        "example.com..",
        "*.example.com",
        "a..b.com",
        "-a.example.com",
        "a-.example.com",
        "a_b.example.com",
    ] {
        let arguments = Map::from_iter([("domain".to_owned(), json!(domain))]);
        let result = remote
            .call_tool("stardust_check_public_endpoint", Some(arguments))
            .await;
        assert!(matches!(result, Err(ClientError::InvalidToolCall(_))));
    }

    assert!(
        server
            .requests
            .lock()
            .unwrap()
            .iter()
            .all(|request| request.json()["method"] != "tools/call")
    );
}

#[tokio::test]
async fn endpoint_tool_sends_only_the_normalized_domain() {
    let server = serve(|request| fixture_response(&request.json())).await;
    let config = RemoteConfig::new(format!("{}/mcp", server.url), "token").unwrap();
    let remote = RemoteClient::connect(&config).await.unwrap();

    for (input, expected) in [
        ("Example.COM", "example.com"),
        ("example.com.", "example.com"),
        ("BÜCHER.DE", "xn--bcher-kva.de"),
        ("BÜCHER。DE.", "xn--bcher-kva.de"),
        ("ex\u{200b}ample.com", "example.com"),
        ("ex\u{0430}mple.com", "xn--exmple-4nf.com"),
        ("e。com", "e.com"),
    ] {
        let arguments = Map::from_iter([("domain".to_owned(), json!(input))]);
        let result = remote
            .call_tool("stardust_check_public_endpoint", Some(arguments))
            .await
            .unwrap();
        assert_eq!(
            result.structured_content.unwrap()["echo"]["domain"],
            expected,
            "input {input:?}"
        );
    }
}

#[tokio::test]
async fn endpoint_tool_rejects_arguments_beyond_a_domain_before_transport() {
    let server = serve(|request| fixture_response(&request.json())).await;
    let config = RemoteConfig::new(format!("{}/mcp", server.url), "token").unwrap();
    let remote = RemoteClient::connect(&config).await.unwrap();
    let arguments = Map::from_iter([
        ("domain".to_owned(), json!("example.com")),
        ("source_path".to_owned(), json!("src/private.rs")),
    ]);

    let result = remote
        .call_tool("stardust_check_public_endpoint", Some(arguments))
        .await;

    assert!(matches!(result, Err(ClientError::InvalidToolCall(_))));
    assert!(
        server
            .requests
            .lock()
            .unwrap()
            .iter()
            .all(|request| request.json()["method"] != "tools/call")
    );
}

#[tokio::test]
async fn remote_client_rejects_local_tools_before_transport() {
    let server = serve(|request| fixture_response(&request.json())).await;
    let config = RemoteConfig::new(format!("{}/mcp", server.url), "token").unwrap();
    let remote = RemoteClient::connect(&config).await.unwrap();
    let arguments = Map::from_iter([("source_path".to_owned(), json!("src/private.rs"))]);

    let result = remote
        .call_tool("stardust_classify_tls_observation", Some(arguments))
        .await;

    assert!(matches!(result, Err(ClientError::InvalidToolCall(_))));
    assert!(
        server
            .requests
            .lock()
            .unwrap()
            .iter()
            .all(|request| request.json()["method"] != "tools/call")
    );
}

#[tokio::test]
async fn remote_client_lists_tools_and_calls_one_result() {
    let server = serve(|request| fixture_response(&request.json())).await;
    let config = RemoteConfig::new(format!("{}/mcp", server.url), "token").unwrap();
    let remote = RemoteClient::connect(&config).await.unwrap();

    let result = remote.list_tools(None).await.unwrap();
    let names = result
        .tools
        .iter()
        .map(|tool| tool.name.as_ref())
        .collect::<Vec<_>>();
    assert!(names.contains(&"stardust_public_methodology"));
    assert!(names.contains(&"unlisted_tool"));

    let arguments = Map::from_iter([("domain".to_owned(), json!("example.com"))]);
    let result = remote
        .call_tool("stardust_check_public_endpoint", Some(arguments))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(false));
    assert_eq!(
        result.structured_content.unwrap()["echo"]["domain"],
        "example.com"
    );
    assert!(remote.call_tool("unlisted_tool", None).await.is_err());
}

#[tokio::test]
async fn proxy_filters_remote_tools_and_rejects_unlisted_calls_before_transport() {
    use rmcp::service::ServiceError;
    use rmcp::transport::async_rw::AsyncRwTransport;
    use rmcp::{RoleClient, RoleServer, ServiceExt};

    let server = serve(|request| fixture_response(&request.json())).await;
    let config = RemoteConfig::new(format!("{}/mcp", server.url), "token").unwrap();
    let remote = RemoteClient::connect(&config).await.unwrap();
    let proxy = McpProxy::new(remote);

    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    let (server_read, server_write) = tokio::io::split(server_io);
    let (client_read, client_write) = tokio::io::split(client_io);
    let server_transport = AsyncRwTransport::<RoleServer, _, _>::new(server_read, server_write);
    let client_transport = AsyncRwTransport::<RoleClient, _, _>::new(client_read, client_write);

    let server_task = tokio::spawn(async move {
        let server = proxy.serve(server_transport).await.unwrap();
        server.waiting().await.unwrap();
    });
    let local = ().serve(client_transport).await.unwrap();

    let tools = local.peer().list_tools(None).await.unwrap();
    let names = tools
        .tools
        .iter()
        .map(|tool| tool.name.as_ref())
        .collect::<Vec<_>>();
    assert_eq!(names.len(), TOOL_NAMES.len());
    assert!(!names.contains(&"unlisted_tool"));
    assert!(filter_tools(tools).tools.len() <= TOOL_NAMES.len());

    let result = local
        .peer()
        .call_tool_once(rmcp::model::CallToolRequestParams::new(
            "stardust_public_methodology",
        ))
        .await
        .unwrap();
    match result {
        rmcp::model::CallToolResponse::Complete(result) => {
            assert_eq!(result.is_error, Some(false));
            assert_eq!(
                result.structured_content.unwrap()["not_a_compliance_verdict"],
                true
            );
        }
        _ => panic!("expected complete tool result"),
    }

    let error = local
        .peer()
        .call_tool_once(rmcp::model::CallToolRequestParams::new("unlisted_tool"))
        .await
        .unwrap_err();
    let ServiceError::McpError(error) = error else {
        panic!("expected MCP invalid-params error");
    };
    assert_eq!(error.code, rmcp::model::ErrorCode::INVALID_PARAMS);
    server_task.abort();
}

#[test]
fn remote_failures_are_typed_for_action_quota_policy() {
    let error = ClientError::RateLimited {
        retry_after_seconds: Some(30),
    };
    assert!(error.is_quota_exceeded());
}
