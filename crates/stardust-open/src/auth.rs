use std::env;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::Url;

pub const AUTH_REQUIRED_ENV: &str = "HELLOORBIT_AUTH_REQUIRED";
pub const TOKEN_ENV: &str = "HELLOORBIT_MCP_TOKEN";
pub const SIGNED_OUT_MESSAGE: &str = "Run `helloorbit login` to sign in: https://helloorbit.app";
const MAX_TOKEN_BYTES: usize = 16 * 1024;
const MAX_AUTH_RESPONSE_BYTES: usize = 64 * 1024;
/// Documented public device authorization route on the approved HelloOrbit host.
pub const DEVICE_AUTHORIZATION_PATH: &str = "/api/pqc/v1/account/device/code";
/// Documented public device token route on the approved HelloOrbit host.
pub const DEVICE_TOKEN_PATH: &str = "/api/pqc/v1/account/device/token";
pub const DEFAULT_DEVICE_URL: &str = "https://helloorbit.app/api/pqc/v1/account/device/code";
pub const DEFAULT_TOKEN_URL: &str = "https://helloorbit.app/api/pqc/v1/account/device/token";
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
const MIN_POLL_INTERVAL_SECONDS: u64 = 5;
const MAX_POLL_INTERVAL_SECONDS: u64 = 300;
const SLOW_DOWN_INCREMENT_SECONDS: u64 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMode {
    Disabled,
    Required,
}

impl AuthMode {
    #[must_use]
    pub fn from_env() -> Self {
        Self::from_value(env::var(AUTH_REQUIRED_ENV).ok().as_deref())
    }

    #[must_use]
    pub fn from_value(value: Option<&str>) -> Self {
        match value {
            Some("1" | "true" | "TRUE" | "yes" | "on") => Self::Required,
            _ => Self::Disabled,
        }
    }
}

#[derive(Debug, Error)]
pub enum AuthError {
    #[error("{SIGNED_OUT_MESSAGE}")]
    SignedOut,
    #[error("sign-in storage is unavailable")]
    Storage,
    #[error("stored sign-in credential is invalid")]
    InvalidStoredCredential,
    #[error(
        "stored sign-in credential belongs to a different HelloOrbit host; run `helloorbit login` again"
    )]
    OriginMismatch,
    #[error("invalid bearer credential")]
    InvalidCredential,
    #[error("set HELLOORBIT_MCP_TOKEN while the sign-in switch is off")]
    MissingEnvironmentToken,
    #[error("sign-in provider is unavailable")]
    ProviderUnavailable,
    #[error("sign-in response is invalid")]
    InvalidResponse,
    #[error("sign-in request was denied or expired")]
    Denied,
}

impl AuthError {
    #[must_use]
    pub fn is_signed_out(&self) -> bool {
        matches!(self, Self::SignedOut)
    }
}

#[derive(Clone)]
pub struct Credential {
    token: String,
}

impl Credential {
    pub fn new(token: impl Into<String>) -> Result<Self, AuthError> {
        let token = token.into();
        if token.is_empty()
            || token.len() > MAX_TOKEN_BYTES
            || token.chars().any(char::is_whitespace)
        {
            return Err(AuthError::InvalidCredential);
        }
        Ok(Self { token })
    }

    #[must_use]
    pub fn expose(&self) -> &str {
        &self.token
    }
}

impl fmt::Debug for Credential {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Credential([redacted])")
    }
}

pub trait TokenStore: Send + Sync {
    fn load(&self) -> Result<Option<String>, AuthError>;
    fn save(&self, value: &str) -> Result<(), AuthError>;
    fn clear(&self) -> Result<(), AuthError>;
}

#[derive(Clone, Default)]
pub struct MemoryTokenStore {
    value: Arc<Mutex<Option<String>>>,
}

impl TokenStore for MemoryTokenStore {
    fn load(&self) -> Result<Option<String>, AuthError> {
        self.value
            .lock()
            .map(|value| value.clone())
            .map_err(|_| AuthError::Storage)
    }

