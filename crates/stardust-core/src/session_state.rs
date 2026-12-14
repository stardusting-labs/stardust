//! The user-visible session state shared by the tray, settings, CLI, timer,
//! and launch sign-in window.
//!
//! The machine is pure: it changes no keychain, opens no socket, and starts no
//! timer. A caller feeds it an event and performs the returned effects. Every
//! entry point uses the same transition function, so a duplicate click, a
//! late poll, or a sign-out cannot leave one surface showing a different
//! session from another.
//!
//! Desktop API v1 has a 300-second bearer and no refresh or revoke route.
//! A rejected or expired token therefore ends in [`SessionState::SignedOut`]
//! or [`SessionState::Expired`], never in a silent refresh.

use chrono::{DateTime, Utc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionState {
    SignedOut,
    RequestingCode,
    WaitingForApproval,
    SignedIn,
    Expired,
    Unavailable,
    Failed,
}

/// Why a state was reached. This is display context, not a second state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionDetail {
    Offline,
    ServiceUnavailable,
    Denied,
    KeychainFailed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    state: SessionState,
    expires_at: Option<DateTime<Utc>>,
    detail: Option<SessionDetail>,
}

impl Session {
    pub fn signed_out() -> Self {
        Self {
            state: SessionState::SignedOut,
            expires_at: None,
            detail: None,
        }
    }

    pub fn signed_in(expires_at: DateTime<Utc>) -> Self {
        Self {
            state: SessionState::SignedIn,
            expires_at: Some(expires_at),
            detail: None,
        }
    }

    pub fn state(&self) -> SessionState {
        self.state
    }

    pub fn expires_at(&self) -> Option<DateTime<Utc>> {
        self.expires_at
    }

    pub fn detail(&self) -> Option<SessionDetail> {
        self.detail
    }

    pub fn is_signed_in(&self) -> bool {
        self.state == SessionState::SignedIn
    }

    pub fn is_active(&self) -> bool {
        match self.state {
            SessionState::RequestingCode | SessionState::WaitingForApproval => true,
            SessionState::Unavailable => self.detail == Some(SessionDetail::Offline),
            _ => false,
        }
    }

