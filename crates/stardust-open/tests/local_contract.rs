#![forbid(unsafe_code)]

mod support;

use serde_json::{Map, json};
use stardust_open::local;
use stardust_open::mcp::{McpProxy, RemoteClient, RemoteConfig};
use support::{json_response, serve};

#[test]
fn local_manifest_has_only_customer_machine_tools() {
    let names = local::tools()
        .into_iter()
        .map(|tool| tool.name.into_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            "stardust_public_methodology",
            "stardust_classify_tls_observation",
            "stardust_prepare_evidence_checklist",
        ]
    );
    assert!(local::is_local_tool("stardust_public_methodology"));
    assert!(!local::is_local_tool("stardust_check_public_endpoint"));
}

#[test]
fn local_manifest_matches_the_reviewed_hashes() {
    let hashes = local::tools()
        .into_iter()
        .map(|tool| {
            let hash = tool
                .meta
                .as_ref()
                .and_then(|meta| meta.0.get("helloorbit/manifest-sha256"))
                .and_then(serde_json::Value::as_str)
                .expect("manifest hash")
                .to_owned();
            (tool.name.into_owned(), hash)
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(
        hashes["stardust_public_methodology"],
        "6eb256d17994a1730e15056adacc78f58974453b02f5fe707b6007fa5d1d04c5"
    );
    assert_eq!(
        hashes["stardust_classify_tls_observation"],
        "f21ae422253f64f0e2a5c7c3999c464827c75e424dc91f6847596e7907ec0b97"
    );
    assert_eq!(
        hashes["stardust_prepare_evidence_checklist"],
        "df4675c1a44a8d8bb58f595305ad20cbee6dde8bc2f2f62349d30e049a9fda21"
    );
}

#[test]
fn local_classification_matches_exact_public_rules() {
    let value = local::call_tool(
        "stardust_classify_tls_observation",
        &Map::from_iter([
            ("named_group_id".to_owned(), json!(4588)),
            (
                "certificate_signature_oid".to_owned(),
                json!("1.2.840.10045.4.3.2"),
            ),
        ]),
    )
    .expect("known local tool")
    .expect("valid arguments");
    assert_eq!(value["key_exchange"]["classification"], "pq-hybrid");
    assert_eq!(
        value["certificate_signature"]["classification"],
        "quantum-vulnerable"
    );
    assert_eq!(value["not_a_compliance_verdict"], true);
}

#[tokio::test]
async fn local_proxy_lists_and_calls_without_a_remote_server() {
    use rmcp::ServiceExt;

    let proxy = McpProxy::local_only();
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    let (server_read, server_write) = tokio::io::split(server_io);
    let (client_read, client_write) = tokio::io::split(client_io);
    let server_transport =
        rmcp::transport::async_rw::AsyncRwTransport::<rmcp::RoleServer, _, _>::new(
            server_read,
            server_write,
        );
    let client_transport =
        rmcp::transport::async_rw::AsyncRwTransport::<rmcp::RoleClient, _, _>::new(
            client_read,
            client_write,
        );
    let server_task = tokio::spawn(async move {
        let server = proxy.serve(server_transport).await.expect("local server");
        server.waiting().await.expect("local server stops");
    });
    let client = ().serve(client_transport).await.expect("client");
    let tools = client.peer().list_tools(None).await.expect("local list");
    assert_eq!(tools.tools.len(), 3);
    assert!(tools.tools.iter().all(|tool| {
        tool.meta
            .as_ref()
            .and_then(|meta| meta.0.get("helloorbit/execution"))
            == Some(&json!("customer_machine"))
    }));
    let result = client
        .peer()
        .call_tool_once(rmcp::model::CallToolRequestParams::new(
            "stardust_public_methodology",
        ))
        .await
        .expect("local call");
    let rmcp::model::CallToolResponse::Complete(result) = result else {
        panic!("expected complete result");
    };
    assert_eq!(result.is_error, Some(false));
    assert_eq!(
        result.structured_content.as_ref().expect("structured")["not_a_compliance_verdict"],
        true
    );
    let meta = result.meta.expect("result meta");
    assert_eq!(
        meta.0.get("helloorbit/execution"),
        Some(&json!("customer_machine"))
    );
    assert_eq!(
        meta.0
            .get("helloorbit/quota")
            .and_then(|quota| quota.get("remaining")),
        Some(&serde_json::Value::Null)
    );
    assert!(
        meta.0
            .get("helloorbit/plan-catalog")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|catalog| catalog.iter().any(|plan| plan["id"] == "enterprise"))
    );
    server_task.abort();
}

#[tokio::test]
async fn remote_proxy_uses_local_first_tools_and_only_the_remote_endpoint() {
    use rmcp::ServiceExt;

    let server = serve(|request| {
        let body = request.json();
        let method = body["method"].as_str();
        let Some(id) = body.get("id") else {
            return (202, "application/json".to_owned(), String::new());
        };
        let result = match method {
            Some("initialize") => json!({
                "protocolVersion": body["params"]["protocolVersion"],
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "fixture", "version": "1"}
            }),
            Some("tools/list") => json!({"tools": [
                {"name": "stardust_public_methodology", "inputSchema": {"type": "object"}, "_meta": {"helloorbit/execution": "helloorbit_server"}},
                {"name": "stardust_classify_tls_observation", "inputSchema": {"type": "object"}, "_meta": {"helloorbit/execution": "helloorbit_server"}},
                {"name": "stardust_prepare_evidence_checklist", "inputSchema": {"type": "object"}, "_meta": {"helloorbit/execution": "helloorbit_server"}},
                {"name": "stardust_check_public_endpoint", "inputSchema": {"type": "object"}, "_meta": {"helloorbit/execution": "helloorbit_server", "helloorbit/plan": {"id": "standard"}}}
            ]}),
            Some("tools/call") => json!({
                "content": [{"type": "text", "text": "remote"}],
                "structuredContent": {"remote": true, "not_a_compliance_verdict": true},
                "isError": false
            }),
            _ => json!({"error": {"code": -32601, "message": "unknown"}}),
        };
        json_response(json!({"jsonrpc": "2.0", "id": id, "result": result}))
    })
    .await;
    let config = RemoteConfig::new(format!("{}/mcp", server.url), "token").unwrap();
    let remote = RemoteClient::connect(&config).await.unwrap();
    let proxy = McpProxy::new(remote);
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    let (server_read, server_write) = tokio::io::split(server_io);
    let (client_read, client_write) = tokio::io::split(client_io);
    let server_transport =
        rmcp::transport::async_rw::AsyncRwTransport::<rmcp::RoleServer, _, _>::new(
            server_read,
            server_write,
        );
    let client_transport =
        rmcp::transport::async_rw::AsyncRwTransport::<rmcp::RoleClient, _, _>::new(
            client_read,
            client_write,
        );
    let server_task = tokio::spawn(async move {
        let server = proxy.serve(server_transport).await.expect("proxy server");
        server.waiting().await.expect("proxy server stops");
    });
    let client = ().serve(client_transport).await.expect("client");
    let tools = client.peer().list_tools(None).await.expect("proxy list");
    assert_eq!(tools.tools.len(), 4);
    for tool in &tools.tools {
        let execution = tool
            .meta
            .as_ref()
            .and_then(|meta| meta.0.get("helloorbit/execution"))
            .and_then(serde_json::Value::as_str);
        if tool.name == "stardust_check_public_endpoint" {
            assert_eq!(execution, Some("helloorbit_server"));
        } else {
            assert_eq!(execution, Some("customer_machine"));
        }
    }
    let result = client
        .peer()
        .call_tool_once(rmcp::model::CallToolRequestParams::new(
            "stardust_public_methodology",
        ))
        .await
        .expect("local call");
    let rmcp::model::CallToolResponse::Complete(result) = result else {
        panic!("expected complete result");
    };
    assert!(
        result.structured_content.as_ref().expect("structured")["model"]
            .as_str()
            .is_some_and(|model| model.contains("customer-provided"))
    );
    server_task.abort();
}
