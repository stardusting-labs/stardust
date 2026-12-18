//! Customer-machine implementations of the three deterministic HelloOrbit tools.
//!
//! This module performs no network, file, credential or provider access. It is
//! intentionally independent of any server implementation.

use std::collections::{BTreeMap, HashSet};

use rmcp::model::{MetaObject, Tool, ToolAnnotations};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::payload::{CHECKLIST_TOOL, CLASSIFY_TOOL, METHODOLOGY_TOOL, TOOL_NAMES};

pub const MANIFEST_VERSION: &str = "stardust-free-tools-v1";
const ENDPOINT_TOOL: &str = "stardust_check_public_endpoint";
const EVIDENCE_LABELS: &[&str] = &[
    "tls-observation",
    "certificate-metadata",
    "key-metadata",
    "vendor-statement",
    "migration-plan",
    "test-result",
    "deployment-inventory",
    "approval-record",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum LocalToolError {
    #[error("tool arguments are invalid")]
    InvalidArguments,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AlgorithmUse {
    QuantumVulnerable,
    PqHybrid,
    Unknown,
}

const fn classify_group(id: u16) -> AlgorithmUse {
    match id {
        0x0017..=0x0019 | 0x001d..=0x001e | 0x0100..=0x0104 => AlgorithmUse::QuantumVulnerable,
        0x11eb..=0x11ee => AlgorithmUse::PqHybrid,
        _ => AlgorithmUse::Unknown,
    }
}

fn classify_certificate_algorithm(oid: &str) -> AlgorithmUse {
    match oid {
        "1.2.840.113549.1.1.1"
        | "1.2.840.113549.1.1.5"
        | "1.2.840.113549.1.1.10"
        | "1.2.840.113549.1.1.11"
        | "1.2.840.113549.1.1.12"
        | "1.2.840.113549.1.1.13"
        | "1.2.840.10045.2.1"
        | "1.2.840.10045.4.3.1"
        | "1.2.840.10045.4.3.2"
        | "1.2.840.10045.4.3.3"
        | "1.2.840.10045.4.3.4"
        | "1.3.101.112"
        | "1.3.101.113"
        | "1.2.840.10040.4.1"
        | "1.2.840.10040.4.3"
        | "2.16.840.1.101.3.4.3.1"
        | "2.16.840.1.101.3.4.3.2"
        | "2.16.840.1.101.3.4.3.3"
        | "2.16.840.1.101.3.4.3.4" => AlgorithmUse::QuantumVulnerable,
        _ => AlgorithmUse::Unknown,
    }
}

const fn classification_name(value: AlgorithmUse) -> &'static str {
    match value {
        AlgorithmUse::QuantumVulnerable => "quantum-vulnerable",
        AlgorithmUse::PqHybrid => "pq-hybrid",
        AlgorithmUse::Unknown => "unknown",
    }
}

const fn classification_meaning(value: AlgorithmUse) -> &'static str {
    match value {
        AlgorithmUse::QuantumVulnerable => {
            "The exact observed identifier is in the classical public-key family covered by the PQC migration guidance."
        }
        AlgorithmUse::PqHybrid => {
            "The exact observed identifier is a recognized post-quantum hybrid. This says nothing about the rest of the system."
        }
        AlgorithmUse::Unknown => {
            "The exact identifier is not recognized. No stronger conclusion is made."
        }
    }
}

fn empty_schema() -> Value {
    json!({
        "type": "object",
        "properties": {},
        "additionalProperties": false
    })
}

fn output_schema(properties: Map<String, Value>, required: &[&str]) -> Value {
    let mut all = Map::from_iter([
        ("evidence_status".to_owned(), json!({"type": "string"})),
        (
            "limitations".to_owned(),
            json!({"type": "array", "items": {"type": "string"}}),
        ),
        (
            "not_a_compliance_verdict".to_owned(),
            json!({"type": "boolean", "const": true}),
        ),
    ]);
    all.extend(properties);
    let mut required_all = vec![
        Value::String("evidence_status".to_owned()),
        Value::String("limitations".to_owned()),
        Value::String("not_a_compliance_verdict".to_owned()),
    ];
    required_all.extend(
        required
            .iter()
            .map(|name| Value::String((*name).to_owned())),
    );
    json!({
        "type": "object",
        "properties": all,
        "required": required_all,
        "additionalProperties": false
    })
}

fn schema(value: Value) -> std::sync::Arc<Map<String, Value>> {
    match value {
        Value::Object(object) => std::sync::Arc::new(object),
        _ => std::sync::Arc::new(Map::new()),
    }
}

