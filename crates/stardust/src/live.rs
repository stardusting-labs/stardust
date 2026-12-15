//! State shared by the tray, the windows, and the check timer: the latest
//! check, the monitor scale, and, with the newer features on, the ORBIT
//! connection and the requests the check timer carries out on its next tick.

use chrono::{DateTime, Utc};
use stardust_core::connect::FlowPhase;
use stardust_core::delivery::{outcome_of_record, DeliveryBoard, Outcome};
use stardust_core::delivery_log::{DeliveryKind, DeliveryLog};
use stardust_core::pet::ObservedCheck;
use stardust_core::session_state::{Session, SessionEffect, SessionEvent, Transition};
use std::path::Path;
use std::sync::{Arc, Mutex};

/// "Send test" requests waiting at once. More clicks are dropped.
const MAX_PENDING_TESTS: usize = 16;

#[derive(Clone)]
pub struct LivePet {
    inner: Arc<Mutex<Inner>>,
}

struct Inner {
    observed: ObservedCheck,
    scale_factor: f64,
    phase: FlowPhase,
    session: Option<Session>,
    signed_in: Option<bool>,
    connect_requested: bool,
    tests: Vec<String>,
    sign_out: Option<SignOutTicket>,
    delivery: DeliveryBoard,
    delivery_log: Option<DeliveryLog>,
    /// The fields below are used only with the launch sign-in window on.
    cancel_requested: bool,
    attempt: u64,
    session_until: Option<DateTime<Utc>>,
    sign_in_window_open: bool,
    clear_token_requested: bool,
    demo: bool,
}

/// What the check timer should do about the device sign-in on this tick. It
/// handles `cancel` first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlowRequests {
    pub cancel: bool,
    /// Start a flow, stamped with this attempt number.
    pub connect: Option<u64>,
}

/// A sign-out from the settings window, finished by the check timer: it
/// deletes the keychain record again in case a running check saved one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignOutTicket;

