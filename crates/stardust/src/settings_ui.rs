//! Semantic layout for the settings window.
//!
//! [`SettingsModel`](stardust_core::settings::SettingsModel) owns the rows and
//! the result of every key or click. This module gives those rows real
//! controls and one logical-pixel hit rectangle per action. The same layout is
//! used to paint and to hit-test, so a control cannot draw in one place and
//! answer the mouse in another.

use crate::ui::{ButtonKind, Canvas, Fonts, Rect, TextStyle, Theme, MIN_TARGET};
use stardust_core::i18n::{interval_label, tr, Language, Msg};
use stardust_core::pet::PetSkin;
use stardust_core::settings::{Line, LineKind, PanelRow, Row, SettingsView};

pub const LOGICAL_WIDTH: f32 = 540.0;
pub const LOGICAL_HEIGHT: f32 = 540.0;
/// A compact page still leaves room for its title, controls, and hint.
pub const MIN_LOGICAL_HEIGHT: f32 = 260.0;
const PAD: f32 = 24.0;
const TITLE_Y: f32 = 24.0;
const MAIN_ROWS_Y: f32 = 118.0;
const MAIN_ROW_H: f32 = 46.0;
const ACCOUNT_GAP: f32 = 12.0;
const ROW_CONTENT_PAD: f32 = 12.0;
const PANEL_Y: f32 = 108.0;
const PANEL_STATUS_Y: f32 = 42.0;
const PANEL_HOST_Y: f32 = 58.0;
const PANEL_STATUS_SIZE: f32 = 13.0;
const PANEL_HOST_SIZE: f32 = 12.0;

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
        .any(|line| matches!(line.kind, LineKind::Row(_)))
    {
        Screen::Main
    } else if lines
        .iter()
        .any(|line| matches!(line.kind, LineKind::Panel(PanelRow::Cancel)))
    {
        Screen::Consent
    } else {
        Screen::Panel
    }
}

/// The bottom of the last ordinary main row. Done follows it with a 20 px gap.
fn main_content_bottom(lines: &[Line]) -> f32 {
    let mut y = MAIN_ROWS_Y;
    for line in lines {
        let LineKind::Row(row) = line.kind else {
            continue;
        };
        if row == Row::Done {
            continue;
        }
        y += MAIN_ROW_H;
        if row == Row::Account {
            y += ACCOUNT_GAP;
        }
    }
    y
}

/// The bottom of the last integrations control, before Back.
fn panel_content_bottom(lines: &[Line]) -> f32 {
    let mut y = PANEL_Y;
    for line in lines {
        match line.kind {
            LineKind::Panel(PanelRow::Toggle(_)) => y += 76.0,
            LineKind::Panel(PanelRow::NextPage) => y += 48.0,
            _ => {}
        }
    }
    y
}

/// Where the consent buttons start. With real fonts, measure the same wrapped
/// lines that paint_consent draws; without them, estimate one line per model
/// row, which is enough for the model's already wrapped text.
fn consent_buttons_y(lines: &[Line], fonts: Option<&Fonts>) -> f32 {
    let mut y = 72.0;
    if let Some(fonts) = fonts {
        let mut pixel = [0u32; 1];
        let canvas = Canvas::new(&mut pixel, 1, 1, 1.0, crate::ui::LIGHT);
        for line in lines.iter().filter(|line| line.kind == LineKind::Info) {
            let style = if y < 100.0 {
                label_style(canvas.theme)
            } else {
                muted_style(canvas.theme)
            };
            let wrapped = canvas.wrap_text(fonts, &line.text, style, LOGICAL_WIDTH - PAD * 2.0);
            y += wrapped.len() as f32 * 22.0;
        }
    } else {
        y += lines
            .iter()
            .filter(|line| line.kind == LineKind::Info)
            .count() as f32
            * 22.0;
    }
    y + 26.0
}