fn plan_catalog() -> Value {
    json!([
        {"id": "free", "label": "Free preview"},
        {"id": "standard", "label": "Standard"},
        {"id": "professional", "label": "Professional"},
        {"id": "enterprise", "label": "Enterprise"}
    ])
}

fn quota_meta() -> Value {
    json!({
        "configured": false,
        "status": "no_charge",
        "remaining": Value::Null,
    })
}

pub(crate) fn tool_meta() -> MetaObject {
    MetaObject(Map::from_iter([
        ("helloorbit/execution".to_owned(), json!("customer_machine")),
        ("helloorbit/availability".to_owned(), json!("enabled")),
        ("helloorbit/quota".to_owned(), quota_meta()),
        ("helloorbit/plan-catalog".to_owned(), plan_catalog()),
    ]))
}

pub(crate) fn result_meta() -> MetaObject {
    tool_meta()
}

#[derive(Debug, Clone)]
struct LocalToolSpec {
    name: &'static str,
    title: &'static str,
    description: &'static str,
    input_schema: Value,
    output_schema: Value,
    data_class: &'static str,
}

fn canonical_json(value: Value) -> Value {
    match value {
        Value::Object(object) => {
            let sorted: BTreeMap<String, Value> = object
                .into_iter()
                .map(|(name, value)| (name, canonical_json(value)))
                .collect();
            let mut canonical = Map::new();
            for (name, value) in sorted {
                canonical.insert(name, value);
            }
            Value::Object(canonical)
        }
        Value::Array(values) => Value::Array(values.into_iter().map(canonical_json).collect()),
        value => value,
    }
}

impl LocalToolSpec {
    fn manifest_sha256(&self) -> String {
        let entry = canonical_json(json!({
            "manifest_version": MANIFEST_VERSION,
            "name": self.name,
            "title": self.title,
            "description": self.description,
            "input_schema": &self.input_schema,
            "output_schema": &self.output_schema,
            "read_only": true,
            "destructive": false,
            "idempotent": true,
            "open_world": false,
            "data_class": self.data_class,
        }));
        let Ok(bytes) = serde_json::to_vec(&entry) else {
            return String::new();
        };
        let digest = Sha256::digest(bytes);
        digest.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn into_tool(self) -> Tool {
        let hash = self.manifest_sha256();
        let mut meta = tool_meta().0;
        meta.insert("helloorbit/manifest-sha256".to_owned(), Value::String(hash));
        meta.insert(
            "helloorbit/data-class".to_owned(),
            Value::String(self.data_class.to_owned()),
        );
        Tool::new(self.name, self.description, schema(self.input_schema))
            .with_title(self.title)
            .with_raw_output_schema(schema(self.output_schema))
            .with_annotations(
                ToolAnnotations::new()
                    .read_only(true)
                    .destructive(false)
                    .idempotent(true)
                    .open_world(false),
            )
            .with_meta(MetaObject(meta))
    }
}

fn local_tool_specs() -> Vec<LocalToolSpec> {
    vec![
        LocalToolSpec {
            name: METHODOLOGY_TOOL,
            title: "Read the Stardust Free evidence methodology",
            description: "Return HelloOrbit's public Stardust evidence vocabulary, review steps, and limits. Reads no account data and calls no model or provider.",
            input_schema: empty_schema(),
            output_schema: output_schema(
                Map::from_iter([
                    (
                        "product".to_owned(),
                        json!({"type": "string", "const": "HelloOrbit Stardust"}),
                    ),
                    (
                        "lane".to_owned(),
                        json!({"type": "string", "const": "Free"}),
                    ),
                    (
                        "manifest_version".to_owned(),
                        json!({"type": "string", "const": MANIFEST_VERSION}),
                    ),
                    ("model".to_owned(), json!({"type": "string"})),
                    (
                        "evidence_vocabulary".to_owned(),
                        json!({
                            "type": "object",
                            "properties": {
                                "claimed": {"type": "string"},
                                "observed": {"type": "string"},
                                "unknown": {"type": "string"}
                            },
                            "required": ["claimed", "observed", "unknown"],
                            "additionalProperties": false
                        }),
                    ),
                    (
                        "review_steps".to_owned(),
                        json!({"type": "array", "items": {"type": "string"}}),
                    ),
                    ("support".to_owned(), json!({"type": "string"})),
                    ("availability".to_owned(), json!({"type": "string"})),
                ]),
                &[
                    "product",
                    "lane",
                    "manifest_version",
                    "model",
                    "evidence_vocabulary",
                    "review_steps",
                    "support",
                    "availability",
                ],
            ),
            data_class: "public constants",
        },
        LocalToolSpec {
            name: CLASSIFY_TOOL,
            title: "Classify a caller-supplied TLS observation",
            description: "Classify one supplied TLS named-group id and optional certificate signature OID using exact public rules. Does not connect to a host or verify the claim.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "named_group_id": {"type": "integer", "minimum": 0, "maximum": 65535},
                    "certificate_signature_oid": {
                        "type": "string",
                        "minLength": 3,
                        "maxLength": 64,
                        "pattern": "^[0-9]+(\\.[0-9]+)+$"
                    }
                },
                "required": ["named_group_id"],
                "additionalProperties": false
            }),
            output_schema: output_schema(
                Map::from_iter([
                    ("named_group_id".to_owned(), json!({"type": "integer"})),
                    (
                        "key_exchange".to_owned(),
                        json!({
                            "type": "object",
                            "properties": {
                                "classification": {"type": "string", "enum": ["quantum-vulnerable", "pq-hybrid", "unknown"]},
                                "meaning": {"type": "string"}
                            },
                            "required": ["classification", "meaning"],
                            "additionalProperties": false
                        }),
                    ),
                    (
                        "certificate_signature".to_owned(),
                        json!({
                            "type": "object",
                            "properties": {
                                "provided": {"type": "boolean"},
                                "classification": {"type": "string", "enum": ["quantum-vulnerable", "pq-hybrid", "unknown"]},
                                "meaning": {"type": "string"}
                            },
                            "required": ["provided", "classification", "meaning"],
                            "additionalProperties": false
                        }),
                    ),
                ]),
                &["named_group_id", "key_exchange", "certificate_signature"],
            ),
            data_class: "caller-supplied observation, not independently observed",
        },
        LocalToolSpec {
            name: CHECKLIST_TOOL,
            title: "Prepare a human evidence checklist",
            description: "Turn up to eight caller-selected evidence labels into a fixed checklist for human review. Does not inspect evidence or make a compliance decision.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "evidence_kinds": {
                        "type": "array",
                        "minItems": 0,
                        "maxItems": EVIDENCE_LABELS.len(),
                        "uniqueItems": true,
                        "items": {"type": "string", "enum": EVIDENCE_LABELS}
                    }
                },
                "required": ["evidence_kinds"],
                "additionalProperties": false
            }),
            output_schema: output_schema(
                Map::from_iter([
                    (
                        "claimed".to_owned(),
                        json!({"type": "array", "items": {"type": "string", "enum": EVIDENCE_LABELS}}),
                    ),
                    (
                        "missing".to_owned(),
                        json!({"type": "array", "items": {"type": "string", "enum": EVIDENCE_LABELS}}),
                    ),
                    (
                        "checklist".to_owned(),
                        json!({
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "kind": {"type": "string", "enum": EVIDENCE_LABELS},
                                    "claimed": {"type": "boolean"},
                                    "verification": {"type": "string"}
                                },
                                "required": ["kind", "claimed", "verification"],
                                "additionalProperties": false
                            }
                        }),
                    ),
                ]),
                &["claimed", "missing", "checklist"],
            ),
            data_class: "caller-selected evidence labels, not inspected evidence",
        },
    ]
}