    fn save(&self, value: &str) -> Result<(), AuthError> {
        let mut stored = self.value.lock().map_err(|_| AuthError::Storage)?;
        *stored = Some(value.to_owned());
        Ok(())
    }

    fn clear(&self) -> Result<(), AuthError> {
        let mut stored = self.value.lock().map_err(|_| AuthError::Storage)?;
        *stored = None;
        Ok(())
    }
}

pub struct KeyringTokenStore {
    service: String,
    account: String,
}

impl KeyringTokenStore {
    #[must_use]
    pub fn new(service: impl Into<String>, account: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            account: account.into(),
        }
    }

    fn entry(&self) -> Result<keyring::Entry, AuthError> {
        keyring::Entry::new(&self.service, &self.account).map_err(|_| AuthError::Storage)
    }
}

impl TokenStore for KeyringTokenStore {
    fn load(&self) -> Result<Option<String>, AuthError> {
        match self.entry()?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(AuthError::Storage),
        }
    }

    fn save(&self, value: &str) -> Result<(), AuthError> {
        self.entry()?
            .set_password(value)
            .map_err(|_| AuthError::Storage)
    }

    fn clear(&self) -> Result<(), AuthError> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err(AuthError::Storage),
        }
    }
}

#[derive(Clone)]
pub struct AuthGate {
    mode: AuthMode,
    env_token: Option<String>,
    store: Arc<dyn TokenStore>,
}

impl AuthGate {
    #[must_use]
    pub fn new(mode: AuthMode, env_token: Option<String>, store: Arc<dyn TokenStore>) -> Self {
        Self {
            mode,
            env_token,
            store,
        }
    }

    #[must_use]
    pub fn from_env(store: Arc<dyn TokenStore>) -> Self {
        Self::new(AuthMode::from_env(), environment_token(), store)
    }

    pub fn credential(&self) -> Result<Credential, AuthError> {
        self.credential_inner(None)
    }

    pub fn credential_for_origin(&self, origin: &str) -> Result<Credential, AuthError> {
        self.credential_inner(Some(origin))
    }

    fn credential_inner(&self, target_origin: Option<&str>) -> Result<Credential, AuthError> {
        match self.mode {
            AuthMode::Disabled => {
                let token = self
                    .env_token
                    .clone()
                    .ok_or(AuthError::MissingEnvironmentToken)?;
                Credential::new(token)
            }
            AuthMode::Required => {
                if let Some(token) = &self.env_token {
                    return Credential::new(token.clone());
                }
                let token = load_token_set(self.store.as_ref())?.ok_or(AuthError::SignedOut)?;
                if let Some(target_origin) = target_origin {
                    let target_origin = origin_for_url(target_origin)?;
                    if token.origin != target_origin {
                        return Err(AuthError::OriginMismatch);
                    }
                }
                Credential::new(token.access_token)
            }
        }
    }
}

#[must_use]
pub fn environment_token() -> Option<String> {
    env::var(TOKEN_ENV).ok().filter(|value| !value.is_empty())
}

#[derive(Clone, Serialize, Deserialize)]
pub struct TokenSet {
    pub access_token: String,
    #[serde(default, skip_serializing)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_in: Option<u64>,
    #[serde(default)]
    pub token_type: Option<String>,
    #[serde(default)]
    pub origin: String,
}

impl fmt::Debug for TokenSet {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TokenSet")
            .field("access_token", &"[redacted]")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[redacted]"),
            )
            .field("expires_in", &self.expires_in)
            .field("token_type", &self.token_type)
            .field("origin", &self.origin)
            .finish()
    }
}

pub fn store_token_set(store: &dyn TokenStore, token: &TokenSet) -> Result<(), AuthError> {
    if !is_origin(&token.origin) {
        return Err(AuthError::InvalidStoredCredential);
    }
    let mut stored = token.clone();
    stored.refresh_token = None;
    let encoded = serde_json::to_string(&stored).map_err(|_| AuthError::Storage)?;
    store.save(&encoded)
}

