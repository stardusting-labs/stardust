//! Launch sign-in window model.
//!
//! The window is drawn by the app. This module owns its states, rows, wording,
//! keys, and clicks, so the behaviour is testable without a display. It is used
//! only with the `launch-sign-in-window` feature on.
//!
//! The device flow itself stays on the check timer. This model only shows where
//! the flow stands, and holds a user code and two addresses, none of them a
//! secret. The device code and the tokens never reach it.

use crate::api::OrbitError;
use crate::connect::IssuedCode;
use crate::i18n::{tr, Language, Msg};
use crate::session_state::{Session, SessionEvent};
use crate::settings::Key;
use crate::token::{TokenError, TokenStore};
use chrono::{DateTime, Utc};
use std::time::{Duration, Instant};

/// Widest line, in bitmap cells. Letters are drawn at a fixed width and cut
/// off at the column limit, so every line is made to fit.
pub const COLUMNS: usize = 52;
/// Lines in the tallest state with an ordinary host. See
/// [`SignInModel::max_lines`].
const BASE_LINES: usize = 20;
/// Keys and clicks wait this long after the window opens or its state changes,
/// so a held key, a stray Enter at login, or the second half of a double click
/// does not act on a row the user has not seen yet.
const INPUT_GUARD: Duration = Duration::from_millis(500);
const SIGNED_IN_CLOSES_AFTER: Duration = Duration::from_secs(2);

/// What the keychain holds at launch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionRead {
    /// A live token. `until` is when it expires.
    Usable {
        until: Option<DateTime<Utc>>,
    },
    Missing,
    /// The keychain could not be read. A corrupt record is not this: a new
    /// sign-in overwrites it, so it counts as [`SessionRead::Missing`].
    Unreadable,
    /// This computer has no keychain service.
    Unavailable,
}

pub fn read_session(store: &dyn TokenStore, now: DateTime<Utc>) -> SessionRead {
    match store.load(now) {
        Ok(Some(token)) => SessionRead::Usable {
            until: Some(token.expires_at()),
        },
        Err(TokenError::Keychain) => SessionRead::Unreadable,
        Err(TokenError::KeychainUnavailable) => SessionRead::Unavailable,
        Ok(None) | Err(_) => SessionRead::Missing,
    }
}

pub fn session_from_read(read: SessionRead, now: DateTime<Utc>) -> Session {
    match read {
        SessionRead::Usable { until: Some(until) } => {
            Session::signed_out()
                .apply(SessionEvent::ExistingToken { expires_at: until }, now)
                .session
        }
        SessionRead::Usable { until: None } => Session::signed_in(DateTime::<Utc>::MAX_UTC),
        SessionRead::Missing => Session::signed_out(),
        SessionRead::Unreadable | SessionRead::Unavailable => {
            Session::signed_out()
                .apply(SessionEvent::KeychainUnavailable, now)
                .session
        }
    }
}

/// What a launch opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchWindow {
    None,
    SignIn,
    KeychainUnreadable,
    KeychainUnavailable,
}

/// The launch rule. `--headless` and a machine with no display never reach it.
pub fn opens_at_launch(flag: bool, session: SessionRead) -> LaunchWindow {
    if !flag {
        return LaunchWindow::None;
    }
    match session {
        SessionRead::Usable { .. } => LaunchWindow::None,
        SessionRead::Missing => LaunchWindow::SignIn,
        SessionRead::Unreadable => LaunchWindow::KeychainUnreadable,
        SessionRead::Unavailable => LaunchWindow::KeychainUnavailable,
    }
}

/// Why a sign-in stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignInEnd {
    Denied,
    Expired,
    Offline,
    Unavailable,
    KeychainFailed,
    KeychainUnavailable,
}

impl SignInEnd {
    pub fn from_error(err: &OrbitError) -> Self {
        match err {
            OrbitError::Denied => Self::Denied,
            OrbitError::Expired => Self::Expired,
            OrbitError::Unreachable => Self::Offline,
            OrbitError::FeatureOff
            | OrbitError::Unauthorized
            | OrbitError::Response
            | OrbitError::Refused
            | OrbitError::ServerBase => Self::Unavailable,
        }
    }

    pub fn from_keychain_error(err: &TokenError) -> Self {
        match err {
            TokenError::KeychainUnavailable => Self::KeychainUnavailable,
            _ => Self::KeychainFailed,
        }
    }

    pub fn message(self, language: Language) -> &'static str {
        tr(
            language,
            match self {
                Self::Denied => Msg::SignInDeniedHeading,
                Self::Expired => Msg::SignInExpired,
                Self::Offline => Msg::SignInOffline,
                Self::Unavailable => Msg::SignInUnavailable,
                Self::KeychainFailed => Msg::SignInKeychainFailed,
                Self::KeychainUnavailable => Msg::SignInKeychainUnavailable,
            },
        )
    }

    /// The large heading in the new one-message layout.
    fn heading(self, language: Language) -> &'static str {
        tr(
            language,
            match self {
                Self::Denied => Msg::SignInDeniedHeading,
                Self::Expired => Msg::SignInExpired,
                Self::Offline => Msg::SignInOffline,
                Self::Unavailable => Msg::SignInUnavailableHeading,
                Self::KeychainFailed => Msg::SignInKeychainFailedHeading,
                Self::KeychainUnavailable => Msg::SignInKeychainUnavailable,
            },
        )
    }

    /// The one short explanation below the heading.
    fn detail(self, language: Language) -> &'static str {
        tr(
            language,
            match self {
                Self::Denied => Msg::SignInDeniedDetail,
                Self::Expired => Msg::SignInExpired,
                Self::Offline => Msg::SignInOfflineDetail,
                Self::Unavailable => Msg::SignInUnavailableDetail,
                Self::KeychainFailed => Msg::SignInKeychainFailedDetail,
                Self::KeychainUnavailable => Msg::SignInKeychainUnavailableDetail,
            },
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignInRow {
    Open,
    Copy,
    Cancel,
    TryAgain,
    NewCode,
    NotNow,
    Close,
}

/// A short remark under the status lines, after the user chose a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Note {
    BrowserFailed,
    Copied,
    CopyFailed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    Requesting,
    Waiting {
        code: IssuedCode,
        expires_at: Instant,
        reconnecting: bool,
        note: Option<Note>,
    },
    SignedIn {
        closes_at: Instant,
    },
    Ended(SignInEnd),
    KeychainUnreadable,
    KeychainUnavailable,
}

/// What a key or a click asks the app to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignInAction {
    None,
    /// Focus moved; redraw only.
    Moved,
    /// Open this page. It is https on the configured host.
    Open(String),
    Copy(String),
    /// Ask for a new code.
    Restart,
    /// Close the window, and stop any sign-in still running.
    Close,
}

