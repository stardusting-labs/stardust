//! Semantic layout and painting for the launch sign-in window.
//!
//! [`SignInModel`] keeps the state, rows, and actions. This module gives those
//! rows controls and uses the same logical-pixel rectangles for painting and
//! hit testing. The code is drawn as text at the device scale, not enlarged
//! from the old bitmap font.

use crate::ui::{ButtonKind, Canvas, Fonts, Rect, TextStyle, Theme, MIN_TARGET};
use stardust_core::signin_window::{SignInLine, SignInLineKind, SignInRow};

pub const LOGICAL_WIDTH: f32 = 540.0;
/// The tallest ordinary sign-in, including three address lines and the hint.
/// The host can add lines, but a state change never resizes the window.
pub const LOGICAL_HEIGHT: f32 = 540.0;
const BASE_LINES: usize = 20;
const PAD: f32 = 28.0;
const TITLE_Y: f32 = 26.0;
const FLOW_Y: f32 = 74.0;
const TITLE_H: f32 = 34.0;
const INFO_H: f32 = 24.0;
const BLANK_H: f32 = 10.0;
const CODE_H: f32 = 56.0;
const CODE_GAP_H: f32 = 8.0;
const ROW_H: f32 = 44.0;
const ROW_STEP: f32 = 52.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    Primary,
    Secondary,
    Quiet,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub line: usize,
    pub rect: Rect,
    pub kind: TargetKind,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SignInLayout {
    pub targets: Vec<Target>,
    placements: Vec<Rect>,
}

impl SignInLayout {
    pub fn target_for_line(&self, line: usize) -> Option<Target> {
        self.targets
            .iter()
            .copied()
            .find(|target| target.line == line)
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<usize> {
        self.targets
            .iter()
            .rev()
            .find(|target| target.rect.contains(x, y))
            .map(|target| target.line)
    }

    #[cfg(test)]
    pub fn primary_count(&self) -> usize {
        self.targets
            .iter()
            .filter(|target| target.kind == TargetKind::Primary)
            .count()
    }

    pub fn rect_for_line(&self, line: usize) -> Option<Rect> {
        self.placements.get(line).copied()
    }
}

/// Extra lines are only for an unusually long configured host. The base height
/// fits the tallest ordinary state, so it stays fixed while a sign-in moves
/// from the code to an ending.
pub fn logical_height(max_lines: usize) -> f32 {
    LOGICAL_HEIGHT + max_lines.saturating_sub(BASE_LINES) as f32 * INFO_H
}

pub fn physical_size(scale: f32, max_lines: usize) -> (u32, u32) {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    (
        (LOGICAL_WIDTH * scale).round() as u32,
        (logical_height(max_lines) * scale).round() as u32,
    )
}

fn clean(text: &str) -> &str {
    text.trim_start_matches("> ").trim_start_matches("  ")
}

fn placements(lines: &[SignInLine], height: f32) -> Vec<Rect> {
    let mut rects = vec![Rect::new(0.0, 0.0, 0.0, 0.0); lines.len()];
    let mut y = FLOW_Y;
    for (index, line) in lines.iter().enumerate() {
        let previous = index
            .checked_sub(1)
            .and_then(|previous| lines.get(previous))
            .map(|previous| previous.kind);
        let rect = match line.kind {
            SignInLineKind::Title => Rect::new(PAD, TITLE_Y, LOGICAL_WIDTH - PAD * 2.0, TITLE_H),
            SignInLineKind::Info => {
                let rect = Rect::new(PAD, y, LOGICAL_WIDTH - PAD * 2.0, INFO_H);
                y += INFO_H;
                rect
            }
            SignInLineKind::Quiet => {
                let rect = Rect::new(PAD, y, LOGICAL_WIDTH - PAD * 2.0, INFO_H);
                y += INFO_H;
                rect
            }
            SignInLineKind::Code => {
                let rect = Rect::new(PAD, y, LOGICAL_WIDTH - PAD * 2.0, CODE_H);
                y += CODE_H;
                rect
            }
            SignInLineKind::CodeGap => {
                let rect = Rect::new(PAD, y, LOGICAL_WIDTH - PAD * 2.0, CODE_GAP_H);
                y += CODE_GAP_H;
                rect
            }
            SignInLineKind::Row(_) => {
                let rect = Rect::new(PAD, y, LOGICAL_WIDTH - PAD * 2.0, ROW_H);
                y += ROW_STEP;
                rect
            }
            SignInLineKind::Blank => {
                // The copy/browser status takes the line after the quiet
                // countdown. Reserve the same height for its empty placeholder
                // so the rows never move when that status appears.
                let blank_h = if previous == Some(SignInLineKind::Quiet) {
                    INFO_H
                } else {
                    BLANK_H
                };
                let rect = Rect::new(PAD, y, LOGICAL_WIDTH - PAD * 2.0, blank_h);
                y += blank_h;
                rect
            }
            SignInLineKind::Hint => Rect::new(PAD, height - 46.0, LOGICAL_WIDTH - PAD * 2.0, 34.0),
        };
        rects[index] = rect;
    }
    rects
}

fn target_kind(lines: &[SignInLine], index: usize, row: SignInRow) -> TargetKind {
    let first_row = lines
        .iter()
        .position(|line| matches!(line.kind, SignInLineKind::Row(_)));
    if first_row == Some(index) && !matches!(row, SignInRow::Cancel | SignInRow::NotNow) {
        TargetKind::Primary
    } else if row == SignInRow::Cancel || row == SignInRow::NotNow {
        TargetKind::Quiet
    } else {
        TargetKind::Secondary
    }
}

/// Build targets from the same model lines used for painting. `line` is the
/// index that `SignInModel::click` expects.
pub fn layout_sign_in(lines: &[SignInLine], height: f32) -> SignInLayout {
    let placements = placements(lines, height);
    let mut targets = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let SignInLineKind::Row(row) = line.kind else {
            continue;
        };
        targets.push(Target {
            line: index,
            rect: placements[index],
            kind: target_kind(lines, index, row),
        });
    }
    debug_assert!(targets
        .iter()
        .all(|target| target.rect.w >= MIN_TARGET && target.rect.h >= MIN_TARGET));
    SignInLayout {
        targets,
        placements,
    }
}

