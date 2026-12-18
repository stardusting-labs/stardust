//! Keychain record for a short-lived access token.
//!
//! The access token from HelloOrbit device sign-in is stored here. Callers can
//! store a token only when it expires within 5 minutes. Debug output redacts
//! the secret. The desktop API v1 issues no refresh token.

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::Mutex;

pub const MAX_ACCESS_TOKEN_LIFETIME: TimeDelta = TimeDelta::seconds(300);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TokenError {
    #[error("token is empty")]
    Empty,
    #[error("token is already expired")]
    AlreadyExpired,
    #[error("token must expire within 5 minutes")]
    LifetimeTooLong,
    #[error("stored token could not be read")]
    Corrupt,
    #[error("keychain request failed")]
    Keychain,
    #[error("no system keychain service")]
    KeychainUnavailable,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct TokenRecord {
    access_token: String,
    expires_at: DateTime<Utc>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct StoredToken {
    record: TokenRecord,
}

impl StoredToken {
    pub fn issue(
        access_token: impl Into<String>,
        expires_at: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<Self, TokenError> {
        let access_token = access_token.into();
        if access_token.trim().is_empty() {
            return Err(TokenError::Empty);
        }
        if expires_at <= now {
            return Err(TokenError::AlreadyExpired);
        }
        if expires_at - now > MAX_ACCESS_TOKEN_LIFETIME {
            return Err(TokenError::LifetimeTooLong);
        }
        Ok(Self {
            record: TokenRecord {
                access_token,
                expires_at,
            },
        })
    }

    pub fn access_token(&self) -> &str {
        &self.record.access_token
    }

    pub fn expires_at(&self) -> DateTime<Utc> {
        self.record.expires_at
    }

    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        self.record.expires_at <= now
    }

    /// The access token is still live. The desktop API v1 has no refresh token.
    pub fn is_usable(&self, now: DateTime<Utc>) -> bool {
        !self.is_expired(now)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(&self.record).unwrap_or_else(|_| "{}".to_string())
    }

    pub fn from_json(text: &str, now: DateTime<Utc>) -> Result<Option<Self>, TokenError> {
        let record: TokenRecord = serde_json::from_str(text).map_err(|_| TokenError::Corrupt)?;
        if record.access_token.trim().is_empty() {
            return Err(TokenError::Corrupt);
        }
        let token = Self { record };
        if !token.is_usable(now) {
            return Ok(None);
        }
        Ok(Some(token))
    }
}

impl fmt::Debug for StoredToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StoredToken")
            .field("access_token", &"<redacted>")
            .field("expires_at", &self.record.expires_at)
            .finish()
    }
}

pub trait TokenStore: Send + Sync {
    fn store(&self, token: &StoredToken) -> Result<(), TokenError>;
    fn load(&self, now: DateTime<Utc>) -> Result<Option<StoredToken>, TokenError>;
    fn clear(&self) -> Result<(), TokenError>;
}

#[derive(Default)]
pub struct MemoryTokenStore {
    inner: Mutex<Option<StoredToken>>,
}

impl MemoryTokenStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl TokenStore for MemoryTokenStore {
    fn store(&self, token: &StoredToken) -> Result<(), TokenError> {
        *self.inner.lock().unwrap_or_else(|err| err.into_inner()) = Some(token.clone());
        Ok(())
    }

    fn load(&self, now: DateTime<Utc>) -> Result<Option<StoredToken>, TokenError> {
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        if guard.as_ref().is_some_and(|token| !token.is_usable(now)) {
            *guard = None;
        }
        Ok(guard.clone())
    }

    fn clear(&self) -> Result<(), TokenError> {
        *self.inner.lock().unwrap_or_else(|err| err.into_inner()) = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{MemoryTokenStore, StoredToken, TokenError, TokenStore};
    use chrono::{TimeDelta, Utc};

    #[test]
    fn stores_loads_and_drops_an_expired_token() {
        let now = Utc::now();
        let store = MemoryTokenStore::new();
        let token =
            StoredToken::issue("example-access", now + TimeDelta::seconds(240), now).unwrap();
        store.store(&token).unwrap();
        let loaded = store.load(now + TimeDelta::seconds(120)).unwrap().unwrap();
        assert_eq!(loaded.access_token(), "example-access");
        assert!(store.load(now + TimeDelta::seconds(240)).unwrap().is_none());
        assert!(store.load(now + TimeDelta::seconds(241)).unwrap().is_none());
    }

    #[test]
    fn old_records_with_extra_fields_still_read_but_keep_no_refresh_state() {
        let now = Utc::now();
        let json = format!(
            r#"{{"access_token":"a","refresh_token":"old-refresh","expires_at":"{}","refresh_expires_at":"{}"}}"#,
            (now + TimeDelta::seconds(120)).to_rfc3339(),
            (now + TimeDelta::days(1)).to_rfc3339()
        );
        let token = StoredToken::from_json(&json, now).unwrap().unwrap();
        assert_eq!(token.access_token(), "a");
        assert!(!token.to_json().contains("refresh"));
    }

    #[test]
    fn rejects_empty_expired_and_long_lived_tokens() {
        let now = Utc::now();
        assert_eq!(
            StoredToken::issue("  ", now + TimeDelta::minutes(5), now).unwrap_err(),
            TokenError::Empty
        );
        assert_eq!(
            StoredToken::issue("example", now, now).unwrap_err(),
            TokenError::AlreadyExpired
        );
        assert_eq!(
            StoredToken::issue("example", now + TimeDelta::seconds(301), now).unwrap_err(),
            TokenError::LifetimeTooLong
        );
        assert!(StoredToken::issue("example", now + TimeDelta::seconds(300), now).is_ok());
        let token =
            StoredToken::issue("super-secret-token", now + TimeDelta::minutes(5), now).unwrap();
        let rendered = format!("{token:?}");
        assert!(!rendered.contains("super-secret-token"));
        let restored = StoredToken::from_json(&token.to_json(), now)
            .unwrap()
            .unwrap();
        assert_eq!(restored, token);
    }
}
