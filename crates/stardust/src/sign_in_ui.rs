//! Semantic layout and painting for the launch sign-in window.
//!
//! [`SignInModel`] owns the state and actions. This module places the
//! owner-approved 413 px frame, paints it, and returns the same rectangles for
//! hit testing. Every size is a logical pixel; the canvas scales it for the
//! display.

use crate::ui::{
    paint_title_bar, title_close_rect, ButtonKind, Canvas, Fonts, Rect, TextStyle, Theme,
    TITLE_HEIGHT, WINDOW_WIDTH,
};
use stardust_core::pet::{PetPose, PetSkin};
use stardust_core::signin_window::{SignInLine, SignInLineKind, SignInRow};

pub const LOGICAL_WIDTH: f32 = WINDOW_WIDTH;
/// The waiting-for-a-code state, as drawn.
#[cfg(test)]
pub const LOGICAL_HEIGHT: f32 = 418.0;
#[cfg(test)]
pub const SIGNED_IN_HEIGHT: f32 = 300.0;
pub const ENDED_HEIGHT: f32 = 212.0;

const PAD_X: f32 = 32.0;
const CONTENT_W: f32 = 349.0;
const BODY_TOP: f32 = 20.0;
const PET: f32 = 72.0;
const PET_GAP: f32 = 16.0;
const HEADING_H: f32 = 26.0;
const DETAIL_GAP: f32 = 6.0;
const DETAIL_H: f32 = 20.0;
const CODE_TOP: f32 = 22.0;
const CODE_H: f32 = 40.0;
const BUTTON_TOP: f32 = 24.0;
const BUTTON_H: f32 = 44.0;
const LINK_TOP: f32 = 16.0;
const LINK_H: f32 = 20.0;
const BOTTOM: f32 = 32.0;
const CODE_SPACING: f32 = 34.0 * 0.06;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    Primary,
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
    pub close: Option<Rect>,
    pub pet: Option<Rect>,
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

fn clean(text: &str) -> &str {
    text.trim_start_matches("> ").trim_start_matches("  ")
}

fn shows_pet(lines: &[SignInLine]) -> bool {
    lines.iter().any(|line| {
        matches!(line.kind, SignInLineKind::Code)
            || matches!(line.kind, SignInLineKind::Row(SignInRow::Close))
    })
}

fn heading_style(theme: Theme) -> TextStyle {
    TextStyle::new(20.0, theme.heading).weight(600)
}

fn detail_style(theme: Theme) -> TextStyle {
    TextStyle::new(13.0, theme.muted)
}

fn code_style(theme: Theme) -> TextStyle {
    TextStyle::new(34.0, theme.heading).weight(600)
}

fn wrapped(canvas: &Canvas<'_>, fonts: &Fonts, text: &str, style: TextStyle) -> Vec<String> {
    canvas.wrap_text(fonts, text, style, CONTENT_W)
}

