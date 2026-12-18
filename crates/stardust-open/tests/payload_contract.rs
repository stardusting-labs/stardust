#![forbid(unsafe_code)]

mod support;

use std::sync::Arc;
use std::sync::Mutex;

use serde_json::{Value, json};
use stardust_open::mcp::{RemoteClient, RemoteConfig};
use stardust_open::payload::{payload_schema, tool_call_payload};
use stardust_open::sarif::{to_public_sarif, to_sarif};
use support::{json_response, serve};

#[test]
fn published_schema_accepts_the_exact_tool_call_payload() {
    let schema_file: Value =
        serde_json::from_str(include_str!("../schemas/tool-call-payload-v1.json")).unwrap();
    assert_eq!(payload_schema(), schema_file);

    let validator = jsonschema::validator_for(&schema_file).unwrap();
    let payload = tool_call_payload(
        2,
        "stardust_classify_tls_observation",
        Some(serde_json::Map::from_iter([(
            "named_group_id".to_owned(),
            json!(4588),
        )])),
    );
    assert!(validator.is_valid(&payload), "{payload}");
    let mut invalid = payload;
    invalid["params"]["name"] = json!("unlisted_tool");
    assert!(!validator.is_valid(&invalid));
}

#[tokio::test]
async fn dry_run_payload_is_byte_identical_to_the_sent_body() {
    let server = serve(|request| {
        let body = request.json();
        match body["method"].as_str() {
            Some("initialize") => json_response(json!({
                "jsonrpc": "2.0",
                "id": body["id"],
                "result": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": "fixture", "version": "1.0.0"}
                }
            })),
            Some("tools/call") => json_response(json!({
                "jsonrpc": "2.0",
                "id": body["id"],
                "result": {
                    "content": [{"type": "text", "text": "ok"}],
                    "isError": false
                }
            })),
            _ => (202, "application/json".to_owned(), String::new()),
        }
    })
    .await;
    let url = format!("{}/mcp", server.url);
    let config = RemoteConfig::new(url, "test-token").unwrap();
    let remote = RemoteClient::connect(&config).await.unwrap();
    let arguments = serde_json::Map::from_iter([("domain".to_owned(), json!("example.com"))]);
    let payload = tool_call_payload(2, "stardust_check_public_endpoint", Some(arguments.clone()));
    let expected = serde_json::to_vec(&payload).unwrap();
    let _ = remote
        .call_tool("stardust_check_public_endpoint", Some(arguments))
        .await
        .unwrap();

    let sent = server
        .requests
        .lock()
        .unwrap()
        .iter()
        .find(|request| {
            request
                .json()
                .get("method")
                .and_then(Value::as_str)
                .is_some_and(|method| method == "tools/call")
        })
        .map(|request| request.body.clone())
        .expect("tools/call request");
    assert_eq!(sent, expected);
}

#[test]
fn sarif_output_is_a_public_endpoint_note_without_source_locations() {
    let result = json!({
        "structuredContent": {
            "grade": "A",
            "evidence_status": "public endpoint observation"
        }
    });
    let sarif = to_sarif("helloorbit-cli", &result).unwrap();
    let schema: Value =
        serde_json::from_str(include_str!("../schemas/sarif-2.1.0-subset.json")).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    assert!(validator.is_valid(&sarif), "{sarif}");
    assert_eq!(sarif["version"], "2.1.0");
    assert_eq!(
        sarif["runs"][0]["results"][0]["ruleId"],
        "helloorbit-public-endpoint-grade"
    );
    assert_eq!(sarif["runs"][0]["results"][0]["locations"], json!([]));
    assert!(!sarif.to_string().contains("findings"));
}

#[test]
fn action_sarif_uses_the_public_projection_and_never_local_paths() {
    let result = json!({
        "structuredContent": {
            "grade": "A",
            "private_note": "Read /home/alice/private/main.rs",
            "api": "RSA_generate_key"
        }
    });
    let sarif = to_public_sarif("helloorbit-action", &result).unwrap();
    let encoded = sarif.to_string();
    assert!(!encoded.contains("/home/alice"));
    assert!(!encoded.contains("main.rs"));
    assert!(!encoded.contains("RSA_generate_key"));
    assert_eq!(sarif["runs"][0]["results"][0]["locations"], json!([]));
}
#[test]
fn remote_config_does_not_leak_token_in_debug() {
    let config = RemoteConfig::new("https://example.com/mcp", "secret").unwrap();
    assert!(!format!("{config:?}").contains("secret"));
    assert!(RemoteConfig::new("http://example.com/mcp", "secret").is_err());
}

#[allow(dead_code)]
fn assert_send_sync<T: Send + Sync>(_: T) {}

#[allow(dead_code)]
fn _unused(_: Arc<Mutex<()>>) {}
