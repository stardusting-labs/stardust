#![forbid(unsafe_code)]

mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::json;
use stardust_open::auth::{
    AuthError, AuthGate, AuthMode, DEFAULT_DEVICE_URL, DEFAULT_TOKEN_URL,
    DEVICE_AUTHORIZATION_PATH, DEVICE_TOKEN_PATH, DeviceFlow, DeviceFlowConfig, MemoryTokenStore,
    TokenSet, TokenStore, load_token_set, store_token_set,
};
use stardust_open::mcp::{RemoteClient, RemoteConfig};
use support::{json_response, serve};

#[test]
fn auth_switch_defaults_off_and_signed_out_message_is_one_line() {
    assert_eq!(AuthMode::from_value(None), AuthMode::Disabled);
    assert_eq!(AuthMode::from_value(Some("0")), AuthMode::Disabled);
    assert_eq!(AuthMode::from_value(Some("1")), AuthMode::Required);

    let store = Arc::new(MemoryTokenStore::default());
    let disabled = AuthGate::new(
        AuthMode::Disabled,
        Some("env-token".to_owned()),
        store.clone(),
    );
    assert_eq!(disabled.credential().unwrap().expose(), "env-token");

    let signed_out = AuthGate::new(AuthMode::Required, None, store).credential();
    assert!(matches!(signed_out, Err(AuthError::SignedOut)));
    let message = signed_out.unwrap_err().to_string();
    assert!(message.contains("helloorbit login"));
    assert!(message.contains("https://helloorbit.app"));
    assert_eq!(message.lines().count(), 1);
}

#[test]
fn default_device_endpoints_are_the_documented_account_routes() {
    assert_eq!(DEVICE_AUTHORIZATION_PATH, "/api/pqc/v1/account/device/code");
    assert_eq!(DEVICE_TOKEN_PATH, "/api/pqc/v1/account/device/token");
    assert_eq!(
        DEFAULT_DEVICE_URL,
        "https://helloorbit.app/api/pqc/v1/account/device/code"
    );
    assert_eq!(
        DEFAULT_TOKEN_URL,
        "https://helloorbit.app/api/pqc/v1/account/device/token"
    );
    assert!(!DEFAULT_DEVICE_URL.contains("/oauth/"));
    assert!(!DEFAULT_TOKEN_URL.contains("/oauth/"));
}

#[test]
fn token_set_round_trips_without_debug_leak() {
    let store = MemoryTokenStore::default();
    let tokens = TokenSet {
        access_token: "secret-access".to_owned(),
        refresh_token: Some("secret-refresh".to_owned()),
        expires_in: Some(3600),
        token_type: Some("Bearer".to_owned()),
        origin: "https://helloorbit.app".to_owned(),
    };
    store_token_set(&store, &tokens).unwrap();
    let raw = store.load().unwrap().expect("stored value");
    assert!(!raw.contains("secret-refresh"));
    let loaded = load_token_set(&store).unwrap().expect("stored token");
    assert_eq!(loaded.access_token, "secret-access");
    assert_eq!(loaded.origin, "https://helloorbit.app");
    assert!(loaded.refresh_token.is_none());
    assert!(!format!("{tokens:?}").contains("secret-access"));
}