/// What a timer tick did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    Idle,
    /// Redraw this window. The tray is not touched.
    Changed,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignInLineKind {
    Title,
    Info,
    /// Secondary status that stays on one line and uses the quiet text style.
    Quiet,
    /// Drawn large, across this line and the [`SignInLineKind::CodeGap`] below.
    Code,
    CodeGap,
    Row(SignInRow),
    Hint,
    Blank,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignInLine {
    pub kind: SignInLineKind,
    pub text: String,
    pub focused: bool,
    /// Draw the focus ring only after keyboard use, never after a mouse click.
    pub show_focus: bool,
}

impl SignInLine {
    fn new(kind: SignInLineKind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
            focused: false,
            show_focus: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignInModel {
    stage: Stage,
    focus: usize,
    /// The HelloOrbit host, without a scheme.
    host: String,
    input_after: Instant,
    /// Focus rings are for keyboard use only. A pointer action clears this.
    show_focus: bool,
    /// The lifetime the server gave this code, used when it expires.
    code_lifetime: Option<Duration>,
}

impl SignInModel {
    /// The window opens asking HelloOrbit for a code.
    pub fn requesting(host: impl Into<String>, now: Instant) -> Self {
        Self {
            stage: Stage::Requesting,
            focus: 0,
            host: host.into(),
            input_after: now + INPUT_GUARD,
            show_focus: false,
            code_lifetime: None,
        }
    }

    /// The window opens saying the keychain could not be read.
    pub fn keychain_unreadable(host: impl Into<String>, now: Instant) -> Self {
        Self {
            stage: Stage::KeychainUnreadable,
            focus: 0,
            host: host.into(),
            input_after: now + INPUT_GUARD,
            show_focus: false,
            code_lifetime: None,
        }
    }

    /// The window opens saying this computer has no keychain service.
    pub fn keychain_unavailable(host: impl Into<String>, now: Instant) -> Self {
        Self {
            stage: Stage::KeychainUnavailable,
            focus: 0,
            host: host.into(),
            input_after: now + INPUT_GUARD,
            show_focus: false,
            code_lifetime: None,
        }
    }

    fn enter(&mut self, stage: Stage, now: Instant) {
        self.stage = stage;
        self.focus = 0;
        self.input_after = now + INPUT_GUARD;
    }

    /// Try again and Get a new code always ask for a new code.
    pub fn start_over(&mut self, now: Instant) {
        self.enter(Stage::Requesting, now);
    }

    /// Once the token is saved the window stays signed in: a code or an ending
    /// that arrives after that belongs to an attempt that no longer matters.
    fn is_signed_in(&self) -> bool {
        matches!(self.stage, Stage::SignedIn { .. })
    }

    pub fn on_code(&mut self, code: IssuedCode, lifetime: Duration, now: Instant) {
        if self.is_signed_in() {
            return;
        }
        self.code_lifetime = Some(lifetime);
        self.enter(
            Stage::Waiting {
                code,
                expires_at: now + lifetime,
                reconnecting: false,
                note: None,
            },
            now,
        );
    }

    pub fn on_end(&mut self, end: SignInEnd, now: Instant) {
        // The countdown may have got there first. Keep the focus where it is.
        if self.stage != Stage::Ended(end) && !self.is_signed_in() {
            self.enter(Stage::Ended(end), now);
        }
    }

    pub fn on_signed_in(&mut self, now: Instant) {
        self.enter(
            Stage::SignedIn {
                closes_at: now + SIGNED_IN_CLOSES_AFTER,
            },
            now,
        );
    }

    /// The last poll reached HelloOrbit, or did not. Only for the code on screen;
    /// returns whether anything changed.
    pub fn on_connection(&mut self, user_code: &str, reachable: bool) -> bool {
        if let Stage::Waiting {
            code, reconnecting, ..
        } = &mut self.stage
        {
            if code.user_code == user_code && *reconnecting == reachable {
                *reconnecting = !reachable;
                return true;
            }
        }
        false
    }

    pub fn is_keychain_unreadable(&self) -> bool {
        self.stage == Stage::KeychainUnreadable
    }

    pub fn note_browser_failed(&mut self) {
        self.set_note(Note::BrowserFailed);
    }

    pub fn note_copied(&mut self, copied: bool) {
        self.set_note(if copied {
            Note::Copied
        } else {
            Note::CopyFailed
        });
    }

    fn set_note(&mut self, value: Note) {
        if let Stage::Waiting { note, .. } = &mut self.stage {
            *note = Some(value);
        }
    }

    /// A pointer went down in the window, including on empty space. Keyboard
    /// focus stays where it is, but its ring belongs to keyboard use only.
    pub fn pointer_down(&mut self) {
        self.show_focus = false;
    }

    /// Moves to Expired when the countdown ends, without waiting for the check
    /// timer, which can be busy for a long time.
    pub fn tick(&mut self, now: Instant) -> Tick {
        match &self.stage {
            Stage::Waiting { expires_at, .. } if now >= *expires_at => {
                self.enter(Stage::Ended(SignInEnd::Expired), now);
                Tick::Changed
            }
            Stage::Waiting { .. } => Tick::Idle,
            Stage::SignedIn { closes_at } if now >= *closes_at => Tick::Close,
            _ => Tick::Idle,
        }
    }

    /// When [`SignInModel::tick`] has something to do: the code expires, or
    /// the signed-in window closes. The code has no on-screen countdown, so
    /// nothing wakes the window once a second.
    pub fn next_wake(&self, now: Instant) -> Option<Instant> {
        match &self.stage {
            Stage::Waiting { expires_at, .. } => Some((*expires_at).max(now)),
            Stage::SignedIn { closes_at } => Some(*closes_at),
            _ => None,
        }
    }

    /// Rows for this state. Open is there only when a page may be opened.
    pub fn rows(&self) -> Vec<SignInRow> {
        match &self.stage {
            Stage::Requesting => vec![SignInRow::Cancel],
            Stage::Waiting { code, .. } => {
                let mut rows = Vec::with_capacity(2);
                if code.open_url.is_some() {
                    rows.push(SignInRow::Open);
                }
                rows.push(SignInRow::Copy);
                rows
            }
            Stage::SignedIn { .. } => vec![SignInRow::Close],
            Stage::Ended(SignInEnd::Expired) => vec![SignInRow::NewCode],
            Stage::Ended(SignInEnd::KeychainUnavailable) | Stage::KeychainUnavailable => {
                vec![SignInRow::Close]
            }
            Stage::Ended(_) | Stage::KeychainUnreadable => vec![SignInRow::TryAgain],
        }
    }

    /// Nothing is focused while asking for a code. Cancel is the only row then,
    /// and asking can take ten seconds, so a second Enter from someone who sees
    /// nothing happening must not end the attempt. Esc and a click still do.
    fn has_focus(&self) -> bool {
        !matches!(self.stage, Stage::Requesting)
    }

    pub fn focused(&self) -> Option<SignInRow> {
        if !self.has_focus() {
            return None;
        }
        self.rows().get(self.focus).copied()
    }

    /// The most lines this window can draw, so it is sized once and does not
    /// jump between states. A host too long for its usual two lines adds to it.
    pub fn max_lines(&self) -> usize {
        BASE_LINES + wrap_words(&self.host, COLUMNS).len().saturating_sub(2)
    }

    /// `repeat` keys are ignored by the caller, which has them from the
    /// platform. Everything else goes through here.
    pub fn handle_key(&mut self, key: Key, now: Instant) -> SignInAction {
        if now < self.input_after {
            return SignInAction::None;
        }
        self.show_focus = true;
        let count = self.rows().len();
        match key {
            Key::Escape => SignInAction::Close,
            Key::Activate => match self.focused() {
                Some(row) => self.activate(row),
                None => SignInAction::None,
            },
            Key::Left | Key::Right => SignInAction::None,
            _ if !self.has_focus() => SignInAction::None,
            Key::Up | Key::BackTab => {
                self.focus = (self.focus + count - 1) % count;
                SignInAction::Moved
            }
            Key::Down | Key::Tab => {
                self.focus = (self.focus + 1) % count;
                SignInAction::Moved
            }
            Key::Home => {
                self.focus = 0;
                SignInAction::Moved
            }
            Key::End => {
                self.focus = count - 1;
                SignInAction::Moved
            }
        }
    }

    /// A click on line `line_index` of [`SignInModel::lines`] focuses that row
    /// and chooses it. Other lines do nothing.
    pub fn click(&mut self, line_index: usize, now: Instant) -> SignInAction {
        if now < self.input_after {
            return SignInAction::None;
        }
        self.show_focus = false;
        let lines = self.lines(now, Language::English);
        let Some(SignInLineKind::Row(row)) = lines.get(line_index).map(|line| line.kind) else {
            return SignInAction::None;
        };
        if let Some(at) = self.rows().iter().position(|candidate| *candidate == row) {
            self.focus = at;
        }
        self.activate(row)
    }

    fn activate(&self, row: SignInRow) -> SignInAction {
        match row {
            SignInRow::Open => match &self.stage {
                Stage::Waiting { code, .. } => code
                    .open_url
                    .clone()
                    .map_or(SignInAction::None, SignInAction::Open),
                _ => SignInAction::None,
            },
            SignInRow::Copy => match &self.stage {
                Stage::Waiting { code, .. } => SignInAction::Copy(code.user_code.clone()),
                _ => SignInAction::None,
            },
            SignInRow::TryAgain | SignInRow::NewCode => SignInAction::Restart,
            SignInRow::Cancel | SignInRow::NotNow | SignInRow::Close => SignInAction::Close,
        }
    }

    pub fn lines(&self, _now: Instant, language: Language) -> Vec<SignInLine> {
        let mut lines = vec![SignInLine::new(
            SignInLineKind::Title,
            tr(language, Msg::SignInTitle),
        )];
        let (heading, details) = match &self.stage {
            Stage::Requesting => (
                tr(language, Msg::SignInTitle).to_string(),
                vec![tr(language, Msg::SignInRequesting).to_string()],
            ),
            Stage::Waiting {
                reconnecting, note, ..
            } => {
                let check = tr(language, Msg::SignInCheckYouStarted);
                let first = if let Some(note) = note {
                    note_text(*note, language)
                } else {
                    tr(language, Msg::SignInBrowserShowsCode)
                };
                let heading = if *reconnecting {
                    tr(language, Msg::SignInReconnectingShort)
                } else {
                    tr(language, Msg::SignInCodesHeading)
                };
                (
                    heading.to_string(),
                    vec![first.to_string(), check.to_string()],
                )
            }
            Stage::SignedIn { .. } => (
                tr(language, Msg::SignInSignedInHeading).to_string(),
                vec![tr(language, Msg::SignInSignedInDetail).to_string()],
            ),
            Stage::Ended(SignInEnd::Expired) => {
                let lifetime = self.code_lifetime.map_or_else(
                    || tr(language, Msg::SignInGetNewCode).to_string(),
                    |lifetime| {
                        tr(language, Msg::SignInCodeLifetime).replacen(
                            "{}",
                            &plain_duration(lifetime),
                            1,
                        )
                    },
                );
                (tr(language, Msg::SignInExpired).to_string(), vec![lifetime])
            }
            Stage::Ended(end) => (
                end.heading(language).to_string(),
                vec![end.detail(language).to_string()],
            ),
            Stage::KeychainUnreadable => (
                tr(language, Msg::SignInKeychainUnreadableHeading).to_string(),
                vec![tr(language, Msg::SignInKeychainUnreadableDetail).to_string()],
            ),
            Stage::KeychainUnavailable => (
                tr(language, Msg::SignInKeychainUnavailable).to_string(),
                vec![tr(language, Msg::SignInKeychainUnavailableDetail).to_string()],
            ),
        };
        lines.push(SignInLine::new(SignInLineKind::Info, heading));
        for detail in details {
            lines.push(SignInLine::new(SignInLineKind::Quiet, detail));
        }
        if let Stage::Waiting { code, .. } = &self.stage {
            lines.push(SignInLine::new(SignInLineKind::Code, &code.user_code));
            if code.open_url.is_none() {
                lines.push(SignInLine::new(
                    SignInLineKind::Quiet,
                    tr(language, Msg::SignInOpenAccountPage),
                ));
            }
        }
        for (index, row) in self.rows().into_iter().enumerate() {
            let focused = self.has_focus() && index == self.focus;
            let marker = if focused { "> " } else { "  " };
            lines.push(SignInLine {
                kind: SignInLineKind::Row(row),
                text: format!("{marker}{}", row_text(row, language)),
                focused,
                show_focus: self.show_focus && focused,
            });
        }
        lines
    }

    /// The window title, which the OS exposes to assistive technology. It
    /// carries the state and the code. The countdown stays out, so a screen
    /// reader is not interrupted every second.
    pub fn title(&self, language: Language) -> String {
        let name = tr(language, Msg::SignInWindowName);
        match &self.stage {
            Stage::Requesting => format!("{name} - {}", tr(language, Msg::SignInRequesting)),
            Stage::Waiting {
                code, reconnecting, ..
            } => {
                let enter = tr(language, Msg::SignInEnterCode);
                if *reconnecting {
                    format!(
                        "{name} - {enter} {} - {}",
                        code.user_code,
                        tr(language, Msg::SignInReconnecting)
                    )
                } else {
                    format!("{name} - {enter} {}", code.user_code)
                }
            }
            Stage::SignedIn { .. } => {
                format!(
                    "{name} - {} {}",
                    tr(language, Msg::SignInSignedInTo),
                    self.host
                )
            }
            Stage::Ended(end) => format!("{name} - {}", end.message(language)),
            Stage::KeychainUnreadable => {
                format!("{name} - {}", tr(language, Msg::SignInKeychainUnreadable))
            }
            Stage::KeychainUnavailable => {
                format!("{name} - {}", tr(language, Msg::SignInKeychainUnavailable))
            }
        }
    }
}

fn row_text(row: SignInRow, language: Language) -> &'static str {
    tr(
        language,
        match row {
            SignInRow::Open => Msg::SignInRowOpen,
            SignInRow::Copy => Msg::SignInRowCopy,
            SignInRow::Cancel => Msg::SignInRowCancel,
            SignInRow::TryAgain => Msg::SignInRowTryAgain,
            SignInRow::NewCode => Msg::SignInRowNewCode,
            SignInRow::NotNow => Msg::SignInRowNotNow,
            SignInRow::Close => Msg::SignInRowClose,
        },
    )
}

fn note_text(note: Note, language: Language) -> &'static str {
    tr(
        language,
        match note {
            Note::BrowserFailed => Msg::SignInBrowserFailed,
            Note::Copied => Msg::SignInCopied,
            Note::CopyFailed => Msg::SignInCopyFailed,
        },
    )
}

/// Break at spaces to fit. A word wider than the window, such as a long host, is
/// split, because drawing would otherwise cut its end off with no sign of it.
fn wrap_words(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut used = 0;
    for word in text.split(' ') {
        if used > 0 && used + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut current));
            used = 0;
        }
        if used > 0 {
            current.push(' ');
            used += 1;
        }
        for ch in word.chars() {
            if used == width {
                lines.push(std::mem::take(&mut current));
                used = 0;
            }
            current.push(ch);
            used += 1;
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Break after a `/` where one is in reach, or at the column limit. The text is
/// printable ASCII, so a byte is a column.
#[cfg(test)]
fn wrap_address(address: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut rest = address;
    while rest.len() > width {
        let window = &rest[..width];
        let cut = window
            .rfind('/')
            .map(|at| at + 1)
            .filter(|at| *at > width / 2)
            .unwrap_or(width);
        lines.push(rest[..cut].to_string());
        rest = &rest[cut..];
    }
    if !rest.is_empty() {
        lines.push(rest.to_string());
    }
    lines
}

/// `5 minutes`, `9 minutes 42 seconds`, or `1 second`, from the server's value.
fn plain_duration(duration: Duration) -> String {
    let seconds = duration.as_secs();
    let minutes = seconds / 60;
    let seconds = seconds % 60;
    let unit = |value: u64, name: &str| {
        if value == 1 {
            format!("1 {name}")
        } else {
            format!("{value} {name}s")
        }
    };
    match (minutes, seconds) {
        (0, seconds) => unit(seconds, "second"),
        (minutes, 0) => unit(minutes, "minute"),
        (minutes, seconds) => format!("{} {}", unit(minutes, "minute"), unit(seconds, "second")),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        opens_at_launch, plain_duration, read_session, wrap_address, wrap_words, LaunchWindow,
        SessionRead, SignInAction, SignInEnd, SignInLineKind, SignInModel, SignInRow, Tick,
        BASE_LINES, COLUMNS, INPUT_GUARD,
    };
    use crate::api::OrbitError;
    use crate::connect::IssuedCode;
    use crate::copy::find_disallowed_copy;
    use crate::i18n::Language;
    use crate::settings::Key;
    use crate::token::{MemoryTokenStore, StoredToken, TokenError, TokenStore};
    use chrono::{DateTime, TimeDelta, Utc};
    use std::time::{Duration, Instant};

    const ENGLISH: Language = Language::English;

    fn code() -> IssuedCode {
        IssuedCode {
            user_code: "ABCD-EFGH".to_string(),
            address: Some("helloorbit.app/rust-preview/pqc/account".to_string()),
            open_url: Some(
                "https://helloorbit.app/rust-preview/pqc/account?user_code=ABCD-EFGH".to_string(),
            ),
        }
    }

    fn waiting(t0: Instant) -> SignInModel {
        let mut model = SignInModel::requesting("helloorbit.app", t0);
        model.on_code(code(), Duration::from_secs(582), t0);
        model
    }

    fn line_text(model: &SignInModel, now: Instant) -> Vec<String> {
        model
            .lines(now, ENGLISH)
            .into_iter()
            .map(|line| line.text)
            .collect()
    }

    fn every_state(t0: Instant) -> Vec<(&'static str, SignInModel)> {
        let mut reconnecting = waiting(t0);
        assert!(reconnecting.on_connection("ABCD-EFGH", false));
        let mut note = waiting(t0);
        note.note_browser_failed();
        let mut copied = waiting(t0);
        copied.note_copied(true);
        let mut copy_failed = waiting(t0);
        copy_failed.note_copied(false);
        let mut no_page = SignInModel::requesting("127.0.0.1:8080", t0);
        no_page.on_code(
            IssuedCode {
                user_code: "ABCD-EFGH".to_string(),
                address: None,
                open_url: None,
            },
            Duration::from_secs(60),
            t0,
        );
        let mut long = SignInModel::requesting("helloorbit.app", t0);
        long.on_code(
            IssuedCode {
                user_code: "ABCD-EFGH".to_string(),
                address: Some(format!("helloorbit.app/{}", "a/".repeat(60))),
                open_url: Some("https://helloorbit.app/".to_string()),
            },
            Duration::from_secs(60),
            t0,
        );
        let mut signed_in = waiting(t0);
        signed_in.on_signed_in(t0);
        let mut states = vec![
            ("requesting", SignInModel::requesting("helloorbit.app", t0)),
            (
                "keychain-unreadable",
                SignInModel::keychain_unreadable("helloorbit.app", t0),
            ),
            ("waiting", waiting(t0)),
            ("reconnecting", reconnecting),
            ("browser-failed", note),
            ("copied", copied),
            ("copy-failed", copy_failed),
            ("no-page", no_page),
            ("long", long),
            ("signed-in", signed_in),
        ];
        for (name, end) in [
            ("denied", SignInEnd::Denied),
            ("expired", SignInEnd::Expired),
            ("offline", SignInEnd::Offline),
            ("unavailable", SignInEnd::Unavailable),
            ("keychain-failed", SignInEnd::KeychainFailed),
            ("keychain-unavailable", SignInEnd::KeychainUnavailable),
        ] {
            let mut ended = waiting(t0);
            ended.on_end(end, t0);
            states.push((name, ended));
        }
        states
    }

    #[test]
    fn the_launch_rule_truth_table() {
        let usable = SessionRead::Usable { until: None };
        let missing = SessionRead::Missing;
        let unreadable = SessionRead::Unreadable;
        let unavailable = SessionRead::Unavailable;
        for session in [usable, missing, unreadable, unavailable] {
            assert_eq!(
                opens_at_launch(false, session),
                LaunchWindow::None,
                "flag off opens nothing"
            );
        }
        assert_eq!(opens_at_launch(true, usable), LaunchWindow::None);
        assert_eq!(opens_at_launch(true, missing), LaunchWindow::SignIn);
        assert_eq!(
            opens_at_launch(true, unreadable),
            LaunchWindow::KeychainUnreadable
        );
        assert_eq!(
            opens_at_launch(true, unavailable),
            LaunchWindow::KeychainUnavailable
        );
    }

    struct Broken(TokenError);

    impl TokenStore for Broken {
        fn store(&self, _: &StoredToken) -> Result<(), TokenError> {
            Err(self.0.clone())
        }
        fn load(&self, _: DateTime<Utc>) -> Result<Option<StoredToken>, TokenError> {
            Err(self.0.clone())
        }
        fn clear(&self) -> Result<(), TokenError> {
            Err(self.0.clone())
        }
    }

    #[test]
    fn the_session_read_tells_a_locked_keychain_from_no_record() {
        let now = Utc::now();
        let store = MemoryTokenStore::new();
        assert_eq!(read_session(&store, now), SessionRead::Missing);
        let expires = now + TimeDelta::seconds(120);
        store
            .store(&StoredToken::issue("access", expires, now).unwrap())
            .unwrap();
        assert_eq!(
            read_session(&store, now),
            SessionRead::Usable {
                until: Some(expires)
            }
        );
        assert_eq!(
            read_session(&store, now + TimeDelta::seconds(121)),
            SessionRead::Missing,
            "an expired bearer is not a session"
        );
        assert_eq!(
            read_session(&Broken(TokenError::Keychain), now),
            SessionRead::Unreadable
        );
        assert_eq!(
            read_session(&Broken(TokenError::KeychainUnavailable), now),
            SessionRead::Unavailable
        );
        assert_eq!(
            read_session(&Broken(TokenError::Corrupt), now),
            SessionRead::Missing,
            "a new sign-in overwrites a corrupt record"
        );
    }

    #[test]
    fn every_state_reads_plainly_and_only_has_its_drawn_rows() {
        let t0 = Instant::now();
        for (name, model) in every_state(t0) {
            let lines = model.lines(t0, ENGLISH);
            assert!(lines.len() <= model.max_lines(), "{name}: {model:?}");
            for line in &lines {
                assert!(line.text.is_ascii(), "{name}: {}", line.text);
                assert!(!line.text.contains('\n'), "{name}: {}", line.text);
                assert_eq!(
                    find_disallowed_copy(&line.text),
                    None,
                    "{name}: {}",
                    line.text
                );
                assert!(
                    !line.text.contains("user_code="),
                    "{name}: no complete server address"
                );
            }
            assert_eq!(find_disallowed_copy(&model.title(ENGLISH)), None, "{name}");
            let focused: Vec<_> = lines.iter().filter(|line| line.focused).collect();
            assert_eq!(
                focused.len(),
                usize::from(model.focused().is_some()),
                "{name}"
            );
            assert!(focused.iter().all(|line| line.text.starts_with("> ")));
            assert!(lines
                .iter()
                .filter(|line| matches!(line.kind, SignInLineKind::Row(_)) && !line.focused)
                .all(|line| line.text.starts_with("  ")));
        }
    }

    #[test]
    fn the_waiting_state_matches_the_check_codes_drawing() {
        let t0 = Instant::now();
        let model = waiting(t0);
        let lines = model.lines(t0, ENGLISH);
        assert!(lines
            .iter()
            .any(|line| line.kind == SignInLineKind::Code && line.text == "ABCD-EFGH"));
        assert_eq!(
            lines
                .iter()
                .find(|line| line.kind == SignInLineKind::Info)
                .unwrap()
                .text,
            "Check that the codes match"
        );
        let detail: Vec<_> = lines
            .iter()
            .filter(|line| line.kind == SignInLineKind::Quiet)
            .map(|line| line.text.as_str())
            .collect();
        assert_eq!(
            detail,
            [
                "Your browser shows the same code.",
                "Approve only if you started this."
            ]
        );
        assert!(
            !line_text(&model, t0)
                .iter()
                .any(|line| line.contains("expires in") || line.contains("Waiting for approval")),
            "the drawing has no countdown or second status"
        );
        assert_eq!(model.rows(), [SignInRow::Open, SignInRow::Copy]);
        assert_eq!(model.focused(), Some(SignInRow::Open));
    }

    #[test]
    fn the_title_carries_the_state_and_the_code_but_no_countdown() {
        let t0 = Instant::now();
        let mut model = waiting(t0);
        assert_eq!(
            model.title(ENGLISH),
            "Stardust sign-in - Enter code ABCD-EFGH"
        );
        let before = model.title(ENGLISH);
        assert_eq!(model.tick(t0 + Duration::from_secs(1)), Tick::Idle);
        assert_eq!(model.title(ENGLISH), before);
        model.on_connection("ABCD-EFGH", false);
        assert_eq!(
            model.title(ENGLISH),
            "Stardust sign-in - Enter code ABCD-EFGH - Cannot reach HelloOrbit. Still trying."
        );
        model.on_end(SignInEnd::Denied, t0);
        assert_eq!(
            model.title(ENGLISH),
            "Stardust sign-in - Sign-in was not approved"
        );
    }

    #[test]
    fn each_end_has_one_short_message_and_one_black_button() {
        let t0 = Instant::now();
        let cases = [
            (
                SignInEnd::Denied,
                "Sign-in was not approved",
                "It was declined in the browser. Try again if that was a mistake.",
                SignInRow::TryAgain,
            ),
            (
                SignInEnd::Expired,
                "This code expired",
                "Codes last 9 minutes 42 seconds.",
                SignInRow::NewCode,
            ),
            (
                SignInEnd::Offline,
                "Cannot reach HelloOrbit",
                "Check your connection, then try again.",
                SignInRow::TryAgain,
            ),
            (
                SignInEnd::Unavailable,
                "Sign-in is not available",
                "Try again in a moment.",
                SignInRow::TryAgain,
            ),
            (
                SignInEnd::KeychainFailed,
                "Could not save your sign-in",
                "Unlock your system keychain, then try again.",
                SignInRow::TryAgain,
            ),
        ];
        for (end, heading, detail, first) in cases {
            let mut model = waiting(t0);
            model.on_end(end, t0);
            let lines = model.lines(t0, ENGLISH);
            assert!(lines.iter().any(|line| line.text == heading), "{end:?}");
            assert!(lines.iter().any(|line| line.text == detail), "{end:?}");
            assert_eq!(model.rows(), [first], "{end:?}");
            assert_eq!(model.focused(), Some(first), "{end:?}");
            let after = t0 + INPUT_GUARD;
            assert_eq!(
                model.handle_key(Key::Activate, after),
                SignInAction::Restart,
                "{end:?}"
            );
            assert_eq!(
                model.handle_key(Key::Escape, after),
                SignInAction::Close,
                "{end:?}"
            );
        }
    }

    #[test]
    fn no_keychain_service_says_so_and_does_not_offer_a_useless_retry() {
        let t0 = Instant::now();
        let mut ended = waiting(t0);
        ended.on_end(SignInEnd::KeychainUnavailable, t0);
        for mut model in [
            SignInModel::keychain_unavailable("helloorbit.app", t0),
            ended,
        ] {
            let lines = model.lines(t0, ENGLISH);
            assert!(lines.iter().any(|line| line.text == "No system keychain"));
            assert!(lines.iter().any(|line| {
                line.text
                    == "This computer has no keychain service. Stardust needs one to stay signed in."
            }));
            assert_eq!(model.rows(), [SignInRow::Close]);
            assert!(!model.rows().contains(&SignInRow::TryAgain));
            assert_eq!(
                model.handle_key(Key::Activate, t0 + INPUT_GUARD),
                SignInAction::Close
            );
        }
    }

    #[test]
    fn an_expired_code_uses_the_lifetime_the_server_gave() {
        let t0 = Instant::now();
        for (seconds, expected) in [
            (300, "Codes last 5 minutes."),
            (60, "Codes last 1 minute."),
            (45, "Codes last 45 seconds."),
            (61, "Codes last 1 minute 1 second."),
        ] {
            let mut model = SignInModel::requesting("helloorbit.app", t0);
            model.on_code(code(), Duration::from_secs(seconds), t0);
            model.on_end(SignInEnd::Expired, t0);
            assert!(
                line_text(&model, t0).contains(&expected.to_string()),
                "{seconds} seconds: {:?}",
                line_text(&model, t0)
            );
        }
    }

    #[test]
    fn errors_map_to_ends() {
        assert_eq!(
            SignInEnd::from_error(&OrbitError::Denied),
            SignInEnd::Denied
        );
        assert_eq!(
            SignInEnd::from_error(&OrbitError::Expired),
            SignInEnd::Expired
        );
        assert_eq!(
            SignInEnd::from_error(&OrbitError::Unreachable),
            SignInEnd::Offline
        );
        for err in [
            OrbitError::FeatureOff,
            OrbitError::Unauthorized,
            OrbitError::Response,
            OrbitError::Refused,
            OrbitError::ServerBase,
        ] {
            assert_eq!(SignInEnd::from_error(&err), SignInEnd::Unavailable, "{err}");
        }
        assert_eq!(
            SignInEnd::from_keychain_error(&TokenError::Keychain),
            SignInEnd::KeychainFailed
        );
        assert_eq!(
            SignInEnd::from_keychain_error(&TokenError::KeychainUnavailable),
            SignInEnd::KeychainUnavailable
        );
    }

    #[test]
    fn the_keyboard_reaches_every_drawn_row() {
        let t0 = Instant::now();
        let after = t0 + INPUT_GUARD;
        let mut model = waiting(t0);
        assert_eq!(
            model.handle_key(Key::Activate, after),
            SignInAction::Open(
                "https://helloorbit.app/rust-preview/pqc/account?user_code=ABCD-EFGH".to_string()
            )
        );
        assert_eq!(model.handle_key(Key::Tab, after), SignInAction::Moved);
        assert_eq!(
            model.handle_key(Key::Activate, after),
            SignInAction::Copy("ABCD-EFGH".to_string())
        );
        assert_eq!(model.handle_key(Key::Down, after), SignInAction::Moved);
        assert_eq!(model.focused(), Some(SignInRow::Open), "wraps around");
        assert_eq!(model.handle_key(Key::BackTab, after), SignInAction::Moved);
        assert_eq!(model.focused(), Some(SignInRow::Copy));
        model.handle_key(Key::Home, after);
        assert_eq!(model.focused(), Some(SignInRow::Open));
        model.handle_key(Key::End, after);
        assert_eq!(model.focused(), Some(SignInRow::Copy));
        assert_eq!(model.handle_key(Key::Left, after), SignInAction::None);
        assert_eq!(model.handle_key(Key::Right, after), SignInAction::None);
        assert_eq!(model.handle_key(Key::Escape, after), SignInAction::Close);
    }

    #[test]
    fn enter_cannot_end_a_request_that_is_still_out_but_esc_and_a_click_can() {
        let t0 = Instant::now();
        let after = t0 + INPUT_GUARD;
        let mut model = SignInModel::requesting("helloorbit.app", t0);
        assert_eq!(model.focused(), None);
        assert_eq!(model.rows(), [SignInRow::Cancel]);
        for key in [Key::Activate, Key::Up, Key::Down, Key::Tab, Key::BackTab] {
            assert_eq!(model.handle_key(key, after), SignInAction::None, "{key:?}");
        }
        assert_eq!(model.handle_key(Key::Escape, after), SignInAction::Close);
        let cancel = model
            .lines(t0, ENGLISH)
            .iter()
            .position(|line| line.kind == SignInLineKind::Row(SignInRow::Cancel))
            .unwrap();
        assert_eq!(model.click(cancel, after), SignInAction::Close);
        assert_eq!(model.click(0, after), SignInAction::None);
        assert_eq!(model.click(99, after), SignInAction::None);
    }

    #[test]
    fn a_late_code_or_ending_does_not_undo_signed_in() {
        let t0 = Instant::now();
        let mut model = SignInModel::requesting("helloorbit.app", t0);
        model.on_signed_in(t0);
        let closes = model.next_wake(t0);
        model.on_code(code(), Duration::from_secs(600), t0);
        model.on_end(SignInEnd::Offline, t0);
        assert!(line_text(&model, t0).contains(&"You are signed in".to_string()));
        assert_eq!(model.rows(), [SignInRow::Close]);
        assert_eq!(model.next_wake(t0), closes, "it still closes on time");
    }

    #[test]
    fn no_complete_server_address_is_drawn_in_any_state() {
        let t0 = Instant::now();
        let open = Some("https://helloorbit.app/".to_string());
        let too_long = Some(format!("helloorbit.app/{}", "a".repeat(COLUMNS * 4)));
        for (address, open_url) in [
            (too_long.clone(), open.clone()),
            (None, open.clone()),
            (too_long, None),
            (None, None),
        ] {
            let mut model = SignInModel::requesting("helloorbit.app", t0);
            model.on_code(
                IssuedCode {
                    user_code: "ABCD-EFGH".to_string(),
                    address,
                    open_url: open_url.clone(),
                },
                Duration::from_secs(600),
                t0,
            );
            let text = line_text(&model, t0);
            assert!(!text.iter().any(|line| line.contains("helloorbit.app/")));
            assert!(!text.iter().any(|line| line.contains("user_code=")));
            assert_eq!(
                model.rows().contains(&SignInRow::Open),
                open_url.is_some(),
                "the Open row is there only when a browser can use it"
            );
        }
    }

    #[test]
    fn the_browser_note_names_the_account_page_without_an_address_line() {
        let t0 = Instant::now();
        for address in [
            code().address,
            Some(format!("helloorbit.app/{}", "a".repeat(COLUMNS * 4))),
            None,
        ] {
            let mut model = SignInModel::requesting("helloorbit.app", t0);
            model.on_code(
                IssuedCode {
                    user_code: "ABCD-EFGH".to_string(),
                    address,
                    open_url: Some("https://helloorbit.app/".to_string()),
                },
                Duration::from_secs(600),
                t0,
            );
            model.note_browser_failed();
            let text = line_text(&model, t0);
            assert!(
                text.contains(&"No browser opened. Go to the HelloOrbit account page.".to_string())
            );
            assert!(
                !text.iter().any(|line| line.contains("address above")),
                "{text:?}"
            );
            assert!(
                !text.iter().any(|line| line.contains("helloorbit.app/")),
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_long_host_does_not_reach_the_drawn_code_layout() {
        let t0 = Instant::now();
        assert_eq!(SignInModel::requesting("h", t0).max_lines(), BASE_LINES);
        let host = format!("{}.example", "h".repeat(120));
        let mut model = SignInModel::requesting(host.as_str(), t0);
        assert_eq!(model.max_lines(), BASE_LINES + 1);
        model.on_signed_in(t0);
        let lines = line_text(&model, t0);
        assert!(lines.iter().all(|line| line.chars().count() <= COLUMNS));
        assert!(
            !lines.join("").contains(&host),
            "only the OS title carries it"
        );
        assert!(model.title(ENGLISH).contains(&host));
        // The compatibility wrapper still cannot split a UTF-8 letter.
        let wrapped = wrap_words(&"\u{e9}".repeat(COLUMNS + 3), COLUMNS);
        assert_eq!(wrapped.len(), 2);
        assert_eq!(wrapped[0].chars().count(), COLUMNS);
    }

    #[test]
    fn a_stray_key_or_click_right_after_a_change_does_nothing() {
        let t0 = Instant::now();
        let mut model = SignInModel::requesting("helloorbit.app", t0);
        let during = t0 + INPUT_GUARD - Duration::from_millis(1);
        assert_eq!(model.handle_key(Key::Activate, during), SignInAction::None);
        assert_eq!(model.handle_key(Key::Escape, during), SignInAction::None);
        let cancel_line = model
            .lines(t0, ENGLISH)
            .iter()
            .position(|line| line.kind == SignInLineKind::Row(SignInRow::Cancel))
            .unwrap();
        assert_eq!(model.click(cancel_line, during), SignInAction::None);

        let landed = t0 + Duration::from_secs(1);
        model.on_code(code(), Duration::from_secs(600), landed);
        assert_eq!(model.focused(), Some(SignInRow::Open));
        assert_eq!(model.handle_key(Key::Activate, landed), SignInAction::None);
        assert!(matches!(
            model.handle_key(Key::Activate, landed + INPUT_GUARD),
            SignInAction::Open(_)
        ));

        let mut ended = waiting(t0);
        ended.on_end(SignInEnd::Offline, t0);
        let retried = t0 + Duration::from_secs(2);
        ended.start_over(retried);
        let cancel_line = ended
            .lines(retried, ENGLISH)
            .iter()
            .position(|line| line.kind == SignInLineKind::Row(SignInRow::Cancel))
            .unwrap();
        assert_eq!(ended.click(cancel_line, retried), SignInAction::None);
    }

    #[test]
    fn a_click_focuses_and_chooses_only_row_lines() {
        let t0 = Instant::now();
        let after = t0 + INPUT_GUARD;
        let mut model = waiting(t0);
        let lines = model.lines(after, ENGLISH);
        let copy = lines
            .iter()
            .position(|line| line.kind == SignInLineKind::Row(SignInRow::Copy))
            .unwrap();
        assert_eq!(
            model.click(copy, after),
            SignInAction::Copy("ABCD-EFGH".to_string())
        );
        assert_eq!(model.focused(), Some(SignInRow::Copy));
        assert_eq!(model.click(0, after), SignInAction::None);
        let code_line = lines
            .iter()
            .position(|line| line.kind == SignInLineKind::Code)
            .unwrap();
        assert_eq!(model.click(code_line, after), SignInAction::None);
        assert!(
            matches!(model.click(code_line + 1, after), SignInAction::Open(_)),
            "the next line is the Open row"
        );
        let info = lines
            .iter()
            .position(|line| line.kind == SignInLineKind::Info)
            .unwrap();
        assert_eq!(model.click(info, after), SignInAction::None);
        assert_eq!(model.click(99, after), SignInAction::None);
        assert!(
            model
                .lines(after, ENGLISH)
                .iter()
                .all(|line| !line.show_focus),
            "a pointer never leaves a focus ring"
        );

        let after = after + INPUT_GUARD;
        model.handle_key(Key::Tab, after);
        assert!(model
            .lines(after, ENGLISH)
            .iter()
            .any(|line| line.show_focus));
        model.pointer_down();
        assert!(
            model
                .lines(after, ENGLISH)
                .iter()
                .all(|line| !line.show_focus),
            "a click on empty space clears the keyboard ring"
        );
    }

    #[test]
    fn a_note_replaces_the_detail_without_adding_a_row() {
        let t0 = Instant::now();
        let mut model = waiting(t0);
        let before = model.lines(t0, ENGLISH);
        model.note_copied(true);
        let after = model.lines(t0, ENGLISH);
        assert_eq!(before.len(), after.len());
        let rows = |lines: &[super::SignInLine]| {
            lines
                .iter()
                .filter(|line| matches!(line.kind, SignInLineKind::Row(_)))
                .count()
        };
        assert_eq!(rows(&before), rows(&after));
        assert!(line_text(&model, t0).contains(&"Code copied.".to_string()));
        model.note_copied(false);
        assert!(line_text(&model, t0)
            .contains(&"Could not copy. Type the code on the HelloOrbit page.".to_string()));
        model.note_browser_failed();
        assert!(line_text(&model, t0)
            .contains(&"No browser opened. Go to the HelloOrbit account page.".to_string()));
    }

    #[test]
    fn with_no_allowed_page_the_open_row_is_left_out_and_the_window_says_where_to_go() {
        let t0 = Instant::now();
        let mut model = SignInModel::requesting("127.0.0.1:8080", t0);
        model.on_code(
            IssuedCode {
                user_code: "ABCD-EFGH".to_string(),
                address: None,
                open_url: None,
            },
            Duration::from_secs(600),
            t0,
        );
        assert_eq!(model.rows(), [SignInRow::Copy]);
        assert!(line_text(&model, t0)
            .contains(&"Open the HelloOrbit account page in your browser.".to_string()));
    }

    #[test]
    fn wrapping_keeps_every_character() {
        for address in [
            "helloorbit.app/rust-preview/pqc/account".to_string(),
            format!("h.example/{}", "seg/".repeat(40)),
            "x".repeat(130),
        ] {
            let wrapped = wrap_address(&address, COLUMNS);
            assert_eq!(wrapped.join(""), address);
            assert!(wrapped.iter().all(|line| line.len() <= COLUMNS));
        }
        let text = "Stardust could not save your sign-in on this computer. Try again.";
        let wrapped = wrap_words(text, COLUMNS);
        assert_eq!(wrapped.join(" "), text);
        assert!(wrapped.iter().all(|line| line.len() <= COLUMNS));
        assert_eq!(plain_duration(Duration::from_secs(1)), "1 second");
        assert_eq!(
            plain_duration(Duration::from_secs(125)),
            "2 minutes 5 seconds"
        );
    }

    #[test]
    fn the_window_expires_by_itself_without_waking_every_second() {
        let t0 = Instant::now();
        let mut model = waiting(t0);
        let end = t0 + Duration::from_secs(582);
        assert_eq!(model.next_wake(t0), Some(end));
        assert_eq!(model.tick(t0 + Duration::from_secs(5)), Tick::Idle);
        assert_eq!(model.tick(end), Tick::Changed);
        assert!(line_text(&model, end).contains(&"This code expired".to_string()));
        assert_eq!(model.next_wake(end), None, "nothing left to count down");
        assert_eq!(model.tick(end + Duration::from_secs(1)), Tick::Idle);
        assert_eq!(model.focused(), Some(SignInRow::NewCode));
        model.handle_key(Key::Down, end + INPUT_GUARD);
        model.on_end(SignInEnd::Expired, end + INPUT_GUARD);
        assert_eq!(model.focused(), Some(SignInRow::NewCode));
        for model in [
            SignInModel::requesting("h", t0),
            SignInModel::keychain_unreadable("h", t0),
        ] {
            assert_eq!(model.next_wake(t0), None);
        }
    }

    #[test]
    fn signed_in_says_where_and_closes_by_itself() {
        let t0 = Instant::now();
        let mut model = waiting(t0);
        model.on_signed_in(t0);
        assert!(line_text(&model, t0).contains(&"You are signed in".to_string()));
        assert!(line_text(&model, t0)
            .contains(&"Stardust will tell you when something needs you.".to_string()));
        assert_eq!(model.rows(), [SignInRow::Close]);
        assert_eq!(
            model.next_wake(t0),
            Some(t0 + Duration::from_secs(2)),
            "closes in two seconds"
        );
        assert_eq!(model.tick(t0 + Duration::from_secs(1)), Tick::Idle);
        assert_eq!(model.tick(t0 + Duration::from_secs(2)), Tick::Close);
        assert_eq!(
            model.handle_key(Key::Activate, t0 + INPUT_GUARD),
            SignInAction::Close
        );
        assert!(model.title(ENGLISH).contains("helloorbit.app"));
    }

    #[test]
    fn reconnecting_only_applies_to_the_code_on_screen() {
        let t0 = Instant::now();
        let mut model = waiting(t0);
        assert!(!model.on_connection("OTHR-CODE", false), "an old flow");
        assert!(!model.on_connection("ABCD-EFGH", true), "no change");
        assert!(model.on_connection("ABCD-EFGH", false));
        let text = line_text(&model, t0).join(" ");
        assert!(text.contains("Still trying to connect"), "{text}");
        assert!(text.contains("Approve only if you started this"), "{text}");
        assert_eq!(model.rows()[0], SignInRow::Open, "the rows stay");
        assert!(model.on_connection("ABCD-EFGH", true));
        let text = line_text(&model, t0);
        assert!(text.contains(&"Your browser shows the same code.".to_string()));
        assert!(text.contains(&"Approve only if you started this.".to_string()));
        let mut requesting = SignInModel::requesting("h", t0);
        assert!(!requesting.on_connection("ABCD-EFGH", false));
    }

    #[test]
    fn starting_over_goes_back_to_asking_for_a_code() {
        let t0 = Instant::now();
        let mut model = waiting(t0);
        model.on_end(SignInEnd::Denied, t0);
        assert_eq!(model.rows(), [SignInRow::TryAgain]);
        model.start_over(t0);
        assert_eq!(model.rows(), [SignInRow::Cancel]);
        assert!(line_text(&model, t0).contains(&"Asking HelloOrbit for a code...".to_string()));
        let keychain = SignInModel::keychain_unreadable("h", t0);
        assert!(keychain.is_keychain_unreadable());
        assert_eq!(keychain.rows(), [SignInRow::TryAgain]);
    }

    #[test]
    fn signed_in_shows_the_host_only_after_approval_and_nothing_secret_is_held() {
        let t0 = Instant::now();
        let model = waiting(t0);
        let debug = format!("{model:?}");
        assert!(debug.contains("ABCD-EFGH"));
        assert!(!debug.to_ascii_lowercase().contains("device_code"));
        assert!(!debug.to_ascii_lowercase().contains("token"));
        assert!(!model.title(ENGLISH).contains("Signed in to helloorbit.app"));
        let mut model = model;
        model.on_signed_in(t0);
        assert!(model.title(ENGLISH).contains("Signed in to helloorbit.app"));
    }
}
