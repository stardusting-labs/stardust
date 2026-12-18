//! The one winit event loop for the whole process.
//!
//! winit allows a single `EventLoop` per process (a second `build()` returns
//! `RecreationAttempt`), and on macOS and Windows the tray icon needs that
//! loop running on the main thread to receive clicks. So the loop is built
//! once, the tray is installed from inside it, and it keeps running while no
//! window is open. It ends only on Quit.

use crate::actions::{apply_menu, MenuEffect};
use crate::browser::{self, OpenOutcome};
use crate::font::{self, Painter, Pen};
use crate::inbox::{Inbox, SignInUpdate, UiMsg, Wake};
use crate::keychain::KeychainTokenStore;
use crate::live::LivePet;
use crate::settings_ui;
use crate::sign_in_ui;
use crate::sprites;
use crate::tray::{tray_text, Tray};
use crate::ui::{Fonts, DARK, LIGHT, TITLE_HEIGHT};
use chrono::Utc;
use stardust_core::a11y::{BUBBLE_BACKGROUND, BUBBLE_TEXT};
use stardust_core::api::{https_origin, is_allowed_https_url, resolve_server_base, ENV_SERVER_URL};
use stardust_core::config::{save_config, Config, ConfigError};
use stardust_core::connect::FlowPhase;
use stardust_core::delivery::Outcome;
use stardust_core::i18n::{tr, Language, Msg};
use stardust_core::pet::{
    pet_frame, pet_pose, tray_glyph, ObservedCheck, PetPose, PetScale, PetSkin,
};
use stardust_core::policy::{Presentation, Summary};
use stardust_core::position::{layout_bubble, LayoutRequest, ScreenPoint, ScreenRect, WindowSize};
use stardust_core::session_state::{
    Session as SessionModel, SessionDetail, SessionEvent, SessionState,
};
use stardust_core::settings::{
    panel_view, Key, LineKind, PanelRow, Row, SettingsAction, SettingsModel, SettingsView,
    SignInStage,
};
use stardust_core::signin_window::{
    opens_at_launch, LaunchWindow, SessionRead, SignInAction, SignInModel, Tick,
};
use stardust_core::text::{session_expiry_summary, test_send_target};
use std::cell::RefCell;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key as WinitKey, NamedKey};
use winit::window::{Window, WindowId, WindowLevel};

#[derive(Clone, Copy, PartialEq, Eq)]
enum SignInStart {
    Normal,
    KeychainUnreadable,
    KeychainUnavailable,
}

const BUBBLE_COLOR: u32 = BUBBLE_BACKGROUND;
const TEXT_COLOR: u32 = BUBBLE_TEXT;
/// How often the tray's "Next check" line is redrawn while nothing else happens.
const TRAY_REFRESH: Duration = Duration::from_secs(45);
type SbContext = softbuffer::Context<winit::event_loop::OwnedDisplayHandle>;
type SbSurface = softbuffer::Surface<winit::event_loop::OwnedDisplayHandle, Window>;

pub struct Session {
    pub config_path: PathBuf,
    pub config: Arc<Mutex<Config>>,
    pub inbox: Inbox,
    pub manual: Arc<AtomicBool>,
    pub quit: Arc<AtomicBool>,
    pub wake: Arc<tokio::sync::Notify>,
    pub tray: Rc<RefCell<Option<Tray>>>,
    pub live: LivePet,
}

pub enum RunError {
    /// No display, or the event loop could not be built. Nothing ran.
    Unavailable(String),
    /// The loop ran and then a window or the tray failed.
    Failed(String),
}

