use chrono::{DateTime, Utc};
use keyring::Entry;
use stardust_core::integrations::{SecretError, SecretStore};
use stardust_core::token::{StoredToken, TokenError, TokenStore};

const SERVICE: &str = "stardust";
const TOKEN_ACCOUNT: &str = "orbit-access-token";

pub struct KeychainTokenStore {
    service: String,
}

impl KeychainTokenStore {
    pub fn new() -> Self {
        Self {
            service: SERVICE.to_string(),
        }
    }

    #[cfg(test)]
    fn for_test_service(service: &str) -> Self {
        Self {
            service: service.to_string(),
        }
    }

    fn entry(&self, account: &str) -> Result<Entry, keyring::Error> {
        Entry::new(&self.service, account)
    }
}

impl TokenStore for KeychainTokenStore {
    fn store(&self, token: &StoredToken) -> Result<(), TokenError> {
        let entry = self
            .entry(TOKEN_ACCOUNT)
            .map_err(|_| TokenError::Keychain)?;
        entry
            .set_password(&token.to_json())
            .map_err(|_| TokenError::Keychain)
    }

    fn load(&self, now: DateTime<Utc>) -> Result<Option<StoredToken>, TokenError> {
        let entry = match self.entry(TOKEN_ACCOUNT) {
            Ok(entry) => entry,
            Err(err) if missing(&err) => return Ok(None),
            Err(_) => return Err(TokenError::Keychain),
        };
        match entry.get_password() {
            Ok(secret) => match StoredToken::from_json(&secret, now)? {
                Some(token) => Ok(Some(token)),
                None => {
                    let _ = entry.delete_credential();
                    Ok(None)
                }
            },
            Err(err) if missing(&err) => Ok(None),
            Err(_) => Err(TokenError::Keychain),
        }
    }

    fn clear(&self) -> Result<(), TokenError> {
        let entry = match self.entry(TOKEN_ACCOUNT) {
            Ok(entry) => entry,
            Err(err) if missing(&err) => return Ok(()),
            Err(_) => return Err(TokenError::Keychain),
        };
        match entry.delete_credential() {
            Ok(()) => Ok(()),
            Err(err) if missing(&err) => Ok(()),
            Err(_) => Err(TokenError::Keychain),
        }
    }
}

impl SecretStore for KeychainTokenStore {
    fn put(&self, account: &str, secret: &str) -> Result<(), SecretError> {
        if secret.is_empty() {
            return Err(SecretError::Empty);
        }
        let entry = self.entry(account).map_err(|_| SecretError::Keychain)?;
        entry
            .set_password(secret)
            .map_err(|_| SecretError::Keychain)
    }

    fn get(&self, account: &str) -> Result<Option<String>, SecretError> {
        let entry = match self.entry(account) {
            Ok(entry) => entry,
            Err(err) if missing(&err) => return Ok(None),
            Err(_) => return Err(SecretError::Keychain),
        };
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(err) if missing(&err) => Ok(None),
            Err(_) => Err(SecretError::Keychain),
        }
    }

    fn delete(&self, account: &str) -> Result<(), SecretError> {
        let entry = match self.entry(account) {
            Ok(entry) => entry,
            Err(err) if missing(&err) => return Ok(()),
            Err(_) => return Err(SecretError::Keychain),
        };
        match entry.delete_credential() {
            Ok(()) => Ok(()),
            Err(err) if missing(&err) => Ok(()),
            Err(_) => Err(SecretError::Keychain),
        }
    }
}

/// No saved item, or no keychain service on this machine.
///
/// Matched on the error variant, not the message, because the message text
/// differs between the macOS, Windows, and Secret Service stores.
fn missing(err: &keyring::Error) -> bool {
    matches!(
        err,
        keyring::Error::NoEntry | keyring::Error::NoDefaultStore
    )
}

#[cfg(test)]
mod tests {
    use super::{missing, KeychainTokenStore};
    use chrono::{TimeDelta, Utc};
    use stardust_core::integrations::{SecretError, SecretStore};
    use stardust_core::token::{StoredToken, TokenStore};