impl LivePet {
    pub fn new(scale_factor: f64) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                observed: ObservedCheck::Waiting,
                scale_factor: finite_scale(scale_factor),
                phase: FlowPhase::Idle,
                session: None,
                signed_in: None,
                connect_requested: false,
                tests: Vec::new(),
                sign_out: None,
                delivery: DeliveryBoard::default(),
                delivery_log: None,
                cancel_requested: false,
                attempt: 0,
                session_until: None,
                sign_in_window_open: false,
                clear_token_requested: false,
                demo: false,
            })),
        }
    }

    pub fn observed(&self) -> ObservedCheck {
        self.lock().observed
    }

    pub fn set_observed(&self, observed: ObservedCheck) {
        self.lock().observed = observed;
    }

    pub fn scale_factor(&self) -> f64 {
        self.lock().scale_factor
    }

    pub fn set_scale_factor(&self, scale_factor: f64) {
        if scale_factor.is_finite() && scale_factor > 0.0 {
            self.lock().scale_factor = scale_factor;
        }
    }

    /// Where the device sign-in on the check timer stands.
    pub fn phase(&self) -> FlowPhase {
        self.lock().phase.clone()
    }

    pub fn set_phase(&self, phase: FlowPhase) {
        self.lock().phase = phase;
    }

    /// The shared session, once an entry point has established it.
    pub fn session(&self) -> Option<Session> {
        self.lock().session.clone()
    }

    pub fn set_session(&self, session: Session) {
        let mut inner = self.lock();
        inner.session = Some(session);
        sync_session_locked(&mut inner);
    }

    /// Feed every entry point through the same transition function.
    pub fn apply_session(&self, event: SessionEvent, now: DateTime<Utc>) -> Transition {
        let mut inner = self.lock();
        let current = inner.session.take().unwrap_or_else(Session::signed_out);
        let transition = current.apply(event, now);
        inner.session = Some(transition.session.clone());
        if transition.effects.contains(&SessionEffect::ClearSavedToken) {
            inner.clear_token_requested = true;
        }
        sync_session_locked(&mut inner);
        transition
    }

    /// Read the session at `now`, letting the machine notice expiry.
    pub fn session_at(&self, now: DateTime<Utc>) -> Option<Session> {
        let mut inner = self.lock();
        let current = inner.session.clone()?;
        let transition = current.apply(SessionEvent::Tick, now);
        if transition.effects.contains(&SessionEffect::ClearSavedToken) {
            inner.clear_token_requested = true;
        }
        inner.session = Some(transition.session);
        sync_session_locked(&mut inner);
        inner.session.clone()
    }

    pub fn take_clear_token_request(&self) -> bool {
        std::mem::take(&mut self.lock().clear_token_requested)
    }

    /// A token is saved, as far as the last sign-in, sign-out, or check
    /// knows. `None` until one of them, or the window at start, tells:
    /// without a window nothing reads the keychain just to fill this in.
    pub fn signed_in(&self) -> Option<bool> {
        self.lock().signed_in
    }

    pub fn set_signed_in(&self, signed_in: bool) {
        let mut inner = self.lock();
        inner.signed_in = Some(signed_in);
        if signed_in {
            let expires_at = inner.session_until.unwrap_or(DateTime::<Utc>::MAX_UTC);
            inner.session = Some(Session::signed_in(expires_at));
        } else {
            inner.session_until = None;
            inner.session = Some(Session::signed_out());
        }
    }

    /// Ask the check timer to start the device sign-in.
    pub fn request_connect(&self) {
        self.lock().connect_requested = true;
    }

    /// Ask the check timer to drop the device sign-in. This also clears a
    /// connect request still waiting. The timer handles a cancel first, so
    /// open then cancel starts nothing.
    pub fn request_cancel(&self) {
        let mut inner = self.lock();
        inner.cancel_requested = true;
        inner.connect_requested = false;
    }

    /// Start a new attempt of the sign-in window: end any code still being
    /// polled and ask for a new one. The window keeps the number returned here
    /// and ignores updates from older attempts.
    ///
    /// One lock, paired with [`LivePet::take_flow_requests`], so the timer
    /// never sees the connect without the cancel. It would start a flow, then
    /// drop it, and the window would show a code nobody is polling.
    pub fn request_new_sign_in(&self) -> u64 {
        let mut inner = self.lock();
        inner.attempt = inner.attempt.wrapping_add(1);
        inner.cancel_requested = true;
        inner.connect_requested = true;
        inner.attempt
    }

    pub fn current_attempt(&self) -> u64 {
        self.lock().attempt
    }

    /// The waiting cancel and connect requests, taken together.
    pub fn take_flow_requests(&self) -> FlowRequests {
        let mut inner = self.lock();
        let cancel = std::mem::take(&mut inner.cancel_requested);
        let connect = std::mem::take(&mut inner.connect_requested).then_some(inner.attempt);
        FlowRequests { cancel, connect }
    }

    /// When the saved record stops being usable. `None` is no known end. The
    /// tray compares this with the clock, because a token with no refresh
    /// token lapses long before the next check would notice.
    pub fn note_session(&self, until: Option<DateTime<Utc>>) {
        let mut inner = self.lock();
        inner.session_until = until;
        if let Some(session) = &inner.session {
            if session.is_signed_in() {
                let expires_at = until.unwrap_or(DateTime::<Utc>::MAX_UTC);
                inner.session = Some(Session::signed_in(expires_at));
            }
        }
    }

    /// [`LivePet::signed_in`], also counting a record that has since lapsed
    /// as signed out. The machine's `Tick` makes that decision.
    pub fn signed_in_at(&self, now: DateTime<Utc>) -> Option<bool> {
        let mut inner = self.lock();
        let known = inner.signed_in?;
        let Some(current) = inner.session.clone() else {
            return Some(known && inner.session_until.is_none_or(|until| until > now));
        };
        let transition = current.apply(SessionEvent::Tick, now);
        if transition.effects.contains(&SessionEffect::ClearSavedToken) {
            inner.clear_token_requested = true;
        }
        inner.session = Some(transition.session);
        sync_session_locked(&mut inner);
        Some(inner.session.as_ref().is_some_and(Session::is_signed_in))
    }

    pub fn set_sign_in_window_open(&self, open: bool) {
        self.lock().sign_in_window_open = open;
    }

    /// The sign-in window is open or a device sign-in is running.
    pub fn sign_in_active(&self) -> bool {
        let inner = self.lock();
        inner.sign_in_window_open
            || inner.phase != FlowPhase::Idle
            || inner.session.as_ref().is_some_and(Session::is_active)
    }

    pub fn set_demo(&self, demo: bool) {
        self.lock().demo = demo;
    }

    pub fn demo(&self) -> bool {
        self.lock().demo
    }

    /// Ask the check timer to post the test message to integration `id`.
    /// A second click before the first is handled does nothing.
    pub fn request_test(&self, id: &str) {
        let mut inner = self.lock();
        if inner.demo {
            return;
        }
        if inner.tests.len() < MAX_PENDING_TESTS && !inner.tests.iter().any(|queued| queued == id) {
            inner.tests.push(id.to_string());
        }
    }

    pub fn take_tests(&self) -> Vec<String> {
        std::mem::take(&mut self.lock().tests)
    }

    /// Hand a sign-out to the check timer. The caller deletes the keychain copy
    /// first.
    pub fn queue_sign_out(&self) {
        self.lock().sign_out = Some(SignOutTicket);
    }

    pub fn take_sign_out(&self) -> Option<SignOutTicket> {
        self.lock().sign_out.take()
    }

    /// The last delivery result per integration, with the panel on.
    pub fn delivery(&self) -> DeliveryBoard {
        self.lock().delivery.clone()
    }

    pub fn record_delivery(&self, id: &str, outcome: Outcome) {
        self.lock().delivery.record(id, outcome);
    }

    pub fn set_delivery_log(&self, log: DeliveryLog) {
        let mut inner = self.lock();
        for (id, record) in log.latest_by_destination() {
            let record = match record.kind {
                DeliveryKind::Test => log
                    .last_alert_for_generation(&id, &record.destination_generation)
                    .filter(|alert| outcome_of_record(alert) == Outcome::RetryPending)
                    .unwrap_or(record),
                DeliveryKind::Alert | DeliveryKind::State => record,
            };
            inner.delivery.record(&id, outcome_of_record(&record));
        }
        inner.delivery_log = Some(log);
    }

    pub fn delivery_log(&self) -> Option<DeliveryLog> {
        self.lock().delivery_log.clone()
    }

    /// Forget a result that no longer says anything, as when the user turns
    /// an integration back on after it was switched off.
    pub fn clear_delivery(&self, id: &str) {
        self.lock().delivery.clear(id);
    }

    pub fn clear_saved_gone(&self, config_path: &Path, id: &str) {
        self.clear_delivery(id);
        let log = self.delivery_log().or_else(|| {
            DeliveryLog::open(DeliveryLog::next_to_config(config_path))
                .map_err(|err| eprintln!("stardust: could not open delivery log: {err}"))
                .ok()
        });
        if let Some(log) = log {
            if let Err(err) = log.clear_gone(id) {
                eprintln!("stardust: could not clear delivery history: {err}");
            }
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|err| err.into_inner())
    }
}

