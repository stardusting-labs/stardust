//! ORBIT device-code sign-in.
//!
//! The user code is printed or shown in the settings window. The device
//! code and the access token are not. Tokens are stored in the OS keychain.

use crate::browser;
use crate::keychain::KeychainTokenStore;
use crate::live::LivePet;
use chrono::Utc;
use stardust_core::api::{
    https_origin, resolve_server_base, verification_url, OrbitError, ENV_SERVER_URL,
};
use stardust_core::config::Config;
use stardust_core::http::HttpOrbitClient;
use stardust_core::session::stored_from_response;
use stardust_core::session_state::{Session, SessionEffect, SessionEvent};
use stardust_core::signin_window::{read_session, session_from_read, SessionRead};
use stardust_core::token::TokenStore;

/// Terminal sign-in for `stardust sign-in`.
pub fn sign_in(config: &Config) -> Result<(), String> {
    let live = LivePet::new(1.0);
    let started = live.apply_session(SessionEvent::StartSignIn, Utc::now());
    if !started.effects.contains(&SessionEffect::RequestCode) {
        return Err("a sign-in is already running".to_string());
    }
    sign_in_with(config, &live, &mut |user_code, url, origin| {
        println!("Enter this code on the ORBIT account page: {user_code}");
        if let Some(url) = url {
            println!("{url}");
        } else if let Some(origin) = origin {
            println!("Open {origin} and enter the code there.");
        } else {
            println!("Open the ORBIT account page in your browser and enter the code there.");
        }
    })?;
    println!("Signed in. The access token is in the system keychain.");
    Ok(())
}

/// Receives the user code, the https verification page when there is one,
/// and the https origin.
pub type OnCode<'a> = dyn FnMut(&str, Option<&str>, Option<&str>) + 'a;

/// Run the device flow through the shared session machine. The page is opened
/// in the browser after `on_code` returns.
pub fn sign_in_with(
    config: &Config,
    live: &LivePet,
    on_code: &mut OnCode<'_>,
) -> Result<(), String> {
    if live.demo() {
        return Err("sign-in is not available in demo mode".to_string());
    }
    if !matches!(
        live.session().as_ref().map(Session::state),
        Some(stardust_core::session_state::SessionState::RequestingCode)
    ) {
        return Err("start sign-in through the session first".to_string());
    }
    let base = resolve_server_base(
        config.server_base_url(),
        std::env::var(ENV_SERVER_URL).ok().as_deref(),
    )
    .map_err(|err| {
        live.apply_session(SessionEvent::ServiceUnavailable, Utc::now());
        err.to_string()
    })?;
    let client = HttpOrbitClient::new(&base).map_err(|err| {
        live.apply_session(SessionEvent::ServiceUnavailable, Utc::now());
        err.to_string()
    })?;
    let started = client.start_device_code().map_err(|err| {
        live.apply_session(session_event_for_error(&err), Utc::now());
        err.to_string()
    })?;
    live.apply_session(SessionEvent::CodeIssued, Utc::now());
    let url = verification_url(&base, &started);
    let origin = https_origin(&base);
    on_code(&started.user_code, url.as_deref(), origin.as_deref());
    if let Some(url) = &url {
        let _ = browser::open(url, live.demo());
    }
    let approved = client
        .wait_for_device_token(&started.device_code, started.expires_in, started.interval)
        .map_err(|err| {
            live.apply_session(session_event_for_error(&err), Utc::now());
            err.to_string()
        })?;
    let stored = stored_from_response(approved, Utc::now()).map_err(|err| {
        live.apply_session(session_event_for_error(&err), Utc::now());
        err.to_string()
    })?;
    KeychainTokenStore::new().store(&stored).map_err(|err| {
        live.apply_session(SessionEvent::KeychainFailed, Utc::now());
        err.to_string()
    })?;
    live.apply_session(
        SessionEvent::Approved {
            expires_at: stored.expires_at(),
        },
        Utc::now(),
    );
    Ok(())
}

pub(crate) fn session_event_for_error(err: &OrbitError) -> SessionEvent {
    match err {
        OrbitError::Denied => SessionEvent::Denied,
        OrbitError::Expired => SessionEvent::CodeExpired,
        OrbitError::Unauthorized => SessionEvent::ServerRejected,
        _ => SessionEvent::ServiceUnavailable,
    }
}

/// `stardust sign-out`. Desktop API v1 has no revoke route, so this only
/// deletes the local keychain record.
pub fn sign_out(_config: Option<&Config>) -> Result<(), String> {
    clear_keychain_token()?;
    let live = LivePet::new(1.0);
    live.apply_session(SessionEvent::SignOut, Utc::now());
    println!("Signed out. The access token was removed from the system keychain.");
    Ok(())
}

pub fn clear_keychain_token() -> Result<(), String> {
    KeychainTokenStore::new()
        .clear()
        .map_err(|err| err.to_string())
}

