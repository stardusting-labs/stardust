//! Semantic layout for the settings and alert-destination windows.
//!
//! The model owns rows and actions. This module places the owner-approved
//! 413 px frame, paints it, and returns the same rectangles for hit testing.
//! Every size is a logical pixel; the canvas scales it for the display.

use crate::ui::{
    paint_title_bar, title_back_rect, title_close_rect, ButtonKind, Canvas, Fonts, Rect, TextStyle,
    Theme, FOCUS_RING_RADIUS, TITLE_HEIGHT, WINDOW_WIDTH,
};
use stardust_core::i18n::{tr, Language, Msg};
use stardust_core::pet::{PetPose, PetSkin};
use stardust_core::settings::{Line, LineKind, PanelRow, Row, SettingsView};

pub const LOGICAL_WIDTH: f32 = WINDOW_WIDTH;
/// The signed-in main page with all six rows, as drawn.
pub const LOGICAL_HEIGHT: f32 = 436.0;
pub const MIN_LOGICAL_HEIGHT: f32 = 173.0;
const PAD: f32 = 24.0;
const CONTENT_W: f32 = 365.0;
const ACCOUNT_Y: f32 = 52.0;
const ACCOUNT_H: f32 = 72.0;
const ACCOUNT_SIGNED_OUT_H: f32 = 136.0;
const ROW_H: f32 = 48.0;
const PANEL_ROW_H: f32 = 60.0;
const PANEL_EMPTY_EXTRA_H: f32 = 20.0;
const PANEL_ROW_Y: f32 = 52.0;
const NEXT_PAGE_H: f32 = 40.0;
const NOTE_LINES: f32 = 2.0;
const NOTE_TOP: f32 = 17.0;
const NOTE_LINE_H: f32 = 20.0;
const BOTTOM_PAD: f32 = 24.0;
pub(crate) const PRIVACY_NOTE: &str =
    "Each alert sends only what its consent page lists. Nothing else.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    Row,
    Switch,
    Choice,
    Primary,
    Secondary,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub line: usize,
    pub rect: Rect,
    pub kind: TargetKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    Main,
    Panel,
    Consent,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingsLayout {
    pub targets: Vec<Target>,
    /// The custom title bar's close box, when a layout has been built.
    pub close: Option<Rect>,
    /// The panel's title-bar Back action.
    pub back: Option<Rect>,
}

/// A failed change is shown beside the control it belongs to. The model does
/// not grow a line for it, so row and keyboard targets keep their indices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineError {
    Save,
    StartAtLogin,
}