pub fn load_token_set(store: &dyn TokenStore) -> Result<Option<TokenSet>, AuthError> {
    let Some(encoded) = store.load()? else {
        return Ok(None);
    };
    let mut token: TokenSet =
        serde_json::from_str(&encoded).map_err(|_| AuthError::InvalidStoredCredential)?;
    if token.access_token.is_empty()
        || token.access_token.len() > MAX_TOKEN_BYTES
        || token.access_token.chars().any(char::is_whitespace)
        || !is_origin(&token.origin)
    {
        return Err(AuthError::InvalidStoredCredential);
    }
    token.refresh_token = None;
    Ok(Some(token))
}

#[derive(Clone)]
pub struct DeviceFlowConfig {
    pub device_authorization_url: String,
    pub token_url: String,
}

impl DeviceFlowConfig {
    #[must_use]
    pub fn new(device_authorization_url: String, token_url: String) -> Self {
        Self {
            device_authorization_url,
            token_url,
        }
    }

    #[must_use]
    pub fn from_env() -> Self {
        Self {
            device_authorization_url: env::var("HELLOORBIT_OAUTH_DEVICE_URL")
                .unwrap_or_else(|_| DEFAULT_DEVICE_URL.to_owned()),
            token_url: env::var("HELLOORBIT_OAUTH_TOKEN_URL")
                .unwrap_or_else(|_| DEFAULT_TOKEN_URL.to_owned()),
        }
    }
}

#[derive(Clone, Deserialize)]
pub struct DeviceAuthorization {
    device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    #[serde(default)]
    pub verification_uri_complete: Option<String>,
    pub expires_in: u64,
    #[serde(default)]
    pub interval: Option<u64>,
}

impl fmt::Debug for DeviceAuthorization {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DeviceAuthorization")
            .field("device_code", &"[redacted]")
            .field("user_code", &self.user_code)
            .field("verification_uri", &self.verification_uri)
            .field("expires_in", &self.expires_in)
            .field("interval", &self.interval)
            .finish()
    }
}

impl DeviceAuthorization {
    #[must_use]
    pub fn browser_url(&self) -> Option<Url> {
        self.verification_uri_complete
            .as_deref()
            .filter(|value| !value.is_empty())
            .or(Some(self.verification_uri.as_str()))
            .and_then(|value| Url::parse(value).ok())
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    expires_in: Option<u64>,
    token_type: Option<String>,
    error: Option<String>,
    #[serde(default)]
    interval: Option<u64>,
}

impl fmt::Debug for TokenResponse {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TokenResponse")
            .field(
                "access_token",
                &self.access_token.as_ref().map(|_| "[redacted]"),
            )
            .field("expires_in", &self.expires_in)
            .field("token_type", &self.token_type)
            .field("error", &self.error)
            .field("interval", &self.interval)
            .finish()
    }
}

pub struct DeviceFlow {
    http: reqwest::Client,
    config: DeviceFlowConfig,
    sign_in_url: Url,
}

