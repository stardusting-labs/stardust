use std::sync::Arc;

use rmcp::model::{CallToolResult, ListToolsResult};
use serde_json::{Map, Value};
use thiserror::Error;

use crate::auth::{
    AuthError, AuthGate, AuthMode, DeviceFlow, DeviceFlowConfig, KeyringTokenStore, TokenStore,
    store_token_set,
};
use crate::mcp::{
    ClientError, RemoteClient, RemoteConfig, endpoint_from_env, filter_tools, origin_for_url,
};
use crate::payload::ENDPOINT_TOOL;
use crate::registration::RegistrationError;

pub const KEYRING_SERVICE: &str = "app.helloorbit.mcp";
pub const KEYRING_ACCOUNT: &str = "default";
const ACTION_REMOTE_UNAVAILABLE: &str =
    "remote GitHub Action mode is not available yet; use a local tool or the CLI";

#[derive(Debug, Error)]
pub enum RuntimeError {
    #[error("{0}")]
    Auth(#[from] AuthError),
    #[error("{0}")]
    Client(#[from] ClientError),
    #[error("{0}")]
    Registration(#[from] RegistrationError),
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

pub type RuntimeResult<T> = Result<T, RuntimeError>;

#[must_use]
pub fn keyring_store() -> Arc<dyn TokenStore> {
    Arc::new(KeyringTokenStore::new(KEYRING_SERVICE, KEYRING_ACCOUNT))
}

pub fn remote_config(url_override: Option<String>) -> RuntimeResult<RemoteConfig> {
    let url = endpoint_from_env(url_override).ok_or(ClientError::Configuration(
        "set HELLOORBIT_MCP_URL or pass --url",
    ))?;
    let origin = origin_for_url(&url)?;
    let mode = AuthMode::from_env();
    let token = AuthGate::new(mode, crate::auth::environment_token(), keyring_store())
        .credential_for_origin(&origin)
        .map(|credential| credential.expose().to_owned())?;
    Ok(RemoteConfig::new(url, token)?)
}

pub async fn list_tools(url: Option<String>) -> RuntimeResult<ListToolsResult> {
    let Some(url) = endpoint_from_env(url) else {
        return Ok(ListToolsResult::with_all_items(crate::local::tools()));
    };
    list_tools_with_config(remote_config(Some(url))?).await
}

pub async fn action_list_tools() -> RuntimeResult<ListToolsResult> {
    if endpoint_from_env(None).is_some() {
        return Err(ClientError::Configuration(ACTION_REMOTE_UNAVAILABLE).into());
    }
    Ok(ListToolsResult::with_all_items(crate::local::tools()))
}

async fn list_tools_with_config(config: RemoteConfig) -> RuntimeResult<ListToolsResult> {
    let remote = RemoteClient::connect(&config).await?;
    let remote_tools = filter_tools(remote.list_tools(None).await?);
    let mut tools = crate::local::tools();
    for tool in remote_tools.tools {
        if tool.name == ENDPOINT_TOOL && !tools.iter().any(|known| known.name == tool.name) {
            tools.push(tool);
        }
    }
    Ok(ListToolsResult::with_all_items(tools))
}

pub async fn action_call_tool(
    name: &str,
    arguments: Option<Map<String, Value>>,
) -> RuntimeResult<CallToolResult> {
    if let Some(result) = local_tool_call(name, arguments.clone())? {
        return Ok(result);
    }
    Err(ClientError::Configuration(ACTION_REMOTE_UNAVAILABLE).into())
}

pub async fn call_tool(
    url: Option<String>,
    name: &str,
    arguments: Option<Map<String, Value>>,
) -> RuntimeResult<CallToolResult> {
    if let Some(result) = local_tool_call(name, arguments.clone())? {
        return Ok(result);
    }
    let config = remote_config(url)?;
    let remote = RemoteClient::connect(&config).await?;
    Ok(remote.call_tool(name, arguments).await?)
}

pub fn local_tool_call(
    name: &str,
    arguments: Option<Map<String, Value>>,
) -> RuntimeResult<Option<CallToolResult>> {
    if !crate::local::is_local_tool(name) {
        return Ok(None);
    }
    let arguments = arguments.unwrap_or_default();
    let value = crate::local::call_tool(name, &arguments)
        .ok_or(ClientError::InvalidToolCall(
            "tool is not in the reviewed HelloOrbit manifest",
        ))?
        .map_err(|_| ClientError::InvalidToolCall("tool arguments are invalid"))?;
    let mut result = CallToolResult::structured(value);
    result.meta = Some(crate::local::result_meta());
    Ok(Some(result))
}

pub async fn login() -> RuntimeResult<()> {
    let config = DeviceFlowConfig::from_env();
    let flow = DeviceFlow::new(config)?;
    let authorization = flow.request_authorization().await?;
    println!(
        "Open {} and enter code {}",
        authorization.verification_uri, authorization.user_code
    );
    if let Some(complete) = authorization.verification_uri_complete.as_deref() {
        println!("Verification link: {complete}");
    }
    if let Some(url) = authorization.browser_url()
        && open::that_detached(url).is_err()
    {
        println!("Could not open a browser. Use the verification link above.");
    }
    let token = flow.wait_for_token(&authorization).await?;
    store_token_set(keyring_store().as_ref(), &token)?;
    println!("Signed in to HelloOrbit.");
    Ok(())
}

pub fn logout() -> RuntimeResult<()> {
    keyring_store().clear()?;
    println!("Signed out of HelloOrbit.");
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_tool_call_does_not_require_remote_configuration() {
        let result = local_tool_call("stardust_public_methodology", None)
            .unwrap()
            .unwrap();
        let value = serde_json::to_value(result).unwrap();
        assert_eq!(
            value["structuredContent"]["evidence_status"],
            "public methodology; no account or tenant data examined"
        );
        assert_eq!(value["_meta"]["helloorbit/execution"], "customer_machine");
        assert_eq!(value["_meta"]["helloorbit/quota"]["configured"], false);
    }

    #[tokio::test]
    async fn local_call_runs_without_auth_or_network() {
        let result = call_tool(
            None,
            "stardust_classify_tls_observation",
            Some(Map::from_iter([(
                "named_group_id".to_owned(),
                Value::from(4588),
            )])),
        )
        .await
        .unwrap();
        let value = serde_json::to_value(result).unwrap();
        assert_eq!(
            value["structuredContent"]["key_exchange"]["classification"],
            "pq-hybrid"
        );
    }
}