impl InlineError {
    fn text(self, language: Language) -> &'static str {
        match self {
            Self::Save => tr(language, Msg::SaveFailed),
            Self::StartAtLogin => tr(language, Msg::StartAtLoginFailed),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SettingsErrors {
    row: Option<(Row, InlineError)>,
    integration: Option<(String, InlineError)>,
}

impl SettingsErrors {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn set_row(&mut self, row: Row, error: InlineError) {
        self.row = Some((row, error));
    }

    pub fn clear_row(&mut self, row: Row) {
        if self.row.is_some_and(|(failed, _)| failed == row) {
            self.row = None;
        }
    }

    pub fn set_integration(&mut self, id: &str, error: InlineError) {
        self.integration = Some((id.to_string(), error));
    }

    pub fn clear_integration(&mut self, id: &str) {
        if self
            .integration
            .as_ref()
            .is_some_and(|(failed, _)| failed == id)
        {
            self.integration = None;
        }
    }

    fn row_error(&self, row: Row) -> Option<InlineError> {
        self.row
            .and_then(|(failed, error)| (failed == row).then_some(error))
    }

    fn integration_error(&self, id: &str) -> Option<InlineError> {
        self.integration
            .as_ref()
            .and_then(|(failed, error)| (failed == id).then_some(*error))
    }
}

impl SettingsLayout {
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
}

fn screen_of(lines: &[Line]) -> Screen {
    if lines
        .iter()
        .any(|line| matches!(line.kind, LineKind::Panel(PanelRow::Accept)))
    {
        Screen::Consent
    } else if lines
        .iter()
        .any(|line| matches!(line.kind, LineKind::Panel(_)))
    {
        Screen::Panel
    } else {
        Screen::Main
    }
}

fn signed_in(lines: &[Line]) -> bool {
    lines.iter().any(|line| {
        matches!(
            line.kind,
            LineKind::Row(Row::CheckEvery | Row::Integrations)
        )
    })
}

fn main_row_count(lines: &[Line]) -> usize {
    lines
        .iter()
        .filter(|line| matches!(line.kind, LineKind::Row(row) if row != Row::Account && row != Row::Done))
        .count()
}

fn main_height(lines: &[Line]) -> f32 {
    let account = if signed_in(lines) {
        ACCOUNT_H
    } else {
        ACCOUNT_SIGNED_OUT_H
    };
    TITLE_HEIGHT + 12.0 + account + main_row_count(lines) as f32 * ROW_H + BOTTOM_PAD
}

fn panel_entry_count(lines: &[Line]) -> usize {
    lines
        .iter()
        .filter(|line| matches!(line.kind, LineKind::Panel(PanelRow::Toggle(_))))
        .count()
}

/// The failed-test row carries two status lines where the other states carry
/// one. It uses the same 13 px type and line height as "Test sent", with a
/// clear 12 px before the divider.
const TEST_STATUS_SIZE: f32 = 13.0;
const FAILED_TEST_TOP: f32 = 32.0;
const FAILED_TEST_BOTTOM_PAD: f32 = 12.0;
const FALLBACK_STATUS_LINE_H: f32 = 16.0;

fn status_line_height(fonts: Option<&Fonts>) -> f32 {
    let Some(fonts) = fonts else {
        return FALLBACK_STATUS_LINE_H;
    };
    let mut pixel = [0u32; 1];
    let canvas = Canvas::new(&mut pixel, 1, 1, 1.0, crate::ui::LIGHT);
    canvas.line_height(
        fonts,
        TextStyle::new(TEST_STATUS_SIZE, crate::ui::LIGHT.text),
    )
}

fn failed_test_row_height(fonts: Option<&Fonts>) -> f32 {
    FAILED_TEST_TOP + status_line_height(fonts) * 2.0 + FAILED_TEST_BOTTOM_PAD
}

/// The model's information line after a toggle carries its delivery status.
fn failed_test_at(lines: &[Line], index: usize) -> bool {
    if !matches!(
        lines.get(index),
        Some(Line {
            kind: LineKind::Panel(PanelRow::Toggle(_)),
            ..
        })
    ) {
        return false;
    }
    lines.get(index + 1).is_some_and(|line| {
        line.kind == LineKind::Info
            && line
                .text
                .trim_start()
                .starts_with(tr(Language::English, Msg::TestFailed))
    })
}

fn panel_toggle_row_height(lines: &[Line], index: usize, fonts: Option<&Fonts>) -> f32 {
    if failed_test_at(lines, index) {
        failed_test_row_height(fonts)
    } else {
        PANEL_ROW_H
    }
}

fn panel_has_next(lines: &[Line]) -> bool {
    lines
        .iter()
        .any(|line| matches!(line.kind, LineKind::Panel(PanelRow::NextPage)))
}

fn panel_height(lines: &[Line], fonts: Option<&Fonts>) -> f32 {
    let entry_count = panel_entry_count(lines);
    let entries = if entry_count == 0 {
        PANEL_ROW_H
    } else {
        lines
            .iter()
            .enumerate()
            .filter(|(_, line)| matches!(line.kind, LineKind::Panel(PanelRow::Toggle(_))))
            .map(|(index, _)| panel_toggle_row_height(lines, index, fonts))
            .sum()
    };
    let empty_extra = if entry_count == 0 {
        PANEL_EMPTY_EXTRA_H
    } else {
        0.0
    };
    let next = if panel_has_next(lines) {
        NEXT_PAGE_H
    } else {
        0.0
    };
    let note_lines = note_line_count(fonts).max(NOTE_LINES);
    TITLE_HEIGHT
        + 12.0
        + entries
        + empty_extra
        + next
        + NOTE_TOP
        + note_lines * NOTE_LINE_H
        + BOTTOM_PAD
}

fn note_line_count(fonts: Option<&Fonts>) -> f32 {
    let Some(fonts) = fonts else {
        return NOTE_LINES;
    };
    let mut pixel = [0u32; 1];
    let canvas = Canvas::new(&mut pixel, 1, 1, 1.0, crate::ui::LIGHT);
    canvas
        .wrap_text(
            fonts,
            PRIVACY_NOTE,
            TextStyle::new(13.0, crate::ui::LIGHT.muted),
            CONTENT_W,
        )
        .len()
        .max(1) as f32
}

fn consent_height(lines: &[Line], fonts: Option<&Fonts>) -> f32 {
    let mut body_lines = 0usize;
    for line in lines.iter().filter(|line| line.kind == LineKind::Info) {
        body_lines += match fonts {
            Some(fonts) => {
                let mut pixel = [0u32; 1];
                let canvas = Canvas::new(&mut pixel, 1, 1, 1.0, crate::ui::LIGHT);
                canvas
                    .wrap_text(
                        fonts,
                        &line.text,
                        TextStyle::new(14.0, crate::ui::LIGHT.text),
                        CONTENT_W,
                    )
                    .len()
                    .max(1)
            }
            None => line.text.chars().count().div_ceil(52).max(1),
        };
    }
    TITLE_HEIGHT + 12.0 + 26.0 + 12.0 + body_lines as f32 * NOTE_LINE_H + 24.0 + 44.0 + BOTTOM_PAD
}

fn measured_logical_height(lines: &[Line], fonts: Option<&Fonts>) -> f32 {
    let height = match screen_of(lines) {
        Screen::Main => main_height(lines),
        Screen::Panel => panel_height(lines, fonts),
        Screen::Consent => consent_height(lines, fonts),
    };
    height.max(MIN_LOGICAL_HEIGHT)
}

/// Natural height of the page described by the model's lines.
pub fn logical_height(lines: &[Line]) -> f32 {
    measured_logical_height(lines, None)
}

/// The same height using the real font metrics, so a wrapped privacy note or
/// consent line cannot push controls out of the window.
pub fn logical_height_with_fonts(lines: &[Line], fonts: &Fonts) -> f32 {
    measured_logical_height(lines, Some(fonts))
}

/// Build the layout from the same model lines that supply the actions. The
/// line index in each target is what `SettingsModel::click` expects.
#[cfg(test)]
pub fn layout_settings(
    lines: &[Line],
    width: f32,
    height: f32,
    language: Language,
) -> SettingsLayout {
    layout_settings_inner(lines, width, height, language, None)
}

pub fn layout_settings_with_fonts(
    lines: &[Line],
    width: f32,
    height: f32,
    language: Language,
    fonts: &Fonts,
) -> SettingsLayout {
    layout_settings_inner(lines, width, height, language, Some(fonts))
}

fn choice_anchor(lines: &[Line], targets: &[Target], row: Row) -> Option<Rect> {
    let index = lines
        .iter()
        .position(|line| line.kind == LineKind::Row(row))?;
    targets
        .iter()
        .find(|target| target.line == index)
        .map(|target| target.rect)
}

fn choice_row(lines: &[Line]) -> Option<Row> {
    lines
        .iter()
        .find(|line| line.kind == LineKind::Choice(0))
        .and_then(|_| {
            lines.iter().find_map(|line| match line.kind {
                LineKind::Row(row) if line.focused => Some(row),
                _ => None,
            })
        })
}

fn choice_popup_rect(lines: &[Line], targets: &[Target], height: f32, row: Row) -> Option<Rect> {
    let anchor = choice_anchor(lines, targets, row)?;
    let count = lines
        .iter()
        .filter(|line| matches!(line.kind, LineKind::Choice(_)))
        .count();
    if count == 0 {
        return None;
    }
    let popup_h = count as f32 * 36.0 + 8.0;
    let mut y = anchor.bottom() + 4.0;
    if y + popup_h > height - 8.0 {
        y = (anchor.y - 4.0 - popup_h).max(TITLE_HEIGHT + 4.0);
    }
    Some(Rect::new(anchor.right() - 188.0, y, 188.0, popup_h))
}

fn rects_overlap(first: Rect, second: Rect) -> bool {
    first.x < second.right()
        && first.right() > second.x
        && first.y < second.bottom()
        && first.bottom() > second.y
}

/// A popup covers only the rows below or above it. Values under that cover
/// are skipped rather than left as half-visible text at the menu edge.
fn choice_value_visible(popup: Option<Rect>, row: Rect) -> bool {
    !popup.is_some_and(|popup| rects_overlap(popup, row))
}

fn layout_choices(lines: &[Line], targets: &mut Vec<Target>, height: f32, row: Row) {
    let Some(_anchor) = choice_anchor(lines, targets, row) else {
        return;
    };
    let count = lines
        .iter()
        .filter(|line| matches!(line.kind, LineKind::Choice(_)))
        .count();
    if count == 0 {
        return;
    }
    let popup =
        choice_popup_rect(lines, targets, height, row).expect("the anchor was checked above");
    for (index, line) in lines.iter().enumerate() {
        if let LineKind::Choice(_) = line.kind {
            targets.push(Target {
                line: index,
                rect: Rect::new(popup.x + 4.0, popup.y + 4.0, popup.w - 8.0, 36.0),
                kind: TargetKind::Choice,
            });
        }
    }
    // Keep the choice targets ordered by their option index even when their
    // painted rectangle is the same size.
    let first = targets.len() - count;
    for (offset, line) in lines.iter().enumerate() {
        if let LineKind::Choice(option) = line.kind {
            if let Some(target) = targets.get_mut(first + option) {
                target.line = offset;
                target.rect.y = popup.y + 4.0 + option as f32 * 36.0;
            }
        }
    }
}

fn layout_settings_inner(
    lines: &[Line],
    width: f32,
    height: f32,
    _language: Language,
    fonts: Option<&Fonts>,
) -> SettingsLayout {
    let width = if width.is_finite() && width > 0.0 {
        width
    } else {
        LOGICAL_WIDTH
    };
    // The approved frame is 413 px. Keeping this parameter named makes a
    // wrong physical size visible in hit tests instead of silently using it.
    debug_assert!((width - LOGICAL_WIDTH).abs() < 0.5);
    let height = if height.is_finite() && height > 0.0 {
        height
    } else {
        logical_height(lines)
    };
    let mut targets = Vec::new();
    let mut back = None;
    match screen_of(lines) {
        Screen::Main => {
            let mut y = ACCOUNT_Y;
            for (index, line) in lines.iter().enumerate() {
                let LineKind::Row(row) = line.kind else {
                    continue;
                };
                if row == Row::Done {
                    continue;
                }
                let row_h = if row == Row::Account {
                    if signed_in(lines) {
                        ACCOUNT_H
                    } else {
                        ACCOUNT_SIGNED_OUT_H
                    }
                } else {
                    ROW_H
                };
                let kind = match row {
                    Row::CheckEvery | Row::PetSkin | Row::PetSize => TargetKind::Choice,
                    Row::StartAtLogin | Row::ShowCharacter => TargetKind::Switch,
                    Row::Account if !signed_in(lines) => TargetKind::Primary,
                    _ => TargetKind::Row,
                };
                targets.push(Target {
                    line: index,
                    rect: Rect::new(PAD, y, CONTENT_W, row_h),
                    kind,
                });
                y += row_h;
            }
            if let Some(row) = choice_row(lines) {
                layout_choices(lines, &mut targets, height, row);
            }
        }
        Screen::Panel => {
            back = Some(title_back_rect());
            let mut y = PANEL_ROW_Y;
            // The model puts each Test row after its status line, but the
            // button belongs beside the toggle in the entry's row.
            let mut entry_y = Vec::new();
            for (index, line) in lines.iter().enumerate() {
                match line.kind {
                    LineKind::Panel(PanelRow::Toggle(entry)) => {
                        entry_y.push((entry, y));
                        let row_h = panel_toggle_row_height(lines, index, fonts);
                        targets.push(Target {
                            line: index,
                            rect: Rect::new(341.0, y, 48.0, row_h),
                            kind: TargetKind::Switch,
                        });
                    }
                    LineKind::Panel(PanelRow::Test(entry)) => {
                        let row_y = entry_y
                            .iter()
                            .find_map(|(at, y)| (*at == entry).then_some(*y))
                            .unwrap_or(y);
                        targets.push(Target {
                            line: index,
                            rect: Rect::new(254.0, row_y + 14.0, 85.0, 32.0),
                            kind: TargetKind::Secondary,
                        });
                    }
                    LineKind::Panel(PanelRow::NextPage) => {
                        targets.push(Target {
                            line: index,
                            rect: Rect::new(PAD, y, CONTENT_W, NEXT_PAGE_H),
                            kind: TargetKind::Secondary,
                        });
                        y += NEXT_PAGE_H;
                    }
                    LineKind::Panel(PanelRow::Back) => targets.push(Target {
                        line: index,
                        rect: title_back_rect(),
                        kind: TargetKind::Secondary,
                    }),
                    _ => {}
                }
                if matches!(line.kind, LineKind::Panel(PanelRow::Toggle(_))) {
                    y += panel_toggle_row_height(lines, index, fonts);
                }
            }
        }
        Screen::Consent => {
            let info_lines = lines
                .iter()
                .filter(|line| line.kind == LineKind::Info)
                .count() as f32;
            let buttons_y = TITLE_HEIGHT + 12.0 + 26.0 + 12.0 + info_lines * NOTE_LINE_H + 24.0;
            let has_accept = lines
                .iter()
                .any(|line| matches!(line.kind, LineKind::Panel(PanelRow::Accept)));
            for (index, line) in lines.iter().enumerate() {
                match line.kind {
                    LineKind::Panel(PanelRow::Accept) => targets.push(Target {
                        line: index,
                        rect: Rect::new(PAD, buttons_y, 210.0, 44.0),
                        kind: TargetKind::Primary,
                    }),
                    LineKind::Panel(PanelRow::Cancel) => targets.push(Target {
                        line: index,
                        rect: if has_accept {
                            Rect::new(PAD + 222.0, buttons_y, 143.0, 44.0)
                        } else {
                            Rect::new(PAD, buttons_y, 143.0, 44.0)
                        },
                        kind: if has_accept {
                            TargetKind::Secondary
                        } else {
                            TargetKind::Primary
                        },
                    }),
                    _ => {}
                }
            }
        }
    }
    debug_assert!(targets
        .iter()
        .all(|target| target.rect.w >= crate::ui::MIN_TARGET
            && target.rect.h >= crate::ui::MIN_TARGET));
    debug_assert!(targets
        .iter()
        .all(|target| target.rect.right() <= LOGICAL_WIDTH + 0.5));
    SettingsLayout {
        targets,
        close: Some(title_close_rect()),
        back,
    }
}

pub fn physical_size_for(scale: f32, logical_height: f32) -> (u32, u32) {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let logical_height = if logical_height.is_finite() && logical_height > 0.0 {
        logical_height
    } else {
        LOGICAL_HEIGHT
    };
    (
        (LOGICAL_WIDTH * scale).round() as u32,
        (logical_height * scale).round() as u32,
    )
}

#[cfg(test)]
pub fn physical_size(scale: f32) -> (u32, u32) {
    physical_size_for(scale, LOGICAL_HEIGHT)
}

fn clean(text: &str) -> &str {
    text.trim_start_matches("> ").trim_start_matches("  ")
}

fn label_style(theme: Theme) -> TextStyle {
    TextStyle::new(14.0, theme.text)
}

fn muted_style(theme: Theme) -> TextStyle {
    TextStyle::new(13.0, theme.muted)
}

/// Keyboard focus stays at the row edge. Move the contents in instead, so the
/// ring never runs through a label, value, switch, or chevron.
fn focus_content_inset(line: &Line) -> f32 {
    if line.show_focus {
        8.0
    } else {
        0.0
    }
}

const HOVER_OUTSET_X: f32 = 8.0;
const HOVER_INSET_Y: f32 = 2.0;
const HOVER_RADIUS: f32 = FOCUS_RING_RADIUS;
const HOVER_FILL_ALPHA: f32 = 0.4;

/// The hover band follows the row content, not the full window: 8 px outside
/// the label and control, and 2 px inside the divider lines.
fn hover_rect(rect: Rect) -> Rect {
    Rect::new(
        rect.x - HOVER_OUTSET_X,
        rect.y + HOVER_INSET_Y,
        rect.w + HOVER_OUTSET_X * 2.0,
        rect.h - HOVER_INSET_Y * 2.0,
    )
}

/// Divider colour at 40 percent over the window background.
fn hover_fill(theme: Theme) -> u32 {
    let mix = |shift: u32| {
        let background = ((theme.background >> shift) & 0xFF) as f32;
        let divider = ((theme.border >> shift) & 0xFF) as f32;
        (background + (divider - background) * HOVER_FILL_ALPHA).round() as u32
    };
    (mix(16) << 16) | (mix(8) << 8) | mix(0)
}

fn paint_hover(canvas: &mut Canvas<'_>, rect: Rect, index: usize, hovered: Option<usize>) {
    if hovered == Some(index) {
        let color = hover_fill(canvas.theme);
        canvas.rounded(hover_rect(rect), HOVER_RADIUS, color);
    }
}

fn row_label(row: Row, language: Language) -> &'static str {
    match row {
        Row::CheckEvery => tr(language, Msg::RowCheckEvery),
        Row::StartAtLogin => tr(language, Msg::RowStartAtLogin),
        Row::ShowCharacter => tr(language, Msg::RowShowCharacter),
        Row::PetSkin => tr(language, Msg::RowPetSkin),
        Row::PetSize => tr(language, Msg::RowPetSize),
        Row::Integrations => tr(language, Msg::RowIntegrations),
        Row::Done => tr(language, Msg::RowDone),
        Row::Account => "",
    }
}

fn choice_value(row: Row, view: &SettingsView, language: Language) -> String {
    match row {
        Row::CheckEvery => match view.interval_minutes {
            Some(1) => "Every minute".to_string(),
            Some(60) => "Every hour".to_string(),
            Some(minutes) => format!(
                "Every {}",
                stardust_core::i18n::interval_label(language, minutes)
            ),
            None => tr(language, Msg::NoInterval).to_string(),
        },
        Row::PetSkin => match view.skin {
            PetSkin::Astronaut => tr(language, Msg::SkinAstronaut),
            PetSkin::Star => tr(language, Msg::SkinStar),
        }
        .to_string(),
        Row::PetSize => match view.scale {
            stardust_core::pet::PetScale::X2 => "Medium",
            stardust_core::pet::PetScale::X3 => "Large",
        }
        .to_string(),
        Row::Integrations => view
            .panel
            .as_ref()
            .and_then(|panel| panel.entries.first())
            .map_or_else(
                || "None".to_string(),
                |entry| entry.kind.label().to_string(),
            ),
        _ => String::new(),
    }
}

fn paint_error(
    canvas: &mut Canvas<'_>,
    fonts: &Fonts,
    error: Option<InlineError>,
    language: Language,
    x: f32,
    y: f32,
    room: f32,
) {
    let Some(error) = error else {
        return;
    };
    let style = TextStyle::new(13.0, canvas.theme.text);
    let text = canvas.fit_text(fonts, error.text(language), style, room);
    canvas.text(fonts, &text, x, y, style);
}

fn row_text_y(canvas: &Canvas<'_>, fonts: &Fonts, y: f32) -> f32 {
    y + (ROW_H - canvas.line_height(fonts, label_style(canvas.theme))) / 2.0
}

fn paint_account(
    canvas: &mut Canvas<'_>,
    fonts: &Fonts,
    view: &SettingsView,
    line: &Line,
    rect: Rect,
) {
    let theme = canvas.theme;
    let inset = focus_content_inset(line);
    let image = crate::sprites::pet_face(
        view.skin,
        PetPose::Normal,
        (48.0 * canvas.scale).round() as u32,
    );
    canvas.image(&image, Rect::new(PAD + inset, 56.0, 48.0, 48.0));
    if view.signed_in {
        let strong = TextStyle::new(15.0, theme.heading).weight(600);
        canvas.text(fonts, "Signed in to HelloOrbit", 86.0 + inset, 60.0, strong);
        let host = canvas.fit_text(fonts, &view.server_host, muted_style(theme), 240.0 - inset);
        canvas.text(fonts, &host, 86.0 + inset, 82.0, muted_style(theme));
        let sign_out = TextStyle::new(13.0, theme.heading);
        let label = "Sign out";
        let width = canvas.text_width(fonts, label, sign_out);
        let x = rect.right() - width - inset;
        canvas.text(fonts, label, x, 70.0, sign_out);
        let underline = 70.0 + canvas.line_height(fonts, sign_out) + 2.0;
        canvas.stroke_segment((x, underline), (x + width, underline), 1.0, theme.heading);
    } else {
        let strong = TextStyle::new(15.0, theme.heading).weight(600);
        canvas.text(
            fonts,
            "Sign in to get your alerts",
            86.0 + inset,
            60.0,
            strong,
        );
        let subtitle = canvas.fit_text(
            fonts,
            "Stardust shows what HelloOrbit finds.",
            muted_style(theme),
            279.0 - inset,
        );
        canvas.text(fonts, &subtitle, 86.0 + inset, 82.0, muted_style(theme));
        canvas.button(
            fonts,
            Rect::new(PAD + inset, 120.0, CONTENT_W - inset * 2.0, 44.0),
            "Sign in",
            ButtonKind::Primary,
            false,
        );
    }
}

fn paint_choice_value(
    canvas: &mut Canvas<'_>,
    fonts: &Fonts,
    rect: Rect,
    row: Row,
    view: &SettingsView,
    language: Language,
    inset: f32,
) {
    let value = choice_value(row, view, language);
    let style = muted_style(canvas.theme);
    let value = canvas.fit_text(fonts, &value, style, 140.0 - inset);
    let width = canvas.text_width(fonts, &value, style);
    let x = rect.right() - 16.0 - inset - width;
    let y = row_text_y(canvas, fonts, rect.y);
    canvas.text(fonts, &value, x, y, style);
    if row == Row::Integrations {
        canvas.chevron(
            rect.right() - 8.0 - inset,
            rect.y + rect.h / 2.0,
            1.0,
            canvas.theme.muted,
        );
    } else {
        canvas.chevron_down(
            rect.right() - 6.0 - inset,
            rect.y + rect.h / 2.0,
            canvas.theme.muted,
        );
    }
}

fn paint_switch_row(
    canvas: &mut Canvas<'_>,
    fonts: &Fonts,
    rect: Rect,
    row: Row,
    view: &SettingsView,
    language: Language,
    line: &Line,
) {
    let label = row_label(row, language);
    let inset = focus_content_inset(line);
    let y = row_text_y(canvas, fonts, rect.y);
    canvas.text(fonts, label, PAD + inset, y, label_style(canvas.theme));
    let on = match row {
        Row::StartAtLogin => view.start_at_login,
        Row::ShowCharacter => view.character_visible,
        _ => false,
    };
    let track = Rect::new(351.0 - inset, rect.y + (ROW_H - 22.0) / 2.0, 38.0, 22.0);
    canvas.switch(track, on, false);
}

#[allow(clippy::too_many_arguments)]
fn paint_main(
    canvas: &mut Canvas<'_>,
    fonts: &Fonts,
    lines: &[Line],
    view: &SettingsView,
    language: Language,
    layout: &SettingsLayout,
    errors: &SettingsErrors,
    hovered: Option<usize>,
) {
    let popup = choice_row(lines)
        .and_then(|row| choice_popup_rect(lines, &layout.targets, canvas.logical_size().1, row));
    for (index, line) in lines.iter().enumerate() {
        match line.kind {
            LineKind::Title | LineKind::Info | LineKind::Hint => {}
            LineKind::Row(row) => {
                let Some(target) = layout.target_for_line(index) else {
                    continue;
                };
                let rect = target.rect;
                if row == Row::Done {
                    continue;
                }
                paint_hover(
                    canvas,
                    Rect::new(PAD, rect.y, CONTENT_W, rect.h),
                    index,
                    hovered,
                );
                if row != Row::Account {
                    canvas.fill_rect(Rect::new(PAD, rect.y, CONTENT_W, 1.0), canvas.theme.border);
                }
                match row {
                    Row::Account => paint_account(canvas, fonts, view, line, rect),
                    Row::StartAtLogin | Row::ShowCharacter => {
                        paint_switch_row(canvas, fonts, rect, row, view, language, line)
                    }
                    Row::CheckEvery | Row::PetSkin | Row::PetSize | Row::Integrations => {
                        let inset = focus_content_inset(line);
                        let y = row_text_y(canvas, fonts, rect.y);
                        canvas.text(
                            fonts,
                            row_label(row, language),
                            PAD + inset,
                            y,
                            label_style(canvas.theme),
                        );
                        if choice_value_visible(popup, rect) {
                            paint_choice_value(canvas, fonts, rect, row, view, language, inset);
                        }
                    }
                    Row::Done => {}
                }
                let room = match row {
                    Row::StartAtLogin | Row::ShowCharacter => 230.0,
                    _ => 200.0,
                };
                paint_error(
                    canvas,
                    fonts,
                    errors.row_error(row),
                    language,
                    PAD,
                    rect.y + 31.0,
                    room,
                );
            }
            LineKind::Panel(_) | LineKind::Choice(_) => {}
        }
    }

    // Focus is painted after every row's hover fill so all four sides of the
    // ring stay visible, including over the band of the next row.
    for (index, line) in lines.iter().enumerate() {
        if line.show_focus && matches!(line.kind, LineKind::Row(_)) {
            if let Some(target) = layout.target_for_line(index) {
                canvas.focus_ring(target.rect);
            }
        }
    }

    // The popup is painted last so it sits above the rows it covers.
    if let Some(popup) = popup {
        let options: Vec<(usize, &Line)> = lines
            .iter()
            .enumerate()
            .filter(|(_, line)| matches!(line.kind, LineKind::Choice(_)))
            .collect();
        canvas.rounded(popup, 8.0, canvas.theme.background);
        canvas.stroke_round(popup, 8.0, 1.0, canvas.theme.switch_off_border);
        for (offset, (index, line)) in options.iter().enumerate() {
            let rect = Rect::new(
                popup.x + 4.0,
                popup.y + 4.0 + offset as f32 * 36.0,
                180.0,
                36.0,
            );
            if hovered == Some(*index) {
                let color = canvas.theme.border;
                canvas.tint_rect(rect, color, 0.55);
            }
            let style = if line.focused {
                TextStyle::new(14.0, canvas.theme.heading).weight(600)
            } else {
                TextStyle::new(14.0, canvas.theme.text)
            };
            let text_y = rect.y + (36.0 - canvas.line_height(fonts, style)) / 2.0;
            canvas.text(fonts, clean(&line.text), rect.x + 10.0, text_y, style);
            if line.show_focus {
                canvas.focus_ring(rect);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_panel(
    canvas: &mut Canvas<'_>,
    fonts: &Fonts,
    lines: &[Line],
    view: &SettingsView,
    language: Language,
    layout: &SettingsLayout,
    errors: &SettingsErrors,
    hovered: Option<usize>,
) {
    let theme = canvas.theme;
    let panel = view.panel.as_ref();
    let mut y = PANEL_ROW_Y;
    let mut focus_rects = Vec::new();
    // With no saved place, the model's two information lines use the same
    // row rhythm as a real destination. This keeps the note below the empty
    // state instead of painting it through that state.
    if panel.is_none_or(|panel| panel.entries.is_empty()) {
        let info: Vec<&Line> = lines
            .iter()
            .filter(|line| line.kind == LineKind::Info)
            .collect();
        if let Some(line) = info.first() {
            let text = canvas.fit_text(fonts, &line.text, label_style(theme), CONTENT_W);
            canvas.text(fonts, &text, PAD, y + 10.0, label_style(theme));
        }
        if let Some(line) = info.get(1) {
            let text = canvas.fit_text(fonts, &line.text, muted_style(theme), CONTENT_W);
            canvas.text(fonts, &text, PAD, y + 32.0, muted_style(theme));
        }
        if let Some(line) = info.get(2) {
            let style = TextStyle {
                mono: true,
                ..muted_style(theme)
            };
            let text = canvas.fit_text(fonts, &line.text, style, CONTENT_W);
            canvas.text(fonts, &text, PAD, y + 54.0, style);
        }
        y += PANEL_ROW_H + PANEL_EMPTY_EXTRA_H;
        canvas.fill_rect(Rect::new(PAD, y, CONTENT_W, 1.0), theme.border);
    }
    for (index, line) in lines.iter().enumerate() {
        match line.kind {
            LineKind::Title | LineKind::Info | LineKind::Hint => {}
            LineKind::Panel(PanelRow::Toggle(entry_index)) => {
                let Some(entry) = panel.and_then(|panel| panel.entries.get(entry_index)) else {
                    continue;
                };
                let row_h = panel_toggle_row_height(lines, index, Some(fonts));
                paint_hover(canvas, Rect::new(PAD, y, CONTENT_W, row_h), index, hovered);
                let inset = focus_content_inset(line);
                let label = format!("{}, #{}", entry.kind.label(), entry.id);
                let label = canvas.fit_text(fonts, &label, label_style(theme), 220.0 - inset);
                canvas.text(fonts, &label, PAD + inset, y + 10.0, label_style(theme));
                let status_error = errors.integration_error(&entry.id);
                if status_error.is_none() && entry.status == tr(language, Msg::TestFailed) {
                    let line_h = status_line_height(Some(fonts));
                    let heading_style = TextStyle::new(TEST_STATUS_SIZE, theme.heading).weight(600);
                    let heading = canvas.fit_text(
                        fonts,
                        tr(language, Msg::TestFailed),
                        heading_style,
                        220.0 - inset,
                    );
                    canvas.text(
                        fonts,
                        &heading,
                        PAD + inset,
                        y + FAILED_TEST_TOP,
                        heading_style,
                    );
                    let detail_style = TextStyle::new(TEST_STATUS_SIZE, theme.text);
                    let detail = canvas.fit_text(
                        fonts,
                        tr(language, Msg::TestFailedDetail),
                        detail_style,
                        CONTENT_W - inset,
                    );
                    canvas.text(
                        fonts,
                        &detail,
                        PAD + inset,
                        y + FAILED_TEST_TOP + line_h,
                        detail_style,
                    );
                } else {
                    let status = status_error.map_or_else(
                        || entry.status.clone(),
                        |error| error.text(language).to_string(),
                    );
                    let status = canvas.fit_text(fonts, &status, muted_style(theme), 220.0 - inset);
                    canvas.text(fonts, &status, PAD + inset, y + 32.0, muted_style(theme));
                }
                let track = Rect::new(351.0 - inset, y + 19.0, 38.0, 22.0);
                canvas.switch(track, entry.on, false);
                if line.show_focus {
                    focus_rects.push(Rect::new(PAD, y, CONTENT_W, row_h));
                }
                y += row_h;
                canvas.fill_rect(Rect::new(PAD, y, CONTENT_W, 1.0), theme.border);
            }
            LineKind::Panel(PanelRow::Test(_)) => {
                if let Some(target) = layout.target_for_line(index) {
                    canvas.button(
                        fonts,
                        target.rect,
                        tr(language, Msg::MenuSendTest),
                        ButtonKind::Secondary,
                        line.show_focus,
                    );
                }
            }
            LineKind::Panel(PanelRow::NextPage) => {
                if let Some(target) = layout.target_for_line(index) {
                    paint_hover(canvas, target.rect, index, hovered);
                    let inset = focus_content_inset(line);
                    canvas.text(
                        fonts,
                        clean(&line.text),
                        PAD + inset,
                        target.rect.y + 10.0,
                        label_style(theme),
                    );
                    canvas.chevron(
                        target.rect.right() - 10.0 - inset,
                        target.rect.y + target.rect.h / 2.0,
                        1.0,
                        theme.muted,
                    );
                    if line.show_focus {
                        focus_rects.push(target.rect);
                    }
                }
                y += NEXT_PAGE_H;
                canvas.fill_rect(Rect::new(PAD, y, CONTENT_W, 1.0), theme.border);
            }
            LineKind::Panel(PanelRow::Back) => {
                if line.show_focus {
                    focus_rects.push(title_back_rect());
                }
            }
            LineKind::Panel(PanelRow::Accept | PanelRow::Cancel) => {}
            LineKind::Choice(_) | LineKind::Row(_) => {}
        }
    }
    let note_y = y + 1.0 + 16.0;
    let note = canvas.wrap_text(fonts, PRIVACY_NOTE, muted_style(theme), CONTENT_W);
    for (index, text) in note.iter().enumerate() {
        canvas.text(
            fonts,
            text,
            PAD,
            note_y + index as f32 * NOTE_LINE_H,
            muted_style(theme),
        );
    }
    // Hover is painted with each row; focus goes on after every row so a
    // neighbouring row's band cannot cover any side of the ring.
    for rect in focus_rects {
        canvas.focus_ring(rect);
    }
}

fn paint_consent(
    canvas: &mut Canvas<'_>,
    fonts: &Fonts,
    lines: &[Line],
    language: Language,
    layout: &SettingsLayout,
) {
    let theme = canvas.theme;
    let mut y = TITLE_HEIGHT + 12.0;
    for (index, line) in lines.iter().enumerate() {
        match line.kind {
            LineKind::Title => {
                let style = TextStyle::new(20.0, theme.heading).weight(600);
                let wrapped = canvas.wrap_text(fonts, &line.text, style, CONTENT_W);
                for text in &wrapped {
                    canvas.text(fonts, text, PAD, y, style);
                    y += 26.0;
                }
                y += 12.0;
            }
            LineKind::Info => {
                let style = TextStyle::new(14.0, theme.text);
                let wrapped = canvas.wrap_text(fonts, &line.text, style, CONTENT_W);
                for text in &wrapped {
                    canvas.text(fonts, text, PAD, y, style);
                    y += NOTE_LINE_H;
                }
            }
            LineKind::Panel(PanelRow::Accept) => {
                if let Some(target) = layout.target_for_line(index) {
                    canvas.button(
                        fonts,
                        target.rect,
                        tr(language, Msg::ConsentAccept),
                        ButtonKind::Primary,
                        line.show_focus,
                    );
                }
            }
            LineKind::Panel(PanelRow::Cancel) => {
                if let Some(target) = layout.target_for_line(index) {
                    let kind = if target.kind == TargetKind::Primary {
                        ButtonKind::Primary
                    } else {
                        ButtonKind::Secondary
                    };
                    canvas.button(
                        fonts,
                        target.rect,
                        tr(language, Msg::ConsentCancel),
                        kind,
                        line.show_focus,
                    );
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn paint_settings(
    pixels: &mut [u32],
    width: u32,
    height: u32,
    scale: f32,
    theme: Theme,
    fonts: &Fonts,
    lines: &[Line],
    view: &SettingsView,
    language: Language,
    errors: &SettingsErrors,
) -> SettingsLayout {
    paint_settings_with_hover(
        pixels, width, height, scale, theme, fonts, lines, view, language, errors, None,
    )
}

/// The pointer's current line, when there is one. The drawing uses it only for
/// hover feedback; the hit layout is still the single source for actions.
#[allow(clippy::too_many_arguments)]
pub fn paint_settings_with_hover(
    pixels: &mut [u32],
    width: u32,
    height: u32,
    scale: f32,
    theme: Theme,
    fonts: &Fonts,
    lines: &[Line],
    view: &SettingsView,
    language: Language,
    errors: &SettingsErrors,
    hovered: Option<usize>,
) -> SettingsLayout {
    let (logical_width, logical_height) = (
        width as f32 / scale.max(0.1),
        height as f32 / scale.max(0.1),
    );
    let layout = layout_settings_with_fonts(lines, logical_width, logical_height, language, fonts);
    let mut canvas = Canvas::new(pixels, width, height, scale, theme);
    canvas.clear_window();
    let screen = screen_of(lines);
    let title = match screen {
        Screen::Main => "Settings",
        Screen::Panel | Screen::Consent => "Send alerts to",
    };
    let _ = paint_title_bar(&mut canvas, fonts, title, screen == Screen::Panel);
    match screen {
        Screen::Main => paint_main(
            &mut canvas,
            fonts,
            lines,
            view,
            language,
            &layout,
            errors,
            hovered,
        ),
        Screen::Panel => paint_panel(
            &mut canvas,
            fonts,
            lines,
            view,
            language,
            &layout,
            errors,
            hovered,
        ),
        Screen::Consent => paint_consent(&mut canvas, fonts, lines, language, &layout),
    }
    layout
}
#[cfg(test)]
mod tests {
    use super::{
        choice_popup_rect, choice_value_visible, focus_content_inset, layout_settings,
        layout_settings_with_fonts, logical_height_with_fonts, paint_settings,
        paint_settings_with_hover, rects_overlap, SettingsErrors, TargetKind, LOGICAL_HEIGHT,
        LOGICAL_WIDTH,
    };
    use crate::ui::{contrast_ratio, Fonts, TextStyle, DARK, LIGHT};
    use stardust_core::i18n::{tr, Language, Msg};
    use stardust_core::integrations::IntegrationKind;
    use stardust_core::pet::{PetScale, PetSkin};
    use stardust_core::settings::{
        Key, LineKind, PanelEntry, PanelRow, PanelView, Row, SettingsModel, SettingsView,
        SignInStage,
    };

    fn entry(id: &str, kind: IntegrationKind, on: bool, status: &str) -> PanelEntry {
        PanelEntry {
            id: id.to_string(),
            kind,
            on,
            host: Some("hooks.example".to_string()),
            status: status.to_string(),
            needs_consent: false,
            waiting_for_consent: false,
        }
    }

    fn view() -> SettingsView {
        SettingsView {
            signed_in: true,
            sign_in: SignInStage::Idle,
            session_expiry: None,
            interval_minutes: Some(60),
            start_at_login: true,
            start_at_login_available: true,
            character_visible: true,
            skin: PetSkin::Astronaut,
            scale: PetScale::X2,
            server_host: "helloorbit.app".to_string(),
            panel: Some(PanelView {
                entries: vec![entry(
                    "ops",
                    IntegrationKind::SlackIncoming,
                    true,
                    "Test sent",
                )],
            }),
        }
    }

    fn target(layout: &super::SettingsLayout, lines: &[super::Line], row: Row) -> super::Target {
        let index = lines
            .iter()
            .position(|line| line.kind == LineKind::Row(row))
            .unwrap();
        layout.target_for_line(index).unwrap()
    }

    #[test]
    fn the_main_pages_match_the_approved_frame_and_rows() {
        let fonts = Fonts::new();
        let view = view();
        let model = SettingsModel::new(false);
        let lines = model.lines(&view, Language::English);
        assert_eq!(logical_height_with_fonts(&lines, &fonts), 436.0);
        assert_eq!(super::physical_size(1.0), (413, 436));
        assert_eq!(super::physical_size(2.0), (826, 872));
        let layout =
            layout_settings_with_fonts(&lines, LOGICAL_WIDTH, 436.0, Language::English, &fonts);
        let account = target(&layout, &lines, Row::Account).rect;
        assert_eq!(
            (account.x, account.y, account.w, account.h),
            (24.0, 52.0, 365.0, 72.0)
        );
        let rows = [
            (Row::CheckEvery, 124.0),
            (Row::StartAtLogin, 172.0),
            (Row::ShowCharacter, 220.0),
            (Row::PetSkin, 268.0),
            (Row::PetSize, 316.0),
            (Row::Integrations, 364.0),
        ];
        for (row, y) in rows {
            let rect = target(&layout, &lines, row).rect;
            assert_eq!((rect.x, rect.y, rect.w, rect.h), (24.0, y, 365.0, 48.0));
        }
        assert!(!lines
            .iter()
            .any(|line| line.kind == LineKind::Row(Row::Done)));
        assert_eq!(layout.primary_count(), 0);
        assert_eq!(layout.close, Some(super::title_close_rect()));
        assert_eq!(layout.back, None);

        let mut signed_out = view.clone();
        signed_out.signed_in = false;
        signed_out.panel = Some(PanelView::default());
        let lines = model.lines(&signed_out, Language::English);
        assert_eq!(logical_height_with_fonts(&lines, &fonts), 404.0);
        let layout = layout_settings(&lines, LOGICAL_WIDTH, 404.0, Language::English);
        let account = target(&layout, &lines, Row::Account).rect;
        assert_eq!((account.y, account.h), (52.0, 136.0));
        assert_eq!(target(&layout, &lines, Row::StartAtLogin).rect.y, 188.0);
        assert_eq!(target(&layout, &lines, Row::PetSize).rect.y, 332.0);
        assert!(!lines
            .iter()
            .any(|line| line.kind == LineKind::Row(Row::CheckEvery)));
        assert!(!lines
            .iter()
            .any(|line| line.kind == LineKind::Row(Row::Integrations)));
        assert_eq!(layout.primary_count(), 1);
    }

    #[test]
    fn choice_rows_open_a_small_list_instead_of_stepper_buttons() {
        let view = view();
        let mut model = SettingsModel::new(false);
        model.handle_key(Key::Down, &view);
        assert_eq!(
            model.handle_key(Key::Activate, &view),
            stardust_core::settings::SettingsAction::Moved
        );
        let lines = model.lines(&view, Language::English);
        let layout = layout_settings(&lines, LOGICAL_WIDTH, 436.0, Language::English);
        let choices: Vec<_> = lines
            .iter()
            .enumerate()
            .filter(|(_, line)| matches!(line.kind, LineKind::Choice(_)))
            .collect();
        assert_eq!(choices.len(), 3);
        assert!(choices.iter().all(|(_, line)| line.text != "2x"));
        for (index, _) in choices {
            let target = layout.target_for_line(index).unwrap();
            assert_eq!(target.kind, TargetKind::Choice);
            assert_eq!(target.rect.h, 36.0);
        }
        let anchor = target(&layout, &lines, Row::CheckEvery).rect;
        let first = layout
            .targets
            .iter()
            .find(|target| target.kind == TargetKind::Choice && target.rect.h == 36.0)
            .unwrap()
            .rect;
        assert!(
            first.y >= anchor.bottom(),
            "anchor={anchor:?} first={first:?}"
        );
        assert!(!model.lines(&view, Language::English).is_empty());
    }

    #[test]
    fn an_open_menu_hides_values_under_it_instead_of_cutting_them() {
        let view = view();
        let mut model = SettingsModel::new(false);
        model.handle_key(Key::Down, &view);
        model.handle_key(Key::Activate, &view);
        let lines = model.lines(&view, Language::English);
        let layout = layout_settings(&lines, LOGICAL_WIDTH, 436.0, Language::English);
        let popup = choice_popup_rect(&lines, &layout.targets, 436.0, Row::CheckEvery).unwrap();
        let skin = target(&layout, &lines, Row::PetSkin).rect;
        let current = target(&layout, &lines, Row::CheckEvery).rect;
        assert!(rects_overlap(popup, skin), "popup={popup:?} skin={skin:?}");
        assert!(!choice_value_visible(Some(popup), skin));
        assert!(!rects_overlap(popup, current));
        assert!(choice_value_visible(Some(popup), current));
    }

    #[test]
    fn the_panel_has_back_send_test_and_toggle_targets() {
        let view = view();
        let mut model = SettingsModel::new(false);
        model.open_panel();
        let lines = model.lines(&view, Language::English);
        let fonts = Fonts::new();
        let height = logical_height_with_fonts(&lines, &fonts);
        assert_eq!(height, 193.0);
        let layout =
            layout_settings_with_fonts(&lines, LOGICAL_WIDTH, height, Language::English, &fonts);
        assert_eq!(layout.back, Some(super::title_back_rect()));
        assert_eq!(layout.primary_count(), 0);
        for kind in [PanelRow::Toggle(0), PanelRow::Test(0), PanelRow::Back] {
            let index = lines
                .iter()
                .position(|line| line.kind == LineKind::Panel(kind))
                .unwrap();
            let target = layout.target_for_line(index).unwrap();
            assert!(target.rect.w >= 32.0 && target.rect.h >= 32.0, "{kind:?}");
        }
        let test = lines
            .iter()
            .position(|line| line.kind == LineKind::Panel(PanelRow::Test(0)))
            .and_then(|index| layout.target_for_line(index))
            .unwrap();
        assert_eq!((test.rect.y, test.rect.h), (66.0, 32.0));
        assert!(super::PRIVACY_NOTE.ends_with('.'));
        assert!(super::PRIVACY_NOTE.contains("consent page"));
        assert_eq!(super::note_line_count(Some(&fonts)), 2.0);

        let mut pixels = vec![0; (413 * height as u32) as usize];
        paint_settings(
            &mut pixels,
            413,
            height as u32,
            1.0,
            LIGHT,
            &fonts,
            &lines,
            &view,
            Language::English,
            &SettingsErrors::default(),
        );
        assert_eq!(pixels[52 * 413 + 24], LIGHT.background);
        assert_eq!(pixels[112 * 413 + 24], LIGHT.border);
    }

    #[test]
    fn an_empty_panel_still_fits_its_note_and_a_failed_test_keeps_targets() {
        let fonts = Fonts::new();
        let mut view = view();
        view.panel = Some(PanelView::default());
        let mut model = SettingsModel::new(false);
        model.open_panel();
        let lines = model.lines(&view, Language::English);
        let height = logical_height_with_fonts(&lines, &fonts);
        assert_eq!(height, 213.0);
        let _plain_layout =
            layout_settings_with_fonts(&lines, LOGICAL_WIDTH, height, Language::English, &fonts);
        assert!(!lines
            .iter()
            .any(|line| matches!(line.kind, LineKind::Panel(PanelRow::Toggle(_)))));
        let empty_info = lines
            .iter()
            .filter(|line| line.kind == LineKind::Info)
            .collect::<Vec<_>>();
        assert_eq!(
            empty_info.len(),
            3,
            "the empty state has its heading, hint, and command"
        );
        assert_eq!(empty_info[0].text, "No destinations yet");
        assert_eq!(empty_info[1].text, "To add Slack, run:");
        assert_eq!(empty_info[2].text, "stardust integration add slack ops");
        let mut empty_pixels = vec![0; (413 * height as u32) as usize];
        paint_settings(
            &mut empty_pixels,
            413,
            height as u32,
            1.0,
            LIGHT,
            &fonts,
            &lines,
            &view,
            Language::English,
            &SettingsErrors::default(),
        );
        let no_info: Vec<_> = lines
            .iter()
            .filter(|line| line.kind != LineKind::Info)
            .cloned()
            .collect();
        let mut without_empty_copy = vec![0; (413 * height as u32) as usize];
        paint_settings(
            &mut without_empty_copy,
            413,
            height as u32,
            1.0,
            LIGHT,
            &fonts,
            &no_info,
            &view,
            Language::English,
            &SettingsErrors::default(),
        );
        assert_ne!(
            empty_pixels, without_empty_copy,
            "the empty state draws its two information lines"
        );

        let mut failed = view.clone();
        failed.panel = Some(PanelView {
            entries: vec![entry(
                "ops",
                IntegrationKind::SlackIncoming,
                true,
                "Test did not go through",
            )],
        });
        let mut errors = SettingsErrors::default();
        errors.set_integration("ops", super::InlineError::Save);
        let failed_lines = model.lines(&failed, Language::English);
        let mut plain_pixels = vec![0; (413 * height as u32) as usize];
        let plain = paint_settings(
            &mut plain_pixels,
            413,
            height as u32,
            1.0,
            LIGHT,
            &fonts,
            &failed_lines,
            &failed,
            Language::English,
            &SettingsErrors::default(),
        );
        let mut failed_pixels = vec![0; (413 * height as u32) as usize];
        let failed_layout = paint_settings(
            &mut failed_pixels,
            413,
            height as u32,
            1.0,
            LIGHT,
            &fonts,
            &failed_lines,
            &failed,
            Language::English,
            &errors,
        );
        assert_eq!(failed_layout.targets, plain.targets);
        assert_ne!(failed_pixels, plain_pixels);
    }

    #[test]
    fn a_failed_test_gets_the_height_its_two_status_lines_need() {
        let fonts = Fonts::new();
        let model = {
            let mut model = SettingsModel::new(false);
            model.open_panel();
            model
        };
        let with_status = |status: &str| {
            let mut view = view();
            view.panel = Some(PanelView {
                entries: vec![entry("ops", IntegrationKind::SlackIncoming, true, status)],
            });
            view
        };
        let failed = with_status("Test did not go through");
        let sent = with_status("Test sent");
        let failed_lines = model.lines(&failed, Language::English);
        let sent_lines = model.lines(&sent, Language::English);
        let failed_height = logical_height_with_fonts(&failed_lines, &fonts);
        let sent_height = logical_height_with_fonts(&sent_lines, &fonts);
        let line_h = super::status_line_height(Some(&fonts));
        let failed_row_h = super::failed_test_row_height(Some(&fonts));
        assert_eq!(failed_row_h, 32.0 + line_h * 2.0 + 12.0);
        assert!((failed_height - (sent_height + failed_row_h - super::PANEL_ROW_H)).abs() < 0.001);
        let paint = |view: &SettingsView, lines: &[super::Line]| {
            let mut pixels = vec![0; (413 * failed_height as u32) as usize];
            let layout = paint_settings(
                &mut pixels,
                413,
                failed_height as u32,
                1.0,
                LIGHT,
                &fonts,
                lines,
                view,
                Language::English,
                &SettingsErrors::default(),
            );
            (pixels, layout)
        };
        let (failed_pixels, failed_layout) = paint(&failed, &failed_lines);
        let (sent_pixels, sent_layout) = paint(&sent, &sent_lines);
        assert_ne!(
            failed_pixels, sent_pixels,
            "the failed-test status is drawn in its own taller row"
        );
        let toggle = |layout: &super::SettingsLayout, lines: &[super::Line]| {
            let index = lines
                .iter()
                .position(|line| line.kind == LineKind::Panel(PanelRow::Toggle(0)))
                .unwrap();
            layout.target_for_line(index).unwrap()
        };
        assert_eq!(toggle(&failed_layout, &failed_lines).rect.h, failed_row_h);
        assert_eq!(toggle(&sent_layout, &sent_lines).rect.h, super::PANEL_ROW_H);
        let mut pixel = [0u32; 1];
        let canvas = super::Canvas::new(&mut pixel, 1, 1, 1.0, LIGHT);
        let heading = TextStyle::new(super::TEST_STATUS_SIZE, LIGHT.heading).weight(600);
        let detail = TextStyle::new(super::TEST_STATUS_SIZE, LIGHT.text);
        assert!(
            canvas.text_width(&fonts, tr(Language::English, Msg::TestFailed), heading) <= 220.0
        );
        assert!(
            canvas.text_width(&fonts, tr(Language::English, Msg::TestFailedDetail), detail)
                <= super::CONTENT_W,
            "the full next step fits without an ellipsis"
        );
        assert!(
            (failed_row_h - super::FAILED_TEST_TOP - line_h * 2.0 - 12.0).abs() < 0.001,
            "the last line keeps 12 px before the divider"
        );
    }

    #[test]
    fn focus_is_drawn_only_after_keyboard_input() {
        let view = view();
        let mut model = SettingsModel::new(false);
        assert!(model
            .lines(&view, Language::English)
            .iter()
            .all(|line| !line.show_focus));
        model.handle_key(Key::Tab, &view);
        let keyboard = model.lines(&view, Language::English);
        assert_eq!(keyboard.iter().filter(|line| line.show_focus).count(), 1);
        let index = keyboard
            .iter()
            .position(|line| line.kind == LineKind::Row(Row::StartAtLogin))
            .unwrap();
        model.click(index, &view);
        assert!(model
            .lines(&view, Language::English)
            .iter()
            .all(|line| !line.show_focus));
    }

    #[test]
    fn hovering_a_row_tints_it_and_focus_keeps_an_eight_pixel_inset() {
        let fonts = Fonts::new();
        let view = view();
        let model = SettingsModel::new(false);
        let lines = model.lines(&view, Language::English);
        let height = 436;
        let mut plain_pixels = vec![0; 413 * height as usize];
        let plain = paint_settings(
            &mut plain_pixels,
            413,
            height,
            1.0,
            LIGHT,
            &fonts,
            &lines,
            &view,
            Language::English,
            &SettingsErrors::default(),
        );
        let index = lines
            .iter()
            .position(|line| line.kind == LineKind::Row(Row::CheckEvery))
            .unwrap();
        let mut hover_pixels = vec![0; 413 * height as usize];
        let hover = paint_settings_with_hover(
            &mut hover_pixels,
            413,
            height,
            1.0,
            LIGHT,
            &fonts,
            &lines,
            &view,
            Language::English,
            &SettingsErrors::default(),
            Some(index),
        );
        assert_eq!(hover.targets, plain.targets);
        let target = plain.target_for_line(index).unwrap().rect;
        let pixel = (target.y as usize + 10) * 413 + target.x as usize + 5;
        assert_eq!(plain_pixels[pixel], LIGHT.background);
        assert_ne!(hover_pixels[pixel], plain_pixels[pixel]);
        assert_ne!(hover_pixels[pixel], 0);

        let mut keyboard = SettingsModel::new(false);
        keyboard.handle_key(Key::Tab, &view);
        let lines = keyboard.lines(&view, Language::English);
        let focused = lines.iter().find(|line| line.show_focus).unwrap();
        assert_eq!(focus_content_inset(focused), 8.0);
        assert!(lines
            .iter()
            .filter(|line| !line.show_focus)
            .all(|line| focus_content_inset(line) == 0.0));
    }

    #[test]
    fn the_hover_band_is_eight_pixels_outside_and_two_inside_the_row_lines() {
        let row = super::Rect::new(24.0, 124.0, 365.0, 48.0);
        let band = super::hover_rect(row);
        assert_eq!((band.x, band.y, band.w, band.h), (16.0, 126.0, 381.0, 44.0));
        assert_eq!(super::HOVER_RADIUS, crate::ui::FOCUS_RING_RADIUS);
    }

    #[test]
    fn hover_fill_is_quiet_and_keeps_text_contrast_in_both_themes() {
        assert_eq!(super::hover_fill(LIGHT), 0x00F0_E8D7);
        assert_eq!(super::hover_fill(DARK), 0x0021_2325);
        for (name, theme) in [("light", LIGHT), ("dark", DARK)] {
            let fill = super::hover_fill(theme);
            for (role, color) in [
                ("heading", theme.heading),
                ("body", theme.text),
                ("quiet", theme.muted),
            ] {
                let ratio = contrast_ratio(color, fill);
                assert!(
                    ratio >= 4.5,
                    "{name} {role} contrast on hover is {ratio:.2}:1"
                );
            }
        }
    }

    #[test]
    fn hover_on_the_next_row_does_not_cover_any_side_of_the_focus_ring() {
        let fonts = Fonts::new();
        let view = view();
        let model = SettingsModel::new(false);
        let mut lines = model.lines(&view, Language::English);
        let check = lines
            .iter()
            .position(|line| line.kind == LineKind::Row(Row::CheckEvery))
            .unwrap();
        let next = lines
            .iter()
            .position(|line| line.kind == LineKind::Row(Row::StartAtLogin))
            .unwrap();
        for (index, line) in lines.iter_mut().enumerate() {
            line.focused = index == check;
            line.show_focus = index == check;
        }
        let mut pixels = vec![0; 413 * 436];
        let layout = paint_settings_with_hover(
            &mut pixels,
            413,
            436,
            1.0,
            LIGHT,
            &fonts,
            &lines,
            &view,
            Language::English,
            &SettingsErrors::default(),
            Some(next),
        );
        let rect = layout.target_for_line(check).unwrap().rect;
        let mid_y = rect.y + rect.h / 2.0;
        for (x, y) in [
            (rect.x + rect.w / 2.0, rect.y - 2.0),
            (rect.x + rect.w / 2.0, rect.bottom() + 2.0),
            (rect.x - 2.0, mid_y),
            (rect.right() + 2.0, mid_y),
        ] {
            let pixel = pixels[y as usize * 413 + x as usize];
            assert_eq!(pixel, LIGHT.focus, "focus ring covered at {x},{y}");
        }
    }

    #[test]
    fn all_text_roles_meet_aa_contrast_in_both_themes() {
        for (name, theme) in [("light", LIGHT), ("dark", DARK)] {
            for (role, color) in [
                ("heading", theme.heading),
                ("body", theme.text),
                ("quiet", theme.muted),
                ("button", theme.primary_text),
            ] {
                let background = if role == "button" {
                    theme.primary
                } else {
                    theme.background
                };
                let ratio = contrast_ratio(color, background);
                assert!(ratio >= 4.5, "{name} {role} contrast is {ratio:.2}:1");
            }
        }
    }

    #[test]
    fn every_control_stays_inside_the_window_at_two_hundred_percent() {
        let fonts = Fonts::new();
        let view = view();
        let model = SettingsModel::new(false);
        let lines = model.lines(&view, Language::English);
        let (width, height) = super::physical_size_for(2.0, 436.0);
        let mut pixels = vec![0; (width * height) as usize];
        let layout = paint_settings(
            &mut pixels,
            width,
            height,
            2.0,
            DARK,
            &fonts,
            &lines,
            &view,
            Language::English,
            &SettingsErrors::default(),
        );
        assert!(pixels.contains(&DARK.background));
        assert!(pixels.contains(&DARK.text));
        assert!(layout
            .targets
            .iter()
            .all(|target| target.rect.right() <= LOGICAL_WIDTH && target.rect.bottom() <= 436.0));
        assert!(layout
            .targets
            .iter()
            .all(|target| target.rect.w >= 32.0 && target.rect.h >= 32.0));
        assert_eq!(LOGICAL_HEIGHT, 436.0);
    }

    #[test]
    fn privacy_note_is_one_short_true_sentence() {
        let note = super::PRIVACY_NOTE;
        assert_eq!(
            note,
            "Each alert sends only what its consent page lists. Nothing else."
        );
        assert_eq!(note.matches('.').count(), 2);
    }
}
#[cfg(test)]
mod original_coverage_tests {
    use super::*;
    use crate::ui::{Canvas, Fonts, TextStyle, DARK, LIGHT};
    use stardust_core::integrations::IntegrationKind;
    use stardust_core::pet::PetScale;
    use stardust_core::settings::{
        Key, LineKind, PanelEntry, PanelRow, PanelView, SettingsAction, SettingsModel,
        SettingsView, SignInStage,
    };

    fn entry(id: &str, kind: IntegrationKind, on: bool, status: &str) -> PanelEntry {
        PanelEntry {
            id: id.to_string(),
            kind,
            on,
            host: Some("hooks.example".to_string()),
            status: status.to_string(),
            needs_consent: false,
            waiting_for_consent: false,
        }
    }

    fn view() -> SettingsView {
        SettingsView {
            signed_in: true,
            sign_in: SignInStage::Idle,
            session_expiry: None,
            interval_minutes: Some(60),
            start_at_login: true,
            start_at_login_available: true,
            character_visible: true,
            skin: PetSkin::Astronaut,
            scale: PetScale::X2,
            server_host: "helloorbit.app".to_string(),
            panel: Some(PanelView {
                entries: vec![
                    entry("ops", IntegrationKind::SlackIncoming, true, "Delivered"),
                    entry(
                        "pager",
                        IntegrationKind::PagerDuty,
                        false,
                        "No test sent yet.",
                    ),
                ],
            }),
        }
    }

    fn target(layout: &SettingsLayout, lines: &[Line], row: Row) -> Target {
        let index = lines
            .iter()
            .position(|line| line.kind == LineKind::Row(row))
            .unwrap();
        layout.target_for_line(index).unwrap()
    }

    #[test]
    fn every_main_control_has_one_hit_target_and_only_the_drawn_actions_are_primary() {
        let view = view();
        let model = SettingsModel::new(false);
        let lines = model.lines(&view, Language::English);
        let layout = layout_settings(&lines, LOGICAL_WIDTH, LOGICAL_HEIGHT, Language::English);
        for row in [
            Row::Account,
            Row::CheckEvery,
            Row::StartAtLogin,
            Row::ShowCharacter,
            Row::PetSkin,
            Row::PetSize,
            Row::Integrations,
        ] {
            let index = lines
                .iter()
                .position(|line| line.kind == LineKind::Row(row))
                .unwrap();
            let target = layout.target_for_line(index).unwrap();
            assert!(target.rect.w >= 32.0 && target.rect.h >= 32.0, "{row:?}");
            assert_eq!(
                layout.hit(target.rect.x + 2.0, target.rect.y + 2.0),
                Some(index),
                "{row:?}"
            );
        }
        assert!(!lines
            .iter()
            .any(|line| line.kind == LineKind::Row(Row::Done)));
        assert_eq!(layout.primary_count(), 0);

        let mut signed_out = view;
        signed_out.signed_in = false;
        signed_out.panel = Some(PanelView::default());
        let lines = model.lines(&signed_out, Language::English);
        let layout = layout_settings(&lines, LOGICAL_WIDTH, 404.0, Language::English);
        assert_eq!(layout.primary_count(), 1, "one black Sign in button");
    }

    #[test]
    fn account_toggles_choices_and_rows_keep_the_drawn_edges() {
        let view = view();
        let model = SettingsModel::new(false);
        let lines = model.lines(&view, Language::English);
        let layout = layout_settings(&lines, LOGICAL_WIDTH, LOGICAL_HEIGHT, Language::English);
        let account = target(&layout, &lines, Row::Account).rect;
        let check = target(&layout, &lines, Row::CheckEvery).rect;
        assert_eq!(check.y, account.bottom());
        for row in [Row::StartAtLogin, Row::ShowCharacter] {
            let rect = target(&layout, &lines, row).rect;
            assert_eq!(rect.right(), 389.0);
            assert_eq!(rect.h, 48.0);
        }
        assert_eq!(
            super::choice_anchor(&lines, &layout.targets, Row::PetSize)
                .unwrap()
                .right(),
            389.0
        );
    }

    #[test]
    fn the_panel_has_switch_test_next_and_back_targets_even_for_an_off_entry() {
        let view = view();
        let mut model = SettingsModel::new(false);
        model.open_panel();
        let lines = model.lines(&view, Language::English);
        let layout = layout_settings(&lines, LOGICAL_WIDTH, 253.0, Language::English);
        assert!(lines
            .iter()
            .any(|line| matches!(line.kind, LineKind::Panel(PanelRow::Test(_)))));
        for kind in [
            PanelRow::Toggle(0),
            PanelRow::Test(0),
            PanelRow::Toggle(1),
            PanelRow::Test(1),
            PanelRow::Back,
        ] {
            let index = lines
                .iter()
                .position(|line| line.kind == LineKind::Panel(kind))
                .unwrap();
            let target = layout.target_for_line(index).unwrap();
            assert!(target.rect.w >= 32.0 && target.rect.h >= 32.0, "{kind:?}");
        }
        assert_eq!(layout.primary_count(), 0);

        let mut paged = view.clone();
        paged.panel = Some(PanelView {
            entries: (0..5)
                .map(|index| {
                    entry(
                        &format!("place-{index}"),
                        IntegrationKind::SlackIncoming,
                        true,
                        "Delivered",
                    )
                })
                .collect(),
        });
        let mut model = SettingsModel::new(false);
        model.open_panel();
        let lines = model.lines(&paged, Language::English);
        let next = lines
            .iter()
            .position(|line| line.kind == LineKind::Panel(PanelRow::NextPage))
            .expect("a second page gets one Next page row");
        let height = logical_height_with_fonts(&lines, &Fonts::new());
        let layout = layout_settings_with_fonts(
            &lines,
            LOGICAL_WIDTH,
            height,
            Language::English,
            &Fonts::new(),
        );
        let target = layout.target_for_line(next).unwrap();
        assert!(target.rect.w >= 32.0 && target.rect.h >= 32.0);
        assert!(target.rect.bottom() <= height);
        let back = lines
            .iter()
            .position(|line| line.kind == LineKind::Panel(PanelRow::Back))
            .and_then(|index| layout.target_for_line(index))
            .unwrap();
        assert_eq!(back.kind, super::TargetKind::Secondary);
        assert_eq!(layout.back, Some(super::title_back_rect()));
    }

    #[test]
    fn send_test_works_while_its_integration_is_off() {
        let view = view();
        let mut model = SettingsModel::new(false);
        model.open_panel();
        let lines = model.lines(&view, Language::English);
        let test = lines
            .iter()
            .position(|line| line.kind == LineKind::Panel(PanelRow::Test(1)))
            .unwrap();
        let mut focused = lines.iter().position(|line| line.focused).unwrap();
        for _ in 0..20 {
            if focused == test {
                break;
            }
            assert_eq!(model.handle_key(Key::Down, &view), SettingsAction::Moved);
            let lines = model.lines(&view, Language::English);
            focused = lines.iter().position(|line| line.focused).unwrap();
        }
        assert_eq!(focused, test);
        let lines = model.lines(&view, Language::English);
        assert_eq!(lines[test].kind, LineKind::Panel(PanelRow::Test(1)));
        assert!(!view.panel.as_ref().unwrap().entries[1].on);
        assert_eq!(
            model.handle_key(Key::Activate, &view),
            SettingsAction::SendTest {
                id: "pager".to_string()
            }
        );
    }

    #[test]
    fn panel_status_and_host_lines_fit_before_the_next_integration() {
        let fonts = Fonts::new();
        let mut pixel = [0u32; 1];
        let canvas = Canvas::new(&mut pixel, 1, 1, 1.0, LIGHT);
        let status = canvas.line_height(&fonts, TextStyle::new(13.0, LIGHT.muted));
        let host = canvas.line_height(&fonts, TextStyle::new(13.0, LIGHT.muted));
        assert!(10.0 + status <= 32.0);
        assert!(32.0 + host <= PANEL_ROW_H - 8.0);
        assert_eq!(PANEL_ROW_H, 60.0);
    }

    #[test]
    fn each_settings_page_has_its_own_fitted_height_without_clipping_or_state_jumps() {
        let fonts = Fonts::new();
        let view = view();
        let mut model = SettingsModel::new(false);
        let main = model.lines(&view, Language::English);
        let main_height = logical_height_with_fonts(&main, &fonts);
        assert_eq!(main_height, LOGICAL_HEIGHT);
        let main_layout = layout_settings_with_fonts(
            &main,
            LOGICAL_WIDTH,
            main_height,
            Language::English,
            &fonts,
        );
        assert!(main_layout
            .targets
            .iter()
            .all(|target| target.rect.bottom() <= main_height - 24.0));

        model.open_panel();
        let panel = model.lines(&view, Language::English);
        let panel_height = logical_height_with_fonts(&panel, &fonts);
        assert!(panel_height >= MIN_LOGICAL_HEIGHT);
        assert!(panel_height < main_height);
        let panel_layout = layout_settings_with_fonts(
            &panel,
            LOGICAL_WIDTH,
            panel_height,
            Language::English,
            &fonts,
        );
        assert!(panel_layout
            .targets
            .iter()
            .filter(|target| target.kind != TargetKind::Secondary)
            .all(|target| target.rect.bottom() <= panel_height - 24.0));

        let mut consent_view = view.clone();
        let entry = &mut consent_view.panel.as_mut().unwrap().entries[0];
        entry.on = false;
        entry.needs_consent = true;
        let mut consent_model = SettingsModel::new(false);
        consent_model.open_panel();
        assert_eq!(
            consent_model.handle_key(Key::Activate, &consent_view),
            SettingsAction::Moved
        );
        let consent = consent_model.lines(&consent_view, Language::English);
        assert!(consent
            .iter()
            .any(|line| line.kind == LineKind::Panel(PanelRow::Accept)));
        let consent_height = logical_height_with_fonts(&consent, &fonts);
        assert!(consent_height >= MIN_LOGICAL_HEIGHT);
        let consent_layout = layout_settings_with_fonts(
            &consent,
            LOGICAL_WIDTH,
            consent_height,
            Language::English,
            &fonts,
        );
        assert!(consent_layout
            .targets
            .iter()
            .all(|target| target.rect.bottom() <= consent_height - 12.0));
        consent_model.handle_key(Key::Down, &consent_view);
        assert_eq!(
            logical_height_with_fonts(
                &consent_model.lines(&consent_view, Language::English),
                &fonts
            ),
            consent_height,
            "moving consent focus cannot resize the page"
        );
    }

    #[test]
    fn a_failed_control_shows_its_message_without_moving_hit_targets() {
        let fonts = Fonts::new();
        let view = view();
        let model = SettingsModel::new(false);
        let lines = model.lines(&view, Language::English);
        let (width, height) = super::physical_size(1.0);
        let mut plain = vec![0; (width * height) as usize];
        let plain_layout = paint_settings(
            &mut plain,
            width,
            height,
            1.0,
            LIGHT,
            &fonts,
            &lines,
            &view,
            Language::English,
            &SettingsErrors::default(),
        );

        for (row, error) in [
            (Row::CheckEvery, InlineError::Save),
            (Row::StartAtLogin, InlineError::StartAtLogin),
            (Row::ShowCharacter, InlineError::Save),
            (Row::PetSkin, InlineError::Save),
            (Row::PetSize, InlineError::Save),
        ] {
            let mut errors = SettingsErrors::default();
            errors.set_row(row, error);
            let mut pixels = vec![0; (width * height) as usize];
            let layout = paint_settings(
                &mut pixels,
                width,
                height,
                1.0,
                LIGHT,
                &fonts,
                &lines,
                &view,
                Language::English,
                &errors,
            );
            assert_eq!(layout.targets, plain_layout.targets, "{row:?}");
            assert_ne!(pixels, plain, "{row:?} should paint its failure");
        }
    }

    #[test]
    fn a_failed_integration_shows_its_message_without_moving_hit_targets() {
        let fonts = Fonts::new();
        let view = view();
        let mut model = SettingsModel::new(false);
        model.open_panel();
        let lines = model.lines(&view, Language::English);
        let height = logical_height_with_fonts(&lines, &fonts) as u32;
        let mut plain = vec![0; (413 * height) as usize];
        let plain_layout = paint_settings(
            &mut plain,
            413,
            height,
            1.0,
            LIGHT,
            &fonts,
            &lines,
            &view,
            Language::English,
            &SettingsErrors::default(),
        );
        let mut errors = SettingsErrors::default();
        errors.set_integration("ops", InlineError::Save);
        let mut pixels = vec![0; (413 * height) as usize];
        let layout = paint_settings(
            &mut pixels,
            413,
            height,
            1.0,
            LIGHT,
            &fonts,
            &lines,
            &view,
            Language::English,
            &errors,
        );
        assert_eq!(layout.targets, plain_layout.targets);
        assert_ne!(pixels, plain);
    }

    #[test]
    fn quiet_text_and_the_dark_canvas_meet_the_same_contrast_rules() {
        for (theme_name, theme) in [("light", LIGHT), ("dark", DARK)] {
            let ratio = crate::ui::contrast_ratio(muted_style(theme).color, theme.background);
            assert!(ratio >= 4.5, "{theme_name} quiet contrast is {ratio:.2}:1");
        }
        let fonts = Fonts::new();
        let view = view();
        let model = SettingsModel::new(false);
        let lines = model.lines(&view, Language::English);
        let (width, height) = super::physical_size(1.0);
        let mut pixels = vec![0; (width * height) as usize];
        paint_settings(
            &mut pixels,
            width,
            height,
            1.0,
            DARK,
            &fonts,
            &lines,
            &view,
            Language::English,
            &SettingsErrors::default(),
        );
        assert!(pixels.contains(&DARK.background));
        assert!(pixels.contains(&DARK.text));
    }
}