    const SECRET_ACCOUNT_A: &str = "integration-a";
    const SECRET_ACCOUNT_B: &str = "integration-b";

    struct TestKeychain {
        store: KeychainTokenStore,
    }

    impl TestKeychain {
        fn new() -> Self {
            let service = format!("stardust-test-{}", uuid::Uuid::new_v4());
            let store = KeychainTokenStore::for_test_service(&service);
            Self { store }
        }
    }

    impl Drop for TestKeychain {
        fn drop(&mut self) {
            let _ = self.store.clear();
            let _ = self.store.delete(SECRET_ACCOUNT_A);
            let _ = self.store.delete(SECRET_ACCOUNT_B);
        }
    }

    #[test]
    fn only_the_no_entry_and_no_store_variants_count_as_missing() {
        assert!(missing(&keyring::Error::NoEntry));
        assert!(missing(&keyring::Error::NoDefaultStore));
        let platform = keyring::Error::PlatformFailure(Box::new(std::io::Error::other(
            "element not found in the vault",
        )));
        assert!(!missing(&platform));
        assert!(!missing(&keyring::Error::NoStorageAccess(Box::new(
            std::io::Error::other("no such keychain")
        ))));
    }

    #[test]
    #[ignore = "requires an unlocked OS keychain; uses an isolated test service"]
    fn os_keychain_stores_loads_replaces_and_clears_the_access_token() {
        let keychain = TestKeychain::new();
        let now = Utc::now();
        let first =
            StoredToken::issue("first-test-token", now + TimeDelta::seconds(240), now).unwrap();
        let second =
            StoredToken::issue("second-test-token", now + TimeDelta::seconds(180), now).unwrap();

        keychain.store.store(&first).unwrap();
        assert_eq!(keychain.store.load(now).unwrap(), Some(first));

        keychain.store.store(&second).unwrap();
        assert_eq!(keychain.store.load(now).unwrap(), Some(second));

        keychain.store.clear().unwrap();
        assert_eq!(keychain.store.load(now).unwrap(), None);
        keychain.store.clear().unwrap();
    }

    #[test]
    #[ignore = "requires an unlocked OS keychain; uses an isolated test service"]
    fn os_keychain_removes_an_expired_access_token() {
        let keychain = TestKeychain::new();
        let now = Utc::now();
        let token =
            StoredToken::issue("expiring-test-token", now + TimeDelta::seconds(60), now).unwrap();

        keychain.store.store(&token).unwrap();
        assert_eq!(
            keychain.store.load(now + TimeDelta::seconds(61)).unwrap(),
            None
        );
        assert_eq!(keychain.store.load(now).unwrap(), None);
    }

    #[test]
    #[ignore = "requires an unlocked OS keychain; uses an isolated test service"]
    fn os_keychain_keeps_integration_secret_accounts_separate() {
        let keychain = TestKeychain::new();
        let secrets = &keychain.store;

        assert_eq!(secrets.get(SECRET_ACCOUNT_A).unwrap(), None);
        assert_eq!(
            secrets.put(SECRET_ACCOUNT_A, "").unwrap_err(),
            SecretError::Empty
        );

        secrets.put(SECRET_ACCOUNT_A, "first-test-secret").unwrap();
        secrets.put(SECRET_ACCOUNT_B, "second-test-secret").unwrap();
        assert_eq!(
            secrets.get(SECRET_ACCOUNT_A).unwrap().as_deref(),
            Some("first-test-secret")
        );
        assert_eq!(
            secrets.get(SECRET_ACCOUNT_B).unwrap().as_deref(),
            Some("second-test-secret")
        );

        secrets.delete(SECRET_ACCOUNT_A).unwrap();
        assert_eq!(secrets.get(SECRET_ACCOUNT_A).unwrap(), None);
        assert_eq!(
            secrets.get(SECRET_ACCOUNT_B).unwrap().as_deref(),
            Some("second-test-secret")
        );
        secrets.delete(SECRET_ACCOUNT_A).unwrap();
    }
}