impl DeviceFlow {
    pub fn new(config: DeviceFlowConfig) -> Result<Self, AuthError> {
        validate_auth_url(&config.device_authorization_url)?;
        validate_auth_url(&config.token_url)?;
        if origin_for_url(&config.device_authorization_url)? != origin_for_url(&config.token_url)? {
            return Err(AuthError::InvalidResponse);
        }
        let sign_in_url =
            Url::parse(&config.device_authorization_url).map_err(|_| AuthError::InvalidResponse)?;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| AuthError::ProviderUnavailable)?;
        Ok(Self {
            http,
            config,
            sign_in_url,
        })
    }

    pub async fn request_authorization(&self) -> Result<DeviceAuthorization, AuthError> {
        let response = self
            .http
            .post(&self.config.device_authorization_url)
            .json(&serde_json::json!({}))
            .send()
            .await
            .map_err(|_| AuthError::ProviderUnavailable)?;
        let (status, bytes) = read_response(response).await?;
        if !status.is_success() {
            return Err(AuthError::ProviderUnavailable);
        }
        let mut authorization: DeviceAuthorization =
            serde_json::from_slice(&bytes).map_err(|_| AuthError::InvalidResponse)?;
        if authorization.device_code.is_empty()
            || authorization.user_code.is_empty()
            || authorization.user_code.len() > 128
            || authorization.user_code.chars().any(char::is_control)
            || authorization.expires_in == 0
            || authorization.expires_in > 3_600
        {
            return Err(AuthError::InvalidResponse);
        }
        let verification_url =
            normalize_verification_url(&authorization.verification_uri, &self.sign_in_url)?;
        authorization.verification_uri = verification_url.into();
        if let Some(complete) = authorization.verification_uri_complete.as_deref()
            && !complete.is_empty()
        {
            let complete_url = normalize_verification_url(complete, &self.sign_in_url)?;
            authorization.verification_uri_complete = Some(complete_url.into());
        }
        Ok(authorization)
    }

    pub async fn wait_for_token(
        &self,
        authorization: &DeviceAuthorization,
    ) -> Result<TokenSet, AuthError> {
        let mut interval = authorization
            .interval
            .unwrap_or(MIN_POLL_INTERVAL_SECONDS)
            .clamp(MIN_POLL_INTERVAL_SECONDS, MAX_POLL_INTERVAL_SECONDS);
        let origin = origin_for_url(&self.config.token_url)?;
        let deadline =
            tokio::time::Instant::now() + Duration::from_secs(authorization.expires_in.min(3_600));
        loop {
            let now = tokio::time::Instant::now();
            if now >= deadline {
                return Err(AuthError::Denied);
            }
            let wait = Duration::from_secs(interval).min(deadline.duration_since(now));
            tokio::time::sleep(wait).await;
            if tokio::time::Instant::now() >= deadline {
                return Err(AuthError::Denied);
            }
            let response = self
                .http
                .post(&self.config.token_url)
                .json(&serde_json::json!({
                    "grant_type": DEVICE_GRANT,
                    "device_code": authorization.device_code.as_str(),
                }))
                .send()
                .await
                .map_err(|_| AuthError::ProviderUnavailable)?;
            let (status, bytes) = read_response(response).await?;
            let token: TokenResponse =
                serde_json::from_slice(&bytes).map_err(|_| AuthError::InvalidResponse)?;
            if let Some(error) = token.error.as_deref() {
                match error {
                    "authorization_pending" => continue,
                    "slow_down" => {
                        interval = next_slow_down_interval(interval, token.interval);
                        continue;
                    }
                    "access_denied" | "expired_token" => return Err(AuthError::Denied),
                    _ => return Err(AuthError::InvalidResponse),
                }
            }
            if !status.is_success() {
                return Err(AuthError::ProviderUnavailable);
            }
            let Some(access_token) = token.access_token else {
                return Err(AuthError::InvalidResponse);
            };
            return Ok(TokenSet {
                access_token,
                refresh_token: None,
                expires_in: token.expires_in,
                token_type: token.token_type,
                origin: origin.clone(),
            });
        }
    }
}

async fn read_response(
    response: reqwest::Response,
) -> Result<(reqwest::StatusCode, Vec<u8>), AuthError> {
    if response
        .content_length()
        .is_some_and(|length| length > MAX_AUTH_RESPONSE_BYTES as u64)
    {
        return Err(AuthError::InvalidResponse);
    }
    let status = response.status();
    let bytes = response
        .bytes()
        .await
        .map_err(|_| AuthError::ProviderUnavailable)?;
    if bytes.len() > MAX_AUTH_RESPONSE_BYTES {
        return Err(AuthError::InvalidResponse);
    }
    Ok((status, bytes.to_vec()))
}

fn normalize_verification_url(value: &str, sign_in_url: &Url) -> Result<Url, AuthError> {
    if value.is_empty() || value.len() > 2048 || value.chars().any(char::is_control) {
        return Err(AuthError::InvalidResponse);
    }
    let url = Url::parse(value).map_err(|_| AuthError::InvalidResponse)?;
    if url.scheme() != "https"
        || url.host().is_none()
        || url.host() != sign_in_url.host()
        || url.port_or_known_default() != sign_in_url.port_or_known_default()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(AuthError::InvalidResponse);
    }
    Ok(url)
}

