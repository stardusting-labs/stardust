use serde_json::{Map, Value};
use url::Url;

const PUBLIC_RESULT_PREFIX: &str = "/api/pqc/v1/stardust/free/results/";
const BLOCKED_KEYS: [&str; 8] = [
    "path",
    "file",
    "file_path",
    "filepath",
    "filename",
    "findings",
    "local_fix",
    "source_path",
];
const PUBLIC_PATH_KEYS: [&str; 2] = ["result_path", "badge_path"];
const SOURCE_EXTENSIONS: &[&str] = &[
    "c", "cc", "cer", "cpp", "crt", "cs", "css", "der", "go", "h", "hpp", "html", "java", "js",
    "json", "jks", "key", "keystore", "md", "p12", "pem", "pfx", "php", "py", "rb", "rs", "sh",
    "sql",
];

#[must_use]
pub fn public_projection(value: &Value) -> Value {
    let inner = value
        .get("structuredContent")
        .or_else(|| value.get("structured_content"))
        .unwrap_or(value);
    sanitize(inner)
}

fn sanitize(value: &Value) -> Value {
    match value {
        Value::Object(object) => {
            let mut projected = Map::new();
            for (name, value) in object {
                if is_blocked_key(name) {
                    continue;
                }
                if PUBLIC_PATH_KEYS.contains(&name.as_str()) {
                    if let Some(path) = value.as_str().and_then(public_api_path) {
                        projected.insert(name.clone(), Value::String(path));
                    } else {
                        projected.insert(name.clone(), Value::String("[redacted]".to_owned()));
                    }
                    continue;
                }
                if name == "pattern" && value.as_str().is_some_and(looks_like_regex) {
                    projected.insert(name.clone(), value.clone());
                    continue;
                }
                projected.insert(projected_key(name), sanitize(value));
            }
            Value::Object(projected)
        }
        Value::Array(values) => Value::Array(values.iter().map(sanitize).collect::<Vec<_>>()),
        Value::String(value) => Value::String(redact_local_paths(value)),
        _ => value.clone(),
    }
}

fn is_blocked_key(key: &str) -> bool {
    let normalized = key.to_ascii_lowercase().replace('-', "_");
    BLOCKED_KEYS.contains(&normalized.as_str())
}

fn projected_key(name: &str) -> String {
    let redacted = redact_local_paths(name);
    if redacted != name {
        return redacted;
    }
    if name.contains('/') && !name.starts_with("helloorbit/") && !name.contains("://") {
        return "[local path]".to_owned();
    }
    name.to_owned()
}

fn redact_local_paths(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    for part in value.split_inclusive(char::is_whitespace) {
        let token = part.trim_end_matches(char::is_whitespace);
        let trailing = &part[token.len()..];
        if looks_like_local_path(token) {
            output.push_str("[local path]");
        } else {
            output.push_str(token);
        }
        output.push_str(trailing);
    }
    if output.is_empty() && !value.is_empty() {
        return "[local path]".to_owned();
    }
    output
}

fn looks_like_regex(token: &str) -> bool {
    if token.contains('\\') {
        return token.starts_with('^')
            || token.ends_with('$')
            || [
                "\\.", "\\d", "\\D", "\\s", "\\S", "\\w", "\\W", "\\b", "\\B", "\\A", "\\z",
                "\\p{", "\\P{", "\\x", "\\u",
            ]
            .iter()
            .any(|escape| token.contains(escape));
    }
    token.chars().any(|character| {
        matches!(
            character,
            '^' | '$' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|'
        )
    })
}

fn looks_like_local_path(token: &str) -> bool {
    let trimmed = token.trim_matches(|character: char| {
        matches!(
            character,
            '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';'
        )
    });
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("file://")
        || lower.starts_with("~/")
        || lower.starts_with("~\\")
        || lower.starts_with("\\\\")
    {
        return true;
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
    {
        return true;
    }
    if trimmed.starts_with("./")
        || trimmed.starts_with("../")
        || trimmed.starts_with(".\\")
        || trimmed.starts_with("..\\")
    {
        return true;
    }
    if trimmed.contains('\\') {
        return true;
    }
    if trimmed.starts_with('/') {
        return !trimmed.starts_with(PUBLIC_RESULT_PREFIX);
    }
    let without_punctuation = trimmed.trim_end_matches(['.', ':', ',', ';']);
    let extension = without_punctuation
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase());
    if extension.is_some_and(|extension| SOURCE_EXTENSIONS.contains(&extension.as_str())) {
        return true;
    }
    trimmed.contains('/')
        && !trimmed.contains("://")
        && trimmed
            .split('/')
            .any(|segment| segment == ".." || segment.starts_with('.'))
}

