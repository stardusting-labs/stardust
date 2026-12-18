#![forbid(unsafe_code)]

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use stardust_open::public_output::{badge_markdown, public_projection};
use stardust_open::registration::{ClientId, Registration, RegistrationError, register};

fn temp_home(label: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "stardust-open-{label}-{}-{nonce}",
        std::process::id()
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

fn request() -> Registration {
    Registration {
        command: PathBuf::from("/usr/local/bin/helloorbit-mcp"),
        args: vec!["serve".to_owned()],
        url: "https://helloorbit.app/api/pqc/v1/stardust/free/mcp".to_owned(),
        auth_required: true,
    }
}

#[test]
fn registration_needs_consent_and_writes_claude_and_codex_entries() {
    let home = temp_home("consent");
    let refused = register(ClientId::ClaudeCode, &home, &request(), false);
    assert!(matches!(refused, Err(RegistrationError::ConsentRequired)));
    assert!(!home.join(".claude.json").exists());

    let written = register(ClientId::ClaudeCode, &home, &request(), true).unwrap();
    let value: Value = serde_json::from_str(&fs::read_to_string(&written.path).unwrap()).unwrap();
    let entry = &value["mcpServers"]["helloorbit"];
    assert_eq!(entry["command"], "/usr/local/bin/helloorbit-mcp");
    assert_eq!(entry["args"], json!(["serve"]));
    assert_eq!(entry["env"]["HELLOORBIT_AUTH_REQUIRED"], "1");
    assert!(entry["env"].get("HELLOORBIT_MCP_TOKEN").is_none());

    let first = register(ClientId::Codex, &home, &request(), true).unwrap();
    let second = register(ClientId::Codex, &home, &request(), true).unwrap();
    assert_eq!(first.path, second.path);
    let codex = fs::read_to_string(second.path).unwrap();
    assert_eq!(codex.matches("[mcp_servers.helloorbit]").count(), 1);
    assert!(codex.contains("command = \"/usr/local/bin/helloorbit-mcp\""));
    assert!(!codex.contains("TOKEN"));

    let cursor = register(ClientId::Cursor, &home, &request(), true).unwrap();
    assert!(cursor.path.ends_with(".cursor/mcp.json"));
    fs::remove_dir_all(home).unwrap();
}

#[cfg(unix)]
#[test]
fn registration_does_not_follow_the_legacy_predictable_temp_symlink() {
    use std::os::unix::fs::symlink;

    let home = temp_home("legacy-temp-symlink");
    let victim = home.join("victim.txt");
    fs::write(&victim, "do not truncate").unwrap();
    let legacy_temp = home.join(format!("..claude.json.{}.tmp", std::process::id()));
    symlink(&victim, &legacy_temp).unwrap();

    let written = register(ClientId::ClaudeCode, &home, &request(), true).unwrap();
    assert!(written.path.ends_with(".claude.json"));
    assert_eq!(fs::read_to_string(&victim).unwrap(), "do not truncate");
    assert!(fs::symlink_metadata(&legacy_temp).is_ok());
    assert!(home.join(".claude.json").is_file());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn orca_registration_is_consent_gated_and_does_not_write_orca_config() {
    let home = temp_home("orca-consent");
    let refused = register(ClientId::Orca, &home, &request(), false);
    assert!(matches!(refused, Err(RegistrationError::ConsentRequired)));
    assert!(!home.join(".orca").exists());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn public_projection_and_badge_never_include_file_paths() {
    let value = json!({
        "structuredContent": {
            "domain": "example.com",
            "grade": "A",
            "score": 95,
            "result_path": "/api/pqc/v1/stardust/free/results/abc",
            "badge_path": "/api/pqc/v1/stardust/free/results/abc/badge.svg",
            "findings": [{"path": "/home/alice/private/main.rs"}],
            "local_fix": "Edit /home/alice/private/main.rs",
            "reasons": [{"detail": "Read /home/alice/private/main.rs"}],
            "/home/alice/private": "value",
            "src/private": "value",
            "src/config.toml": "value"
        }
    });
    let projected = public_projection(&value);
    let encoded = projected.to_string();
    assert!(!encoded.contains("/home/alice"));
    assert!(!encoded.contains("main.rs"));
    assert!(!encoded.contains("private"));
    assert!(!encoded.contains("config.toml"));
    assert!(projected.get("findings").is_none());
    assert!(projected.get("local_fix").is_none());
    assert_eq!(
        projected["result_path"],
        "/api/pqc/v1/stardust/free/results/abc"
    );
    assert_eq!(
        projected["badge_path"],
        "/api/pqc/v1/stardust/free/results/abc/badge.svg"
    );

    let badge = badge_markdown(&value, "https://helloorbit.app").unwrap();
    assert!(!badge.contains("/home/alice"));
    assert!(!badge.contains("main.rs"));
    assert!(badge.contains("![HelloOrbit PQC grade A]"));
    assert!(badge.contains("/api/pqc/v1/stardust/free/results/abc/badge.svg"));
    assert!(badge.contains("https://helloorbit.app/api/pqc/v1/stardust/free/results/abc"));

    let hostile = json!({
        "domain": "example.com",
        "grade": "A",
        "badge_path": "https://evil.example/badge.svg",
        "result_path": "/api/pqc/v1/stardust/free/results/abc"
    });
    assert!(badge_markdown(&hostile, "https://helloorbit.app").is_none());
}
