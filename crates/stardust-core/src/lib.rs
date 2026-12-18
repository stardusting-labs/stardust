//! Shared logic for the Stardust tray app.
//!
//! Device sign-in follows the HelloOrbit account routes. [`http`] calls the
//! desktop status and alerts routes. Webhook helpers still do not open a
//! socket; only the HelloOrbit client does.

#![forbid(unsafe_code)]

pub mod a11y;
pub mod api;
pub mod autostart;
pub mod check;
pub mod config;
pub mod connect;
pub mod consent;
pub mod copy;
pub mod delivery;
pub mod delivery_log;
pub mod dnd;
pub mod http;
pub mod i18n;
pub mod integrations;
pub mod mcp;
pub mod outbound;
pub mod pet;
pub mod policy;
pub mod position;
pub mod route;
pub mod schedule;
pub mod session;
pub mod session_state;
pub mod settings;
pub mod signin_window;
pub mod sink;
#[cfg(any(test, feature = "test-support"))]
pub mod testserver;
pub mod text;
pub mod token;
pub mod voice;