#[must_use]
pub fn tools() -> Vec<Tool> {
    local_tool_specs()
        .into_iter()
        .map(LocalToolSpec::into_tool)
        .collect()
}

#[must_use]
pub fn is_local_tool(name: &str) -> bool {
    name != ENDPOINT_TOOL && TOOL_NAMES.contains(&name)
}

fn exact_keys(arguments: &Map<String, Value>, allowed: &[&str]) -> bool {
    arguments.keys().all(|key| allowed.contains(&key.as_str()))
}

fn public_methodology(arguments: &Map<String, Value>) -> Result<Value, LocalToolError> {
    if !arguments.is_empty() {
        return Err(LocalToolError::InvalidArguments);
    }
    Ok(json!({
        "product": "HelloOrbit Stardust",
        "lane": "Free",
        "manifest_version": MANIFEST_VERSION,
        "model": "customer-provided; HelloOrbit does not invoke a model",
        "evidence_vocabulary": {
            "claimed": "selected or stated by the caller",
            "observed": "read from a named source by an authorized HelloOrbit observation",
            "unknown": "not read, not understood, or not independently verified"
        },
        "review_steps": [
            "name the source and its owner",
            "separate caller claims from observed facts",
            "record missing evidence and its consequence",
            "have a qualified person review the result"
        ],
        "support": "hello@helloorbit.app",
        "availability": "public preview; see https://helloorbit.app for current availability",
        "evidence_status": "public methodology; no account or tenant data examined",
        "limitations": [
            "No hostname, network, tenant store, or provider was contacted.",
            "No model ran and no evidence was independently verified.",
            "A person remains responsible for security and compliance decisions."
        ],
        "not_a_compliance_verdict": true
    }))
}