fn measured_logical_height(lines: &[Line], fonts: Option<&Fonts>) -> f32 {
    let content = match screen_of(lines) {
        Screen::Main => main_content_bottom(lines) + 88.0,
        Screen::Panel => panel_content_bottom(lines) + 88.0,
        // Leave room for the hint below both buttons, not behind them.
        Screen::Consent => consent_buttons_y(lines, fonts) + 96.0,
    };
    content.max(MIN_LOGICAL_HEIGHT)
}

/// Natural height of the page described by the model's lines. Main, panel and
/// consent each keep their own height, while a state change that does not
/// change the page keeps the same height.
pub fn logical_height(lines: &[Line]) -> f32 {
    measured_logical_height(lines, None)
}

/// The same height using the real font metrics, so a wrapped consent line
/// cannot push the buttons out of the window.
pub fn logical_height_with_fonts(lines: &[Line], fonts: &Fonts) -> f32 {
    match screen_of(lines) {
        Screen::Consent => measured_logical_height(lines, Some(fonts)),
        Screen::Main | Screen::Panel => logical_height(lines),
    }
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

/// Layout with real text metrics, used by the painter.
pub fn layout_settings_with_fonts(
    lines: &[Line],
    width: f32,
    height: f32,
    language: Language,
    fonts: &Fonts,
) -> SettingsLayout {
    layout_settings_inner(lines, width, height, language, Some(fonts))
}

fn layout_settings_inner(
    lines: &[Line],
    width: f32,
    _height: f32,
    language: Language,
    fonts: Option<&Fonts>,
) -> SettingsLayout {
    let mut targets = Vec::new();
    match screen_of(lines) {
        Screen::Main => {
            let done_y = main_content_bottom(lines) + 20.0;
            let mut y = MAIN_ROWS_Y;
            for (index, line) in lines.iter().enumerate() {
                let LineKind::Row(row) = line.kind else {
                    continue;
                };
                if row == Row::Done {
                    targets.push(Target {
                        line: index,
                        rect: Rect::new(width - PAD - 132.0, done_y, 132.0, 44.0),
                        kind: TargetKind::Primary,
                    });
                    continue;
                }
                let kind = match row {
                    Row::CheckEvery | Row::PetSkin | Row::PetSize => TargetKind::Choice,
                    Row::StartAtLogin | Row::ShowCharacter => TargetKind::Switch,
                    _ => TargetKind::Row,
                };
                targets.push(Target {
                    line: index,
                    rect: Rect::new(PAD, y, width - PAD * 2.0, MAIN_ROW_H - 2.0),
                    kind,
                });
                y += MAIN_ROW_H;
                if row == Row::Account {
                    y += ACCOUNT_GAP;
                }
            }
        }
        Screen::Panel => {
            let back_y = panel_content_bottom(lines) + 20.0;
            let mut y = PANEL_Y;
            let mut index = 0;
            while index < lines.len() {
                let line = &lines[index];
                let LineKind::Panel(row) = line.kind else {
                    index += 1;
                    continue;
                };
                match row {
                    PanelRow::Toggle(_) => {
                        targets.push(Target {
                            line: index,
                            rect: Rect::new(PAD, y, width - PAD * 2.0, 42.0),
                            kind: TargetKind::Switch,
                        });
                        if let Some(test) = lines
                            .get(index + 2)
                            .filter(|line| matches!(line.kind, LineKind::Panel(PanelRow::Test(_))))
                        {
                            let _ = test;
                            targets.push(Target {
                                line: index + 2,
                                rect: Rect::new(width - PAD - 112.0, y + 44.0, 112.0, 32.0),
                                kind: TargetKind::Secondary,
                            });
                        }
                        y += 76.0;
                    }
                    PanelRow::Test(_) => {}
                    PanelRow::NextPage => {
                        targets.push(Target {
                            line: index,
                            rect: Rect::new(PAD, y, 160.0, 38.0),
                            kind: TargetKind::Secondary,
                        });
                        y += 48.0;
                    }
                    PanelRow::Back => targets.push(Target {
                        line: index,
                        rect: Rect::new(width - PAD - 112.0, back_y, 112.0, 44.0),
                        kind: TargetKind::Secondary,
                    }),
                    PanelRow::Accept | PanelRow::Cancel => {}
                }
                index += 1;
            }
        }
        Screen::Consent => {
            let buttons_y = consent_buttons_y(lines, fonts);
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
                            Rect::new(PAD + 222.0, buttons_y, 120.0, 44.0)
                        } else {
                            Rect::new(PAD, buttons_y, 132.0, 44.0)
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
    let _ = language;
    debug_assert!(targets
        .iter()
        .all(|target| target.rect.w >= MIN_TARGET && target.rect.h >= MIN_TARGET));
    SettingsLayout { targets }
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
    TextStyle::new(16.0, theme.text)
}

fn muted_style(theme: Theme) -> TextStyle {
    TextStyle::new(14.0, theme.muted)
}

fn centered_label_y(canvas: &Canvas<'_>, fonts: &Fonts, rect: Rect, style: TextStyle) -> f32 {
    rect.y + (rect.h - canvas.line_height(fonts, style)) / 2.0
}

fn choice_rect(row: Rect) -> Rect {
    Rect::new(row.right() - 220.0, row.y + 2.0, 220.0, 38.0)
}

fn switch_rect(row: Rect) -> Rect {
    Rect::new(row.right() - 48.0, row.y + 5.0, 48.0, 32.0)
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

fn row_label(row: Row, language: Language) -> &'static str {
    match row {
        Row::CheckEvery => tr(language, Msg::RowCheckEvery),
        Row::StartAtLogin => tr(language, Msg::RowStartAtLogin),
        Row::ShowCharacter => tr(language, Msg::RowShowCharacter),
        Row::PetSkin => tr(language, Msg::RowPetSkin),
        Row::PetSize => tr(language, Msg::RowPetSize),
        Row::Integrations => tr(language, Msg::RowIntegrations).trim_end_matches('.'),
        Row::Done => tr(language, Msg::RowDone),
        Row::Account => "",
    }
}

fn choice_value(row: Row, view: &SettingsView, language: Language) -> String {
    match row {
        Row::CheckEvery => view
            .interval_minutes
            .map(|minutes| interval_label(language, minutes))
            .unwrap_or_else(|| tr(language, Msg::NoInterval).to_string()),
        Row::PetSkin => match view.skin {
            PetSkin::Astronaut => tr(language, Msg::SkinAstronaut),
            PetSkin::Star => tr(language, Msg::SkinStar),
        }
        .to_string(),
        Row::PetSize => format!("{}x", view.scale.factor()),
        _ => String::new(),
    }
}

fn paint_main(
    canvas: &mut Canvas<'_>,
    fonts: &Fonts,
    lines: &[Line],
    view: &SettingsView,
    language: Language,
    layout: &SettingsLayout,
    errors: &SettingsErrors,
) {
    let theme = canvas.theme;
    let (_, height) = canvas.logical_size();
    for (index, line) in lines.iter().enumerate() {
        match line.kind {
            LineKind::Title => {
                canvas.text(
                    fonts,
                    &line.text,
                    PAD,
                    TITLE_Y,
                    TextStyle::new(26.0, theme.text),
                );
            }
            LineKind::Info if index == 1 => {
                let style = TextStyle::new(16.0, theme.text);
                let text = canvas.fit_text(fonts, &line.text, style, LOGICAL_WIDTH - PAD * 2.0);
                canvas.text(fonts, &text, PAD, 66.0, style);
            }
            LineKind::Info if index == 2 => {
                let style = muted_style(theme);
                let text = canvas.fit_text(fonts, &line.text, style, LOGICAL_WIDTH - PAD * 2.0);
                canvas.text(fonts, &text, PAD, 91.0, style);
            }
            LineKind::Row(row) => {
                let Some(target) = layout.target_for_line(index) else {
                    continue;
                };
                let rect = target.rect;
                match row {
                    Row::Done => {
                        canvas.button(
                            fonts,
                            rect,
                            tr(language, Msg::RowDone),
                            ButtonKind::Primary,
                            line.focused,
                        );
                    }
                    Row::Account => {
                        let style = label_style(theme);
                        let label = canvas.fit_text(
                            fonts,
                            clean(&line.text),
                            style,
                            rect.w - 44.0 - ROW_CONTENT_PAD,
                        );
                        let y = centered_label_y(canvas, fonts, rect, style);
                        canvas.text(fonts, &label, rect.x + ROW_CONTENT_PAD, y, style);
                        canvas.chevron(rect.right() - 15.0, rect.y + rect.h / 2.0, 1.0, theme.text);
                        if line.focused {
                            canvas.focus_ring(rect);
                        }
                    }
                    Row::CheckEvery | Row::PetSkin | Row::PetSize => {
                        let label = row_label(row, language);
                        let style = label_style(theme);
                        let choice = choice_rect(rect);
                        let y = centered_label_y(canvas, fonts, choice, style);
                        canvas.text(fonts, label, rect.x + ROW_CONTENT_PAD, y, style);
                        canvas.choice(
                            fonts,
                            choice,
                            &choice_value(row, view, language),
                            line.focused,
                        );
                    }
                    Row::StartAtLogin | Row::ShowCharacter => {
                        let style = label_style(theme);
                        let on = if row == Row::StartAtLogin {
                            view.start_at_login
                        } else {
                            view.character_visible
                        };
                        let switch = switch_rect(rect);
                        let y = centered_label_y(canvas, fonts, switch, style);
                        canvas.text(
                            fonts,
                            row_label(row, language),
                            rect.x + ROW_CONTENT_PAD,
                            y,
                            style,
                        );
                        canvas.switch(switch, on, line.focused);
                    }
                    Row::Integrations => {
                        let style = label_style(theme);
                        let y = centered_label_y(canvas, fonts, rect, style);
                        canvas.text(
                            fonts,
                            row_label(row, language),
                            rect.x + ROW_CONTENT_PAD,
                            y,
                            style,
                        );
                        let text = tr(language, Msg::Open);
                        let text_style = muted_style(theme);
                        let width = canvas.text_width(fonts, text, text_style);
                        let open_y = centered_label_y(canvas, fonts, rect, text_style);
                        canvas.text(fonts, text, rect.right() - 30.0 - width, open_y, text_style);
                        canvas.chevron(
                            rect.right() - 15.0,
                            rect.y + rect.h / 2.0,
                            1.0,
                            theme.muted,
                        );
                        if line.focused {
                            canvas.focus_ring(rect);
                        }
                    }
                }
                let room = match row {
                    Row::CheckEvery | Row::PetSkin | Row::PetSize => rect.w - 240.0,
                    Row::StartAtLogin | Row::ShowCharacter => rect.w - 80.0,
                    _ => rect.w - 20.0,
                };
                paint_error(
                    canvas,
                    fonts,
                    errors.row_error(row),
                    language,
                    rect.x,
                    rect.y + 30.0,
                    room,
                );
            }
            LineKind::Hint => {
                let text = tr(language, Msg::ChangesSaveHint);
                let style = muted_style(theme);
                let fitted = canvas.fit_text(fonts, text, style, 300.0);
                canvas.text(fonts, &fitted, PAD, height - 40.0, style);
            }
            _ => {}
        }
    }
}

fn paint_panel(
    canvas: &mut Canvas<'_>,
    fonts: &Fonts,
    lines: &[Line],
    view: &SettingsView,
    language: Language,
    layout: &SettingsLayout,
    errors: &SettingsErrors,
) {
    let theme = canvas.theme;
    let panel = view.panel.as_ref();
    for (index, line) in lines.iter().enumerate() {
        match line.kind {
            LineKind::Title => {
                canvas.text(
                    fonts,
                    &line.text,
                    PAD,
                    TITLE_Y,
                    TextStyle::new(26.0, theme.text),
                );
            }
            LineKind::Info if index == 1 => {
                let style = muted_style(theme);
                let wrapped = canvas.wrap_text(fonts, &line.text, style, LOGICAL_WIDTH - PAD * 2.0);
                for (row, text) in wrapped.iter().take(2).enumerate() {
                    canvas.text(fonts, text, PAD, 66.0 + row as f32 * 20.0, style);
                }
            }
            LineKind::Panel(PanelRow::Toggle(entry_index)) => {
                let Some(target) = layout.target_for_line(index) else {
                    continue;
                };
                let Some(entry) = panel.and_then(|panel| panel.entries.get(entry_index)) else {
                    continue;
                };
                let label = format!("{}: {}", entry.kind.label(), entry.id);
                let style = label_style(theme);
                let fitted = canvas.fit_text(fonts, &label, style, target.rect.w - 88.0);
                let switch = switch_rect(target.rect);
                let label_y = centered_label_y(canvas, fonts, switch, style);
                canvas.text(fonts, &fitted, target.rect.x, label_y, style);
                canvas.switch(switch, entry.on, line.focused);
                if let Some(error) = errors.integration_error(&entry.id) {
                    let style = TextStyle::new(PANEL_STATUS_SIZE, theme.text);
                    let room = target.rect.w - 132.0;
                    let text = canvas.fit_text(fonts, error.text(language), style, room);
                    canvas.text(
                        fonts,
                        &text,
                        target.rect.x,
                        target.rect.y + PANEL_STATUS_Y,
                        style,
                    );
                } else {
                    let status_style = TextStyle::new(PANEL_STATUS_SIZE, theme.muted);
                    let room = target.rect.w - 132.0;
                    let text = canvas.fit_text(fonts, &entry.status, status_style, room);
                    canvas.text(
                        fonts,
                        &text,
                        target.rect.x,
                        target.rect.y + PANEL_STATUS_Y,
                        status_style,
                    );
                }
                if let Some(host) = &entry.host {
                    // The destination stays visible on its own line, even when
                    // the result above it changes.
                    let host_style = TextStyle::new(PANEL_HOST_SIZE, theme.muted);
                    let room = target.rect.w - 132.0;
                    let text = canvas.fit_text(fonts, host, host_style, room);
                    canvas.text(
                        fonts,
                        &text,
                        target.rect.x,
                        target.rect.y + PANEL_HOST_Y,
                        host_style,
                    );
                }
            }
            LineKind::Panel(PanelRow::Test(_)) => {
                let Some(target) = layout.target_for_line(index) else {
                    continue;
                };
                canvas.button(
                    fonts,
                    target.rect,
                    tr(language, Msg::MenuSendTest),
                    ButtonKind::Secondary,
                    line.focused,
                );
            }
            LineKind::Panel(PanelRow::NextPage) => {
                let Some(target) = layout.target_for_line(index) else {
                    continue;
                };
                canvas.button(
                    fonts,
                    target.rect,
                    clean(&line.text),
                    ButtonKind::Secondary,
                    line.focused,
                );
            }
            LineKind::Panel(PanelRow::Back) => {
                let Some(target) = layout.target_for_line(index) else {
                    continue;
                };
                canvas.button(
                    fonts,
                    target.rect,
                    tr(language, Msg::RowBack),
                    ButtonKind::Secondary,
                    line.focused,
                );
            }
            LineKind::Hint => {
                let style = muted_style(theme);
                let text = canvas.fit_text(fonts, &line.text, style, 300.0);
                let (_, height) = canvas.logical_size();
                canvas.text(fonts, &text, PAD, height - 40.0, style);
            }
            _ => {}
        }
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
    let mut y = 72.0;
    for (index, line) in lines.iter().enumerate() {
        match line.kind {
            LineKind::Title => {
                canvas.text(
                    fonts,
                    &line.text,
                    PAD,
                    TITLE_Y,
                    TextStyle::new(25.0, theme.text),
                );
            }
            LineKind::Info => {
                let style = if y < 100.0 {
                    label_style(theme)
                } else {
                    muted_style(theme)
                };
                let wrapped = canvas.wrap_text(fonts, &line.text, style, LOGICAL_WIDTH - PAD * 2.0);
                for text in &wrapped {
                    canvas.text(fonts, text, PAD, y, style);
                    y += 22.0;
                }
            }
            LineKind::Panel(PanelRow::Accept) => {
                if let Some(target) = layout.target_for_line(index) {
                    canvas.button(
                        fonts,
                        target.rect,
                        tr(language, Msg::ConsentAccept),
                        ButtonKind::Primary,
                        line.focused,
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
                        line.focused,
                    );
                }
            }
            LineKind::Hint => {
                let style = muted_style(theme);
                let text = canvas.fit_text(fonts, &line.text, style, 300.0);
                let (_, height) = canvas.logical_size();
                canvas.text(fonts, &text, PAD, height - 40.0, style);
            }
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn paint_settings(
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
    let (logical_width, logical_height) = (
        width as f32 / scale.max(0.1),
        height as f32 / scale.max(0.1),
    );
    let layout = layout_settings_with_fonts(lines, logical_width, logical_height, language, fonts);
    let mut canvas = Canvas::new(pixels, width, height, scale, theme);
    canvas.clear();
    match screen_of(lines) {
        Screen::Main => paint_main(&mut canvas, fonts, lines, view, language, &layout, errors),
        Screen::Panel => paint_panel(&mut canvas, fonts, lines, view, language, &layout, errors),
        Screen::Consent => paint_consent(&mut canvas, fonts, lines, language, &layout),
    }
    layout
}

#[cfg(test)]
mod tests {
    use super::{
        layout_settings, layout_settings_with_fonts, logical_height_with_fonts, paint_settings,
        SettingsErrors, LOGICAL_HEIGHT, LOGICAL_WIDTH, MIN_LOGICAL_HEIGHT,
    };
    use crate::ui::{Canvas, Fonts, TextStyle, DARK, LIGHT};
    use stardust_core::i18n::Language;
    use stardust_core::integrations::IntegrationKind;
    use stardust_core::pet::{PetScale, PetSkin};
    use stardust_core::settings::{
        Key, LineKind, PanelEntry, PanelRow, PanelView, Row, SettingsAction, SettingsModel,
        SettingsView, SignInStage,
    };

    fn view() -> SettingsView {
        SettingsView {
            signed_in: false,
            sign_in: SignInStage::Idle,
            session_expiry: None,
            interval_minutes: Some(30),
            start_at_login: true,
            start_at_login_available: true,
            character_visible: true,
            skin: PetSkin::Astronaut,
            scale: PetScale::X2,
            server_host: "helloorbit.app".to_string(),
            panel: Some(PanelView {
                entries: vec![
                    PanelEntry {
                        id: "ops".to_string(),
                        kind: IntegrationKind::SlackIncoming,
                        on: true,
                        host: Some("hooks.slack.com".to_string()),
                        status: "Delivered".to_string(),
                        needs_consent: false,
                        waiting_for_consent: false,
                    },
                    PanelEntry {
                        id: "pager".to_string(),
                        kind: IntegrationKind::PagerDuty,
                        on: false,
                        host: Some("events.pagerduty.com".to_string()),
                        status: "No test sent yet.".to_string(),
                        needs_consent: false,
                        waiting_for_consent: false,
                    },
                    PanelEntry {
                        id: "chat".to_string(),
                        kind: IntegrationKind::TeamsIncoming,
                        on: true,
                        host: Some("example.webhook.office.com".to_string()),
                        status: "Delivered".to_string(),
                        needs_consent: false,
                        waiting_for_consent: false,
                    },
                    PanelEntry {
                        id: "hooks".to_string(),
                        kind: IntegrationKind::GenericJson,
                        on: false,
                        host: Some("example.com".to_string()),
                        status: "No test sent yet.".to_string(),
                        needs_consent: false,
                        waiting_for_consent: false,
                    },
                ],
            }),
        }
    }

    #[test]
    fn every_main_control_has_one_hit_target_and_only_done_is_primary() {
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
            Row::Done,
        ] {
            let index = lines
                .iter()
                .position(|line| line.kind == LineKind::Row(row))
                .unwrap();
            let target = layout.target_for_line(index).unwrap();
            assert!(target.rect.w >= 32.0 && target.rect.h >= 32.0, "{row:?}");
            assert_eq!(
                layout.hit(target.rect.x + 2.0, target.rect.y + 2.0),
                Some(index)
            );
        }
        assert_eq!(layout.primary_count(), 1);
        assert_eq!(
            layout.targets.last().unwrap().kind,
            super::TargetKind::Primary
        );
    }

    #[test]
    fn account_focus_has_a_gap_and_toggles_align_with_choice_edges() {
        let view = view();
        let model = SettingsModel::new(false);
        let lines = model.lines(&view, Language::English);
        let layout = layout_settings(&lines, LOGICAL_WIDTH, LOGICAL_HEIGHT, Language::English);
        let target = |row| {
            let index = lines
                .iter()
                .position(|line| line.kind == LineKind::Row(row))
                .unwrap();
            layout.target_for_line(index).unwrap().rect
        };
        let account = target(Row::Account);
        let check = target(Row::CheckEvery);
        assert!(check.y - account.bottom() >= super::ACCOUNT_GAP);

        let choice_right = super::choice_rect(target(Row::PetSize)).right();
        for row in [Row::StartAtLogin, Row::ShowCharacter] {
            assert_eq!(super::switch_rect(target(row)).right(), choice_right);
        }
    }

    #[test]
    fn the_panel_has_switch_test_next_and_back_targets() {
        let view = view();
        let mut model = SettingsModel::new(false);
        model.open_panel();
        let lines = model.lines(&view, Language::English);
        let layout = layout_settings(&lines, LOGICAL_WIDTH, LOGICAL_HEIGHT, Language::English);
        assert!(lines
            .iter()
            .any(|line| matches!(line.kind, LineKind::Panel(PanelRow::Test(_)))));
        for kind in [
            PanelRow::Toggle(0),
            PanelRow::Test(0),
            PanelRow::Toggle(1),
            PanelRow::NextPage,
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
        let back = lines
            .iter()
            .position(|line| line.kind == LineKind::Panel(PanelRow::Back))
            .and_then(|index| layout.target_for_line(index))
            .unwrap();
        assert_eq!(back.kind, super::TargetKind::Secondary);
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
        let status = canvas.line_height(
            &fonts,
            TextStyle::new(super::PANEL_STATUS_SIZE, LIGHT.muted),
        );
        let host = canvas.line_height(&fonts, TextStyle::new(super::PANEL_HOST_SIZE, LIGHT.muted));
        assert!(super::PANEL_STATUS_Y + status <= super::PANEL_HOST_Y);
        assert!(super::PANEL_HOST_Y + host <= 76.0);
    }

    #[test]
    fn each_settings_page_has_its_own_fitted_height_without_clipping_or_state_jumps() {
        let fonts = Fonts::new();
        let view = view();
        let mut model = SettingsModel::new(false);
        let main = model.lines(&view, Language::English);
        let main_height = logical_height_with_fonts(&main, &fonts);
        assert_eq!(main_height, LOGICAL_HEIGHT);

        let mut signed_in = view.clone();
        signed_in.signed_in = true;
        assert_eq!(
            logical_height_with_fonts(&model.lines(&signed_in, Language::English), &fonts),
            main_height,
            "signing in changes the account text, not the page height"
        );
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
            .all(|target| target.rect.bottom() <= panel_height - 24.0));
        let next = panel
            .iter()
            .position(|line| line.kind == LineKind::Panel(PanelRow::NextPage))
            .and_then(|index| panel_layout.target_for_line(index))
            .unwrap();
        let back = panel
            .iter()
            .position(|line| line.kind == LineKind::Panel(PanelRow::Back))
            .and_then(|index| panel_layout.target_for_line(index))
            .unwrap();
        assert!(next.rect.bottom() <= back.rect.y);
        assert_eq!(back.rect.bottom(), panel_height - 24.0);

        let mut consent_view = view.clone();
        let entry = &mut consent_view.panel.as_mut().unwrap().entries[0];
        entry.on = false;
        entry.needs_consent = true;
        let mut consent_model = SettingsModel::new(false);
        consent_model.open_panel();
        assert_eq!(
            consent_model.handle_key(Key::Activate, &consent_view),
            stardust_core::settings::SettingsAction::Moved
        );
        let consent = consent_model.lines(&consent_view, Language::English);
        assert!(consent
            .iter()
            .any(|line| line.kind == LineKind::Panel(PanelRow::Accept)));
        let consent_height = logical_height_with_fonts(&consent, &fonts);
        assert!(consent_height >= MIN_LOGICAL_HEIGHT);
        assert!(consent_height < panel_height);
        let consent_layout = layout_settings_with_fonts(
            &consent,
            LOGICAL_WIDTH,
            consent_height,
            Language::English,
            &fonts,
        );
        let accept = consent
            .iter()
            .position(|line| line.kind == LineKind::Panel(PanelRow::Accept))
            .and_then(|index| consent_layout.target_for_line(index))
            .unwrap();
        assert_eq!(accept.rect.bottom() + 12.0, consent_height - 40.0);
        assert!(consent_layout
            .targets
            .iter()
            .all(|target| target.rect.bottom() <= consent_height - 52.0));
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
    fn painting_at_200_percent_uses_real_scale_and_stays_in_the_window() {
        let fonts = Fonts::new();
        let view = view();
        let model = SettingsModel::new(false);
        let lines = model.lines(&view, Language::English);
        let scale = 2.0;
        let (width, height) = super::physical_size(scale);
        let mut pixels = vec![0; (width * height) as usize];
        let layout = paint_settings(
            &mut pixels,
            width,
            height,
            scale,
            LIGHT,
            &fonts,
            &lines,
            &view,
            Language::English,
            &SettingsErrors::default(),
        );
        assert!(pixels.contains(&LIGHT.background));
        assert!(pixels.contains(&LIGHT.text));
        assert!(layout
            .targets
            .iter()
            .all(|target| target.rect.right() <= LOGICAL_WIDTH
                && target.rect.bottom() <= LOGICAL_HEIGHT));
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
            (Row::CheckEvery, super::InlineError::Save),
            (Row::StartAtLogin, super::InlineError::StartAtLogin),
            (Row::ShowCharacter, super::InlineError::Save),
            (Row::PetSkin, super::InlineError::Save),
            (Row::PetSize, super::InlineError::Save),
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
        let mut errors = SettingsErrors::default();
        errors.set_integration("ops", super::InlineError::Save);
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
        assert_eq!(layout.targets, plain_layout.targets);
        assert_ne!(pixels, plain);
    }

    #[test]
    fn expiry_key_hints_and_save_hint_meet_aa_contrast_in_both_themes() {
        for (theme_name, theme) in [("light", LIGHT), ("dark", DARK)] {
            for (role, style) in [
                ("expiry", super::muted_style(theme)),
                ("key hint", super::muted_style(theme)),
                ("changes save hint", super::muted_style(theme)),
            ] {
                let ratio = crate::ui::contrast_ratio(style.color, theme.background);
                assert!(ratio >= 4.5, "{theme_name} {role} contrast is {ratio:.2}:1");
            }
        }
    }

    #[test]
    fn dark_theme_is_used_by_the_canvas() {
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