fn paint_hint(canvas: &mut Canvas<'_>, fonts: &Fonts, text: &str, rect: Rect) {
    let style = TextStyle::new(13.0, canvas.theme.muted);
    let wrapped = canvas.wrap_text(fonts, text, style, rect.w);
    let line_height = canvas.line_height(fonts, style) + 2.0;
    let total = line_height * wrapped.len().saturating_sub(1) as f32;
    let y = rect.bottom() - canvas.line_height(fonts, style) - total;
    for (index, line) in wrapped.iter().enumerate() {
        canvas.text(fonts, line, rect.x, y + index as f32 * line_height, style);
    }
}

/// The model deliberately withholds focus while the code request is out, so a
/// second Enter cannot cancel it. The drawing still shows Cancel as the active
/// action of the window that just opened. The model keeps the same row.
fn paint_focus(lines: &[SignInLine], index: usize) -> bool {
    if lines[index].focused {
        return true;
    }
    if lines.iter().any(|line| line.focused) {
        return false;
    }
    let only_row = lines
        .iter()
        .filter(|line| matches!(line.kind, SignInLineKind::Row(_)))
        .count()
        == 1;
    matches!(lines[index].kind, SignInLineKind::Row(SignInRow::Cancel)) && only_row
}

/// Paint the whole sign-in window and return the matching hit layout.
pub fn paint_sign_in(
    pixels: &mut [u32],
    width: u32,
    height: u32,
    scale: f32,
    theme: Theme,
    fonts: &Fonts,
    lines: &[SignInLine],
) -> SignInLayout {
    let logical_height = height as f32 / scale.max(0.1);
    let layout = layout_sign_in(lines, logical_height);
    let mut canvas = Canvas::new(pixels, width, height, scale, theme);
    canvas.clear();
    for (index, line) in lines.iter().enumerate() {
        let Some(rect) = layout.rect_for_line(index) else {
            continue;
        };
        match line.kind {
            SignInLineKind::Title => {
                let style = TextStyle::new(26.0, canvas.theme.text);
                let text = canvas.fit_text(fonts, &line.text, style, rect.w);
                canvas.text(fonts, &text, rect.x, rect.y, style);
            }
            SignInLineKind::Info => {
                let style = TextStyle::new(16.0, canvas.theme.text);
                let text = canvas.fit_text(fonts, &line.text, style, rect.w);
                canvas.text(fonts, &text, rect.x, rect.y + 1.0, style);
            }
            SignInLineKind::Quiet => {
                let style = TextStyle::new(14.0, canvas.theme.muted);
                let text = canvas.fit_text(fonts, &line.text, style, rect.w);
                canvas.text(fonts, &text, rect.x, rect.y + 1.0, style);
            }
            SignInLineKind::Code => {
                canvas.centered_text(
                    fonts,
                    &line.text,
                    rect,
                    TextStyle::new(36.0, canvas.theme.text).mono(),
                );
            }
            SignInLineKind::Row(_) => {
                let target = layout.target_for_line(index).expect("row has a target");
                let kind = match target.kind {
                    TargetKind::Primary => ButtonKind::Primary,
                    TargetKind::Secondary => ButtonKind::Secondary,
                    TargetKind::Quiet => ButtonKind::Quiet,
                };
                canvas.button(
                    fonts,
                    target.rect,
                    clean(&line.text),
                    kind,
                    paint_focus(lines, index),
                );
            }
            SignInLineKind::Hint => paint_hint(&mut canvas, fonts, &line.text, rect),
            SignInLineKind::Blank | SignInLineKind::CodeGap => {}
        }
    }
    layout
}

