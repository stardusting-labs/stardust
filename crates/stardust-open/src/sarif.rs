use serde_json::{Value, json};
use thiserror::Error;

const SARIF_SCHEMA: &str = "https://json.schemastore.org/sarif-2.1.0.json";
const ENDPOINT_RULE_ID: &str = "helloorbit-public-endpoint-grade";

#[derive(Debug, Error)]
pub enum SarifError {
    #[error("SARIF input is not a JSON object")]
    InvalidInput,
}

/// Convert a public endpoint observation into a SARIF note for human review.
///
/// Local inventory findings and source locations are deliberately not part of
/// this public format. Both public entry points apply the public projection so
/// a caller cannot accidentally copy private fields into SARIF output.
pub fn to_sarif(tool_name: &str, result: &Value) -> Result<Value, SarifError> {
    let projected = crate::public_output::public_projection(result);
    let inner = projected
        .get("structuredContent")
        .or_else(|| projected.get("structured_content"))
        .unwrap_or(&projected);
    let object = inner.as_object().ok_or(SarifError::InvalidInput)?;
    let grade = object
        .get("grade")
        .and_then(Value::as_str)
        .filter(|grade| valid_grade(grade));
    let (rules, results) = match grade {
        Some(grade) => (
            vec![json!({
                "id": ENDPOINT_RULE_ID,
                "name": "PublicEndpointEvidence",
                "shortDescription": {
                    "text": "Public endpoint evidence; human review required"
                }
            })],
            vec![json!({
                "ruleId": ENDPOINT_RULE_ID,
                "level": "note",
                "message": {
                    "text": format!(
                        "HelloOrbit public endpoint observation: grade {grade}. Evidence only, not a compliance verdict."
                    )
                },
                "locations": []
            })],
        ),
        None => (Vec::new(), Vec::new()),
    };
    Ok(json!({
        "version": "2.1.0",
        "$schema": SARIF_SCHEMA,
        "runs": [{
            "tool": {
                "driver": {
                    "name": tool_name,
                    "version": env!("CARGO_PKG_VERSION"),
                    "informationUri": "https://helloorbit.app",
                    "rules": rules
                }
            },
            "results": results
        }]
    }))
}

/// SARIF for public surfaces. Private finding locations do not survive the
/// public projection, so they are never written to a workflow log.
pub fn to_public_sarif(tool_name: &str, result: &Value) -> Result<Value, SarifError> {
    to_sarif(tool_name, result)
}

fn valid_grade(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 4
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-'))
}