fn sync_session_locked(inner: &mut Inner) {
    let Some(session) = &inner.session else {
        return;
    };
    match session.state() {
        stardust_core::session_state::SessionState::SignedIn => {
            inner.signed_in = Some(true);
            inner.session_until = session.expires_at();
        }
        stardust_core::session_state::SessionState::SignedOut => {
            inner.signed_in = Some(false);
            inner.session_until = None;
        }
        stardust_core::session_state::SessionState::Expired => {
            inner.signed_in = Some(false);
            inner.session_until = session.expires_at();
        }
        stardust_core::session_state::SessionState::Unavailable
        | stardust_core::session_state::SessionState::Failed => {
            inner.signed_in = Some(false);
        }
        stardust_core::session_state::SessionState::RequestingCode
        | stardust_core::session_state::SessionState::WaitingForApproval => {}
    }
}

fn finite_scale(scale_factor: f64) -> f64 {
    if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::LivePet;

    #[test]
    fn requests_are_taken_once_and_tests_are_not_queued_twice() {
        let live = LivePet::new(1.0);
        let none = super::FlowRequests {
            cancel: false,
            connect: None,
        };
        assert_eq!(live.take_flow_requests(), none);
        live.request_connect();
        live.request_connect();
        assert!(live.take_flow_requests().connect.is_some());
        assert_eq!(live.take_flow_requests().connect, None);
        live.request_test("ops");
        live.request_test("ops");
        live.request_test("pd");
        assert_eq!(live.take_tests(), ["ops", "pd"]);
        assert!(live.take_tests().is_empty());
        for index in 0..40 {
            live.request_test(&format!("id-{index}"));
        }
        assert_eq!(live.take_tests().len(), super::MAX_PENDING_TESTS);
    }

    #[test]
    fn a_demo_never_queues_a_test_send() {
        let live = LivePet::new(1.0);
        live.set_demo(true);
        live.request_test("ops");
        assert!(live.take_tests().is_empty());
    }

    #[test]
    fn a_queued_sign_out_is_taken_once() {
        let live = LivePet::new(1.0);
        assert!(live.take_sign_out().is_none());
        live.queue_sign_out();
        assert_eq!(live.take_sign_out(), Some(super::SignOutTicket));
        assert!(live.take_sign_out().is_none());
    }

    #[test]
    fn delivery_results_are_kept_per_integration_until_cleared() {
        use stardust_core::delivery::Outcome;
        let live = LivePet::new(1.0);
        assert_eq!(live.delivery().get("ops"), None);
        live.record_delivery("ops", Outcome::RetryPending);
        live.clone().record_delivery("ops", Outcome::Delivered);
        assert_eq!(live.delivery().get("ops"), Some(Outcome::Delivered));
        live.clear_delivery("ops");
        assert_eq!(live.delivery().get("ops"), None);
    }

    #[test]
    fn the_panel_starts_with_the_last_saved_delivery_results() {
        use stardust_core::delivery::Outcome;
        use stardust_core::delivery_log::{DeliveryLog, DeliveryReason, RetryPolicy};

        let now = chrono::Utc::now();
        let log = DeliveryLog::in_memory();
        let stardust_core::delivery_log::Begin::Send { id, .. } =
            log.begin_test("ops", now).unwrap()
        else {
            panic!("first test should send");
        };
        log.finish(&id, Ok(()), now, RetryPolicy::once()).unwrap();
        log.record_skip("quiet", DeliveryReason::QuietHours, now)
            .unwrap();
        let live = LivePet::new(1.0);
        live.set_delivery_log(log);
        assert_eq!(live.delivery().get("ops"), Some(Outcome::TestSent));
        assert_eq!(
            live.delivery().get("quiet"),
            Some(Outcome::HeldByQuietHours)
        );
        assert!(live.delivery_log().is_some());
    }

    #[test]
    fn a_later_test_result_does_not_hide_a_pending_alert_retry_after_restart() {
        use stardust_core::api::Severity;
        use stardust_core::delivery::Outcome;
        use stardust_core::delivery_log::{DeliveryLog, RetryPolicy};
        use stardust_core::sink::SinkError;

        let now = chrono::Utc::now();
        let log = DeliveryLog::in_memory();
        let stardust_core::delivery_log::Begin::Send { id, .. } = log
            .begin_alert(
                "ops",
                "alert-a",
                Severity::High,
                now,
                RetryPolicy::default(),
            )
            .unwrap()
        else {
            panic!("first alert attempt should send");
        };
        log.finish(
            &id,
            Err(SinkError::Unreachable),
            now,
            RetryPolicy::default(),
        )
        .unwrap();
        let stardust_core::delivery_log::Begin::Send { id, .. } = log
            .begin_test("ops", now + chrono::Duration::seconds(1))
            .unwrap()
        else {
            panic!("the test should send");
        };
        log.finish(
            &id,
            Ok(()),
            now + chrono::Duration::seconds(1),
            RetryPolicy::once(),
        )
        .unwrap();

        let live = LivePet::new(1.0);
        live.set_delivery_log(log);

        assert_eq!(live.delivery().get("ops"), Some(Outcome::RetryPending));
    }

    #[test]
    fn open_then_cancel_starts_nothing_and_cancel_then_open_starts_one() {
        use super::FlowRequests;
        let live = LivePet::new(1.0);
        let none = FlowRequests {
            cancel: false,
            connect: None,
        };
        assert_eq!(live.take_flow_requests(), none);

        assert_eq!(live.request_new_sign_in(), 1);
        live.request_cancel();
        assert_eq!(
            live.take_flow_requests(),
            FlowRequests {
                cancel: true,
                connect: None
            },
            "the cancel cleared the waiting open"
        );
        assert_eq!(live.take_flow_requests(), none);

        live.request_cancel();
        assert_eq!(live.request_new_sign_in(), 2);
        assert_eq!(
            live.take_flow_requests(),
            FlowRequests {
                cancel: true,
                connect: Some(2)
            },
            "both are taken together, numbered with the newest attempt"
        );
        assert_eq!(live.take_flow_requests(), none);
    }

    #[test]
    fn a_lapsed_record_reads_as_signed_out_without_another_look_at_the_keychain() {
        let live = LivePet::new(1.0);
        let now = chrono::Utc::now();
        assert_eq!(live.signed_in_at(now), None, "not known yet");
        live.set_signed_in(true);
        assert_eq!(live.signed_in_at(now), Some(true), "no known end");
        live.note_session(Some(now + chrono::TimeDelta::seconds(60)));
        assert_eq!(live.signed_in_at(now), Some(true));
        assert_eq!(
            live.signed_in_at(now + chrono::TimeDelta::seconds(60)),
            Some(false)
        );
        assert_eq!(
            live.signed_in(),
            Some(false),
            "the shared answer is signed out"
        );
        live.set_signed_in(false);
        assert_eq!(live.signed_in_at(now), Some(false));
    }

    #[test]
    fn every_surface_reads_the_same_session_transition() {
        use stardust_core::session_state::{Session, SessionEvent, SessionState};

        let now = chrono::Utc::now();
        let live = LivePet::new(1.0);
        live.set_session(Session::signed_out());
        assert_eq!(live.signed_in_at(now), Some(false));

        let started = live.apply_session(SessionEvent::StartSignIn, now);
        assert_eq!(started.session.state(), SessionState::RequestingCode);
        assert_eq!(
            started.effects,
            [stardust_core::session_state::SessionEffect::RequestCode]
        );
        assert_eq!(
            live.apply_session(SessionEvent::CodeIssued, now)
                .session
                .state(),
            SessionState::WaitingForApproval
        );

        let expires = now + chrono::TimeDelta::seconds(60);
        let approved = live.apply_session(
            SessionEvent::Approved {
                expires_at: expires,
            },
            now,
        );
        assert_eq!(approved.session, Session::signed_in(expires));
        assert_eq!(live.signed_in(), Some(true));
        assert_eq!(live.signed_in_at(now), Some(true));
        assert_eq!(
            live.signed_in_at(expires),
            Some(false),
            "the tray and settings see the same expiry"
        );
        assert!(live.take_clear_token_request());
        assert!(!live.take_clear_token_request());
    }

    #[test]
    fn sign_out_wins_in_the_shared_session() {
        use stardust_core::session_state::{Session, SessionEvent, SessionState};

        let now = chrono::Utc::now();
        let live = LivePet::new(1.0);
        live.set_session(Session::signed_in(now + chrono::TimeDelta::seconds(60)));
        let out = live.apply_session(SessionEvent::SignOut, now);
        assert_eq!(out.session.state(), SessionState::SignedOut);
        assert_eq!(live.signed_in(), Some(false));
        assert!(live.take_clear_token_request());
    }

    #[test]
    fn a_sign_in_is_active_while_the_window_is_open_or_a_flow_is_running() {
        use stardust_core::connect::FlowPhase;
        let live = LivePet::new(1.0);
        assert!(!live.sign_in_active());
        live.set_sign_in_window_open(true);
        assert!(live.sign_in_active());
        live.set_sign_in_window_open(false);
        assert!(!live.sign_in_active());
        live.set_phase(FlowPhase::Waiting {
            user_code: "ABCD-EFGH".to_string(),
        });
        assert!(live.sign_in_active());
        live.set_phase(FlowPhase::Idle);
        assert!(!live.sign_in_active());
    }
}
