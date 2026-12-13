//! Access-token lifecycle between sign-in and each check.
//!
//! A check needs a live access token. Desktop API v1 issues a bearer for at
//! most 300 seconds and no refresh token. An expired or rejected record is
//! cleared and the user is asked to sign in again.

use crate::api::{DeviceTokenResponse, OrbitError};
use crate::token::{StoredToken, TokenStore, MAX_ACCESS_TOKEN_LIFETIME};
use chrono::{DateTime, TimeDelta, Utc};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Access {
    /// A live access token.
    Ready { token: StoredToken },
    /// No usable record. The user needs to sign in.
    SignedOut,
}

/// Build the keychain record from a device-token response.
pub fn stored_from_response(
    response: DeviceTokenResponse,
    now: DateTime<Utc>,
) -> Result<StoredToken, OrbitError> {
    let expires_at = access_expiry(now, response.expires_in, response.expires_at_epoch_ms)?;
    StoredToken::issue(response.access_token, expires_at, now).map_err(|_| OrbitError::Response)
}

/// The earlier of `expires_in` and `expires_at_epoch_ms`, capped at 5 minutes.
pub fn access_expiry(
    now: DateTime<Utc>,
    expires_in: u64,
    expires_at_epoch_ms: u64,
) -> Result<DateTime<Utc>, OrbitError> {
    let cap = now + MAX_ACCESS_TOKEN_LIFETIME;
    let from_ttl = (expires_in > 0).then(|| {
        let seconds = i64::try_from(expires_in).unwrap_or(i64::MAX);
        now.checked_add_signed(TimeDelta::seconds(seconds))
            .unwrap_or(cap)
    });
    let from_ms = (expires_at_epoch_ms > 0)
        .then(|| {
            i64::try_from(expires_at_epoch_ms)
                .ok()
                .and_then(DateTime::from_timestamp_millis)
        })
        .flatten();
    let chosen = match (from_ttl, from_ms) {
        (Some(ttl), Some(stamp)) => ttl.min(stamp),
        (Some(ttl), None) => ttl,
        (None, Some(stamp)) => stamp,
        (None, None) => return Err(OrbitError::Expired),
    };
    if chosen <= now {
        return Err(OrbitError::Expired);
    }
    Ok(chosen.min(cap))
}

/// Return a live access token, or clear the record and ask for a new sign-in.
///
/// `server_rejected` is used after the server answered 401 to a token that
/// looked live here. The desktop API v1 has no refresh route, so a rejected
/// bearer always ends the local session.
pub fn current_access(store: &dyn TokenStore, now: DateTime<Utc>, server_rejected: bool) -> Access {
    if server_rejected {
        let _ = store.clear();
        return Access::SignedOut;
    }
    match store.load(now) {
        Ok(Some(token)) if !token.is_expired(now) => Access::Ready { token },
        Ok(Some(_)) => {
            let _ = store.clear();
            Access::SignedOut
        }
        Ok(None) | Err(_) => Access::SignedOut,
    }
}

#[cfg(test)]
mod tests {
    use super::{access_expiry, current_access, stored_from_response, Access};
    use crate::api::{DeviceTokenResponse, OrbitError};
    use crate::token::{MemoryTokenStore, StoredToken, TokenStore};
    use chrono::{TimeDelta, Utc};

    fn response(access: &str) -> DeviceTokenResponse {
        DeviceTokenResponse {
            token: access.to_string(),
            access_token: access.to_string(),
            token_type: "Bearer".to_string(),
            expires_in: 300,
            expires_at_epoch_ms: 0,
        }
    }

    #[test]
    fn a_live_token_is_used() {
        let now = Utc::now();
        let store = MemoryTokenStore::new();
        store
            .store(&stored_from_response(response("access-1"), now).unwrap())
            .unwrap();
        let got = current_access(&store, now + TimeDelta::seconds(60), false);
        assert!(matches!(got, Access::Ready { ref token } if token.access_token() == "access-1"));
    }

    #[test]
    fn an_expired_token_signs_out_and_clears_the_record() {
        let now = Utc::now();
        let store = MemoryTokenStore::new();
        store
            .store(&stored_from_response(response("access-1"), now).unwrap())
            .unwrap();
        let later = now + TimeDelta::seconds(301);
        assert_eq!(current_access(&store, later, false), Access::SignedOut);
        assert!(store.load(later).unwrap().is_none());
    }

    #[test]
    fn a_server_rejection_clears_even_a_live_token() {
        let now = Utc::now();
        let store = MemoryTokenStore::new();
        store
            .store(&stored_from_response(response("access-1"), now).unwrap())
            .unwrap();
        assert_eq!(current_access(&store, now, true), Access::SignedOut);
        assert!(store.load(now).unwrap().is_none());
    }

    #[test]
    fn a_stored_token_expires_five_minutes_after_sign_in() {
        let now = Utc::now();
        let store = MemoryTokenStore::new();
        store
            .store(&StoredToken::issue("access-1", now + TimeDelta::seconds(10), now).unwrap())
            .unwrap();
        assert!(matches!(
            current_access(&store, now + TimeDelta::seconds(11), false),
            Access::SignedOut
        ));
    }

    #[test]
    fn access_expiry_takes_the_earlier_value_and_caps_at_five_minutes() {
        let now = chrono::DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        assert_eq!(
            access_expiry(now, 120, 0).unwrap(),
            now + TimeDelta::seconds(120)
        );
        assert_eq!(
            access_expiry(now, 3_600, 0).unwrap(),
            now + TimeDelta::seconds(300)
        );
        assert_eq!(
            access_expiry(now, 200, 1_800_000_060_000).unwrap(),
            now + TimeDelta::seconds(60)
        );
        assert_eq!(access_expiry(now, 0, 0).unwrap_err(), OrbitError::Expired);
        assert_eq!(
            access_expiry(now, 0, 1_799_999_999_000).unwrap_err(),
            OrbitError::Expired
        );
    }
}