#[cfg(test)]
mod tests {
    use super::{
        layout_sign_in, logical_height, paint_sign_in, TargetKind, LOGICAL_HEIGHT, LOGICAL_WIDTH,
    };
    use crate::ui::{Fonts, DARK, LIGHT};
    use stardust_core::connect::IssuedCode;
    use stardust_core::i18n::Language;
    use stardust_core::signin_window::{
        SignInAction, SignInEnd, SignInLineKind, SignInModel, SignInRow,
    };
    use std::time::{Duration, Instant};

    fn issued() -> IssuedCode {
        IssuedCode {
            user_code: "ABCD-EFGH".to_string(),
            address: Some("helloorbit.app/rust-preview/pqc/account".to_string()),
            open_url: Some(
                "https://helloorbit.app/rust-preview/pqc/account?user_code=ABCD-EFGH".to_string(),
            ),
        }
    }

    fn waiting(now: Instant) -> SignInModel {
        let mut model = SignInModel::requesting("helloorbit.app", now);
        model.on_code(issued(), Duration::from_secs(582), now);
        model
    }

    fn every_state(now: Instant) -> Vec<(&'static str, SignInModel)> {
        let mut copied = waiting(now);
        copied.note_copied(true);
        let mut copy_failed = waiting(now);
        copy_failed.note_copied(false);
        let mut browser_failed = waiting(now);
        browser_failed.note_browser_failed();
        let mut reconnecting = waiting(now);
        reconnecting.on_connection("ABCD-EFGH", false);
        let mut signed_in = waiting(now);
        signed_in.on_signed_in(now);
        let mut denied = waiting(now);
        denied.on_end(SignInEnd::Denied, now);
        let mut expired = waiting(now);
        expired.on_end(SignInEnd::Expired, now);
        let mut offline = waiting(now);
        offline.on_end(SignInEnd::Offline, now);
        let mut unavailable = waiting(now);
        unavailable.on_end(SignInEnd::Unavailable, now);
        let mut keychain_failed = waiting(now);
        keychain_failed.on_end(SignInEnd::KeychainFailed, now);
        vec![
            ("requesting", SignInModel::requesting("helloorbit.app", now)),
            ("waiting", waiting(now)),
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
                SignInModel::keychain_unreadable("helloorbit.app", now),
            ),
        ]
    }

    fn layout_for(model: &SignInModel, now: Instant) -> super::SignInLayout {
        let lines = model.lines(now, Language::English);
        layout_sign_in(&lines, logical_height(model.max_lines()))
    }

    fn expected_primary(name: &str) -> usize {
        usize::from(name != "requesting")
    }

    #[test]
    fn every_state_has_the_right_primary_count_and_a_target_for_every_row() {
        let now = Instant::now();
        for (name, model) in every_state(now) {
            let lines = model.lines(now, Language::English);
            let layout = layout_for(&model, now);
            let expected_primary = expected_primary(name);
            assert_eq!(layout.primary_count(), expected_primary, "{name}");
            for (index, line) in lines.iter().enumerate() {
                if !matches!(line.kind, SignInLineKind::Row(_)) {
                    continue;
                }
                let target = layout.target_for_line(index).unwrap();
                assert!(target.rect.w >= 32.0 && target.rect.h >= 32.0, "{name}");
                assert_eq!(
                    layout.hit(
                        target.rect.x + target.rect.w / 2.0,
                        target.rect.y + target.rect.h / 2.0
                    ),
                    Some(index),
                    "{name}"
                );
                assert!(target.rect.right() <= LOGICAL_WIDTH, "{name}");
                assert!(
                    target.rect.bottom() <= logical_height(model.max_lines()),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn result_messages_and_buttons_start_under_the_title_at_the_stable_height() {
        let now = Instant::now();
        for (name, model) in every_state(now).into_iter().filter(|(name, _)| {
            matches!(
                *name,
                "signed-in"
                    | "denied"
                    | "expired"
                    | "offline"
                    | "unavailable"
                    | "keychain-failed"
                    | "keychain-unreadable"
            )
        }) {
            let lines = model.lines(now, Language::English);
            let layout = layout_for(&model, now);
            let message = lines
                .iter()
                .position(|line| line.kind == SignInLineKind::Info)
                .unwrap();
            assert_eq!(
                layout.rect_for_line(message).unwrap().y,
                super::FLOW_Y + super::BLANK_H,
                "{name}"
            );
            let first_row = lines
                .iter()
                .position(|line| matches!(line.kind, SignInLineKind::Row(_)))
                .unwrap();
            let row = layout.rect_for_line(first_row).unwrap();
            assert!(row.y < 160.0, "{name}: the button follows the message");
            assert_eq!(logical_height(model.max_lines()), LOGICAL_HEIGHT, "{name}");
        }
    }

    #[test]
    fn a_copy_or_browser_status_keeps_the_waiting_rows_in_place() {
        let now = Instant::now();
        let baseline = layout_for(&waiting(now), now).targets;
        for (name, model) in every_state(now).into_iter().filter(|(name, _)| {
            matches!(
                *name,
                "copied" | "copy-failed" | "browser-failed" | "reconnecting"
            )
        }) {
            let layout = layout_for(&model, now);
            assert_eq!(layout.targets, baseline, "{name}");
            let lines = model.lines(now, Language::English);
            let quiet = lines
                .iter()
                .position(|line| line.kind == SignInLineKind::Quiet)
                .unwrap();
            let status = layout.rect_for_line(quiet + 1).unwrap();
            assert_eq!(status.h, super::INFO_H, "{name}: reserved status line");
        }
    }

    #[test]
    fn the_waiting_rows_keep_open_primary_copy_secondary_and_cancel_quiet() {
        let now = Instant::now();
        let model = waiting(now);
        let lines = model.lines(now, Language::English);
        let layout = layout_for(&model, now);
        for (row, kind) in [
            (SignInRow::Open, TargetKind::Primary),
            (SignInRow::Copy, TargetKind::Secondary),
            (SignInRow::Cancel, TargetKind::Quiet),
        ] {
            let index = lines
                .iter()
                .position(|line| line.kind == SignInLineKind::Row(row))
                .unwrap();
            assert_eq!(layout.target_for_line(index).unwrap().kind, kind);
        }
        assert_eq!(layout.primary_count(), 1);
    }

    #[test]
    fn sign_in_height_is_stable_and_fits_the_tallest_ordinary_content() {
        let now = Instant::now();
        let states = every_state(now);
        let expected = logical_height(states[0].1.max_lines());
        assert!(expected >= 480.0, "a sensible minimum for a dialog");
        assert_eq!(expected, LOGICAL_HEIGHT);
        for (name, model) in &states {
            assert_eq!(logical_height(model.max_lines()), expected, "{name}");
        }

        let mut long_address = SignInModel::requesting("helloorbit.app", now);
        long_address.on_code(
            IssuedCode {
                address: Some("a".repeat(120)),
                ..issued()
            },
            Duration::from_secs(582),
            now,
        );
        let mut signed_in = waiting(now);
        signed_in.on_signed_in(now);
        let mut expired = waiting(now);
        expired.on_end(SignInEnd::Expired, now);
        for (name, model) in [
            ("waiting", waiting(now)),
            ("three address lines", long_address),
            ("signed-in", signed_in),
            ("requesting", SignInModel::requesting("helloorbit.app", now)),
            ("expired", expired),
            (
                "keychain-unreadable",
                SignInModel::keychain_unreadable("helloorbit.app", now),
            ),
        ] {
            let lines = model.lines(now, Language::English);
            let layout = layout_sign_in(&lines, logical_height(model.max_lines()));
            let first_info = lines
                .iter()
                .position(|line| line.kind == SignInLineKind::Info)
                .unwrap();
            assert_eq!(
                layout.rect_for_line(first_info).unwrap().y,
                super::FLOW_Y + super::BLANK_H,
                "{name}: the message starts under the title"
            );
            let last_row = layout.targets.last().unwrap().rect;
            let hint = lines
                .iter()
                .position(|line| line.kind == SignInLineKind::Hint)
                .and_then(|index| layout.rect_for_line(index))
                .unwrap();
            assert!(hint.y >= last_row.bottom(), "{name}: {hint:?} {last_row:?}");
            assert!(hint.bottom() <= expected, "{name}");
        }

        let lines = waiting(now).lines(now, Language::English);
        let layout = layout_sign_in(&lines, expected);
        let last_row = layout.targets.last().unwrap().rect;
        let hint = lines
            .iter()
            .position(|line| line.kind == SignInLineKind::Hint)
            .and_then(|index| layout.rect_for_line(index))
            .unwrap();
        assert!(
            hint.y - last_row.bottom() <= 80.0,
            "the lower edge stays near the content"
        );
    }

    #[test]
    fn expiry_and_waiting_share_one_quiet_line_and_requesting_cancel_is_quiet() {
        let now = Instant::now();
        let lines = waiting(now).lines(now, Language::English);
        let quiet: Vec<_> = lines
            .iter()
            .filter(|line| line.kind == SignInLineKind::Quiet)
            .collect();
        assert_eq!(quiet.len(), 1);
        assert!(quiet[0].text.starts_with("Code expires in 9:42."));
        assert!(quiet[0].text.contains("Waiting for approval"));
        assert!(!lines.iter().any(|line| line.kind == SignInLineKind::Info
            && (line.text.starts_with("Code expires in")
                || line.text.starts_with("Waiting for approval"))));

        let requesting = SignInModel::requesting("helloorbit.app", now);
        let lines = requesting.lines(now, Language::English);
        let layout = layout_for(&requesting, now);
        let cancel = lines
            .iter()
            .position(|line| line.kind == SignInLineKind::Row(SignInRow::Cancel))
            .unwrap();
        assert_eq!(
            layout.target_for_line(cancel).unwrap().kind,
            TargetKind::Quiet
        );
        assert_eq!(layout.primary_count(), 0);
    }

    #[test]
    fn the_code_is_large_and_the_focused_row_has_a_visible_ring() {
        let now = Instant::now();
        let model = waiting(now);
        let lines = model.lines(now, Language::English);
        let scale = 2.0;
        let (width, height) = super::physical_size(scale, model.max_lines());
        let mut pixels = vec![0; (width * height) as usize];
        let layout = paint_sign_in(
            &mut pixels,
            width,
            height,
            scale,
            LIGHT,
            &Fonts::new(),
            &lines,
        );
        assert!(pixels.contains(&LIGHT.background));
        assert!(pixels.contains(&LIGHT.text));
        assert!(pixels.contains(&LIGHT.primary));
        assert!(pixels.contains(&LIGHT.focus));
        let code_at = lines
            .iter()
            .position(|line| line.kind == SignInLineKind::Code)
            .unwrap();
        let code = layout.placements[code_at];
        assert!(code.h >= 56.0);
        let focused = lines.iter().position(|line| line.focused).unwrap();
        assert_eq!(lines[focused].kind, SignInLineKind::Row(SignInRow::Open));
        let target = layout.target_for_line(focused).unwrap();
        assert!(target.rect.bottom() < logical_height(model.max_lines()));
    }

    #[test]
    fn the_requesting_cancel_shows_a_focus_ring_when_the_window_opens() {
        let now = Instant::now();
        let model = SignInModel::requesting("helloorbit.app", now);
        let lines = model.lines(now, Language::English);
        assert!(lines.iter().all(|line| !line.focused));
        let (width, height) = super::physical_size(1.0, model.max_lines());
        let mut pixels = vec![0; (width * height) as usize];
        let layout = paint_sign_in(
            &mut pixels,
            width,
            height,
            1.0,
            LIGHT,
            &Fonts::new(),
            &lines,
        );
        let cancel = lines
            .iter()
            .position(|line| line.kind == SignInLineKind::Row(SignInRow::Cancel))
            .unwrap();
        let rect = layout.target_for_line(cancel).unwrap().rect;
        let x = (rect.x + rect.w / 2.0) as usize;
        let y = (rect.y - 2.0) as usize;
        assert_eq!(pixels[y * width as usize + x], LIGHT.focus);
        assert_eq!(layout.primary_count(), 0);
    }

    #[test]
    fn every_state_paints_at_100_150_and_200_percent_in_light_and_dark() {
        let now = Instant::now();
        let fonts = Fonts::new();
        for (name, model) in every_state(now) {
            let lines = model.lines(now, Language::English);
            for scale in [1.0, 1.5, 2.0] {
                for theme in [LIGHT, DARK] {
                    let (width, height) = super::physical_size(scale, model.max_lines());
                    let mut pixels = vec![0; (width * height) as usize];
                    let layout =
                        paint_sign_in(&mut pixels, width, height, scale, theme, &fonts, &lines);
                    assert_eq!(layout.primary_count(), expected_primary(name), "{name}");
                    assert!(pixels.contains(&theme.background), "{name}");
                    assert!(pixels.contains(&theme.text), "{name}");
                    assert!(layout.targets.iter().all(|target| {
                        target.rect.right() <= LOGICAL_WIDTH
                            && target.rect.bottom() <= logical_height(model.max_lines())
                    }));
                }
            }
        }
    }

    #[test]
    fn clicking_each_visible_row_returns_its_action_after_the_guard() {
        let t0 = Instant::now();
        let after = t0 + Duration::from_secs(1);
        for (name, mut model) in every_state(t0) {
            let layout = layout_for(&model, after);
            for target in layout.targets {
                let action = model.click(target.line, after);
                let row = match model.lines(after, Language::English)[target.line].kind {
                    SignInLineKind::Row(row) => row,
                    _ => panic!("target is not a row"),
                };
                match row {
                    SignInRow::Open => assert!(matches!(action, SignInAction::Open(_)), "{name}"),
                    SignInRow::Copy => {
                        assert!(matches!(action, SignInAction::Copy(_)), "{name}")
                    }
                    SignInRow::Cancel | SignInRow::NotNow | SignInRow::Close => {
                        assert_eq!(action, SignInAction::Close, "{name}")
                    }
                    SignInRow::TryAgain | SignInRow::NewCode => {
                        assert_eq!(action, SignInAction::Restart, "{name}")
                    }
                }
            }
        }
    }

    #[test]
    fn keyboard_focus_moves_through_the_same_rows_and_escape_closes() {
        use stardust_core::settings::Key;

        let t0 = Instant::now();
        let after = t0 + Duration::from_secs(1);
        let mut model = waiting(t0);
        assert_eq!(model.focused(), Some(SignInRow::Open));
        assert_eq!(model.handle_key(Key::Tab, after), SignInAction::Moved);
        assert_eq!(model.focused(), Some(SignInRow::Copy));
        assert_eq!(model.handle_key(Key::Down, after), SignInAction::Moved);
        assert_eq!(model.focused(), Some(SignInRow::Cancel));
        assert_eq!(model.handle_key(Key::BackTab, after), SignInAction::Moved);
        assert_eq!(model.focused(), Some(SignInRow::Copy));
        assert_eq!(
            model.handle_key(Key::Activate, after),
            SignInAction::Copy("ABCD-EFGH".to_string())
        );
        assert_eq!(model.handle_key(Key::Escape, after), SignInAction::Close);
        let layout = layout_for(&model, after);
        let focused = model
            .lines(after, Language::English)
            .iter()
            .position(|line| line.focused)
            .unwrap();
        assert!(layout.target_for_line(focused).is_some());
    }

    #[test]
    fn notes_and_terminal_states_change_the_painted_window_without_moving_rows() {
        let now = Instant::now();
        let fonts = Fonts::new();
        let plain = waiting(now);
        let plain_lines = plain.lines(now, Language::English);
        let plain_layout = layout_for(&plain, now);
        let mut plain_pixels = vec![0; (540 * logical_height(plain.max_lines()) as u32) as usize];
        paint_sign_in(
            &mut plain_pixels,
            540,
            logical_height(plain.max_lines()) as u32,
            1.0,
            LIGHT,
            &fonts,
            &plain_lines,
        );
        for (name, model) in every_state(now)
            .into_iter()
            .filter(|(name, _)| *name != "waiting")
        {
            let lines = model.lines(now, Language::English);
            let layout = layout_for(&model, now);
            let mut pixels = vec![0; (540 * logical_height(model.max_lines()) as u32) as usize];
            paint_sign_in(
                &mut pixels,
                540,
                logical_height(model.max_lines()) as u32,
                1.0,
                LIGHT,
                &fonts,
                &lines,
            );
            assert_ne!(pixels, plain_pixels, "{name}");
            if matches!(
                model.lines(now, Language::English)[0].kind,
                SignInLineKind::Title
            ) {
                assert_eq!(layout.primary_count(), expected_primary(name), "{name}");
            }
        }
        assert_eq!(
            layout_for(&waiting(now), now).targets,
            plain_layout.targets,
            "the note states keep the waiting row geometry"
        );
    }

    #[test]
    fn no_sign_in_text_uses_the_bare_product_name() {
        let now = Instant::now();
        for (_, model) in every_state(now) {
            for line in model.lines(now, Language::English) {
                for word in line.text.split(|ch: char| !ch.is_ascii_alphabetic()) {
                    assert_ne!(word, "ORBIT");
                }
            }
        }
    }
}