fn next_slow_down_interval(current: u64, advertised: Option<u64>) -> u64 {
    current
        .saturating_add(SLOW_DOWN_INCREMENT_SECONDS)
        .max(advertised.unwrap_or(0))
        .clamp(MIN_POLL_INTERVAL_SECONDS, MAX_POLL_INTERVAL_SECONDS)
}

fn validate_auth_url(value: &str) -> Result<(), AuthError> {
    if value.is_empty() || value.len() > 2048 {
        return Err(AuthError::InvalidResponse);
    }
    let url = Url::parse(value).map_err(|_| AuthError::InvalidResponse)?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(AuthError::InvalidResponse);
    }
    match url.scheme() {
        "https" => Ok(()),
        "http" if is_loopback(&url) => Ok(()),
        _ => Err(AuthError::InvalidResponse),
    }
}

fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    }
}

fn origin_for_url(value: &str) -> Result<String, AuthError> {
    validate_auth_url(value)?;
    let url = Url::parse(value).map_err(|_| AuthError::InvalidResponse)?;
    let origin = url.origin().ascii_serialization();
    if origin == "null" {
        return Err(AuthError::InvalidResponse);
    }
    Ok(origin)
}

fn is_origin(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 2048
        && origin_for_url(value).is_ok_and(|origin| origin == value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn authorization(complete: Option<&str>) -> DeviceAuthorization {
        DeviceAuthorization {
            device_code: "device-secret".to_owned(),
            user_code: "ABCD-EFGH".to_owned(),
            verification_uri: "https://helloorbit.app/activate".to_owned(),
            verification_uri_complete: complete.map(str::to_owned),
            expires_in: 600,
            interval: Some(5),
        }
    }

    #[test]
    fn browser_url_prefers_the_complete_verification_link() {
        let complete = "https://helloorbit.app/activate?code=ABCD-EFGH";
        assert_eq!(
            authorization(Some(complete))
                .browser_url()
                .unwrap()
                .as_str(),
            complete
        );
        assert_eq!(
            authorization(Some("")).browser_url().unwrap().as_str(),
            "https://helloorbit.app/activate"
        );
    }

    fn sign_in_url() -> Url {
        Url::parse("https://helloorbit.app/api/pqc/v1/account/device/code").unwrap()
    }

    #[test]
    fn verification_url_requires_https_on_the_sign_in_host_and_port() {
        let sign_in = sign_in_url();
        for value in [
            "javascript:alert(1)",
            "file:///tmp/activate",
            "http://127.0.0.1:8080/activate",
            "http://helloorbit.app/activate",
            "https://user:pass@helloorbit.app/activate",
            "https://helloorbit.app/activate#fragment",
            "https://helloorbit.app/activate\n",
            "https://helloorbit.app.evil.example/activate",
            "https://evil.example/activate",
            "https://helloorbit.app:444/activate",
        ] {
            assert!(
                normalize_verification_url(value, &sign_in).is_err(),
                "accepted {value:?}"
            );
        }
        for value in [
            "https://helloorbit.app/activate",
            "https://helloorbit.app/activate?code=ABCD-EFGH",
            "https://helloorbit.app:443/activate",
        ] {
            assert!(
                normalize_verification_url(value, &sign_in).is_ok(),
                "rejected {value:?}"
            );
        }
    }

    #[test]
    fn verification_url_is_parsed_before_it_is_printed_or_opened() {
        let normalized = normalize_verification_url(
            "https://helloorbit.app/activate path?code=ABCD EFGH",
            &sign_in_url(),
        )
        .unwrap();
        assert_eq!(
            normalized.as_str(),
            "https://helloorbit.app/activate%20path?code=ABCD%20EFGH"
        );
    }

    #[test]
    fn slow_down_adds_five_seconds_and_keeps_a_larger_server_interval() {
        assert_eq!(next_slow_down_interval(5, None), 10);
        assert_eq!(next_slow_down_interval(10, Some(7)), 15);
        assert_eq!(next_slow_down_interval(10, Some(20)), 20);
        assert_eq!(next_slow_down_interval(298, None), 300);
        assert_eq!(next_slow_down_interval(300, Some(1_000)), 300);
    }
}