/// What the keychain holds. Unlike [`signed_in`] this tells a keychain that
/// could not be read from one with no record.
pub fn session() -> SessionRead {
    read_session(&KeychainTokenStore::new(), Utc::now())
}

pub fn adopt_session(live: &LivePet, read: SessionRead, now: chrono::DateTime<Utc>) -> Session {
    match read {
        SessionRead::Usable { until: Some(until) } => {
            let session = live
                .apply_session(SessionEvent::ExistingToken { expires_at: until }, now)
                .session;
            live.note_session(Some(until));
            session
        }
        SessionRead::Missing => {
            let session = Session::signed_out();
            live.set_session(session.clone());
            session
        }
        SessionRead::Unreadable => {
            live.apply_session(SessionEvent::KeychainUnavailable, now)
                .session
        }
        SessionRead::Usable { until: None } => {
            let session = session_from_read(read, now);
            live.set_session(session.clone());
            session
        }
    }
}

/// Sign out with the launch sign-in window on, from the tray or the settings
/// window: delete the keychain copy, then hand the rest to the check timer,
/// which drops any sign-in still running.
///
/// A record that could not be deleted is an error, and nothing else changes,
/// so the app does not claim to be signed out while the keychain holds one.
pub fn begin_sign_out(tokens: &dyn TokenStore, live: &LivePet) -> Result<(), String> {
    if live.demo() {
        return Ok(());
    }
    tokens.clear().map_err(|err| err.to_string())?;
    live.apply_session(SessionEvent::SignOut, Utc::now());
    live.queue_sign_out();
    live.request_cancel();
    live.set_observed(stardust_core::pet::ObservedCheck::SignedOut);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{begin_sign_out, sign_in_with};
    use crate::live::LivePet;
    use chrono::{DateTime, TimeDelta, Utc};
    use stardust_core::config::Config;
    use stardust_core::pet::ObservedCheck;
    use stardust_core::token::{MemoryTokenStore, StoredToken, TokenError, TokenStore};

    struct Locked;

    impl TokenStore for Locked {
        fn store(&self, _: &StoredToken) -> Result<(), TokenError> {
            Err(TokenError::Keychain)
        }
        fn load(&self, _: DateTime<Utc>) -> Result<Option<StoredToken>, TokenError> {
            Err(TokenError::Keychain)
        }
        fn clear(&self) -> Result<(), TokenError> {
            Err(TokenError::Keychain)
        }
    }

    #[test]
    fn sign_out_deletes_the_record_and_queues_the_cancel() {
        let now = Utc::now();
        let store = MemoryTokenStore::new();
        let expires = now + TimeDelta::seconds(120);
        store
            .store(&StoredToken::issue("access", expires, now).unwrap())
            .unwrap();
        let live = LivePet::new(1.0);
        live.set_signed_in(true);
        live.request_connect();
        begin_sign_out(&store, &live).unwrap();
        assert_eq!(store.load(now).unwrap(), None);
        assert_eq!(live.signed_in(), Some(false));
        assert_eq!(live.observed(), ObservedCheck::SignedOut);
        let requests = live.take_flow_requests();
        assert!(requests.cancel, "a running sign-in is dropped");
        assert_eq!(requests.connect, None, "and one about to start never does");
        assert!(live.take_sign_out().is_some(), "the timer finishes it");
    }

    #[test]
    fn demo_sign_in_stops_before_a_code_or_browser() {
        let config = Config::default_for("UTC").unwrap();
        let live = LivePet::new(1.0);
        live.set_demo(true);
        let mut code_shown = false;

        let result = sign_in_with(&config, &live, &mut |_, _, _| code_shown = true);

        assert_eq!(result.unwrap_err(), "sign-in is not available in demo mode");
        assert!(!code_shown);
    }

    #[test]
    fn demo_sign_out_never_touches_the_real_keychain() {
        let now = Utc::now();
        let store = MemoryTokenStore::new();
        store
            .store(&StoredToken::issue("access", now + TimeDelta::seconds(120), now).unwrap())
            .unwrap();
        let live = LivePet::new(1.0);
        live.set_demo(true);
        live.set_signed_in(true);
        begin_sign_out(&store, &live).unwrap();
        assert!(store.load(now).unwrap().is_some());
        assert_eq!(live.signed_in(), Some(true));
        assert!(live.take_sign_out().is_none());
        assert!(!live.take_flow_requests().cancel);
    }

    #[test]
    fn a_keychain_that_will_not_delete_says_so_and_stays_signed_in() {
        let live = LivePet::new(1.0);
        live.set_signed_in(true);
        live.set_observed(ObservedCheck::Waiting);
        assert!(begin_sign_out(&Locked, &live).is_err());
        assert_eq!(live.signed_in(), Some(true));
        assert_eq!(live.observed(), ObservedCheck::Waiting);
        assert!(live.take_sign_out().is_none(), "nothing was queued");
        assert!(!live.take_flow_requests().cancel);
    }
}