fn wrapped_detail(canvas: &Canvas<'_>, fonts: &Fonts, text: &str) -> Vec<String> {
    // Keep a short note on one line. A longer detail breaks at its sentence
    // boundary first, so the waiting drawing keeps the approved two lines and
    // other states keep the explanation together.
    let style = detail_style(canvas.theme);
    let whole = wrapped(canvas, fonts, text, style);
    if whole.len() == 1 {
        return whole;
    }
    let mut lines = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(". ") {
        let sentence = rest[..=at].trim();
        lines.extend(wrapped(canvas, fonts, sentence, style));
        rest = rest[at + 2..].trim_start();
    }
    if !rest.is_empty() {
        lines.extend(wrapped(canvas, fonts, rest, style));
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// Build all placements in logical pixels. The drawing and hit testing both use
/// these rectangles, so the state cannot resize without moving its buttons.
fn place(
    lines: &[SignInLine],
    fonts: Option<&Fonts>,
) -> (Vec<Rect>, Vec<Target>, Option<Rect>, f32) {
    let mut placements = vec![Rect::new(0.0, 0.0, 0.0, 0.0); lines.len()];
    let mut targets = Vec::new();
    let mut pixel = [0u32; 1];
    let canvas = Canvas::new(&mut pixel, 1, 1, 1.0, crate::ui::LIGHT);
    let pet = shows_pet(lines).then(|| {
        Rect::new(
            (LOGICAL_WIDTH - PET) / 2.0,
            TITLE_HEIGHT + BODY_TOP,
            PET,
            PET,
        )
    });
    let mut y = TITLE_HEIGHT + BODY_TOP;
    if pet.is_some() {
        y += PET + PET_GAP;
    }
    let mut first_row = true;
    for (index, line) in lines.iter().enumerate() {
        match line.kind {
            SignInLineKind::Title => {
                placements[index] = Rect::new(0.0, 0.0, LOGICAL_WIDTH, TITLE_HEIGHT);
            }
            SignInLineKind::Info => {
                let wrapped = fonts.map_or_else(
                    || vec![line.text.clone()],
                    |fonts| wrapped(&canvas, fonts, &line.text, heading_style(canvas.theme)),
                );
                let height = wrapped.len().max(1) as f32 * HEADING_H;
                placements[index] = Rect::new(PAD_X, y, CONTENT_W, height);
                y += height + DETAIL_GAP;
            }
            SignInLineKind::Quiet => {
                let wrapped = fonts.map_or_else(
                    || vec![line.text.clone()],
                    |fonts| wrapped_detail(&canvas, fonts, &line.text),
                );
                let height = wrapped.len().max(1) as f32 * DETAIL_H;
                placements[index] = Rect::new(PAD_X, y, CONTENT_W, height);
                y += height;
            }
            SignInLineKind::Code => {
                y += CODE_TOP;
                placements[index] = Rect::new(PAD_X, y, CONTENT_W, CODE_H);
                y += CODE_H;
            }
            SignInLineKind::Row(row) => {
                if first_row {
                    y += BUTTON_TOP;
                } else {
                    y += LINK_TOP;
                }
                let height = if first_row { BUTTON_H } else { LINK_H };
                placements[index] = Rect::new(PAD_X, y, CONTENT_W, height);
                let kind = if first_row {
                    TargetKind::Primary
                } else {
                    TargetKind::Quiet
                };
                let target_rect = if first_row {
                    placements[index]
                } else {
                    let width = fonts.map_or(120.0, |fonts| {
                        let style = TextStyle::new(13.0, canvas.theme.heading);
                        canvas.text_width(fonts, clean(&line.text), style).max(80.0) + 32.0
                    });
                    Rect::new((LOGICAL_WIDTH - width) / 2.0, y - 6.0, width, height + 12.0)
                };
                targets.push(Target {
                    line: index,
                    rect: target_rect,
                    kind,
                });
                if first_row && matches!(row, SignInRow::Cancel) {
                    // Cancel is the one available action while the request is
                    // out, so it is the black button in that state.
                }
                first_row = false;
                y += height;
            }
            SignInLineKind::CodeGap | SignInLineKind::Hint | SignInLineKind::Blank => {}
        }
    }
    (placements, targets, pet, y + BOTTOM)
}

/// Natural height of the state described by the model's lines.
pub fn logical_height_for_lines(lines: &[SignInLine], fonts: &Fonts) -> f32 {
    place(lines, Some(fonts)).3.max(ENDED_HEIGHT)
}

pub fn physical_size_for_height(scale: f32, logical_height: f32) -> (u32, u32) {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    (
        (LOGICAL_WIDTH * scale).round() as u32,
        (logical_height * scale).round() as u32,
    )
}

pub fn layout_sign_in_with_fonts(lines: &[SignInLine], fonts: Option<&Fonts>) -> SignInLayout {
    let (placements, targets, pet, _) = place(lines, fonts);
    SignInLayout {
        targets,
        close: Some(title_close_rect()),
        pet,
        placements,
    }
}

fn centered_lines(
    canvas: &mut Canvas<'_>,
    fonts: &Fonts,
    text: &str,
    rect: Rect,
    style: TextStyle,
) {
    let lines = canvas.wrap_text(fonts, text, style, rect.w);
    let line_h = if style.size >= 20.0 {
        HEADING_H
    } else {
        DETAIL_H
    };
    for (index, line) in lines.iter().enumerate() {
        canvas.centered_text(
            fonts,
            line,
            Rect::new(rect.x, rect.y + index as f32 * line_h, rect.w, line_h),
            style,
        );
    }
}

fn paint_code(canvas: &mut Canvas<'_>, fonts: &Fonts, text: &str, rect: Rect) {
    let style = code_style(canvas.theme);
    let width = canvas.spaced_text_width(fonts, text, style, CODE_SPACING);
    let x = rect.x + (rect.w - width) / 2.0;
    let y = rect.y + (rect.h - canvas.line_height(fonts, style)) / 2.0;
    canvas.spaced_text(fonts, text, x, y, style, CODE_SPACING);
}

fn paint_quiet_link(canvas: &mut Canvas<'_>, fonts: &Fonts, text: &str, rect: Rect, focused: bool) {
    let style = TextStyle::new(13.0, canvas.theme.heading);
    let width = canvas.text_width(fonts, text, style);
    let link = Rect::new(
        rect.x + (rect.w - width) / 2.0 - 8.0,
        rect.y,
        width + 16.0,
        rect.h,
    );
    canvas.button(fonts, link, text, ButtonKind::Quiet, false);
    if focused {
        // The hit rectangle has six pixels of slack above and below. The
        // focus ring belongs to the visible line, so it stays clear of the
        // primary button above.
        canvas.focus_ring(Rect::new(
            link.x,
            link.y + 6.0,
            link.w,
            (link.h - 12.0).max(0.0),
        ));
    }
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
    let layout = layout_sign_in_with_fonts(lines, Some(fonts));
    let mut canvas = Canvas::new(pixels, width, height, scale, theme);
    canvas.clear_window();
    let _ = paint_title_bar(&mut canvas, fonts, "Sign in", false);
    if let Some(pet) = layout.pet {
        let image = crate::sprites::pet_face(
            PetSkin::Astronaut,
            PetPose::Normal,
            (PET * scale).round() as u32,
        );
        canvas.image(&image, pet);
    }
    for (index, line) in lines.iter().enumerate() {
        let Some(rect) = layout.rect_for_line(index) else {
            continue;
        };
        match line.kind {
            SignInLineKind::Title | SignInLineKind::CodeGap | SignInLineKind::Blank => {}
            SignInLineKind::Info => {
                centered_lines(&mut canvas, fonts, &line.text, rect, heading_style(theme));
            }
            SignInLineKind::Quiet => {
                let detail = wrapped_detail(&canvas, fonts, &line.text);
                for (line_index, detail_line) in detail.iter().enumerate() {
                    canvas.centered_text(
                        fonts,
                        detail_line,
                        Rect::new(
                            rect.x,
                            rect.y + line_index as f32 * DETAIL_H,
                            rect.w,
                            DETAIL_H,
                        ),
                        detail_style(theme),
                    );
                }
            }
            SignInLineKind::Code => paint_code(&mut canvas, fonts, &line.text, rect),
            SignInLineKind::Row(_) => {
                let target = layout.target_for_line(index).expect("row has a target");
                let label = clean(&line.text);
                if target.kind == TargetKind::Primary {
                    canvas.button(fonts, rect, label, ButtonKind::Primary, line.show_focus);
                } else {
                    paint_quiet_link(&mut canvas, fonts, label, target.rect, line.show_focus);
                }
            }
            SignInLineKind::Hint => {}
        }
    }
    layout
}
#[cfg(test)]
mod tests {
    use super::{
        layout_sign_in_with_fonts, logical_height_for_lines, paint_sign_in,
        physical_size_for_height, TargetKind, LOGICAL_HEIGHT, LOGICAL_WIDTH, SIGNED_IN_HEIGHT,
    };
    use crate::ui::{contrast_ratio, Fonts, DARK, LIGHT};
    use stardust_core::connect::IssuedCode;
    use stardust_core::i18n::Language;
    use stardust_core::settings::Key;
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
            (
                "keychain-unavailable",
                SignInModel::keychain_unavailable("helloorbit.app", now),
            ),
        ]
    }

    fn layout_for(model: &SignInModel, now: Instant) -> super::SignInLayout {
        let fonts = Fonts::new();
        let lines = model.lines(now, Language::English);
        layout_sign_in_with_fonts(&lines, Some(&fonts))
    }

    #[test]
    fn every_state_has_one_black_button_and_a_target_for_every_drawn_row() {
        let now = Instant::now();
        for (name, model) in every_state(now) {
            let lines = model.lines(now, Language::English);
            let layout = layout_for(&model, now);
            assert_eq!(layout.primary_count(), 1, "{name}");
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
                    target.rect.bottom() <= logical_height_for_lines(&lines, &Fonts::new()),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn the_copy_focus_ring_clears_the_primary_button() {
        let now = Instant::now();
        let mut model = waiting(now);
        model.handle_key(Key::Tab, now + Duration::from_secs(1));
        assert_eq!(model.focused(), Some(SignInRow::Copy));
        let lines = model.lines(now, Language::English);
        let fonts = Fonts::new();
        let (width, height) =
            physical_size_for_height(1.0, logical_height_for_lines(&lines, &fonts));
        let mut pixels = vec![0; (width * height) as usize];
        let layout = paint_sign_in(&mut pixels, width, height, 1.0, LIGHT, &fonts, &lines);
        let primary = lines
            .iter()
            .position(|line| line.kind == SignInLineKind::Row(SignInRow::Open))
            .and_then(|index| layout.target_for_line(index))
            .unwrap()
            .rect;
        let copy = lines
            .iter()
            .position(|line| line.kind == SignInLineKind::Row(SignInRow::Copy))
            .unwrap();
        let copy_target = layout.target_for_line(copy).unwrap().rect;
        let copy_visible = layout.rect_for_line(copy).unwrap();
        assert_eq!((primary.y, primary.h), (306.0, 44.0));
        assert_eq!((copy_target.y, copy_visible.y), (360.0, 366.0));
        for y in (primary.bottom() as u32 + 2)..(copy_visible.y as u32 - 4) {
            for x in (copy_target.x as u32 + 2)..(copy_target.right() as u32 - 2) {
                assert_ne!(
                    pixels[(y * width + x) as usize],
                    LIGHT.focus,
                    "focus reaches the button at {x},{y}"
                );
            }
        }
    }

    #[test]
    fn the_three_drawn_states_match_the_approved_geometry() {
        let now = Instant::now();
        let fonts = Fonts::new();

        let model = waiting(now);
        let lines = model.lines(now, Language::English);
        assert_eq!(logical_height_for_lines(&lines, &fonts), LOGICAL_HEIGHT);
        let layout = layout_sign_in_with_fonts(&lines, Some(&fonts));
        assert_eq!(layout.pet.unwrap().y, 60.0);
        let heading = lines
            .iter()
            .position(|line| line.kind == SignInLineKind::Info)
            .unwrap();
        assert_eq!(layout.rect_for_line(heading).unwrap().y, 148.0);
        let quiet = lines
            .iter()
            .position(|line| line.kind == SignInLineKind::Quiet)
            .unwrap();
        assert_eq!(layout.rect_for_line(quiet).unwrap().y, 180.0);
        assert_eq!(layout.rect_for_line(quiet).unwrap().h, 20.0);
        let safety = lines
            .iter()
            .position(|line| line.text == "Approve only if you started this.")
            .unwrap();
        assert_eq!(layout.rect_for_line(safety).unwrap().y, 200.0);
        assert_eq!(layout.rect_for_line(safety).unwrap().h, 20.0);
        let code = lines
            .iter()
            .position(|line| line.kind == SignInLineKind::Code)
            .unwrap();
        let code_rect = layout.rect_for_line(code).unwrap();
        assert_eq!(
            (code_rect.x, code_rect.y, code_rect.w, code_rect.h),
            (32.0, 242.0, 349.0, 40.0)
        );
        let open = lines
            .iter()
            .position(|line| line.kind == SignInLineKind::Row(SignInRow::Open))
            .unwrap();
        let copy = lines
            .iter()
            .position(|line| line.kind == SignInLineKind::Row(SignInRow::Copy))
            .unwrap();
        assert_eq!(layout.target_for_line(open).unwrap().rect.y, 306.0);
        assert_eq!(
            layout.target_for_line(open).unwrap().kind,
            TargetKind::Primary
        );
        assert_eq!(layout.target_for_line(copy).unwrap().rect.y, 360.0);
        assert_eq!(
            layout.target_for_line(copy).unwrap().kind,
            TargetKind::Quiet
        );
        assert_eq!(layout.rect_for_line(copy).unwrap().y, 366.0);

        let mut signed_in = waiting(now);
        signed_in.on_signed_in(now);
        let lines = signed_in.lines(now, Language::English);
        assert_eq!(logical_height_for_lines(&lines, &fonts), SIGNED_IN_HEIGHT);
        let layout = layout_sign_in_with_fonts(&lines, Some(&fonts));
        let close = lines
            .iter()
            .position(|line| line.kind == SignInLineKind::Row(SignInRow::Close))
            .unwrap();
        assert_eq!(layout.target_for_line(close).unwrap().rect.y, 224.0);

        let mut expired = waiting(now);
        expired.on_end(SignInEnd::Expired, now);
        let lines = expired.lines(now, Language::English);
        assert_eq!(logical_height_for_lines(&lines, &fonts), 212.0);
        let layout = layout_sign_in_with_fonts(&lines, Some(&fonts));
        assert!(layout.pet.is_none());
        let heading = lines
            .iter()
            .position(|line| line.kind == SignInLineKind::Info)
            .unwrap();
        assert_eq!(layout.rect_for_line(heading).unwrap().y, 60.0);
        let new_code = lines
            .iter()
            .position(|line| line.kind == SignInLineKind::Row(SignInRow::NewCode))
            .unwrap();
        assert_eq!(layout.target_for_line(new_code).unwrap().rect.y, 136.0);
    }

    #[test]
    fn every_waiting_note_keeps_the_safety_sentence_and_the_same_height() {
        let now = Instant::now();
        let fonts = Fonts::new();
        let mut copied = waiting(now);
        copied.note_copied(true);
        let mut copy_failed = waiting(now);
        copy_failed.note_copied(false);
        let mut browser_failed = waiting(now);
        browser_failed.note_browser_failed();
        let mut reconnecting = waiting(now);
        reconnecting.on_connection("ABCD-EFGH", false);
        for (name, model) in [
            ("waiting", waiting(now)),
            ("copied", copied),
            ("copy-failed", copy_failed),
            ("browser-failed", browser_failed),
            ("reconnecting", reconnecting),
        ] {
            let lines = model.lines(now, Language::English);
            assert!(
                lines
                    .iter()
                    .any(|line| line.text == "Approve only if you started this."),
                "{name}"
            );
            assert_eq!(
                lines
                    .iter()
                    .filter(|line| line.kind == SignInLineKind::Quiet)
                    .count(),
                2,
                "{name}"
            );
            assert_eq!(
                logical_height_for_lines(&lines, &fonts),
                LOGICAL_HEIGHT,
                "{name}"
            );
        }
    }

    #[test]
    fn the_short_states_use_one_heading_one_short_line_and_one_button() {
        let now = Instant::now();
        for (name, model) in every_state(now).into_iter().filter(|(name, _)| {
            matches!(
                *name,
                "requesting"
                    | "denied"
                    | "expired"
                    | "offline"
                    | "unavailable"
                    | "keychain-failed"
                    | "keychain-unreadable"
                    | "keychain-unavailable"
            )
        }) {
            let lines = model.lines(now, Language::English);
            assert_eq!(
                lines
                    .iter()
                    .filter(|line| line.kind == SignInLineKind::Info)
                    .count(),
                1,
                "{name}"
            );
            assert_eq!(
                lines
                    .iter()
                    .filter(|line| matches!(line.kind, SignInLineKind::Row(_)))
                    .count(),
                1,
                "{name}"
            );
            let layout = layout_for(&model, now);
            let button = lines
                .iter()
                .position(|line| matches!(line.kind, SignInLineKind::Row(_)))
                .and_then(|index| layout.target_for_line(index))
                .unwrap();
            assert_eq!(button.kind, TargetKind::Primary, "{name}");
            assert_eq!((button.rect.x, button.rect.w), (32.0, 349.0), "{name}");
        }
    }

    #[test]
    fn the_code_is_large_and_focus_appears_only_after_keyboard_input() {
        let now = Instant::now();
        let mut model = waiting(now);
        let lines = model.lines(now, Language::English);
        assert!(lines.iter().all(|line| !line.show_focus));
        let fonts = Fonts::new();
        let scale = 2.0;
        let height = logical_height_for_lines(&lines, &fonts);
        let (width, physical_height) = super::physical_size_for_height(scale, height);
        let mut pixels = vec![0; (width * physical_height) as usize];
        let layout = paint_sign_in(
            &mut pixels,
            width,
            physical_height,
            scale,
            LIGHT,
            &fonts,
            &lines,
        );
        assert!(pixels.contains(&LIGHT.background));
        assert!(pixels.contains(&LIGHT.heading));
        assert!(pixels.contains(&LIGHT.primary));
        let code_at = lines
            .iter()
            .position(|line| line.kind == SignInLineKind::Code)
            .unwrap();
        let code = layout.rect_for_line(code_at).unwrap();
        assert_eq!(code.h, 40.0);
        let focused = lines.iter().position(|line| line.focused).unwrap();
        assert_eq!(lines[focused].kind, SignInLineKind::Row(SignInRow::Open));
        let mut ring_lines = lines.clone();
        ring_lines[focused].show_focus = true;
        let mut with_ring = vec![0; (width * physical_height) as usize];
        paint_sign_in(
            &mut with_ring,
            width,
            physical_height,
            scale,
            LIGHT,
            &fonts,
            &ring_lines,
        );
        assert_ne!(pixels, with_ring, "the forced ring proves the pixel check");

        model.handle_key(Key::Tab, now + Duration::from_secs(1));
        let lines = model.lines(now, Language::English);
        assert_eq!(lines.iter().filter(|line| line.show_focus).count(), 1);
        let mut keyboard_pixels = vec![0; (width * physical_height) as usize];
        paint_sign_in(
            &mut keyboard_pixels,
            width,
            physical_height,
            scale,
            LIGHT,
            &fonts,
            &lines,
        );
        assert!(keyboard_pixels.contains(&LIGHT.focus));
        let click = lines
            .iter()
            .position(|line| line.kind == SignInLineKind::Row(SignInRow::Open))
            .unwrap();
        model.click(click, now + Duration::from_secs(1));
        assert!(model
            .lines(now, Language::English)
            .iter()
            .all(|line| !line.show_focus));
    }

    #[test]
    fn every_state_paints_at_100_150_and_200_percent_in_light_and_dark() {
        let now = Instant::now();
        let fonts = Fonts::new();
        for (name, model) in every_state(now) {
            let lines = model.lines(now, Language::English);
            let logical_height = logical_height_for_lines(&lines, &fonts);
            for scale in [1.0, 1.5, 2.0] {
                for theme in [LIGHT, DARK] {
                    let (width, height) = super::physical_size_for_height(scale, logical_height);
                    let mut pixels = vec![0; (width * height) as usize];
                    let layout =
                        paint_sign_in(&mut pixels, width, height, scale, theme, &fonts, &lines);
                    assert_eq!(layout.primary_count(), 1, "{name}");
                    assert!(pixels.contains(&theme.background), "{name}");
                    assert!(pixels.contains(&theme.heading), "{name}");
                    assert!(layout.targets.iter().all(|target| {
                        target.rect.right() <= LOGICAL_WIDTH
                            && target.rect.bottom() <= logical_height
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
        let t0 = Instant::now();
        let after = t0 + Duration::from_secs(1);
        let mut model = waiting(t0);
        assert_eq!(model.focused(), Some(SignInRow::Open));
        assert_eq!(model.handle_key(Key::Tab, after), SignInAction::Moved);
        assert_eq!(model.focused(), Some(SignInRow::Copy));
        assert_eq!(model.handle_key(Key::Down, after), SignInAction::Moved);
        assert_eq!(model.focused(), Some(SignInRow::Open));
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
    fn notes_and_terminal_states_paint_different_content() {
        let now = Instant::now();
        let fonts = Fonts::new();
        let plain = waiting(now);
        let plain_lines = plain.lines(now, Language::English);
        let plain_height = logical_height_for_lines(&plain_lines, &fonts);
        let (width, height) = super::physical_size_for_height(1.0, plain_height);
        let mut plain_pixels = vec![0; (width * height) as usize];
        paint_sign_in(
            &mut plain_pixels,
            width,
            height,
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
            let height = logical_height_for_lines(&lines, &fonts);
            let (width, height) = super::physical_size_for_height(1.0, height);
            let mut pixels = vec![0; (width * height) as usize];
            paint_sign_in(&mut pixels, width, height, 1.0, LIGHT, &fonts, &lines);
            assert_ne!(pixels, plain_pixels, "{name}");
        }
    }

    #[test]
    fn text_contrast_is_aa_in_both_themes() {
        for (name, theme) in [("light", LIGHT), ("dark", DARK)] {
            for (role, color, background) in [
                ("heading", theme.heading, theme.background),
                ("detail", theme.muted, theme.background),
                ("button", theme.primary_text, theme.primary),
            ] {
                let ratio = contrast_ratio(color, background);
                assert!(ratio >= 4.5, "{name} {role} contrast is {ratio:.2}:1");
            }
        }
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
