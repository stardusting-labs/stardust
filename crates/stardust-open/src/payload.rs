use serde_json::{Map, Value, json};

pub const METHODOLOGY_TOOL: &str = "stardust_public_methodology";
pub const CLASSIFY_TOOL: &str = "stardust_classify_tls_observation";
pub const CHECKLIST_TOOL: &str = "stardust_prepare_evidence_checklist";
pub const ENDPOINT_TOOL: &str = "stardust_check_public_endpoint";

pub const TOOL_NAMES: [&str; 4] = [
    METHODOLOGY_TOOL,
    CLASSIFY_TOOL,
    CHECKLIST_TOOL,
    ENDPOINT_TOOL,
];

pub const PAYLOAD_SCHEMA_PATH: &str = "schemas/tool-call-payload-v1.json";

#[must_use]
pub fn is_tool_name(name: &str) -> bool {
    TOOL_NAMES.contains(&name)
}

#[must_use]
pub fn tool_call_payload(id: u64, name: &str, arguments: Option<Map<String, Value>>) -> Value {
    let mut params = Map::from_iter([("name".to_owned(), Value::String(name.to_owned()))]);
    if let Some(arguments) = arguments {
        params.insert("arguments".to_owned(), Value::Object(arguments));
    }
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "tools/call",
        "params": Value::Object(params),
    })
}

#[must_use]
pub fn list_tools_payload(id: u64) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "tools/list",
        "params": {},
    })
}

#[must_use]
pub fn initialize_payload(id: u64, protocol_version: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "initialize",
        "params": {
            "protocolVersion": protocol_version,
            "capabilities": {},
            "clientInfo": {
                "name": "helloorbit-mcp",
                "version": env!("CARGO_PKG_VERSION")
            }
        }
    })
}

#[must_use]
pub fn initialized_notification() -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized"
    })
}

#[must_use]
pub fn payload_schema() -> Value {
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": "https://helloorbit.app/schemas/stardust-mcp-tool-call-v1.json",
        "title": "HelloOrbit MCP tool call payload",
        "type": "object",
        "properties": {
            "jsonrpc": { "const": "2.0" },
            "id": { "type": "integer", "minimum": 1 },
            "method": { "const": "tools/call" },
            "params": {
                "type": "object",
                "properties": {
                    "name": {
                        "enum": TOOL_NAMES,
                    },
                    "arguments": { "type": "object" }
                },
                "required": ["name"],
                "additionalProperties": false
            }
        },
        "required": ["jsonrpc", "id", "method", "params"],
        "additionalProperties": false
    })
}

#[must_use]
pub fn canonical_bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).unwrap_or_default()
}
