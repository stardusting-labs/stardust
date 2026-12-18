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
const PAD: f32 = 24.0;
const TITLE_Y: f32 = 24.0;
const MAIN_ROWS_Y: f32 = 118.0;
const MAIN_ROW_H: f32 = 46.0;
const ACCOUNT_GAP: f32 = 12.0;
const ROW_CONTENT_PAD: f32 = 12.0;
const PANEL_Y: f32 = 108.0;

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

/// Build the layout from the same model lines that supply the actions. The
/// line index in each target is what `SettingsModel::click` expects.
pub fn layout_settings(
    lines: &[Line],
    width: f32,
    height: f32,
    language: Language,
) -> SettingsLayout {
    let mut targets = Vec::new();
    match screen_of(lines) {
        Screen::Main => {
            let mut y = MAIN_ROWS_Y;
            for (index, line) in lines.iter().enumerate() {
                let LineKind::Row(row) = line.kind else {
                    continue;
                };
                if row == Row::Done {
                    targets.push(Target {
                        line: index,
                        rect: Rect::new(width - PAD - 132.0, height - 68.0, 132.0, 44.0),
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
                        rect: Rect::new(width - PAD - 112.0, height - 68.0, 112.0, 44.0),
                        kind: TargetKind::Primary,
                    }),
                    PanelRow::Accept | PanelRow::Cancel => {}
                }
                index += 1;
            }
        }
        Screen::Consent => {
            let info_lines = lines
                .iter()
                .filter(|line| line.kind == LineKind::Info)
                .count();
            let buttons_y = (108.0 + info_lines as f32 * 24.0 + 18.0).min(height - 68.0 - 44.0);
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

pub fn physical_size(scale: f32) -> (u32, u32) {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    (
        (LOGICAL_WIDTH * scale).round() as u32,
        (LOGICAL_HEIGHT * scale).round() as u32,
    )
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
                    let style = TextStyle::new(13.0, theme.text);
                    let room = target.rect.w - 132.0;
                    let text = canvas.fit_text(fonts, error.text(language), style, room);
                    canvas.text(fonts, &text, target.rect.x, target.rect.y + 45.0, style);
                } else if let Some(status) = lines
                    .get(index + 1)
                    .filter(|line| line.kind == LineKind::Info)
                {
                    let status_style = muted_style(theme);
                    let room = target.rect.w - 132.0;
                    let text = canvas.fit_text(fonts, clean(&status.text), status_style, room);
                    canvas.text(
                        fonts,
                        &text,
                        target.rect.x,
                        target.rect.y + 45.0,
                        status_style,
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
                    ButtonKind::Primary,
                    line.focused,
                );
            }
            LineKind::Hint => {
                let style = muted_style(theme);
                let text = canvas.fit_text(fonts, &line.text, style, 300.0);
                canvas.text(fonts, &text, PAD, 480.0, style);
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
                for text in wrapped.iter().take(3) {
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
                canvas.text(fonts, &text, PAD, 480.0, style);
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
    let layout = layout_settings(lines, logical_width, logical_height, language);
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
    use super::{layout_settings, paint_settings, SettingsErrors, LOGICAL_HEIGHT, LOGICAL_WIDTH};
    use crate::ui::{Fonts, DARK, LIGHT};
    use stardust_core::i18n::Language;
    use stardust_core::integrations::IntegrationKind;
    use stardust_core::pet::{PetScale, PetSkin};
    use stardust_core::settings::{
        LineKind, PanelEntry, PanelRow, PanelView, Row, SettingsModel, SettingsView, SignInStage,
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
                        status: "No delivery yet".to_string(),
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
                        status: "No delivery yet".to_string(),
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
        assert_eq!(layout.primary_count(), 1);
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