fn classify_tls_observation(arguments: &Map<String, Value>) -> Result<Value, LocalToolError> {
    if !exact_keys(arguments, &["named_group_id", "certificate_signature_oid"]) {
        return Err(LocalToolError::InvalidArguments);
    }
    let Some(group_id) = arguments.get("named_group_id").and_then(Value::as_u64) else {
        return Err(LocalToolError::InvalidArguments);
    };
    if group_id > u64::from(u16::MAX) {
        return Err(LocalToolError::InvalidArguments);
    }
    let oid = match arguments.get("certificate_signature_oid") {
        None | Some(Value::Null) => None,
        Some(Value::String(value))
            if (3..=64).contains(&value.len())
                && value
                    .split('.')
                    .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
                && value.matches('.').count() >= 1 =>
        {
            Some(value.as_str())
        }
        Some(_) => return Err(LocalToolError::InvalidArguments),
    };
    let group = classify_group(group_id as u16);
    let signature = oid.map_or(AlgorithmUse::Unknown, classify_certificate_algorithm);
    Ok(json!({
        "named_group_id": group_id,
        "key_exchange": {
            "classification": classification_name(group),
            "meaning": classification_meaning(group)
        },
        "certificate_signature": {
            "provided": oid.is_some(),
            "classification": classification_name(signature),
            "meaning": classification_meaning(signature)
        },
        "evidence_status": "caller-supplied observation; not independently observed or verified",
        "limitations": [
            "Only the supplied identifiers were classified.",
            "No hostname was resolved and no network connection was opened.",
            "One algorithm observation is not a system or vendor security verdict."
        ],
        "not_a_compliance_verdict": true
    }))
}

fn evidence_checklist(arguments: &Map<String, Value>) -> Result<Value, LocalToolError> {
    if !exact_keys(arguments, &["evidence_kinds"]) {
        return Err(LocalToolError::InvalidArguments);
    }
    let Some(values) = arguments.get("evidence_kinds").and_then(Value::as_array) else {
        return Err(LocalToolError::InvalidArguments);
    };
    if values.len() > EVIDENCE_LABELS.len() {
        return Err(LocalToolError::InvalidArguments);
    }
    let mut selected = HashSet::new();
    for value in values {
        let Some(label) = value.as_str() else {
            return Err(LocalToolError::InvalidArguments);
        };
        if !EVIDENCE_LABELS.contains(&label) || !selected.insert(label) {
            return Err(LocalToolError::InvalidArguments);
        }
    }
    let claimed: Vec<&str> = EVIDENCE_LABELS
        .iter()
        .copied()
        .filter(|label| selected.contains(label))
        .collect();
    let missing: Vec<&str> = EVIDENCE_LABELS
        .iter()
        .copied()
        .filter(|label| !selected.contains(label))
        .collect();
    let checklist: Vec<Value> = EVIDENCE_LABELS
        .iter()
        .map(|label| {
            json!({
                "kind": label,
                "claimed": selected.contains(label),
                "verification": "not independently verified"
            })
        })
        .collect();
    Ok(json!({
        "claimed": claimed,
        "missing": missing,
        "checklist": checklist,
        "evidence_status": "caller-selected labels; no underlying evidence was read",
        "limitations": [
            "The labels are not proof that an artifact exists or is accurate.",
            "No file, repository, cloud account, connection, or tenant store was read.",
            "A qualified person must review the underlying evidence."
        ],
        "not_a_compliance_verdict": true
    }))
}

pub fn call_tool(
    name: &str,
    arguments: &Map<String, Value>,
) -> Option<Result<Value, LocalToolError>> {
    match name {
        METHODOLOGY_TOOL => Some(public_methodology(arguments)),
        CLASSIFY_TOOL => Some(classify_tls_observation(arguments)),
        CHECKLIST_TOOL => Some(evidence_checklist(arguments)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checklist_matches_the_public_server_result() {
        let result = call_tool(
            CHECKLIST_TOOL,
            &Map::from_iter([(
                "evidence_kinds".to_owned(),
                json!(["tls-observation", "vendor-statement"]),
            )]),
        )
        .expect("known")
        .expect("valid");
        assert_eq!(
            result["claimed"],
            json!(["tls-observation", "vendor-statement"])
        );
        assert_eq!(result["missing"][0], json!("certificate-metadata"));
        assert_eq!(result["checklist"][0]["kind"], json!("tls-observation"));
        assert_eq!(result["checklist"][0]["claimed"], json!(true));
        assert_eq!(result["checklist"][1]["claimed"], json!(false));
    }
}
