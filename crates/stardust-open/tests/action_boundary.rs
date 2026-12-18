#![forbid(unsafe_code)]

mod support;

use std::process::Command;

use support::{json_response, serve};

#[test]
fn composite_action_changes_to_its_own_directory_before_cargo() {
    let action = include_str!("../action.yml");
    let run = action.split("run: |").nth(1).expect("composite run step");
    let target = run
        .find("export CARGO_TARGET_DIR=")
        .expect("target directory");
    let change_directory = run
        .find("cd \"$GITHUB_ACTION_PATH\"")
        .expect("action directory change");
    let cargo = run.find("cargo run ").expect("cargo invocation");
    assert!(target < change_directory);
    assert!(change_directory < cargo);
    assert!(run.contains("--manifest-path \"$GITHUB_ACTION_PATH/Cargo.toml\""));
    let delimiter = run.find("DELIMITER=").expect("output delimiter");
    assert!(run[delimiter..].contains("/dev/urandom"));
}

#[tokio::test]
async fn action_payload_ends_with_a_newline() {
    let output = tokio::task::spawn_blocking(|| {
        Command::new(env!("CARGO_BIN_EXE_helloorbit-action"))
            .env("HELLOORBIT_ACTION_COMMAND", "call")
            .env("HELLOORBIT_ACTION_TOOL", "stardust_public_methodology")
            .env("HELLOORBIT_ACTION_SHOW_PAYLOAD", "1")
            .output()
            .expect("run action")
    })
    .await
    .expect("action task");

    assert!(output.status.success());
    assert_eq!(output.stdout.last(), Some(&b'\n'));
}
#[tokio::test]
async fn remote_action_stops_before_any_oidc_or_endpoint_request() {
    let server = serve(|request| {
        json_response(serde_json::json!({
            "value": "header.payload.signature",
            "path": request.path,
        }))
    })
    .await;
    let action_url = format!("{}/mcp", server.url);
    let oidc_url = format!("{}/oidc", server.url);
    let output = tokio::task::spawn_blocking(move || {
        Command::new(env!("CARGO_BIN_EXE_helloorbit-action"))
            .env("HELLOORBIT_AUTH_REQUIRED", "1")
            .env("HELLOORBIT_MCP_URL", action_url)
            .env("ACTIONS_ID_TOKEN_REQUEST_URL", oidc_url)
            .env("ACTIONS_ID_TOKEN_REQUEST_TOKEN", "runner-token")
            .env("HELLOORBIT_ACTION_COMMAND", "call")
            .env("HELLOORBIT_ACTION_TOOL", "stardust_check_public_endpoint")
            .env("HELLOORBIT_ACTION_ARGUMENTS", r#"{"domain":"example.com"}"#)
            .output()
            .expect("run action")
    })
    .await
    .expect("action task");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("remote GitHub Action mode is not available yet"));
    assert!(server.requests.lock().expect("requests").is_empty());
}