fn sign_in_stage_for(session: Option<&SessionModel>, phase: &FlowPhase) -> SignInStage {
    let Some(session) = session else {
        return SignInStage::Idle;
    };
    let user_code = match phase {
        FlowPhase::Waiting { user_code } | FlowPhase::Offline { user_code } => user_code.clone(),
        FlowPhase::Idle => String::new(),
    };
    match session.state() {
        SessionState::RequestingCode => SignInStage::Requesting,
        SessionState::WaitingForApproval => SignInStage::Waiting { user_code },
        SessionState::Unavailable
            if session.detail() == Some(SessionDetail::Offline) && !user_code.is_empty() =>
        {
            SignInStage::Waiting { user_code }
        }
        SessionState::Unavailable => SignInStage::Unavailable,
        SessionState::Expired => SignInStage::Expired,
        SessionState::Failed => SignInStage::Failed,
        SessionState::SignedOut | SessionState::SignedIn => SignInStage::Idle,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SettingsPress {
    Close,
    Back,
    Line(usize),
}

struct SettingsWindow {
    surface: SbSurface,
    model: SettingsModel,
    cursor_x: f32,
    cursor_y: f32,
    layout: settings_ui::SettingsLayout,
    /// The target under the pointer when the button went down.
    pressed: Option<SettingsPress>,
    /// Clicks before this are dropped: a click just changed the page, and the
    /// second click of a double-click would land on the new one.
    clicks_after: Option<Instant>,
}

/// How long after a click changes the page another click is dropped. About
/// the usual double-click interval.
const PAGE_CHANGE_CLICK_GUARD: Duration = Duration::from_millis(500);

fn cursor_known(x: f32, y: f32) -> bool {
    x.is_finite() && y.is_finite() && x >= 0.0 && y >= 0.0
}

fn settings_press_at(settings: &SettingsWindow) -> Option<SettingsPress> {
    if !cursor_known(settings.cursor_x, settings.cursor_y) {
        return None;
    }
    if settings
        .layout
        .close
        .is_some_and(|rect| rect.contains(settings.cursor_x, settings.cursor_y))
    {
        return Some(SettingsPress::Close);
    }
    if settings
        .layout
        .back
        .is_some_and(|rect| rect.contains(settings.cursor_x, settings.cursor_y))
    {
        return Some(SettingsPress::Back);
    }
    settings
        .layout
        .hit(settings.cursor_x, settings.cursor_y)
        .map(SettingsPress::Line)
}

fn sign_in_press_at(window: &SignInWindow) -> Option<SignInPress> {
    if !cursor_known(window.cursor_x, window.cursor_y) {
        return None;
    }
    if window
        .layout
        .close
        .is_some_and(|rect| rect.contains(window.cursor_x, window.cursor_y))
    {
        return Some(SignInPress::Close);
    }
    window
        .layout
        .hit(window.cursor_x, window.cursor_y)
        .map(SignInPress::Line)
}

fn released_target<T: Copy + PartialEq>(pressed: Option<T>, released: Option<T>) -> Option<T> {
    match (pressed, released) {
        (Some(pressed), Some(released)) if pressed == released => Some(pressed),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SignInPress {
    Close,
    Line(usize),
}

/// The launch sign-in window. It only draws: polling stays on the check timer.
struct SignInWindow {
    surface: SbSurface,
    model: SignInModel,
    /// Updates from any other attempt are ignored.
    attempt: u64,
    cursor_x: f32,
    cursor_y: f32,
    layout: sign_in_ui::SignInLayout,
    /// The target under the pointer when the button went down.
    pressed: Option<SignInPress>,
    /// Made on the first Copy. On Linux the copied text is served from here,
    /// so it stays until this window closes.
    clipboard: Option<arboard::Clipboard>,
    title: String,
    next_tick: Option<Instant>,
}

struct Bubble {
    surface: SbSurface,
    presentation: Presentation,
    deadline: Instant,
}

struct Drag {
    grab_x: f64,
    grab_y: f64,
}

pub struct PopupApp {
    session: Session,
    context: SbContext,
    character: Option<SbSurface>,
    bubble: Option<Bubble>,
    settings: Option<SettingsWindow>,
    sign_in_window: Option<SignInWindow>,
    settings_errors: settings_ui::SettingsErrors,
    /// What the keychain held at launch. Read only with the launch sign-in
    /// window on.
    launch_session: Option<SessionRead>,
    /// The first-run settings window waits for the sign-in window to close,
    /// so two windows never compete at launch.
    pending_first_run: bool,
    monitors: Vec<ScreenRect>,
    drag: Option<Drag>,
    failure: Option<String>,
    started: bool,
    painter: Painter,
    fonts: Fonts,
    shift: bool,
    signed_in: bool,
    sign_in: SignInStage,
    sign_in_running: bool,
    start_at_login: bool,
    next_tray_refresh: Instant,
}

impl Drop for PopupApp {
    fn drop(&mut self) {
        self.session.inbox.clear_proxy();
        // Its windows go with it. A run that carries on with no windows must
        // not keep holding back the notice that says to sign in.
        self.session.live.set_sign_in_window_open(false);
    }
}

/// Build the event loop once and run it until Quit.
pub fn run(session: Session) -> Result<(), RunError> {
    let event_loop = EventLoop::<Wake>::with_user_event()
        .build()
        .map_err(|err| RunError::Unavailable(err.to_string()))?;
    let context = softbuffer::Context::new(event_loop.owned_display_handle())
        .map_err(|err| RunError::Unavailable(err.to_string()))?;
    session.inbox.set_proxy(event_loop.create_proxy());
    let launch_window = session
        .config
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .features()
        .launch_sign_in_window;
    let launch_session = launch_window.then(crate::signin::session);
    let read = launch_session.unwrap_or_else(crate::signin::session);
    crate::signin::adopt_session(&session.live, read, Utc::now());
    let signed_in = session.live.signed_in().unwrap_or(false);
    let mut app = PopupApp {
        session,
        context,
        character: None,
        bubble: None,
        settings: None,
        sign_in_window: None,
        settings_errors: settings_ui::SettingsErrors::default(),
        launch_session,
        pending_first_run: false,
        monitors: Vec::new(),
        drag: None,
        failure: None,
        started: false,
        painter: Painter::new(),
        fonts: Fonts::new(),
        shift: false,
        signed_in,
        sign_in: SignInStage::Idle,
        sign_in_running: false,
        start_at_login: crate::autostart::is_enabled(),
        next_tray_refresh: Instant::now() + TRAY_REFRESH,
    };
    let ran = event_loop.run_app(&mut app).map_err(|err| err.to_string());
    match (ran, app.failure.take()) {
        (Err(err), _) => Err(RunError::Failed(err)),
        (Ok(()), Some(err)) => Err(RunError::Failed(err)),
        (Ok(()), None) => Ok(()),
    }
}

/// Apply one settings change as a file transaction. The snapshot is needed
/// because the file's integration list is adopted before the save. A validation
/// or disk failure restores it, so the controls show the old values again.
fn save_config_change(
    config: &mut Config,
    path: &Path,
    change: impl FnOnce(&mut Config) -> Result<(), ConfigError>,
) -> Result<(), ConfigError> {
    let before = config.clone();
    config.adopt_saved_integrations(path);
    if let Err(err) = change(config) {
        *config = before;
        return Err(err);
    }
    if let Err(err) = save_config(path, config) {
        *config = before;
        return Err(err);
    }
    Ok(())
}

impl PopupApp {
    fn fail(&mut self, event_loop: &ActiveEventLoop, err: String) {
        self.failure = Some(err);
        event_loop.exit();
    }

    fn refresh_monitors(&mut self, event_loop: &ActiveEventLoop) {
        let mut scale = 0.0f64;
        self.monitors = event_loop
            .available_monitors()
            .map(|monitor| {
                let factor = monitor.scale_factor();
                if factor.is_finite() {
                    scale = scale.max(factor);
                }
                let position = monitor.position();
                let size = monitor.size();
                ScreenRect {
                    x: position.x,
                    y: position.y,
                    width: size.width,
                    height: size.height,
                }
            })
            .collect();
        if scale > 0.0 {
            self.session.live.set_scale_factor(scale);
        }
    }

    fn open_window(
        &self,
        event_loop: &ActiveEventLoop,
        origin: ScreenPoint,
        width: u32,
        height: u32,
    ) -> Result<SbSurface, String> {
        let attributes = Window::default_attributes()
            .with_title("Stardust")
            .with_decorations(false)
            .with_resizable(false)
            .with_transparent(true)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_active(false)
            .with_position(PhysicalPosition::new(origin.x, origin.y))
            .with_inner_size(PhysicalSize::new(width, height));
        self.surface_for(event_loop, attributes)
    }

    fn surface_for(
        &self,
        event_loop: &ActiveEventLoop,
        attributes: winit::window::WindowAttributes,
    ) -> Result<SbSurface, String> {
        let window = event_loop
            .create_window(attributes)
            .map_err(|err| err.to_string())?;
        let mut surface =
            softbuffer::Surface::new(&self.context, window).map_err(|err| err.to_string())?;
        resize_surface(&mut surface)?;
        Ok(surface)
    }

    fn language(&self) -> Language {
        self.session
            .config
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .effective_language()
    }

    fn sync_session_fields(&mut self) {
        let session = if self.launch_window_on() {
            self.session.live.session_at(Utc::now())
        } else {
            self.session.live.session()
        };
        if let Some(session) = &session {
            self.signed_in = session.is_signed_in();
            self.sign_in = sign_in_stage_for(Some(session), &self.session.live.phase());
        }
    }

    fn install_tray(&mut self) {
        if self.session.tray.borrow().is_some() {
            return;
        }
        let language = self.language();
        let (text, glyph) = {
            let config = self
                .session
                .config
                .lock()
                .unwrap_or_else(|err| err.into_inner());
            let observed = self.session.live.observed();
            let local = Utc::now().with_timezone(&config.schedule().timezone());
            (
                tray_text(&config, &self.session.live, language),
                tray_glyph(pet_pose(observed, config.schedule().is_quiet_at(local))),
            )
        };
        match Tray::install(
            &self.session.inbox,
            &text,
            glyph,
            self.session.live.scale_factor(),
            language,
        ) {
            Ok(tray) => *self.session.tray.borrow_mut() = Some(tray),
            Err(err) => self.failure = Some(format!("tray: {err}")),
        }
    }

    fn settings_view(&self) -> SettingsView {
        let config = self
            .session
            .config
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let host = server_host(&config);
        let now = Utc::now();
        let session = if config.features().launch_sign_in_window {
            self.session.live.session_at(now)
        } else {
            self.session.live.session()
        };
        let signed_in = session
            .as_ref()
            .map(SessionModel::is_signed_in)
            .unwrap_or(self.signed_in);
        let sign_in = sign_in_stage_for(session.as_ref(), &self.session.live.phase());
        let language = config.effective_language();
        let session_expiry = signed_in.then(|| {
            session_expiry_summary(
                session.as_ref().and_then(SessionModel::expires_at),
                now,
                config.schedule().timezone(),
                language,
            )
        });
        SettingsView {
            signed_in,
            sign_in,
            session_expiry,
            interval_minutes: config.schedule().interval_minutes(),
            start_at_login: self.start_at_login,
            start_at_login_available: crate::autostart::available(),
            character_visible: config.character_visible(),
            skin: config.pet_skin(),
            scale: config.pet_scale(),
            server_host: host,
            panel: config.features().integrations_panel.then(|| {
                panel_view(
                    config.integrations(),
                    &self.session.live.delivery(),
                    language,
                )
            }),
        }
    }

    fn open_settings(&mut self, event_loop: &ActiveEventLoop, first_run: bool) {
        self.session
            .config
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .adopt_saved_integrations(&self.session.config_path);
        if let Some(settings) = self.settings.as_ref() {
            settings.surface.window().focus_window();
            settings.surface.window().request_redraw();
            return;
        }
        // Settings opened from the tray while the sign-in window is up takes
        // over the welcome, or `onboarded` would never be set.
        let first_run = first_run || std::mem::take(&mut self.pending_first_run);
        self.settings_errors.clear();
        let model = SettingsModel::new(first_run);
        let view = self.settings_view();
        let language = self.language();
        let lines = model.lines(&view, language);
        let logical_height = settings_ui::logical_height_with_fonts(&lines, &self.fonts);
        let monitor = self.monitors.first().copied().unwrap_or(ScreenRect {
            x: 0,
            y: 0,
            width: 1280,
            height: 800,
        });
        let scale = monitor_scale(event_loop, monitor);
        let (width, height) = settings_ui::physical_size_for(scale, logical_height);
        let origin = centered(monitor, width, height);
        let attributes = Window::default_attributes()
            .with_title(model.focus_label(&view, language))
            .with_decorations(false)
            .with_resizable(false)
            .with_transparent(true)
            .with_active(true)
            .with_position(PhysicalPosition::new(origin.x, origin.y))
            .with_inner_size(PhysicalSize::new(width, height));
        match self.surface_for(event_loop, attributes) {
            Ok(mut surface) => {
                let scale = window_scale(surface.window());
                let (width, height) = settings_ui::physical_size_for(scale, logical_height);
                let origin = centered(monitor, width, height);
                let _ = surface
                    .window()
                    .request_inner_size(PhysicalSize::new(width, height));
                surface
                    .window()
                    .set_outer_position(PhysicalPosition::new(origin.x, origin.y));
                let _ = resize_surface(&mut surface);
                surface.window().request_redraw();
                self.settings = Some(SettingsWindow {
                    surface,
                    model,
                    cursor_x: -1.0,
                    cursor_y: -1.0,
                    layout: settings_ui::SettingsLayout::default(),
                    pressed: None,
                    clicks_after: None,
                });
            }
            Err(err) => self.fail(event_loop, err),
        }
    }

    fn close_settings(&mut self) {
        let Some(settings) = self.settings.take() else {
            return;
        };
        if settings.model.first_run() {
            let mut config = self
                .session
                .config
                .lock()
                .unwrap_or_else(|err| err.into_inner());
            config.adopt_saved_integrations(&self.session.config_path);
            config.set_onboarded(true);
            if let Err(err) = save_config(&self.session.config_path, &config) {
                eprintln!("stardust: could not save config: {err}");
            }
        }
    }

    fn settings_id(&self) -> Option<WindowId> {
        self.settings
            .as_ref()
            .map(|settings| settings.surface.window().id())
    }

    /// The tray's integrations line. With the panel off it is only a label,
    /// so a click cannot arrive here, and if one did it would do nothing.
    fn open_integrations(&mut self, event_loop: &ActiveEventLoop) {
        let panel_on = self
            .session
            .config
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .features()
            .integrations_panel;
        if !panel_on {
            return;
        }
        self.open_settings(event_loop, false);
        if let Some(settings) = self.settings.as_mut() {
            settings.model.open_panel();
        }
        self.redraw_settings();
    }

    /// A new delivery result, for the integrations page if it is showing.
    fn redraw_panel(&self) {
        if self
            .settings
            .as_ref()
            .is_some_and(|settings| settings.model.in_panel())
        {
            self.redraw_settings();
        }
    }

    /// `accepted_host` is the host the consent page showed, when this follows
    /// one. The file is read again first, so if `stardust integration url`
    /// moved the destination since, nothing is recorded or turned on.
    fn set_integration(&mut self, id: &str, on: bool, accepted_host: Option<&str>) {
        let saved = self.update_config(|config| {
            let changed = match accepted_host {
                Some(host) => config.accept_integration_consent_for(id, host),
                None => Ok(()),
            }
            .and_then(|()| config.set_integration_enabled(id, on));
            changed.map_err(ConfigError::from)
        });
        match saved {
            Ok(()) => {
                self.settings_errors.clear_integration(id);
                if on {
                    // A note such as "destination gone" no longer says anything.
                    self.session
                        .live
                        .clear_saved_gone(&self.session.config_path, id);
                }
            }
            Err(err) => {
                eprintln!("stardust: could not change integration {id}: {err}");
                self.settings_errors
                    .set_integration(id, settings_ui::InlineError::Save);
            }
        }
        self.refresh_tray();
    }

    fn redraw_settings(&self) {
        let Some(settings) = self.settings.as_ref() else {
            return;
        };
        let view = self.settings_view();
        let language = self.language();
        let lines = settings.model.lines(&view, language);
        let scale = window_scale(settings.surface.window());
        let logical_height = settings_ui::logical_height_with_fonts(&lines, &self.fonts);
        let (width, height) = settings_ui::physical_size_for(scale, logical_height);
        let current = settings.surface.window().inner_size();
        if current.width != width || current.height != height {
            let _ = settings
                .surface
                .window()
                .request_inner_size(PhysicalSize::new(width, height));
        }
        settings
            .surface
            .window()
            .set_title(&settings.model.focus_label(&view, language));
        settings.surface.window().request_redraw();
    }

    fn paint_settings(&mut self) {
        let view = self.settings_view();
        let language = self.language();
        let Some(settings) = self.settings.as_mut() else {
            return;
        };
        let scale = window_scale(settings.surface.window());
        if resize_surface(&mut settings.surface).is_err() {
            return;
        }
        let theme = match settings.surface.window().theme() {
            Some(winit::window::Theme::Dark) => DARK,
            _ => LIGHT,
        };
        let Ok(mut buffer) = settings.surface.buffer_mut() else {
            return;
        };
        let width = buffer.width().get();
        let height = buffer.height().get();
        let lines = settings.model.lines(&view, language);
        let hovered = settings.layout.hit(settings.cursor_x, settings.cursor_y);
        settings.layout = settings_ui::paint_settings_with_hover(
            &mut buffer,
            width,
            height,
            scale,
            theme,
            &self.fonts,
            &lines,
            &view,
            language,
            &self.settings_errors,
            hovered,
        );
        let _ = buffer.present();
    }

    fn on_settings_key(&mut self, event_loop: &ActiveEventLoop, event: &KeyEvent) {
        if event.state != ElementState::Pressed {
            return;
        }
        let Some(key) = window_key(&event.logical_key, self.shift) else {
            return;
        };
        let view = self.settings_view();
        let Some(settings) = self.settings.as_mut() else {
            return;
        };
        let action = settings.model.handle_key(key, &view);
        self.apply_settings(event_loop, action);
        self.redraw_settings();
    }

    /// Drag from the drawn title bar, except over its actions. The native title
    /// stays set so screen readers and the window list have a name.
    fn drag_settings_title(&mut self) {
        let Some(settings) = self.settings.as_ref() else {
            return;
        };
        let x = settings.cursor_x;
        let y = settings.cursor_y;
        let on_action = settings
            .layout
            .close
            .into_iter()
            .chain(settings.layout.back)
            .any(|rect| rect.contains(x, y));
        if (0.0..TITLE_HEIGHT).contains(&y) && !on_action {
            let _ = settings.surface.window().drag_window();
        }
    }

    fn drag_sign_in_title(&mut self) {
        let Some(window) = self.sign_in_window.as_ref() else {
            return;
        };
        let x = window.cursor_x;
        let y = window.cursor_y;
        let on_close = window.layout.close.is_some_and(|rect| rect.contains(x, y));
        if (0.0..TITLE_HEIGHT).contains(&y) && !on_close {
            let _ = window.surface.window().drag_window();
        }
    }

    fn press_settings(&mut self) {
        let Some(settings) = self.settings.as_mut() else {
            return;
        };
        if cursor_known(settings.cursor_x, settings.cursor_y) {
            settings.model.pointer_down();
            settings.pressed = settings_press_at(settings);
        } else {
            settings.pressed = None;
        }
        self.redraw_settings();
    }

    fn release_settings(&mut self, event_loop: &ActiveEventLoop) {
        let Some(settings) = self.settings.as_ref() else {
            return;
        };
        let pressed = settings.pressed;
        let released = settings_press_at(settings);
        if let Some(settings) = self.settings.as_mut() {
            settings.pressed = None;
        }
        if let Some(target) = released_target(pressed, released) {
            self.activate_settings_target(event_loop, target);
        }
        self.redraw_settings();
    }

    fn activate_settings_target(&mut self, event_loop: &ActiveEventLoop, target: SettingsPress) {
        let view = self.settings_view();
        let language = self.language();
        match target {
            SettingsPress::Close => {
                self.close_settings();
            }
            SettingsPress::Back => {
                let Some(settings) = self.settings.as_ref() else {
                    return;
                };
                let lines = settings.model.lines(&view, language);
                let Some(index) = lines
                    .iter()
                    .position(|line| line.kind == LineKind::Panel(PanelRow::Back))
                else {
                    return;
                };
                let action = self
                    .settings
                    .as_mut()
                    .map(|settings| settings.model.click(index, &view))
                    .unwrap_or(SettingsAction::None);
                self.apply_settings(event_loop, action);
            }
            SettingsPress::Line(index) => {
                let Some(settings) = self.settings.as_mut() else {
                    return;
                };
                let now = Instant::now();
                if settings.clicks_after.is_some_and(|after| now < after) {
                    return;
                }
                let before = settings.model.page_marker();
                let action = settings.model.click(index, &view);
                if settings.model.page_marker() != before {
                    settings.clicks_after = Some(now + PAGE_CHANGE_CLICK_GUARD);
                }
                self.apply_settings(event_loop, action);
            }
        }
    }

    fn request_settings_test(live: &LivePet, id: &str) -> bool {
        live.record_delivery(id, Outcome::TestSending);
        live.request_test(id);
        true
    }

    fn apply_settings(&mut self, event_loop: &ActiveEventLoop, action: SettingsAction) {
        match action {
            SettingsAction::None => return,
            SettingsAction::Moved => {}
            SettingsAction::Close => {
                self.close_settings();
                return;
            }
            SettingsAction::StartSignIn if self.launch_window_on() => {
                self.sign_in_from_menu(event_loop);
            }
            SettingsAction::StartSignIn => self.start_sign_in(),
            SettingsAction::SignOut if self.launch_window_on() => {
                self.sign_out_under_flag(event_loop);
            }
            SettingsAction::SignOut => {
                // A failed delete keeps the UI signed in: the keychain
                // still holds the token.
                if let Err(err) = crate::signin::clear_keychain_token() {
                    eprintln!("stardust: could not sign out: {err}");
                    self.show_sign_out_failed(event_loop);
                    self.refresh_tray();
                    return;
                }
                self.session
                    .live
                    .apply_session(SessionEvent::SignOut, Utc::now());
                if self.auto_sign_in() {
                    // The check timer deletes again in case a running
                    // check saved a new record.
                    self.session.live.queue_sign_out();
                    self.session.wake.notify_one();
                }
                self.session.live.set_observed(ObservedCheck::SignedOut);
                self.sync_session_fields();
                self.refresh_tray();
            }
            SettingsAction::SetInterval(minutes) => {
                self.apply_settings_menu(
                    event_loop,
                    &format!("interval-{minutes}"),
                    Row::CheckEvery,
                );
            }
            SettingsAction::SetStartAtLogin(enabled) => {
                let applied = Self::apply_start_at_login_setting(
                    &mut self.start_at_login,
                    enabled,
                    |value| crate::autostart::set_enabled(value).map_err(|err| err.to_string()),
                    crate::autostart::is_enabled,
                );
                match applied {
                    Ok(()) => self.settings_errors.clear_row(Row::StartAtLogin),
                    Err(err) => {
                        eprintln!("stardust: {err}");
                        self.settings_errors
                            .set_row(Row::StartAtLogin, settings_ui::InlineError::StartAtLogin);
                    }
                }
            }
            SettingsAction::SetCharacterVisible(visible) => {
                let saved = self.update_config(|config| {
                    config.set_character_visible(visible);
                    Ok(())
                });
                match saved {
                    Ok(()) => self.settings_errors.clear_row(Row::ShowCharacter),
                    Err(err) => {
                        eprintln!("stardust: could not save character visibility: {err}");
                        self.settings_errors
                            .set_row(Row::ShowCharacter, settings_ui::InlineError::Save);
                    }
                }
                self.sync_character(event_loop);
            }
            SettingsAction::SetSkin(skin) => {
                self.apply_settings_menu(event_loop, skin.menu_id(), Row::PetSkin);
                self.redraw_character();
            }
            SettingsAction::SetScale(scale) => {
                self.apply_settings_menu(event_loop, scale.menu_id(), Row::PetSize);
                self.redraw_character();
            }
            SettingsAction::SetIntegration { id, on } => self.set_integration(&id, on, None),
            SettingsAction::AcceptConsent { id, host } => {
                self.set_integration(&id, true, Some(&host));
            }
            SettingsAction::SendTest { id } => {
                if Self::request_settings_test(&self.session.live, &id) {
                    self.session.wake.notify_one();
                }
            }
        }
        self.redraw_settings();
    }

    fn apply_settings_menu(&mut self, event_loop: &ActiveEventLoop, id: &str, row: Row) {
        let now = Utc::now();
        let mut effect = MenuEffect::None;
        let saved = self.update_config(|config| {
            effect = apply_menu(config, id, now).map_err(ConfigError::from)?;
            Ok(())
        });
        match saved {
            Ok(()) => {
                self.settings_errors.clear_row(row);
                if matches!(effect, MenuEffect::Refresh) {
                    self.refresh_monitors(event_loop);
                    self.sync_character(event_loop);
                    self.refresh_tray();
                }
            }
            Err(err) => {
                eprintln!("stardust: could not save config: {err}");
                self.settings_errors
                    .set_row(row, settings_ui::InlineError::Save);
            }
        }
    }

    /// Apply an autostart change. `current` is only written after the write
    /// succeeds, so a failure leaves the value the user saw.
    fn apply_start_at_login_setting<E>(
        current: &mut bool,
        requested: bool,
        set_enabled: impl FnOnce(bool) -> Result<(), E>,
        read_enabled: impl FnOnce() -> bool,
    ) -> Result<(), E> {
        set_enabled(requested)?;
        *current = read_enabled();
        Ok(())
    }

    fn update_config(
        &self,
        change: impl FnOnce(&mut Config) -> Result<(), ConfigError>,
    ) -> Result<(), ConfigError> {
        let mut config = self
            .session
            .config
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        save_config_change(&mut config, &self.session.config_path, change)
    }

    fn auto_sign_in(&self) -> bool {
        self.session
            .config
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .features()
            .auto_sign_in
    }

    fn launch_window_on(&self) -> bool {
        self.session
            .config
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .features()
            .launch_sign_in_window
    }

    /// "Sign in..." in the tray, or the settings Account row, with the launch
    /// sign-in window on. Looks in the keychain first, so a sign-in made in a
    /// terminal shows as signed in rather than starting another one.
    fn sign_in_from_menu(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(window) = self.sign_in_window.as_ref() {
            window.surface.window().focus_window();
            return;
        }
        match crate::signin::session() {
            SessionRead::Usable { until } => self.found_session(until),
            SessionRead::Missing => self.open_sign_in_window(event_loop, SignInStart::Normal),
            SessionRead::Unreadable => {
                self.open_sign_in_window(event_loop, SignInStart::KeychainUnreadable)
            }
            SessionRead::Unavailable => {
                self.open_sign_in_window(event_loop, SignInStart::KeychainUnavailable)
            }
        }
    }

    /// The keychain holds a usable record the app did not know about.
    fn found_session(&mut self, until: Option<chrono::DateTime<Utc>>) {
        crate::signin::adopt_session(
            &self.session.live,
            SessionRead::Usable { until },
            Utc::now(),
        );
        self.session.live.set_observed(ObservedCheck::Waiting);
        self.on_sign_in(SignInUpdate::Done);
    }

    fn open_sign_in_window(&mut self, event_loop: &ActiveEventLoop, start: SignInStart) {
        let now = Instant::now();
        let host = server_host(
            &self
                .session
                .config
                .lock()
                .unwrap_or_else(|err| err.into_inner()),
        );
        let model = match start {
            SignInStart::Normal => SignInModel::requesting(host, now),
            SignInStart::KeychainUnreadable => SignInModel::keychain_unreadable(host, now),
            SignInStart::KeychainUnavailable => SignInModel::keychain_unavailable(host, now),
        };
        let lines = model.lines(now, self.language());
        let logical_height = sign_in_ui::logical_height_for_lines(&lines, &self.fonts);
        let monitor = self.monitors.first().copied().unwrap_or(ScreenRect {
            x: 0,
            y: 0,
            width: 1280,
            height: 800,
        });
        let scale = monitor_scale(event_loop, monitor);
        let (width, height) = sign_in_ui::physical_size_for_height(scale, logical_height);
        let origin = centered(monitor, width, height);
        let title = model.title(self.language());
        let attributes = Window::default_attributes()
            .with_title(title.as_str())
            .with_decorations(false)
            .with_resizable(false)
            .with_transparent(true)
            .with_active(true)
            .with_position(PhysicalPosition::new(origin.x, origin.y))
            .with_inner_size(PhysicalSize::new(width, height));
        match self.surface_for(event_loop, attributes) {
            Ok(mut surface) => {
                let scale = window_scale(surface.window());
                let (width, height) = sign_in_ui::physical_size_for_height(scale, logical_height);
                let origin = centered(monitor, width, height);
                let _ = surface
                    .window()
                    .request_inner_size(PhysicalSize::new(width, height));
                surface
                    .window()
                    .set_outer_position(PhysicalPosition::new(origin.x, origin.y));
                let _ = resize_surface(&mut surface);
                surface.window().request_redraw();
                let attempt = if start != SignInStart::Normal {
                    self.session
                        .live
                        .apply_session(SessionEvent::KeychainUnavailable, Utc::now());
                    0
                } else {
                    let state = self.session.live.session().map(|session| session.state());
                    let event = if matches!(
                        state,
                        Some(
                            SessionState::RequestingCode
                                | SessionState::WaitingForApproval
                                | SessionState::Unavailable
                        )
                    ) {
                        SessionEvent::RequestNewCode
                    } else {
                        SessionEvent::StartSignIn
                    };
                    let transition = self.session.live.apply_session(event, Utc::now());
                    if transition
                        .effects
                        .contains(&stardust_core::session_state::SessionEffect::RequestCode)
                    {
                        let attempt = self.session.live.request_new_sign_in();
                        self.session.wake.notify_one();
                        attempt
                    } else {
                        self.session.live.current_attempt()
                    }
                };
                self.session.live.set_sign_in_window_open(true);
                self.sign_in_window = Some(SignInWindow {
                    surface,
                    model,
                    attempt,
                    cursor_x: -1.0,
                    cursor_y: -1.0,
                    layout: sign_in_ui::SignInLayout::default(),
                    pressed: None,
                    clipboard: None,
                    title,
                    next_tick: None,
                });
            }
            Err(err) => self.fail(event_loop, err),
        }
    }

    /// Closing always stops the polling, because every flow under this flag
    /// belongs to this window and nothing could cancel one left behind. The app
    /// keeps running in the tray.
    fn close_sign_in_window(&mut self, event_loop: &ActiveEventLoop) {
        if self.sign_in_window.take().is_none() {
            return;
        }
        self.session.live.set_sign_in_window_open(false);
        self.session
            .live
            .apply_session(SessionEvent::Cancel, Utc::now());
        self.session.live.request_cancel();
        self.session.wake.notify_one();
        if std::mem::take(&mut self.pending_first_run) {
            self.open_settings(event_loop, true);
        }
        self.refresh_tray();
    }

    fn sign_in_window_id(&self) -> Option<WindowId> {
        self.sign_in_window
            .as_ref()
            .map(|window| window.surface.window().id())
    }

    /// Redraw only this window. The title changes when the state does, and
    /// the tray is left alone, because rebuilding its menu every second could
    /// disturb one that is open.
    fn redraw_sign_in_window(&mut self) {
        let language = self.language();
        let now = Instant::now();
        let Some(window) = self.sign_in_window.as_mut() else {
            return;
        };
        let title = window.model.title(language);
        if title != window.title {
            window.surface.window().set_title(&title);
            window.title = title;
        }
        let lines = window.model.lines(now, language);
        let logical_height = sign_in_ui::logical_height_for_lines(&lines, &self.fonts);
        let scale = window_scale(window.surface.window());
        let (width, height) = sign_in_ui::physical_size_for_height(scale, logical_height);
        let current = window.surface.window().inner_size();
        if current.width != width || current.height != height {
            let _ = window
                .surface
                .window()
                .request_inner_size(PhysicalSize::new(width, height));
        }
        window.next_tick = window.model.next_wake(now);
        window.surface.window().request_redraw();
    }

    fn paint_sign_in_window(&mut self) {
        let language = self.language();
        let Some(window) = self.sign_in_window.as_mut() else {
            return;
        };
        if resize_surface(&mut window.surface).is_err() {
            return;
        }
        let scale = window_scale(window.surface.window());
        let theme = match window.surface.window().theme() {
            Some(winit::window::Theme::Dark) => DARK,
            _ => LIGHT,
        };
        let lines = window.model.lines(Instant::now(), language);
        let Ok(mut buffer) = window.surface.buffer_mut() else {
            return;
        };
        let width = buffer.width().get();
        let height = buffer.height().get();
        window.layout = sign_in_ui::paint_sign_in(
            &mut buffer,
            width,
            height,
            scale,
            theme,
            &self.fonts,
            &lines,
        );
        let _ = buffer.present();
    }

    fn on_sign_in_window_key(&mut self, event_loop: &ActiveEventLoop, event: &KeyEvent) {
        if event.state != ElementState::Pressed || event.repeat {
            return;
        }
        let Some(key) = window_key(&event.logical_key, self.shift) else {
            return;
        };
        let Some(window) = self.sign_in_window.as_mut() else {
            return;
        };
        let action = window.model.handle_key(key, Instant::now());
        self.apply_sign_in_window(event_loop, action);
        self.redraw_sign_in_window();
    }

    fn press_sign_in_window(&mut self) {
        let Some(window) = self.sign_in_window.as_mut() else {
            return;
        };
        if cursor_known(window.cursor_x, window.cursor_y) {
            window.model.pointer_down();
            window.pressed = sign_in_press_at(window);
        } else {
            window.pressed = None;
        }
        self.redraw_sign_in_window();
    }

    fn release_sign_in_window(&mut self, event_loop: &ActiveEventLoop) {
        let Some(window) = self.sign_in_window.as_ref() else {
            return;
        };
        let pressed = window.pressed;
        let released = sign_in_press_at(window);
        if let Some(window) = self.sign_in_window.as_mut() {
            window.pressed = None;
        }
        if let Some(target) = released_target(pressed, released) {
            self.activate_sign_in_target(event_loop, target);
        }
        self.redraw_sign_in_window();
    }

    fn activate_sign_in_target(&mut self, event_loop: &ActiveEventLoop, target: SignInPress) {
        match target {
            SignInPress::Close => self.close_sign_in_window(event_loop),
            SignInPress::Line(index) => {
                let Some(window) = self.sign_in_window.as_mut() else {
                    return;
                };
                let action = window.model.click(index, Instant::now());
                self.apply_sign_in_window(event_loop, action);
            }
        }
    }

    fn apply_sign_in_window(&mut self, event_loop: &ActiveEventLoop, action: SignInAction) {
        match action {
            SignInAction::None => return,
            SignInAction::Moved => {}
            SignInAction::Open(url) => {
                let outcome = browser::open_detached(&url);
                if outcome != OpenOutcome::Opened {
                    if let Some(window) = self.sign_in_window.as_mut() {
                        window.model.note_browser_failed();
                    }
                }
            }
            SignInAction::Copy(user_code) => {
                if let Some(window) = self.sign_in_window.as_mut() {
                    let copied = copy_user_code(&mut window.clipboard, &user_code);
                    window.model.note_copied(copied);
                }
            }
            SignInAction::Close => {
                self.close_sign_in_window(event_loop);
                return;
            }
            SignInAction::Restart => {
                if self.restart_sign_in(event_loop) {
                    return;
                }
            }
        }
        self.redraw_sign_in_window();
    }

    /// Ask for a new code. Returns true when the window closed instead, because
    /// the keychain turned out to hold a usable record.
    fn restart_sign_in(&mut self, event_loop: &ActiveEventLoop) -> bool {
        let reread = self
            .sign_in_window
            .as_ref()
            .is_some_and(|window| window.model.is_keychain_unreadable());
        if reread {
            match crate::signin::session() {
                SessionRead::Usable { until } => {
                    self.found_session(until);
                    self.close_sign_in_window(event_loop);
                    return true;
                }
                SessionRead::Unreadable | SessionRead::Unavailable => return false,
                SessionRead::Missing => {}
            }
        }
        let transition = self
            .session
            .live
            .apply_session(SessionEvent::RequestNewCode, Utc::now());
        let attempt = if transition
            .effects
            .contains(&stardust_core::session_state::SessionEffect::RequestCode)
        {
            let attempt = self.session.live.request_new_sign_in();
            self.session.wake.notify_one();
            attempt
        } else {
            self.session.live.current_attempt()
        };
        if let Some(window) = self.sign_in_window.as_mut() {
            window.attempt = attempt;
            window.model.start_over(Instant::now());
        }
        false
    }

    /// The window for this attempt, if it is still the one on screen.
    fn sign_in_window_for(&mut self, attempt: u64) -> Option<&mut SignInWindow> {
        self.sign_in_window
            .as_mut()
            .filter(|window| window.attempt == attempt)
    }

    /// A phase change from the check timer: the last poll did or did not
    /// reach HelloOrbit.
    fn sync_sign_in_phase(&mut self) {
        let (user_code, reachable, event) = match self.session.live.phase() {
            FlowPhase::Waiting { user_code } => (user_code, true, SessionEvent::PollPending),
            FlowPhase::Offline { user_code } => (user_code, false, SessionEvent::PollOffline),
            FlowPhase::Idle => return,
        };
        self.session.live.apply_session(event, Utc::now());
        let changed = self
            .sign_in_window
            .as_mut()
            .is_some_and(|window| window.model.on_connection(&user_code, reachable));
        if changed {
            self.redraw_sign_in_window();
        }
    }

    /// The countdown, and closing after a sign-in. Returns when to wake next.
    fn tick_sign_in_window(&mut self, event_loop: &ActiveEventLoop) -> Option<Instant> {
        let now = Instant::now();
        self.session.live.session_at(Utc::now());
        let window = self.sign_in_window.as_mut()?;
        if window.next_tick.is_some_and(|at| now >= at) {
            match window.model.tick(now) {
                Tick::Close => {
                    self.close_sign_in_window(event_loop);
                    return None;
                }
                Tick::Changed => self.redraw_sign_in_window(),
                Tick::Idle => window.next_tick = window.model.next_wake(now),
            }
        }
        self.sign_in_window.as_ref()?.next_tick
    }

    /// Sign out from the tray or the settings window with the launch sign-in
    /// window on. Immediate, like the settings row has always been.
    fn sign_out_under_flag(&mut self, event_loop: &ActiveEventLoop) {
        match crate::signin::begin_sign_out(&KeychainTokenStore::new(), &self.session.live) {
            Ok(()) => {
                self.session.wake.notify_one();
                self.sync_session_fields();
                self.close_sign_in_window(event_loop);
            }
            Err(err) => {
                eprintln!("stardust: could not sign out: {err}");
                self.show_sign_out_failed(event_loop);
            }
        }
        self.refresh_tray();
    }

    /// No window may be open, so this goes in a bubble.
    fn show_sign_out_failed(&mut self, event_loop: &ActiveEventLoop) {
        let language = self.language();
        self.refresh_monitors(event_loop);
        self.show_bubble(
            event_loop,
            Presentation {
                show_bubble: true,
                show_os_notification: false,
                summary: Summary {
                    lines: vec![
                        tr(language, Msg::SignOutFailed).to_string(),
                        tr(language, Msg::SignOutFailedHint).to_string(),
                    ],
                    details_url: String::new(),
                },
            },
        );
    }

    fn start_sign_in(&mut self) {
        if self.sign_in_running {
            return;
        }
        if self.auto_sign_in() {
            // The check timer runs the device flow; no sign-in thread.
            if let FlowPhase::Waiting { .. } | FlowPhase::Offline { .. } = self.session.live.phase()
            {
                self.sync_session_fields();
                return;
            }
            let transition = self
                .session
                .live
                .apply_session(SessionEvent::StartSignIn, Utc::now());
            if transition
                .effects
                .contains(&stardust_core::session_state::SessionEffect::RequestCode)
            {
                self.session.live.request_connect();
                self.session.wake.notify_one();
            }
            self.sync_session_fields();
            return;
        }
        let transition = self
            .session
            .live
            .apply_session(SessionEvent::StartSignIn, Utc::now());
        if !transition
            .effects
            .contains(&stardust_core::session_state::SessionEffect::RequestCode)
        {
            self.sync_session_fields();
            return;
        }
        self.sign_in_running = true;
        let config = self
            .session
            .config
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone();
        let inbox = self.session.inbox.clone();
        let live = self.session.live.clone();
        let spawned = std::thread::Builder::new()
            .name("stardust-sign-in".to_string())
            .spawn(move || {
                let result = crate::signin::sign_in_with(&config, &live, &mut |code, _, _| {
                    inbox.push(UiMsg::SignIn(SignInUpdate::Code(code.to_string())));
                });
                inbox.push(UiMsg::SignIn(match result {
                    Ok(()) => SignInUpdate::Done,
                    Err(err) => {
                        eprintln!("stardust: sign-in: {err}");
                        SignInUpdate::Failed
                    }
                }));
            });
        if spawned.is_err() {
            self.session
                .live
                .apply_session(SessionEvent::ServiceUnavailable, Utc::now());
            self.sign_in_running = false;
        }
        self.sync_session_fields();
    }

    fn on_sign_in(&mut self, update: SignInUpdate) {
        let done = matches!(update, SignInUpdate::Done);
        match update {
            SignInUpdate::Code(_) => {}
            SignInUpdate::Done => {
                self.sign_in_running = false;
            }
            SignInUpdate::Failed => {
                self.sign_in_running = false;
            }
            SignInUpdate::Issued {
                attempt,
                code,
                lifetime,
            } => {
                if let Some(window) = self.sign_in_window_for(attempt) {
                    window.model.on_code(code, lifetime, Instant::now());
                }
            }
            SignInUpdate::Ended { attempt, end } => {
                if let Some(window) = self.sign_in_window_for(attempt) {
                    window.model.on_end(end, Instant::now());
                }
            }
        }
        self.sync_session_fields();
        if done {
            let signed_in_now = self
                .session
                .live
                .session()
                .is_some_and(|session| session.is_signed_in());
            if signed_in_now {
                // Not numbered: the token is already saved, so whichever
                // attempt this was, the app is signed in.
                if let Some(window) = self.sign_in_window.as_mut() {
                    window.model.on_signed_in(Instant::now());
                }
                self.session.manual.store(true, Ordering::SeqCst);
                self.session.wake.notify_one();
            }
        }
        self.redraw_sign_in_window();
        if self.auto_sign_in() || self.launch_window_on() {
            self.refresh_tray();
        }
        self.redraw_settings();
    }

    fn pet_window_size(&self) -> WindowSize {
        let config = self
            .session
            .config
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        pet_frame(config.pet_skin(), config.pet_scale()).canvas
    }

    fn sync_character(&mut self, event_loop: &ActiveEventLoop) {
        let visible = self
            .session
            .config
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .character_visible();
        if !visible {
            self.character = None;
            self.drag = None;
            return;
        }
        let size = self.pet_window_size();
        if let Some(surface) = self.character.as_ref() {
            let current = surface.window().inner_size();
            if current.width != size.width || current.height != size.height {
                let _ = surface
                    .window()
                    .request_inner_size(PhysicalSize::new(size.width, size.height));
            }
            surface.window().request_redraw();
            return;
        }
        let stored = self
            .session
            .config
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .character_position();
        let layout = layout_bubble(&LayoutRequest {
            character_visible: true,
            stored_position: stored,
            monitors: &self.monitors,
            character_size: size,
            bubble_size: WindowSize {
                width: 1,
                height: 1,
            },
        });
        let Some(origin) = layout.character_origin else {
            return;
        };
        match self.open_window(event_loop, origin, size.width, size.height) {
            Ok(surface) => {
                surface.window().request_redraw();
                self.character = Some(surface);
            }
            Err(err) => self.fail(event_loop, err),
        }
    }

    fn show_bubble(&mut self, event_loop: &ActiveEventLoop, presentation: Presentation) {
        if !presentation.show_bubble {
            self.bubble = None;
            return;
        }
        let (width, height) = font::text_size(&presentation.summary.lines);
        let (visible, stored) = {
            let config = self
                .session
                .config
                .lock()
                .unwrap_or_else(|err| err.into_inner());
            (config.character_visible(), config.character_position())
        };
        let layout = layout_bubble(&LayoutRequest {
            character_visible: visible,
            stored_position: stored,
            monitors: &self.monitors,
            character_size: self.pet_window_size(),
            bubble_size: WindowSize { width, height },
        });
        match self.open_window(event_loop, layout.origin, width, height) {
            Ok(surface) => {
                surface.window().request_redraw();
                self.bubble = Some(Bubble {
                    surface,
                    presentation,
                    deadline: Instant::now() + stardust_core::policy::BUBBLE_VISIBLE_FOR,
                });
            }
            Err(err) => self.fail(event_loop, err),
        }
    }

    fn dismiss_expired(&mut self) {
        if self
            .bubble
            .as_ref()
            .is_some_and(|bubble| Instant::now() >= bubble.deadline)
        {
            self.bubble = None;
        }
    }

    fn open_bubble_link(&mut self) {
        let Some(presentation) = self
            .bubble
            .as_ref()
            .map(|bubble| bubble.presentation.clone())
        else {
            return;
        };
        if presentation.summary.details_url.is_empty() {
            self.bubble = None;
            return;
        }
        {
            let config = self
                .session
                .config
                .lock()
                .unwrap_or_else(|err| err.into_inner());
            let _ = open_details(&config, &presentation.summary.details_url);
        }
        self.bubble = None;
    }

    fn drain(&mut self, event_loop: &ActiveEventLoop) {
        while self.failure.is_none() {
            let Some(message) = self.session.inbox.try_pop() else {
                break;
            };
            match message {
                UiMsg::Menu(id) => self.on_menu(event_loop, &id),
                UiMsg::Checked(presentation) => {
                    self.refresh_monitors(event_loop);
                    self.sync_character(event_loop);
                    self.show_bubble(event_loop, presentation);
                    self.redraw_character();
                    self.refresh_tray();
                    self.redraw_panel();
                }
                UiMsg::Pet => {
                    if self.session.live.observed() == ObservedCheck::SignedOut {
                        self.signed_in = false;
                    }
                    self.sync_character(event_loop);
                    self.redraw_character();
                    self.refresh_tray();
                    self.redraw_panel();
                    self.sync_sign_in_phase();
                }
                UiMsg::SignIn(update) => self.on_sign_in(update),
            }
        }
    }

    fn on_menu(&mut self, event_loop: &ActiveEventLoop, id: &str) {
        match id {
            "settings" => {
                self.open_settings(event_loop, false);
                return;
            }
            "sign-in" if self.launch_window_on() => {
                self.sign_in_from_menu(event_loop);
                return;
            }
            "sign-out" if self.launch_window_on() => {
                self.sign_out_under_flag(event_loop);
                self.redraw_settings();
                return;
            }
            "sign-in" => {
                self.open_settings(event_loop, false);
                if !self.signed_in {
                    self.start_sign_in();
                }
                self.redraw_settings();
                return;
            }
            "integrations" => {
                self.open_integrations(event_loop);
                return;
            }
            other => {
                if let Some(target) = test_send_target(other) {
                    let routing = self
                        .session
                        .config
                        .lock()
                        .unwrap_or_else(|err| err.into_inner())
                        .features()
                        .routing;
                    if routing {
                        // Posted from the check timer, like every alert.
                        self.session.live.request_test(target);
                        self.session.wake.notify_one();
                    }
                    return;
                }
            }
        }
        let now = Utc::now();
        let effect = {
            let mut config = self
                .session
                .config
                .lock()
                .unwrap_or_else(|err| err.into_inner());
            config.adopt_saved_integrations(&self.session.config_path);
            match apply_menu(&mut config, id, now) {
                Ok(effect) => {
                    if matches!(effect, MenuEffect::Refresh) {
                        if let Err(err) = save_config(&self.session.config_path, &config) {
                            eprintln!("stardust: could not save config: {err}");
                        }
                    }
                    effect
                }
                Err(err) => {
                    eprintln!("stardust: could not apply menu: {err}");
                    MenuEffect::None
                }
            }
        };
        match effect {
            MenuEffect::None => {}
            MenuEffect::Quit => {
                self.session.quit.store(true, Ordering::SeqCst);
                self.session.wake.notify_one();
                event_loop.exit();
            }
            MenuEffect::CheckNow => {
                self.session.manual.store(true, Ordering::SeqCst);
                self.session.wake.notify_one();
            }
            MenuEffect::Refresh => {
                self.refresh_monitors(event_loop);
                self.sync_character(event_loop);
                self.refresh_tray();
                self.redraw_settings();
            }
        }
    }

    fn refresh_tray(&self) {
        let observed = self.session.live.observed();
        let scale = self.session.live.scale_factor();
        let language = self.language();
        let (text, glyph) = {
            let config = self
                .session
                .config
                .lock()
                .unwrap_or_else(|err| err.into_inner());
            let local = Utc::now().with_timezone(&config.schedule().timezone());
            let pose = pet_pose(observed, config.schedule().is_quiet_at(local));
            (
                tray_text(&config, &self.session.live, language),
                tray_glyph(pose),
            )
        };
        if let Some(tray) = self.session.tray.borrow().as_ref() {
            if let Err(err) = tray.apply(&text, glyph, scale, language) {
                eprintln!("stardust: could not update the tray menu: {err}");
            }
        }
    }

    fn redraw_character(&self) {
        if let Some(surface) = self.character.as_ref() {
            surface.window().request_redraw();
        }
    }

    fn pet_paint(&self) -> (PetSkin, PetPose, PetScale) {
        let observed = self.session.live.observed();
        let config = self
            .session
            .config
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let local = Utc::now().with_timezone(&config.schedule().timezone());
        let pose = pet_pose(observed, config.schedule().is_quiet_at(local));
        (config.pet_skin(), pose, config.pet_scale())
    }

    fn save_character_position(&self, point: ScreenPoint) {
        let mut config = self
            .session
            .config
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        config.adopt_saved_integrations(&self.session.config_path);
        config.set_character_position(point);
        if let Err(err) = save_config(&self.session.config_path, &config) {
            eprintln!("stardust: could not save config: {err}");
        }
    }

    fn character_id(&self) -> Option<WindowId> {
        self.character.as_ref().map(|surface| surface.window().id())
    }

    fn bubble_id(&self) -> Option<WindowId> {
        self.bubble
            .as_ref()
            .map(|bubble| bubble.surface.window().id())
    }
}

impl ApplicationHandler<Wake> for PopupApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.refresh_monitors(event_loop);
        if !self.started {
            self.started = true;
            self.install_tray();
            if self.failure.is_some() {
                event_loop.exit();
                return;
            }
            let onboarded = self
                .session
                .config
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .onboarded();
            let session = self.launch_session.take().unwrap_or(SessionRead::Missing);
            match opens_at_launch(self.launch_window_on(), session) {
                LaunchWindow::None => {
                    if !onboarded {
                        self.open_settings(event_loop, true);
                    }
                }
                LaunchWindow::SignIn => {
                    self.pending_first_run = !onboarded;
                    self.open_sign_in_window(event_loop, SignInStart::Normal);
                }
                LaunchWindow::KeychainUnreadable => {
                    self.pending_first_run = !onboarded;
                    self.open_sign_in_window(event_loop, SignInStart::KeychainUnreadable);
                }
                LaunchWindow::KeychainUnavailable => {
                    self.pending_first_run = !onboarded;
                    self.open_sign_in_window(event_loop, SignInStart::KeychainUnavailable);
                }
            }
        }
        self.sync_character(event_loop);
        self.drain(event_loop);
        self.refresh_tray();
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, _event: Wake) {
        self.drain(event_loop);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.sign_in_window_id() == Some(id) {
            match event {
                // Closing the window stops polling. The app stays in the tray.
                WindowEvent::CloseRequested => self.close_sign_in_window(event_loop),
                WindowEvent::RedrawRequested => self.paint_sign_in_window(),
                WindowEvent::Resized(_) => self.redraw_sign_in_window(),
                WindowEvent::ModifiersChanged(modifiers) => {
                    self.shift = modifiers.state().shift_key();
                }
                WindowEvent::KeyboardInput { event, .. } => {
                    self.on_sign_in_window_key(event_loop, &event);
                }
                WindowEvent::CursorMoved { position, .. } => {
                    if let Some(window) = self.sign_in_window.as_mut() {
                        let scale = window_scale(window.surface.window());
                        (window.cursor_x, window.cursor_y) = logical_cursor(position, scale);
                    }
                }
                WindowEvent::CursorLeft { .. } => {
                    if let Some(window) = self.sign_in_window.as_mut() {
                        window.cursor_x = -1.0;
                        window.cursor_y = -1.0;
                        window.pressed = None;
                    }
                }
                WindowEvent::ScaleFactorChanged { .. } => {
                    self.redraw_sign_in_window();
                }
                WindowEvent::MouseInput {
                    state,
                    button: MouseButton::Left,
                    ..
                } => match state {
                    ElementState::Pressed => {
                        self.press_sign_in_window();
                        self.drag_sign_in_title();
                    }
                    ElementState::Released => self.release_sign_in_window(event_loop),
                },
                _ => {}
            }
            return;
        }
        if self.settings_id() == Some(id) {
            match event {
                WindowEvent::CloseRequested => self.close_settings(),
                WindowEvent::RedrawRequested => self.paint_settings(),
                WindowEvent::Resized(_) => self.redraw_settings(),
                WindowEvent::ModifiersChanged(modifiers) => {
                    self.shift = modifiers.state().shift_key();
                }
                WindowEvent::KeyboardInput { event, .. } => {
                    self.on_settings_key(event_loop, &event);
                }
                WindowEvent::CursorMoved { position, .. } => {
                    if let Some(settings) = self.settings.as_mut() {
                        let scale = window_scale(settings.surface.window());
                        (settings.cursor_x, settings.cursor_y) = logical_cursor(position, scale);
                    }
                    self.redraw_settings();
                }
                WindowEvent::CursorLeft { .. } => {
                    if let Some(settings) = self.settings.as_mut() {
                        settings.cursor_x = -1.0;
                        settings.cursor_y = -1.0;
                        settings.pressed = None;
                    }
                    self.redraw_settings();
                }
                WindowEvent::ScaleFactorChanged { .. } => {
                    self.redraw_settings();
                }
                WindowEvent::MouseInput {
                    state,
                    button: MouseButton::Left,
                    ..
                } => match state {
                    ElementState::Pressed => {
                        self.press_settings();
                        self.drag_settings_title();
                    }
                    ElementState::Released => self.release_settings(event_loop),
                },
                _ => {}
            }
            return;
        }
        match event {
            WindowEvent::CloseRequested => {
                if self.character_id() == Some(id) {
                    let mut config = self
                        .session
                        .config
                        .lock()
                        .unwrap_or_else(|err| err.into_inner());
                    config.adopt_saved_integrations(&self.session.config_path);
                    config.set_character_visible(false);
                    if let Err(err) = save_config(&self.session.config_path, &config) {
                        eprintln!("stardust: could not save config: {err}");
                    }
                    drop(config);
                    self.character = None;
                    self.refresh_tray();
                }
                if self.bubble_id() == Some(id) {
                    self.bubble = None;
                }
            }
            WindowEvent::RedrawRequested => {
                if self.character_id() == Some(id) {
                    let (skin, pose, scale) = self.pet_paint();
                    if let Some(surface) = self.character.as_mut() {
                        paint_character(surface, skin, pose, scale);
                    }
                }
                if self.bubble_id() == Some(id) {
                    if let Some(bubble) = self.bubble.as_mut() {
                        paint_bubble(&mut bubble.surface, &bubble.presentation, &self.painter);
                    }
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                if self.bubble_id() == Some(id) && state == ElementState::Pressed {
                    self.open_bubble_link();
                }
                if self.character_id() == Some(id) {
                    match state {
                        ElementState::Pressed => {
                            self.drag = Some(Drag {
                                grab_x: f64::NAN,
                                grab_y: f64::NAN,
                            });
                        }
                        ElementState::Released => {
                            if let Some(surface) = self.character.as_ref() {
                                if let Ok(position) = surface.window().outer_position() {
                                    self.save_character_position(ScreenPoint {
                                        x: position.x,
                                        y: position.y,
                                    });
                                }
                            }
                            self.drag = None;
                        }
                    }
                }
            }
            WindowEvent::Resized(_) => {
                if self.character_id() == Some(id) || self.bubble_id() == Some(id) {
                    if self.character_id() == Some(id) {
                        self.redraw_character();
                    }
                    if self.bubble_id() == Some(id) {
                        if let Some(bubble) = self.bubble.as_ref() {
                            bubble.surface.window().request_redraw();
                        }
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } if self.character_id() == Some(id) => {
                let Some(drag) = self.drag.as_mut() else {
                    return;
                };
                if drag.grab_x.is_nan() {
                    drag.grab_x = position.x;
                    drag.grab_y = position.y;
                    return;
                }
                let Some(surface) = self.character.as_ref() else {
                    return;
                };
                if let Ok(outer) = surface.window().outer_position() {
                    let x = outer.x + position.x as i32 - drag.grab_x as i32;
                    let y = outer.y + position.y as i32 - drag.grab_y as i32;
                    surface
                        .window()
                        .set_outer_position(PhysicalPosition::new(x, y));
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.drain(event_loop);
        if self.failure.is_some() || self.session.quit.load(Ordering::SeqCst) {
            event_loop.exit();
            return;
        }
        self.dismiss_expired();
        let sign_in_wake = self.tick_sign_in_window(event_loop);
        let visible = self
            .session
            .config
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .character_visible();
        if !visible {
            self.character = None;
        }
        let now = Instant::now();
        if now >= self.next_tray_refresh {
            self.refresh_tray();
            self.next_tray_refresh = now + TRAY_REFRESH;
        }
        let wake_at = match &self.bubble {
            Some(bubble) => bubble.deadline.min(self.next_tray_refresh),
            None => self.next_tray_refresh,
        };
        // Sooner only while the sign-in window has a clock on screen.
        let wake_at = sign_in_wake.map_or(wake_at, |at| at.min(wake_at));
        event_loop.set_control_flow(ControlFlow::WaitUntil(wake_at));
    }
}

/// A usable window scale. Windows and macOS can report a fractional value.
fn usable_scale(scale: f64) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale as f32
    } else {
        1.0
    }
}

fn window_scale(window: &Window) -> f32 {
    usable_scale(window.scale_factor())
}

/// Pick the scale of the monitor the new window asks for. The window's own
/// scale is authoritative as soon as winit has created it.
fn monitor_scale(event_loop: &ActiveEventLoop, monitor: ScreenRect) -> f32 {
    event_loop
        .available_monitors()
        .find(|candidate| {
            let position = candidate.position();
            let size = candidate.size();
            ScreenRect {
                x: position.x,
                y: position.y,
                width: size.width,
                height: size.height,
            } == monitor
        })
        .map(|found| usable_scale(found.scale_factor()))
        .unwrap_or(1.0)
}

/// CursorMoved is physical. The layout and hit targets are logical.
fn logical_cursor(position: PhysicalPosition<f64>, scale: f32) -> (f32, f32) {
    let scale = usable_scale(scale as f64) as f64;
    ((position.x / scale) as f32, (position.y / scale) as f32)
}

/// The HelloOrbit host, without a scheme.
fn server_host(config: &Config) -> String {
    let server = resolve_server_base(
        config.server_base_url(),
        std::env::var(ENV_SERVER_URL).ok().as_deref(),
    )
    .unwrap_or_else(|_| stardust_core::api::DEFAULT_SERVER_BASE.to_string());
    https_origin(&server)
        .unwrap_or(server)
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .to_string()
}

/// The keys the settings and sign-in windows act on.
fn window_key(key: &WinitKey, shift: bool) -> Option<Key> {
    Some(match key {
        WinitKey::Named(NamedKey::ArrowUp) => Key::Up,
        WinitKey::Named(NamedKey::ArrowDown) => Key::Down,
        WinitKey::Named(NamedKey::ArrowLeft) => Key::Left,
        WinitKey::Named(NamedKey::ArrowRight) => Key::Right,
        WinitKey::Named(NamedKey::Tab) if shift => Key::BackTab,
        WinitKey::Named(NamedKey::Tab) => Key::Tab,
        WinitKey::Named(NamedKey::Enter | NamedKey::Space) => Key::Activate,
        WinitKey::Named(NamedKey::Escape) => Key::Escape,
        WinitKey::Named(NamedKey::Home) => Key::Home,
        WinitKey::Named(NamedKey::End) => Key::End,
        _ => return None,
    })
}

/// Only the user code goes on the clipboard. A clipboard that cannot be reached
/// (a Wayland session with no X11 bridge, for one) is reported in the window.
fn copy_user_code(clipboard: &mut Option<arboard::Clipboard>, user_code: &str) -> bool {
    if clipboard.is_none() {
        match arboard::Clipboard::new() {
            Ok(opened) => *clipboard = Some(opened),
            Err(err) => {
                eprintln!("stardust: could not reach the clipboard: {err}");
                return false;
            }
        }
    }
    let Some(opened) = clipboard.as_mut() else {
        return false;
    };
    match opened.set_text(user_code) {
        Ok(()) => true,
        Err(err) => {
            eprintln!("stardust: could not copy the code: {err}");
            false
        }
    }
}

fn resize_surface(surface: &mut SbSurface) -> Result<(), String> {
    let size = surface.window().inner_size();
    let (Some(width), Some(height)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
    else {
        return Ok(());
    };
    surface.resize(width, height).map_err(|err| err.to_string())
}

fn paint_character(surface: &mut SbSurface, skin: PetSkin, pose: PetPose, scale: PetScale) {
    if resize_surface(surface).is_err() {
        return;
    }
    let Ok(mut buffer) = surface.buffer_mut() else {
        return;
    };
    let frame = sprites::render_pet(skin, pose, scale);
    let width = buffer.width().get();
    let height = buffer.height().get();
    for pixel in buffer.iter_mut() {
        *pixel = 0;
    }
    let copy_w = frame.width.min(width);
    let copy_h = frame.height.min(height);
    for y in 0..copy_h {
        for x in 0..copy_w {
            let index = ((y * frame.width + x) * 4) as usize;
            buffer[(y * width + x) as usize] = pack_xrgb([
                frame.pixels[index],
                frame.pixels[index + 1],
                frame.pixels[index + 2],
                frame.pixels[index + 3],
            ]);
        }
    }
    let _ = buffer.present();
}

fn pack_xrgb(px: [u8; 4]) -> u32 {
    if px[3] < 128 {
        0
    } else {
        (u32::from(px[0]) << 16) | (u32::from(px[1]) << 8) | u32::from(px[2])
    }
}

fn paint_bubble(surface: &mut SbSurface, presentation: &Presentation, painter: &Painter) {
    if resize_surface(surface).is_err() {
        return;
    }
    let Ok(mut buffer) = surface.buffer_mut() else {
        return;
    };
    let width = buffer.width().get();
    let height = buffer.height().get();
    for pixel in buffer.iter_mut() {
        *pixel = BUBBLE_COLOR;
    }
    let radius = 8u32.min(width / 4).min(height / 4);
    for y in 0..height {
        for x in 0..width {
            if corner_outside(x, y, width, height, radius) {
                buffer[(y * width + x) as usize] = 0;
            }
        }
    }
    for (row, line) in presentation.summary.lines.iter().take(6).enumerate() {
        let pen = Pen {
            x: font::PAD as i32,
            y: (font::PAD + row as u32 * font::CELL_H * font::SCALE) as i32,
            color: TEXT_COLOR,
            scale: font::SCALE,
        };
        painter.draw(&mut buffer, width, line, pen, font::MAX_COLUMNS);
    }
    let _ = buffer.present();
}

fn corner_outside(x: u32, y: u32, width: u32, height: u32, radius: u32) -> bool {
    let (cx, cy) = if x < radius && y < radius {
        (radius, radius)
    } else if x >= width.saturating_sub(radius) && y < radius {
        (width - radius, radius)
    } else if x < radius && y >= height.saturating_sub(radius) {
        (radius, height - radius)
    } else if x >= width.saturating_sub(radius) && y >= height.saturating_sub(radius) {
        (width - radius, height - radius)
    } else {
        return false;
    };
    let dx = x as i32 - cx as i32;
    let dy = y as i32 - cy as i32;
    dx * dx + dy * dy > (radius as i32) * (radius as i32)
}

fn open_details(config: &stardust_core::config::Config, url: &str) -> OpenOutcome {
    let Ok(base) = resolve_server_base(
        config.server_base_url(),
        std::env::var(ENV_SERVER_URL).ok().as_deref(),
    ) else {
        return OpenOutcome::Failed;
    };
    if is_allowed_https_url(&base, url) {
        browser::open(url)
    } else {
        OpenOutcome::Failed
    }
}

fn centered(monitor: ScreenRect, width: u32, height: u32) -> ScreenPoint {
    let x = monitor.x + (i64::from(monitor.width) - i64::from(width)).max(0) as i32 / 2;
    let y = monitor.y + (i64::from(monitor.height) - i64::from(height)).max(0) as i32 / 2;
    ScreenPoint { x, y }
}

#[cfg(test)]
mod tests {
    use super::{
        centered, cursor_known, logical_cursor, released_target, save_config_change,
        sign_in_stage_for, PopupApp,
    };
    use crate::live::LivePet;
    use crate::ui::{Theme, DARK, LIGHT};
    use stardust_core::connect::{FlowPhase, IssuedCode};
    use stardust_core::delivery::Outcome;
    use stardust_core::i18n::Language;
    use stardust_core::position::{ScreenPoint, ScreenRect};
    use stardust_core::session_state::{Session, SessionEvent};
    use stardust_core::settings::SignInStage;
    use stardust_core::signin_window::{SignInEnd, SignInLineKind, SignInModel, SignInRow};
    use std::time::{Duration, Instant};
    use winit::dpi::PhysicalPosition;

    fn issued() -> IssuedCode {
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
        model.on_code(issued(), Duration::from_secs(582), t0);
        model
    }

    fn all_sign_in_states(t0: Instant) -> Vec<(&'static str, SignInModel)> {
        let waiting = waiting(t0);
        let mut copied = waiting.clone();
        copied.note_copied(true);
        let mut copy_failed = waiting.clone();
        copy_failed.note_copied(false);
        let mut browser_failed = waiting.clone();
        browser_failed.note_browser_failed();
        let mut reconnecting = waiting.clone();
        reconnecting.on_connection("ABCD-EFGH", false);
        let mut signed_in = waiting.clone();
        signed_in.on_signed_in(t0);
        let mut denied = waiting.clone();
        denied.on_end(SignInEnd::Denied, t0);
        let mut expired = waiting.clone();
        expired.on_end(SignInEnd::Expired, t0);
        let mut offline = waiting.clone();
        offline.on_end(SignInEnd::Offline, t0);
        let mut unavailable = waiting.clone();
        unavailable.on_end(SignInEnd::Unavailable, t0);
        let mut keychain_failed = waiting.clone();
        keychain_failed.on_end(SignInEnd::KeychainFailed, t0);
        vec![
            ("requesting", SignInModel::requesting("helloorbit.app", t0)),
            ("waiting", waiting),
            ("copied", copied),
            ("copy-failed", copy_failed),
            ("browser-failed", browser_failed),
            ("reconnecting", reconnecting),
            ("signed-in", signed_in),
            ("denied", denied),
            ("expired", expired),
            ("offline", offline),
            ("unavailable", unavailable),
            ("keychain-failed", keychain_failed),
            (
                "keychain-unreadable",
                SignInModel::keychain_unreadable("helloorbit.app", t0),
            ),
            (
                "keychain-unavailable",
                SignInModel::keychain_unavailable("helloorbit.app", t0),
            ),
        ]
    }

    fn sign_in_pixels(
        model: &SignInModel,
        now: Instant,
        scale: f32,
        theme: Theme,
    ) -> (Vec<u32>, u32, u32, crate::sign_in_ui::SignInLayout) {
        let lines = model.lines(now, Language::English);
        let fonts = crate::ui::Fonts::new();
        let logical_height = crate::sign_in_ui::logical_height_for_lines(&lines, &fonts);
        let (width, height) = crate::sign_in_ui::physical_size_for_height(scale, logical_height);
        let mut buffer = vec![0_u32; (width * height) as usize];
        let layout = crate::sign_in_ui::paint_sign_in(
            &mut buffer,
            width,
            height,
            scale,
            theme,
            &fonts,
            &lines,
        );
        (buffer, width, height, layout)
    }

    #[test]
    fn a_mouse_action_needs_release_on_the_pressed_target() {
        assert_eq!(released_target(Some(7), Some(7)), Some(7));
        assert_eq!(released_target(Some(7), Some(8)), None);
        assert_eq!(released_target(Some(7), None), None);
        assert_eq!(released_target(None, Some(7)), None);
        assert!(cursor_known(0.0, 0.0));
        assert!(cursor_known(24.0, 52.0));
        assert!(!cursor_known(-1.0, 20.0));
        assert!(!cursor_known(f32::NAN, 20.0));
        assert!(!cursor_known(f32::INFINITY, 20.0));
    }

    #[test]
    fn a_settings_send_test_is_queued() {
        let live = LivePet::new(1.0);

        assert!(PopupApp::request_settings_test(&live, "ops"));
        assert_eq!(live.take_tests(), ["ops".to_string()]);
        assert_eq!(live.delivery().get("ops"), Some(Outcome::TestSending));
    }

    #[test]
    fn settings_changes_are_read_back_from_the_saved_file() {
        use stardust_core::config::{load_config, save_config, Config};
        use stardust_core::integrations::IntegrationKind;
        use stardust_core::pet::{PetScale, PetSkin};

        let dir = std::env::temp_dir().join(format!(
            "stardust-settings-readback-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let mut config = Config::default_for("UTC").unwrap();
        config.set_feature(stardust_core::config::Feature::IntegrationsPanel, true);
        config
            .add_integration(IntegrationKind::SlackIncoming, "ops")
            .unwrap();
        save_config(&path, &config).unwrap();

        save_config_change(&mut config, &path, |config| {
            let now = chrono::Utc::now();
            crate::actions::apply_menu(config, "interval-30", now)?;
            crate::actions::apply_menu(config, PetSkin::Star.menu_id(), now)?;
            crate::actions::apply_menu(config, PetScale::X3.menu_id(), now)?;
            config.set_character_visible(true);
            config.set_integration_enabled("ops", true)?;
            Ok(())
        })
        .unwrap();

        let loaded = load_config(&path).unwrap().unwrap();
        assert_eq!(loaded, config);
        assert_eq!(loaded.schedule().interval_minutes(), Some(30));
        assert!(loaded.character_visible());
        assert_eq!(loaded.pet_skin(), PetSkin::Star);
        assert_eq!(loaded.pet_scale(), PetScale::X3);
        assert!(loaded.integrations()[0].enabled);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_save_restores_the_whole_config_and_leaves_the_file() {
        use stardust_core::config::{load_config, save_config, Config, Feature};
        use stardust_core::integrations::IntegrationKind;
        use stardust_core::pet::{PetScale, PetSkin};

        let dir = std::env::temp_dir().join(format!(
            "stardust-settings-rollback-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let mut on_disk = Config::default_for("UTC").unwrap();
        on_disk.set_feature(Feature::IntegrationsPanel, true);
        on_disk
            .add_integration(IntegrationKind::SlackIncoming, "disk")
            .unwrap();
        save_config(&path, &on_disk).unwrap();

        // The running copy has its own integration list. The save adopts the
        // file's list before changing it, so a failure must put both back.
        let mut running = Config::default_for("UTC").unwrap();
        running.set_feature(Feature::IntegrationsPanel, true);
        running
            .add_integration(IntegrationKind::PagerDuty, "running")
            .unwrap();
        running.set_character_visible(false);
        let before = running.clone();
        std::fs::create_dir(path.with_file_name("config.json.tmp")).unwrap();

        let saved = save_config_change(&mut running, &path, |config| {
            config.set_character_visible(true);
            config.set_pet_skin(PetSkin::Star);
            config.set_pet_scale(PetScale::X3);
            Ok(())
        });

        assert!(saved.is_err());
        assert_eq!(running, before);
        assert_eq!(load_config(&path).unwrap().unwrap(), on_disk);

        // A validation failure also restores the list adopted from disk.
        let invalid = save_config_change(&mut running, &path, |config| {
            config.set_character_visible(true);
            config.set_integration_enabled("missing", true)?;
            Ok(())
        });
        assert!(invalid.is_err());
        assert_eq!(running, before);
        assert_eq!(load_config(&path).unwrap().unwrap(), on_disk);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_start_at_login_change_keeps_the_old_value() {
        let mut current = true;
        let failed = PopupApp::apply_start_at_login_setting(
            &mut current,
            false,
            |_| Err::<(), &str>("no"),
            || false,
        );
        assert!(failed.is_err());
        assert!(current, "a failed write must not flip the visible switch");

        let applied = PopupApp::apply_start_at_login_setting(
            &mut current,
            false,
            |_| Ok::<(), &str>(()),
            || false,
        );
        assert!(applied.is_ok());
        assert!(!current);
    }

    #[test]
    fn the_settings_stage_follows_the_shared_session() {
        let now = chrono::Utc::now();
        let idle = FlowPhase::Idle;
        let mut session = Session::signed_out();
        assert_eq!(sign_in_stage_for(Some(&session), &idle), SignInStage::Idle);

        session = session.apply(SessionEvent::StartSignIn, now).session;
        assert_eq!(
            sign_in_stage_for(Some(&session), &idle),
            SignInStage::Requesting
        );
        session = session.apply(SessionEvent::CodeIssued, now).session;
        let waiting = FlowPhase::Waiting {
            user_code: "ABCD-EFGH".to_string(),
        };
        assert_eq!(
            sign_in_stage_for(Some(&session), &waiting),
            SignInStage::Waiting {
                user_code: "ABCD-EFGH".to_string()
            }
        );

        session = session.apply(SessionEvent::PollOffline, now).session;
        assert_eq!(
            sign_in_stage_for(Some(&session), &waiting),
            SignInStage::Waiting {
                user_code: "ABCD-EFGH".to_string()
            },
            "an offline attempt keeps its code visible"
        );

        let expires = now + chrono::TimeDelta::seconds(60);
        session = session
            .apply(
                SessionEvent::Approved {
                    expires_at: expires,
                },
                now,
            )
            .session;
        assert_eq!(sign_in_stage_for(Some(&session), &idle), SignInStage::Idle);
        assert!(session.is_signed_in());
    }

    #[test]
    fn the_sign_in_window_fits_the_logical_layout_at_each_scale() {
        let t0 = Instant::now();
        for (_, model) in all_sign_in_states(t0) {
            for scale in [1.0, 1.5, 2.0] {
                let (_, width, height, layout) = sign_in_pixels(&model, t0, scale, LIGHT);
                let lines = model.lines(t0, Language::English);
                let logical_height =
                    crate::sign_in_ui::logical_height_for_lines(&lines, &crate::ui::Fonts::new());
                assert_eq!(
                    (width, height),
                    crate::sign_in_ui::physical_size_for_height(scale, logical_height)
                );
                assert!(layout.targets.iter().all(|target| {
                    target.rect.right() <= crate::sign_in_ui::LOGICAL_WIDTH
                        && target.rect.bottom() <= logical_height
                }));
            }
        }
    }

    #[test]
    fn the_sign_in_window_draws_the_code_large_and_marks_the_focused_row() {
        let t0 = Instant::now();
        let mut model = waiting(t0);
        model.handle_key(
            stardust_core::settings::Key::Tab,
            t0 + Duration::from_secs(1),
        );
        let scale = 2.0;
        let (pixels, width, _, layout) = sign_in_pixels(&model, t0, scale, LIGHT);
        assert!(pixels.contains(&LIGHT.background));
        assert!(pixels.contains(&LIGHT.heading));
        assert!(pixels.contains(&LIGHT.primary));
        assert!(pixels.contains(&LIGHT.focus));

        let lines = model.lines(t0, Language::English);
        let code_at = lines
            .iter()
            .position(|line| line.kind == SignInLineKind::Code)
            .unwrap();
        assert_eq!(
            lines[code_at + 1].kind,
            SignInLineKind::Row(SignInRow::Open)
        );
        let code = layout.rect_for_line(code_at).unwrap();
        let left = (code.x * scale) as u32;
        let right = (code.right() * scale).ceil() as u32;
        let top = (code.y * scale) as u32;
        let bottom = (code.bottom() * scale).ceil() as u32;
        let row_has_ink =
            |y: u32, color: u32| (left..right).any(|x| pixels[(y * width + x) as usize] == color);
        let tallest = (top..bottom)
            .filter(|y| row_has_ink(*y, LIGHT.heading))
            .count() as u32;
        assert!(
            tallest > 7 * scale as u32,
            "{tallest} px is taller than one line of bitmap text"
        );

        let focused_at = lines.iter().position(|line| line.focused).unwrap();
        assert_eq!(lines[focused_at].kind, SignInLineKind::Row(SignInRow::Copy));
        let target = layout.target_for_line(focused_at).unwrap();
        let ring = target.rect.outset(3.0);
        let ring_left = (ring.x * scale).floor().max(0.0) as u32;
        let ring_right = (ring.right() * scale).ceil() as u32;
        let ring_top = (ring.y * scale).floor().max(0.0) as u32;
        let ring_bottom = (ring.bottom() * scale).ceil() as u32;
        assert!((ring_top..ring_bottom).any(|y| {
            (ring_left..ring_right).any(|x| pixels[(y * width + x) as usize] == LIGHT.focus)
        }));
    }

    #[test]
    fn the_sign_in_window_draws_each_state_in_both_themes() {
        let t0 = Instant::now();
        for (name, model) in all_sign_in_states(t0) {
            for theme in [LIGHT, DARK] {
                let (pixels, _, _, layout) = sign_in_pixels(&model, t0, 1.5, theme);
                assert!(pixels.contains(&theme.background), "{name}");
                assert!(pixels.contains(&theme.heading), "{name}");
                let expected_primary = 1;
                assert_eq!(layout.primary_count(), expected_primary, "{name}");
            }
        }
    }

    #[test]
    fn the_settings_window_maps_the_documented_keys() {
        use stardust_core::settings::Key;
        use winit::keyboard::{Key as WinitKey, NamedKey};

        let key = |named, shift| super::window_key(&WinitKey::Named(named), shift);
        assert_eq!(key(NamedKey::Tab, false), Some(Key::Tab));
        assert_eq!(key(NamedKey::Tab, true), Some(Key::BackTab));
        assert_eq!(key(NamedKey::ArrowUp, false), Some(Key::Up));
        assert_eq!(key(NamedKey::ArrowDown, false), Some(Key::Down));
        assert_eq!(key(NamedKey::ArrowLeft, false), Some(Key::Left));
        assert_eq!(key(NamedKey::ArrowRight, false), Some(Key::Right));
        assert_eq!(key(NamedKey::Enter, false), Some(Key::Activate));
        assert_eq!(key(NamedKey::Space, false), Some(Key::Activate));
        assert_eq!(key(NamedKey::Escape, false), Some(Key::Escape));
    }

    #[test]
    fn a_click_on_a_drawn_row_maps_back_to_that_row() {
        let t0 = Instant::now();
        let after = t0 + Duration::from_secs(1);
        let mut model = waiting(t0);
        let lines = model.lines(after, Language::English);
        let open_at = lines
            .iter()
            .position(|line| line.kind == SignInLineKind::Row(SignInRow::Open))
            .unwrap();
        let (_, _, _, layout) = sign_in_pixels(&model, after, 3.0, LIGHT);
        let target = layout.target_for_line(open_at).unwrap();
        assert_eq!(
            layout.hit(
                target.rect.x + target.rect.w / 2.0,
                target.rect.y + target.rect.h / 2.0
            ),
            Some(open_at)
        );
        assert!(matches!(
            model.click(open_at, after),
            stardust_core::signin_window::SignInAction::Open(_)
        ));
    }

    /// Writes what each state looks like, to look at by eye. Nothing else in
    /// the test suite can see the drawing. Run it with
    /// `cargo test preview_sign_in_window -- --ignored`.
    #[test]
    #[ignore = "writes PNG files for a manual look"]
    fn preview_sign_in_window() {
        let dir = std::env::temp_dir().join("stardust-sign-in-preview");
        std::fs::create_dir_all(&dir).unwrap();
        let t0 = Instant::now();
        for (name, model) in all_sign_in_states(t0) {
            for (theme_name, theme) in [("light", LIGHT), ("dark", DARK)] {
                let (pixels, width, height, _) = sign_in_pixels(&model, t0, 2.0, theme);
                let rgba: Vec<u8> = pixels
                    .iter()
                    .flat_map(|pixel| {
                        let [_, red, green, blue] = pixel.to_be_bytes();
                        [red, green, blue, 255]
                    })
                    .collect();
                let file =
                    std::fs::File::create(dir.join(format!("{name}-{theme_name}.png"))).unwrap();
                let mut encoder = png::Encoder::new(file, width, height);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                let mut writer = encoder.write_header().unwrap();
                writer.write_image_data(&rgba).unwrap();
            }
        }
    }

    /// This is why the app builds one loop for the whole process. winit
    /// checks its once-per-process guard before it touches the display, so
    /// this holds on a machine without one. Test threads are not the main
    /// thread, so the X11 `any_thread` switch is used; that switch exists on
    /// Linux and the BSDs only.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn a_second_event_loop_is_refused_by_winit() {
        use winit::platform::x11::EventLoopBuilderExtX11;
        let first = winit::event_loop::EventLoop::<()>::with_user_event()
            .with_any_thread(true)
            .build();
        let second = winit::event_loop::EventLoop::<()>::with_user_event()
            .with_any_thread(true)
            .build();
        assert!(matches!(
            second,
            Err(winit::error::EventLoopError::RecreationAttempt)
        ));
        drop(first);
    }

    #[test]
    fn settings_controls_map_back_from_the_logical_cursor() {
        use crate::settings_ui::{layout_settings, LOGICAL_HEIGHT, LOGICAL_WIDTH};
        use stardust_core::pet::{PetScale, PetSkin};
        use stardust_core::settings::{SettingsModel, SettingsView};

        let model = SettingsModel::new(false);
        let view = SettingsView {
            signed_in: true,
            sign_in: SignInStage::Idle,
            session_expiry: None,
            interval_minutes: Some(5),
            start_at_login: true,
            start_at_login_available: true,
            character_visible: true,
            skin: PetSkin::Astronaut,
            scale: PetScale::X2,
            server_host: "helloorbit.app".to_string(),
            panel: None,
        };
        let lines = model.lines(&view, Language::English);
        let layout = layout_settings(&lines, LOGICAL_WIDTH, LOGICAL_HEIGHT, Language::English);
        let first = layout.targets.first().unwrap();
        assert_eq!(
            layout.hit(
                first.rect.x + first.rect.w / 2.0,
                first.rect.y + first.rect.h / 2.0
            ),
            Some(first.line)
        );
        assert_eq!(layout.hit(-1.0, -1.0), None);

        // The largest monitor scale can belong to another window. Pointer
        // mapping must follow this window's own scale at every common value.
        let center_x = first.rect.x + first.rect.w / 2.0;
        let center_y = first.rect.y + first.rect.h / 2.0;
        for scale in [1.0, 1.5, 2.0] {
            let monitor_max = if scale == 2.0 { 1.0 } else { 2.0 };
            let (x, y) = logical_cursor(
                PhysicalPosition::new(
                    f64::from(center_x) * f64::from(scale),
                    f64::from(center_y) * f64::from(scale),
                ),
                scale,
            );
            let (other_x, other_y) = logical_cursor(
                PhysicalPosition::new(
                    f64::from(center_x) * f64::from(scale),
                    f64::from(center_y) * f64::from(scale),
                ),
                monitor_max,
            );
            assert_eq!((x, y), (center_x, center_y));
            assert_ne!((other_x, other_y), (center_x, center_y));
            assert_eq!(layout.hit(x, y), Some(first.line));
        }
    }

    #[test]
    fn settings_window_is_centered_and_stays_on_a_small_monitor() {
        let monitor = ScreenRect {
            x: 100,
            y: 50,
            width: 1000,
            height: 600,
        };
        assert_eq!(centered(monitor, 400, 200), ScreenPoint { x: 400, y: 250 });
        assert_eq!(centered(monitor, 2000, 900), ScreenPoint { x: 100, y: 50 });
    }
}