    /// Apply one event from any entry point. `now` is only read for expiry.
    pub fn apply(self, event: SessionEvent, now: DateTime<Utc>) -> Transition {
        use SessionEffect::{ClearSavedToken, CloseSignInWindow, RequestCode, StopPolling};
        use SessionEvent as Event;
        use SessionState as State;

        let transition = match (self.state, event) {
            // Sign-out always wins, including a second click while the first
            // is still being handled.
            (_, Event::SignOut) => Transition::new(
                State::SignedOut,
                [StopPolling, ClearSavedToken, CloseSignInWindow],
            ),
            // A 401 means the server rejected the bearer. The 300-second
            // contract has no refresh route.
            (_, Event::ServerRejected) => Transition::new(
                State::SignedOut,
                [StopPolling, ClearSavedToken, CloseSignInWindow],
            ),
            (State::SignedIn, Event::SessionExpired) => Transition::new(
                State::Expired,
                [StopPolling, ClearSavedToken, CloseSignInWindow],
            ),
            (State::SignedOut | State::Unavailable, Event::KeychainUnavailable) => {
                Transition::with_detail(State::Unavailable, SessionDetail::KeychainFailed, [])
            }
            (State::RequestingCode | State::WaitingForApproval, Event::KeychainUnavailable) => {
                Transition::with_detail(
                    State::Unavailable,
                    SessionDetail::KeychainFailed,
                    [StopPolling],
                )
            }
            // A token found by a later keychain read is authoritative.
            (_, Event::ExistingToken { expires_at }) if expires_at > now => {
                Transition::to(Session::signed_in(expires_at))
            }
            (_, Event::ExistingToken { .. }) => Transition::new(State::Expired, [ClearSavedToken]),
            (State::SignedIn, Event::Tick) => match self.expires_at {
                Some(expires_at) if expires_at <= now => {
                    Transition::new(State::Expired, [ClearSavedToken])
                }
                _ => Transition::same(self),
            },
            // Starting twice focuses the existing attempt. Only an explicit
            // New code replaces it.
            (State::RequestingCode | State::WaitingForApproval, Event::StartSignIn) => {
                Transition::same(self)
            }
            (State::SignedIn, Event::StartSignIn | Event::RequestNewCode) => Transition::same(self),
            (State::SignedOut, Event::StartSignIn) => {
                Transition::new(State::RequestingCode, [RequestCode])
            }
            (State::Expired | State::Failed, Event::StartSignIn | Event::RequestNewCode) => {
                Transition::new(State::RequestingCode, [RequestCode])
            }
            (State::Unavailable, Event::StartSignIn)
                if self.detail == Some(SessionDetail::Offline) =>
            {
                // Polling is still running. Opening another code would
                // abandon it.
                Transition::same(self)
            }
            (State::Unavailable, Event::StartSignIn | Event::RequestNewCode) => {
                Transition::new(State::RequestingCode, [RequestCode])
            }
            (State::RequestingCode, Event::RequestNewCode) => {
                Transition::new(State::RequestingCode, [RequestCode])
            }
            (State::WaitingForApproval, Event::RequestNewCode) => {
                Transition::new(State::RequestingCode, [StopPolling, RequestCode])
            }
            (State::RequestingCode, Event::CodeIssued) => {
                Transition::new(State::WaitingForApproval, [])
            }
            (State::RequestingCode, Event::ServiceUnavailable) => {
                Transition::with_detail(State::Unavailable, SessionDetail::ServiceUnavailable, [])
            }
            (State::RequestingCode, Event::PollOffline) => {
                Transition::with_detail(State::Unavailable, SessionDetail::Offline, [])
            }
            (
                State::WaitingForApproval,
                Event::PollPending | Event::PollOffline | Event::ServiceUnavailable,
            ) => match event {
                Event::PollPending => Transition::same(self),
                Event::PollOffline => {
                    Transition::with_detail(State::Unavailable, SessionDetail::Offline, [])
                }
                _ => Transition::with_detail(
                    State::Unavailable,
                    SessionDetail::ServiceUnavailable,
                    [StopPolling],
                ),
            },
            (State::Unavailable, Event::PollPending)
                if self.detail == Some(SessionDetail::Offline) =>
            {
                Transition::new(State::WaitingForApproval, [])
            }
            (State::Unavailable, Event::PollOffline)
                if self.detail == Some(SessionDetail::Offline) =>
            {
                Transition::with_detail(State::Unavailable, SessionDetail::Offline, [])
            }
            (State::Unavailable, Event::ServiceUnavailable) => Transition::with_detail(
                State::Unavailable,
                SessionDetail::ServiceUnavailable,
                [StopPolling],
            ),
            // Approval is accepted only while this attempt is live. A late
            // answer after cancel, expiry, denial, or another sign-in is
            // ignored.
            (State::WaitingForApproval, Event::Approved { expires_at }) if expires_at > now => {
                Transition::signed_in(
                    expires_at,
                    [SessionEffect::StopPolling, SessionEffect::CloseSignInWindow],
                )
            }
            (State::Unavailable, Event::Approved { expires_at })
                if self.detail == Some(SessionDetail::Offline) && expires_at > now =>
            {
                Transition::signed_in(
                    expires_at,
                    [SessionEffect::StopPolling, SessionEffect::CloseSignInWindow],
                )
            }
            (State::WaitingForApproval, Event::Approved { .. }) => {
                Transition::new(State::Expired, [StopPolling, ClearSavedToken])
            }
            (State::Unavailable, Event::Approved { .. })
                if self.detail == Some(SessionDetail::Offline) =>
            {
                Transition::new(State::Expired, [StopPolling, ClearSavedToken])
            }
            (State::WaitingForApproval, Event::Denied) => {
                Transition::with_detail(State::Failed, SessionDetail::Denied, [StopPolling])
            }
            (
                State::RequestingCode | State::WaitingForApproval | State::Unavailable,
                Event::CodeExpired,
            ) => Transition::new(State::Expired, [StopPolling, ClearSavedToken]),
            (State::WaitingForApproval | State::Unavailable, Event::KeychainFailed) => {
                Transition::with_detail(State::Failed, SessionDetail::KeychainFailed, [StopPolling])
            }
            (State::RequestingCode | State::WaitingForApproval, Event::Cancel) => {
                Transition::new(State::SignedOut, [StopPolling, CloseSignInWindow])
            }
            (State::Unavailable, Event::Cancel) => {
                Transition::new(State::SignedOut, [StopPolling, CloseSignInWindow])
            }
            // Events that do not apply leave the current state untouched. In
            // particular a late poll cannot replace a newer session.
            _ => Transition::same(self),
        };
        debug_assert_eq!(
            transition.session.state == State::SignedIn,
            transition.session.expires_at.is_some(),
            "only a signed-in session carries an expiry"
        );
        transition
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionEvent {
    StartSignIn,
    RequestNewCode,
    CodeIssued,
    PollPending,
    PollOffline,
    Approved { expires_at: DateTime<Utc> },
    Denied,
    CodeExpired,
    ServiceUnavailable,
    ServerRejected,
    SessionExpired,
    KeychainFailed,
    KeychainUnavailable,
    Cancel,
    SignOut,
    ExistingToken { expires_at: DateTime<Utc> },
    Tick,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionEffect {
    RequestCode,
    StopPolling,
    ClearSavedToken,
    CloseSignInWindow,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transition {
    pub session: Session,
    pub effects: Vec<SessionEffect>,
}

impl Transition {
    fn new(state: SessionState, effects: impl IntoIterator<Item = SessionEffect>) -> Self {
        Self {
            session: Session {
                state,
                expires_at: None,
                detail: None,
            },
            effects: effects.into_iter().collect(),
        }
    }

    fn with_detail(
        state: SessionState,
        detail: SessionDetail,
        effects: impl IntoIterator<Item = SessionEffect>,
    ) -> Self {
        let mut transition = Self::new(state, effects);
        transition.session.detail = Some(detail);
        transition
    }

    fn to(session: Session) -> Self {
        Self {
            session,
            effects: Vec::new(),
        }
    }

    fn signed_in(
        expires_at: DateTime<Utc>,
        effects: impl IntoIterator<Item = SessionEffect>,
    ) -> Self {
        let mut transition = Self::new(SessionState::SignedIn, effects);
        transition.session.expires_at = Some(expires_at);
        transition
    }

    fn same(session: Session) -> Self {
        Self::to(session)
    }
}

#[cfg(test)]
mod tests {
    use super::{Session, SessionDetail, SessionEffect, SessionEvent, SessionState};
    use chrono::{DateTime, TimeDelta};

    fn now() -> DateTime<chrono::Utc> {
        DateTime::from_timestamp(1_800_000_000, 0).unwrap()
    }

    fn state(session: Session, event: SessionEvent) -> SessionState {
        session.apply(event, now()).session.state()
    }

    #[test]
    fn every_entry_point_starts_the_same_request() {
        let started = Session::signed_out().apply(SessionEvent::StartSignIn, now());
        assert_eq!(started.session.state(), SessionState::RequestingCode);
        assert_eq!(started.effects, [SessionEffect::RequestCode]);
    }

    #[test]
    fn duplicate_start_does_not_replace_the_visible_code() {
        let waiting = Session::signed_out()
            .apply(SessionEvent::StartSignIn, now())
            .session
            .apply(SessionEvent::CodeIssued, now());
        let duplicate = waiting
            .session
            .clone()
            .apply(SessionEvent::StartSignIn, now());
        assert_eq!(duplicate.session, waiting.session);
        assert!(duplicate.effects.is_empty());
    }

    #[test]
    fn only_new_code_replaces_a_waiting_attempt() {
        let waiting = Session::signed_out()
            .apply(SessionEvent::StartSignIn, now())
            .session
            .apply(SessionEvent::CodeIssued, now());
        let restarted = waiting.session.apply(SessionEvent::RequestNewCode, now());
        assert_eq!(restarted.session.state(), SessionState::RequestingCode);
        assert_eq!(
            restarted.effects,
            [SessionEffect::StopPolling, SessionEffect::RequestCode]
        );
    }

    #[test]
    fn approved_poll_signs_in_and_closes_the_window() {
        let expires = now() + TimeDelta::seconds(300);
        let approved = Session::signed_out()
            .apply(SessionEvent::StartSignIn, now())
            .session
            .apply(SessionEvent::CodeIssued, now())
            .session
            .apply(
                SessionEvent::Approved {
                    expires_at: expires,
                },
                now(),
            );
        assert_eq!(approved.session, Session::signed_in(expires));
        assert_eq!(
            approved.effects,
            [SessionEffect::StopPolling, SessionEffect::CloseSignInWindow]
        );
    }

    #[test]
    fn late_approval_cannot_replace_a_newer_state() {
        let signed_in = Session::signed_in(now() + TimeDelta::seconds(300));
        let late = signed_in.clone().apply(
            SessionEvent::Approved {
                expires_at: now() + TimeDelta::seconds(60),
            },
            now(),
        );
        assert_eq!(late.session, signed_in);
        assert!(late.effects.is_empty());

        let cancelled = Session::signed_out()
            .apply(SessionEvent::StartSignIn, now())
            .session
            .apply(SessionEvent::Cancel, now());
        let late = cancelled.session.clone().apply(
            SessionEvent::Approved {
                expires_at: now() + TimeDelta::seconds(300),
            },
            now(),
        );
        assert_eq!(late.session, cancelled.session);
    }

    #[test]
    fn offline_poll_keeps_the_attempt_alive_until_it_returns() {
        let waiting = Session::signed_out()
            .apply(SessionEvent::StartSignIn, now())
            .session
            .apply(SessionEvent::CodeIssued, now());
        let offline = waiting.session.apply(SessionEvent::PollOffline, now());
        assert_eq!(offline.session.state(), SessionState::Unavailable);
        assert_eq!(offline.session.detail(), Some(SessionDetail::Offline));
        assert!(offline.effects.is_empty(), "polling continues");

        let pending = offline.session.apply(SessionEvent::PollPending, now());
        assert_eq!(pending.session.state(), SessionState::WaitingForApproval);
    }

    #[test]
    fn route_unavailable_stops_the_attempt_without_signing_out_a_token() {
        let unavailable = Session::signed_out()
            .apply(SessionEvent::StartSignIn, now())
            .session
            .apply(SessionEvent::ServiceUnavailable, now());
        assert_eq!(unavailable.session.state(), SessionState::Unavailable);
        assert_eq!(
            unavailable.session.detail(),
            Some(SessionDetail::ServiceUnavailable)
        );
        assert!(unavailable.effects.is_empty());

        let signed_in = Session::signed_in(now() + TimeDelta::seconds(300));
        let still_signed_in = signed_in
            .clone()
            .apply(SessionEvent::ServiceUnavailable, now());
        assert_eq!(still_signed_in.session, signed_in);
    }

    #[test]
    fn a_keychain_that_cannot_be_read_is_not_a_live_attempt() {
        let keychain = Session::signed_out()
            .apply(SessionEvent::KeychainUnavailable, now())
            .session;
        assert_eq!(keychain.state(), SessionState::Unavailable);
        assert_eq!(keychain.detail(), Some(SessionDetail::KeychainFailed));
        assert!(!keychain.is_active());

        let waiting = Session::signed_out()
            .apply(SessionEvent::StartSignIn, now())
            .session
            .apply(SessionEvent::CodeIssued, now())
            .session;
        let stopped = waiting.apply(SessionEvent::KeychainUnavailable, now());
        assert_eq!(stopped.session.state(), SessionState::Unavailable);
        assert_eq!(stopped.effects, [SessionEffect::StopPolling]);
        assert!(!stopped.session.is_active());
    }

    #[test]
    fn denial_expiry_and_keychain_failure_are_distinct_endings() {
        let waiting = || {
            Session::signed_out()
                .apply(SessionEvent::StartSignIn, now())
                .session
                .apply(SessionEvent::CodeIssued, now())
                .session
        };
        let denied = waiting().apply(SessionEvent::Denied, now());
        assert_eq!(denied.session.state(), SessionState::Failed);
        assert_eq!(denied.session.detail(), Some(SessionDetail::Denied));
        assert_eq!(denied.effects, [SessionEffect::StopPolling]);

        let expired = waiting().apply(SessionEvent::CodeExpired, now());
        assert_eq!(expired.session.state(), SessionState::Expired);
        assert_eq!(
            expired.effects,
            [SessionEffect::StopPolling, SessionEffect::ClearSavedToken]
        );

        let keychain = waiting().apply(SessionEvent::KeychainFailed, now());
        assert_eq!(keychain.session.state(), SessionState::Failed);
        assert_eq!(
            keychain.session.detail(),
            Some(SessionDetail::KeychainFailed)
        );
    }

    #[test]
    fn cancel_and_sign_out_stop_the_attempt() {
        let waiting = || {
            Session::signed_out()
                .apply(SessionEvent::StartSignIn, now())
                .session
                .apply(SessionEvent::CodeIssued, now())
                .session
        };
        let cancelled = waiting().apply(SessionEvent::Cancel, now());
        assert_eq!(cancelled.session.state(), SessionState::SignedOut);
        assert_eq!(
            cancelled.effects,
            [SessionEffect::StopPolling, SessionEffect::CloseSignInWindow]
        );

        let signed_out = waiting().apply(SessionEvent::SignOut, now());
        assert_eq!(signed_out.session.state(), SessionState::SignedOut);
        assert_eq!(
            signed_out.effects,
            [
                SessionEffect::StopPolling,
                SessionEffect::ClearSavedToken,
                SessionEffect::CloseSignInWindow
            ]
        );
    }

    #[test]
    fn rejected_or_expired_bearer_ends_the_session() {
        let signed_in = Session::signed_in(now() + TimeDelta::seconds(300));
        let rejected = signed_in.apply(SessionEvent::ServerRejected, now());
        assert_eq!(rejected.session.state(), SessionState::SignedOut);
        assert!(rejected.effects.contains(&SessionEffect::ClearSavedToken));

        let expiring = Session::signed_in(now() + TimeDelta::seconds(1));
        let expired = expiring.apply(SessionEvent::Tick, now() + TimeDelta::seconds(1));
        assert_eq!(expired.session.state(), SessionState::Expired);
        assert_eq!(expired.effects, [SessionEffect::ClearSavedToken]);
    }

    #[test]
    fn a_signed_in_session_stays_signed_in_until_its_expiry() {
        let expires = now() + TimeDelta::seconds(300);
        let signed_in = Session::signed_in(expires);
        let early = signed_in
            .clone()
            .apply(SessionEvent::Tick, now() + TimeDelta::seconds(299));
        assert_eq!(early.session, signed_in);
        assert!(early.effects.is_empty());
    }

    #[test]
    fn an_old_saved_record_is_expired_not_signed_in() {
        let found = Session::signed_out().apply(
            SessionEvent::ExistingToken {
                expires_at: now() - TimeDelta::seconds(1),
            },
            now(),
        );
        assert_eq!(found.session.state(), SessionState::Expired);
        assert_eq!(found.effects, [SessionEffect::ClearSavedToken]);
    }

    #[test]
    fn unhandled_events_leave_the_session_untouched() {
        let signed_out = Session::signed_out();
        assert_eq!(
            state(signed_out.clone(), SessionEvent::Denied),
            SessionState::SignedOut
        );
        assert_eq!(
            state(signed_out.clone(), SessionEvent::CodeExpired),
            SessionState::SignedOut
        );
        assert_eq!(
            state(
                signed_out,
                SessionEvent::Approved {
                    expires_at: now() + TimeDelta::seconds(60),
                }
            ),
            SessionState::SignedOut
        );
    }
}