#[tokio::test]
async fn device_flow_polls_until_a_mock_server_returns_a_token() {
    let polls = Arc::new(AtomicUsize::new(0));
    let server_polls = polls.clone();
    let server = serve(move |request| match request.path.as_str() {
        "/device" => json_response(json!({
            "device_code": "device-secret",
            "user_code": "ABCD-EFGH",
            "verification_uri": "https://helloorbit.app/activate",
            "verification_uri_complete": "https://helloorbit.app/activate?code=ABCD-EFGH",
            "expires_in": 60,
            "interval": 0
        })),
        "/token" => {
            let attempt = server_polls.fetch_add(1, Ordering::SeqCst);
            let body = if attempt == 0 {
                json!({"error": "authorization_pending"})
            } else {
                json!({
                    "access_token": "access-token",
                    "refresh_token": "refresh-token",
                    "token_type": "Bearer",
                    "expires_in": 3600
                })
            };
            let status = if attempt == 0 { 400 } else { 200 };
            (status, "application/json".to_owned(), body.to_string())
        }
        _ => (404, "text/plain".to_owned(), "not found".to_owned()),
    })
    .await;

    let flow = DeviceFlow::new(DeviceFlowConfig::new(
        format!("{}/device", server.url),
        format!("{}/token", server.url),
    ))
    .unwrap();
    let authorization = flow.request_authorization().await.unwrap();
    assert_eq!(authorization.user_code, "ABCD-EFGH");
    assert!(!format!("{authorization:?}").contains("device-secret"));

    let token = flow.wait_for_token(&authorization).await.unwrap();
    assert_eq!(token.access_token, "access-token");
    assert_eq!(token.origin, server.url);
    assert!(token.refresh_token.is_none());
    assert_eq!(polls.load(Ordering::SeqCst), 2);

    let requests = server.requests.lock().unwrap();
    assert!(requests.iter().any(|request| {
        request
            .headers
            .get("content-type")
            .is_some_and(|value| value.starts_with("application/json"))
    }));
    let authorization = requests
        .iter()
        .find(|request| request.path == "/device")
        .expect("device authorization request");
    assert_eq!(authorization.json(), json!({}));
    let token = requests
        .iter()
        .find(|request| request.path == "/token")
        .expect("token request");
    assert_eq!(
        token.json(),
        json!({
            "grant_type": "urn:ietf:params:oauth:grant-type:device_code",
            "device_code": "device-secret"
        })
    );
    assert!(token.json().get("client_id").is_none());
}

#[test]
fn keychain_credential_is_bound_to_its_issuing_origin() {
    let store = Arc::new(MemoryTokenStore::default());
    let tokens = TokenSet {
        access_token: "secret-access".to_owned(),
        refresh_token: Some("secret-refresh".to_owned()),
        expires_in: Some(3600),
        token_type: Some("Bearer".to_owned()),
        origin: "https://helloorbit.app".to_owned(),
    };
    store_token_set(store.as_ref(), &tokens).unwrap();
    let gate = AuthGate::new(AuthMode::Required, None, store);

    let credential = gate
        .credential_for_origin("https://helloorbit.app")
        .unwrap();
    assert_eq!(credential.expose(), "secret-access");
    let error = gate
        .credential_for_origin("https://attacker.example")
        .unwrap_err();
    assert!(matches!(error, AuthError::OriginMismatch));
}

#[test]
fn explicit_environment_token_remains_caller_directed() {
    let store = Arc::new(MemoryTokenStore::default());
    let gate = AuthGate::new(
        AuthMode::Required,
        Some("environment-token".to_owned()),
        store,
    );
    let credential = gate
        .credential_for_origin("https://deployment.example")
        .unwrap();
    assert_eq!(credential.expose(), "environment-token");
}

#[tokio::test]
async fn stored_access_token_is_the_only_bearer_sent_to_the_server() {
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
            _ => (202, "application/json".to_owned(), String::new()),
        }
    })
    .await;
    let store = Arc::new(MemoryTokenStore::default());
    let tokens = TokenSet {
        access_token: "ACCESS".to_owned(),
        refresh_token: Some("REFRESH".to_owned()),
        expires_in: Some(3600),
        token_type: Some("Bearer".to_owned()),
        origin: server.url.clone(),
    };
    store_token_set(store.as_ref(), &tokens).unwrap();
    let gate = AuthGate::new(AuthMode::Required, None, store);
    let credential = gate.credential_for_origin(&server.url).unwrap();
    assert_eq!(credential.expose(), "ACCESS");

    let config = RemoteConfig::new(format!("{}/mcp", server.url), credential.expose()).unwrap();
    let _remote = RemoteClient::connect(&config).await.unwrap();
    let requests = server.requests.lock().unwrap();
    assert!(!requests.is_empty());
    assert!(requests.iter().all(|request| {
        request.headers.get("authorization").map(String::as_str) == Some("Bearer ACCESS")
    }));
    assert!(requests.iter().all(|request| {
        !request
            .headers
            .get("authorization")
            .is_some_and(|value| value.contains("REFRESH") || value.contains('{'))
    }));
}