#[must_use]
pub fn badge_markdown(value: &Value, base_url: &str) -> Option<String> {
    let projection = public_projection(value);
    let grade = projection
        .get("grade")
        .and_then(Value::as_str)
        .filter(|grade| valid_grade(grade))?;
    let badge_path = projection
        .get("badge_path")
        .and_then(Value::as_str)
        .and_then(public_api_path)
        .filter(|path| path.ends_with("/badge.svg"))?;
    let result_path = projection
        .get("result_path")
        .and_then(Value::as_str)
        .and_then(public_api_path)?;
    let base = safe_base_url(base_url)?;
    let badge = base.join(&badge_path).ok()?;
    let result = base.join(&result_path).ok()?;
    if badge.origin() != base.origin() || result.origin() != base.origin() {
        return None;
    }
    Some(format!(
        "[![HelloOrbit PQC grade {grade}]({})]({})",
        badge.as_str(),
        result.as_str()
    ))
}

fn public_api_path(value: &str) -> Option<String> {
    if !value.starts_with(PUBLIC_RESULT_PREFIX)
        || value.len() > 512
        || value
            .chars()
            .any(|character| character.is_control() || matches!(character, '\\' | '"' | '<' | '>'))
        || value
            .split('/')
            .any(|segment| segment == "." || segment == ".." || segment == "~")
    {
        return None;
    }
    Some(value.to_owned())
}

fn valid_grade(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 4
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-'))
}

fn safe_base_url(value: &str) -> Option<Url> {
    let url = Url::parse(value).ok()?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.path().is_empty() && url.path() != "/"
    {
        return None;
    }
    match url.scheme() {
        "https" => Some(url),
        "http" if url.host_str().is_some_and(|host| host == "localhost") => Some(url),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sanitizes_windows_and_relative_paths_recursively() {
        let value = json!({
            "message": r"Edit C:\Users\alice\private\main.rs and src/lib.rs",
            "other": r"..\secret\file.txt",
        });
        let encoded = public_projection(&value).to_string();
        assert!(!encoded.contains("alice"));
        assert!(!encoded.contains("main.rs"));
        assert!(!encoded.contains("src/lib.rs"));
        assert!(!encoded.contains("secret"));
    }

    #[test]
    fn sanitizes_windows_relative_paths_with_regex_like_segments() {
        let value = json!({
            "message": r"Edit secret\data\weekly\file and [draft]\private\notes",
        });
        let encoded = public_projection(&value).to_string();
        assert!(!encoded.contains("secret"));
        assert!(!encoded.contains("data"));
        assert!(!encoded.contains("weekly"));
        assert!(!encoded.contains("draft"));
        assert!(!encoded.contains("private"));
    }

    #[test]
    fn public_projection_preserves_json_schema_patterns() {
        let anchored = r"^[0-9]+(\.[0-9]+)+$";
        let unanchored = r"[a-z]+\.[a-z]+";
        let value = json!({"patterns": [{"pattern": anchored}, {"pattern": unanchored}]});
        let projected = public_projection(&value);
        assert_eq!(projected["patterns"][0]["pattern"], anchored);
        assert_eq!(projected["patterns"][1]["pattern"], unanchored);
    }

    #[test]
    fn pattern_values_that_are_paths_are_still_redacted() {
        let value = json!({"pattern": r"C:\Users\alice\private.txt"});
        let encoded = public_projection(&value).to_string();
        assert!(!encoded.contains("alice"));
    }

    #[test]
    fn badge_does_not_leak_paths() {
        let value = json!({
            "grade": "A",
            "result_path": "/api/pqc/v1/stardust/free/results/abc",
            "badge_path": "/api/pqc/v1/stardust/free/results/abc/badge.svg",
        });
        let badge = badge_markdown(&value, "https://helloorbit.app").unwrap();
        assert!(badge.contains("![HelloOrbit PQC grade A]"));
    }
}
