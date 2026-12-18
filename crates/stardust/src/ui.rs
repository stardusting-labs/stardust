//! Small anti-aliased drawing kit for the settings and sign-in windows.
//!
//! The tray windows stay on `winit` + `softbuffer`; this module draws their
//! controls as pixels. Layout and hit areas use logical pixels. The canvas
//! multiplies by the window scale factor, so text is rasterized at the real
//! device size rather than scaled up from a bitmap.

use ab_glyph::{point, Font, FontRef, PxScale, ScaleFont, VariableFont};
use stardust_core::a11y::{
    DARK_BACKGROUND, DARK_CONTROL_BORDER, DARK_DIVIDER, DARK_FOCUS_RING, DARK_HEADING, DARK_MUTED,
    DARK_PRIMARY_FILL, DARK_PRIMARY_TEXT, DARK_ROW_TEXT, LIGHT_BACKGROUND, LIGHT_CONTROL_BORDER,
    LIGHT_DIVIDER, LIGHT_FOCUS_RING, LIGHT_HEADING, LIGHT_MUTED, LIGHT_PRIMARY_FILL,
    LIGHT_PRIMARY_TEXT, LIGHT_ROW_TEXT,
};

/// Shared frame geometry for every settings and sign-in window.
pub const WINDOW_WIDTH: f32 = 413.0;
pub const TITLE_HEIGHT: f32 = 40.0;
pub const WINDOW_RADIUS: f32 = 12.0;
pub const FOCUS_RING_RADIUS: f32 = 8.0;
pub const MIN_TARGET: f32 = 32.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub background: u32,
    pub surface: u32,
    pub heading: u32,
    pub text: u32,
    pub muted: u32,
    pub border: u32,
    pub primary: u32,
    pub primary_text: u32,
    pub focus: u32,
    pub switch_off_border: u32,
}

pub const LIGHT: Theme = Theme {
    background: LIGHT_BACKGROUND,
    // Menus use the window background, not a separate lighter surface.
    surface: LIGHT_BACKGROUND,
    heading: LIGHT_HEADING,
    text: LIGHT_ROW_TEXT,
    muted: LIGHT_MUTED,
    border: LIGHT_DIVIDER,
    primary: LIGHT_PRIMARY_FILL,
    primary_text: LIGHT_PRIMARY_TEXT,
    focus: LIGHT_FOCUS_RING,
    switch_off_border: LIGHT_CONTROL_BORDER,
};

pub const DARK: Theme = Theme {
    background: DARK_BACKGROUND,
    surface: DARK_BACKGROUND,
    heading: DARK_HEADING,
    text: DARK_ROW_TEXT,
    muted: DARK_MUTED,
    border: DARK_DIVIDER,
    primary: DARK_PRIMARY_FILL,
    primary_text: DARK_PRIMARY_TEXT,
    focus: DARK_FOCUS_RING,
    switch_off_border: DARK_CONTROL_BORDER,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn inset(self, amount: f32) -> Self {
        Self::new(
            self.x + amount,
            self.y + amount,
            (self.w - amount * 2.0).max(0.0),
            (self.h - amount * 2.0).max(0.0),
        )
    }

    pub fn outset(self, amount: f32) -> Self {
        self.inset(-amount)
    }
}

/// Embedded Geist and Geist Mono fonts, both SIL Open Font License 1.1.
pub struct Fonts {
    regular: FontRef<'static>,
    medium: FontRef<'static>,
    semibold: FontRef<'static>,
    mono: FontRef<'static>,
}

impl Fonts {
    pub fn new() -> Self {
        let mut regular =
            FontRef::try_from_slice(include_bytes!("../assets/fonts/Geist[wght].ttf"))
                .expect("embedded Geist font is valid");
        let mut medium = regular.clone();
        let mut semibold = regular.clone();
        let _ = regular.set_variation(b"wght", 400.0);
        let _ = medium.set_variation(b"wght", 500.0);
        let _ = semibold.set_variation(b"wght", 600.0);
        let mut mono =
            FontRef::try_from_slice(include_bytes!("../assets/fonts/GeistMono[wght].ttf"))
                .expect("embedded Geist Mono font is valid");
        let _ = mono.set_variation(b"wght", 400.0);
        Self {
            regular,
            medium,
            semibold,
            mono,
        }
    }

    fn mono(&self) -> &FontRef<'static> {
        &self.mono
    }

    fn weighted(&self, weight: u16) -> &FontRef<'static> {
        match weight {
            0..=449 => &self.regular,
            450..=549 => &self.medium,
            _ => &self.semibold,
        }
    }
}

impl Default for Fonts {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub color: u32,
    pub mono: bool,
    pub weight: u16,
}

impl TextStyle {
    pub const fn new(size: f32, color: u32) -> Self {
        Self {
            size,
            color,
            mono: false,
            weight: 400,
        }
    }

    pub const fn weight(mut self, weight: u16) -> Self {
        self.weight = weight;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Quiet,
}

pub struct Canvas<'a> {
    pixels: &'a mut [u32],
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub theme: Theme,
}

impl<'a> Canvas<'a> {
    pub fn new(pixels: &'a mut [u32], width: u32, height: u32, scale: f32, theme: Theme) -> Self {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale.clamp(0.5, 4.0)
        } else {
            1.0
        };
        Self {
            pixels,
            width,
            height,
            scale,
            theme,
        }
    }

    pub fn logical_size(&self) -> (f32, f32) {
        (
            self.width as f32 / self.scale,
            self.height as f32 / self.scale,
        )
    }

    #[cfg(test)]
    pub fn clear(&mut self) {
        self.pixels.fill(self.theme.background);
    }

    /// Transparent window edges around the approved 12 px rounded frame.
    pub fn clear_window(&mut self) {
        self.pixels.fill(0);
        let (width, height) = self.logical_size();
        self.rounded(
            Rect::new(0.0, 0.0, width, height),
            WINDOW_RADIUS,
            self.theme.background,
        );
    }

    pub fn fill_rect(&mut self, rect: Rect, color: u32) {
        self.tint_rect(rect, color, 1.0);
    }

    /// Blend one existing colour over the pixels already in the frame.
    pub(crate) fn tint_rect(&mut self, rect: Rect, color: u32, alpha: f32) {
        let left = self.physical(rect.x).floor().max(0.0) as i32;
        let top = self.physical(rect.y).floor().max(0.0) as i32;
        let right = self.physical(rect.right()).ceil() as i32;
        let bottom = self.physical(rect.bottom()).ceil() as i32;
        for y in top..bottom {
            for x in left..right {
                self.blend_pixel(x, y, color, alpha);
            }
        }
    }

    /// Draw an embedded RGBA sprite with nearest-neighbour scaling.
    pub fn image(&mut self, image: &crate::sprites::RgbaImage, rect: Rect) {
        if rect.w <= 0.0 || rect.h <= 0.0 || image.width == 0 || image.height == 0 {
            return;
        }
        let left = self.physical(rect.x).floor().max(0.0) as i32;
        let top = self.physical(rect.y).floor().max(0.0) as i32;
        let right = self.physical(rect.right()).ceil() as i32;
        let bottom = self.physical(rect.bottom()).ceil() as i32;
        for y in top..bottom {
            for x in left..right {
                let sx = (((x as f32 + 0.5) / self.scale - rect.x) / rect.w * image.width as f32)
                    .floor()
                    .clamp(0.0, image.width.saturating_sub(1) as f32)
                    as u32;
                let sy = (((y as f32 + 0.5) / self.scale - rect.y) / rect.h * image.height as f32)
                    .floor()
                    .clamp(0.0, image.height.saturating_sub(1) as f32)
                    as u32;
                let at = ((sy * image.width + sx) * 4) as usize;
                let Some(pixel) = image.pixels.get(at..at + 4) else {
                    continue;
                };
                let color =
                    (u32::from(pixel[0]) << 16) | (u32::from(pixel[1]) << 8) | u32::from(pixel[2]);
                self.blend_pixel(x, y, color, f32::from(pixel[3]) / 255.0);
            }
        }
    }

    fn physical(&self, value: f32) -> f32 {
        value * self.scale
    }

    fn blend_pixel(&mut self, x: i32, y: i32, color: u32, coverage: f32) {
        if x < 0 || y < 0 || x as u32 >= self.width || y as u32 >= self.height {
            return;
        }
        let alpha = coverage.clamp(0.0, 1.0);
        if alpha <= 0.0 {
            return;
        }
        let at = y as usize * self.width as usize + x as usize;
        let old = self.pixels[at];
        if alpha >= 1.0 {
            self.pixels[at] = color;
            return;
        }
        let mix = |shift: u32| {
            let source = ((color >> shift) & 0xFF) as f32;
            let dest = ((old >> shift) & 0xFF) as f32;
            (source * alpha + dest * (1.0 - alpha)).round() as u32
        };
        self.pixels[at] = (mix(16) << 16) | (mix(8) << 8) | mix(0);
    }

    fn shape_coverage(px: f32, py: f32, rect: Rect, radius: f32) -> f32 {
        let radius = radius.min(rect.w / 2.0).min(rect.h / 2.0).max(0.0);
        let cx = rect.x + rect.w / 2.0;
        let cy = rect.y + rect.h / 2.0;
        let qx = (px - cx).abs() - (rect.w / 2.0 - radius);
        let qy = (py - cy).abs() - (rect.h / 2.0 - radius);
        let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
        let inside = qx.max(qy).min(0.0);
        let distance = outside + inside - radius;
        (0.5 - distance).clamp(0.0, 1.0)
    }

    pub(crate) fn rounded(&mut self, rect: Rect, radius: f32, color: u32) {
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let rect = Rect::new(
            self.physical(rect.x),
            self.physical(rect.y),
            self.physical(rect.w),
            self.physical(rect.h),
        );
        let radius = self.physical(radius);
        let left = rect.x.floor() as i32 - 1;
        let top = rect.y.floor() as i32 - 1;
        let right = (rect.x + rect.w).ceil() as i32 + 1;
        let bottom = (rect.y + rect.h).ceil() as i32 + 1;
        for y in top..bottom {
            for x in left..right {
                let coverage = Self::shape_coverage(x as f32 + 0.5, y as f32 + 0.5, rect, radius);
                self.blend_pixel(x, y, color, coverage);
            }
        }
    }

    pub fn stroke_round(&mut self, rect: Rect, radius: f32, width: f32, color: u32) {
        let inner = rect.inset(width);
        if inner.w <= 0.0 || inner.h <= 0.0 {
            self.rounded(rect, radius, color);
            return;
        }
        let outer = Rect::new(
            self.physical(rect.x),
            self.physical(rect.y),
            self.physical(rect.w),
            self.physical(rect.h),
        );
        let inner_physical = Rect::new(
            self.physical(inner.x),
            self.physical(inner.y),
            self.physical(inner.w),
            self.physical(inner.h),
        );
        let radius_physical = self.physical(radius);
        let inner_radius = (radius_physical - self.physical(width)).max(0.0);
        let left = outer.x.floor() as i32 - 1;
        let top = outer.y.floor() as i32 - 1;
        let right = (outer.x + outer.w).ceil() as i32 + 1;
        let bottom = (outer.y + outer.h).ceil() as i32 + 1;
        for y in top..bottom {
            for x in left..right {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let outer_cov = Self::shape_coverage(px, py, outer, radius_physical);
                let inner_cov = Self::shape_coverage(px, py, inner_physical, inner_radius);
                self.blend_pixel(x, y, color, outer_cov * (1.0 - inner_cov));
            }
        }
    }

    pub fn focus_ring(&mut self, rect: Rect) {
        self.stroke_round(rect.outset(3.0), FOCUS_RING_RADIUS, 2.0, self.theme.focus);
    }

    fn font<'b>(&self, fonts: &'b Fonts, style: TextStyle) -> &'b FontRef<'static> {
        if style.mono {
            fonts.mono()
        } else {
            fonts.weighted(style.weight)
        }
    }

    /// Convert a CSS pixel font size to the pixel-height scale `ab_glyph` uses.
    ///
    /// CSS sizes a font by its em square. `ab_glyph` sizes it by the font's
    /// ascent-to-descent height, so passing the CSS size directly would render
    /// Geist about 23 percent too small.
    fn pixel_scale(&self, font: &FontRef<'_>, style: TextStyle) -> PxScale {
        let css_px = self.physical(style.size);
        let units_per_em = font.units_per_em().unwrap_or(1000.0);
        let scale = if units_per_em > 0.0 {
            css_px * font.height_unscaled() / units_per_em
        } else {
            css_px
        };
        PxScale { x: scale, y: scale }
    }

    pub fn text_width(&self, fonts: &Fonts, text: &str, style: TextStyle) -> f32 {
        let font = self.font(fonts, style);
        let font = font.as_scaled(self.pixel_scale(font, style));
        text.chars()
            .map(|ch| font.h_advance(font.glyph_id(ch)))
            .sum::<f32>()
            / self.scale
    }

    pub fn line_height(&self, fonts: &Fonts, style: TextStyle) -> f32 {
        let font = self.font(fonts, style);
        let font = font.as_scaled(self.pixel_scale(font, style));
        (font.ascent() - font.descent() + font.line_gap()) / self.scale
    }

    fn glyph_height(&self, fonts: &Fonts, style: TextStyle) -> f32 {
        let font = self.font(fonts, style);
        let font = font.as_scaled(self.pixel_scale(font, style));
        (font.ascent() - font.descent()) / self.scale
    }

    pub fn fit_text(&self, fonts: &Fonts, text: &str, style: TextStyle, max_width: f32) -> String {
        if self.text_width(fonts, text, style) <= max_width {
            return text.to_string();
        }
        let ellipsis = "...";
        let mut kept = String::new();
        for ch in text.chars() {
            kept.push(ch);
            if self.text_width(fonts, &format!("{kept}{ellipsis}"), style) > max_width {
                kept.pop();
                break;
            }
        }
        kept.push_str(ellipsis);
        kept
    }

    pub fn wrap_text(
        &self,
        fonts: &Fonts,
        text: &str,
        style: TextStyle,
        max_width: f32,
    ) -> Vec<String> {
        let mut lines = Vec::new();
        let mut current = String::new();
        for word in text.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_string()
            } else {
                format!("{current} {word}")
            };
            if !current.is_empty() && self.text_width(fonts, &candidate, style) > max_width {
                lines.push(std::mem::take(&mut current));
            } else {
                current = candidate;
                continue;
            }
            if self.text_width(fonts, word, style) > max_width {
                let mut piece = String::new();
                for ch in word.chars() {
                    let next = format!("{piece}{ch}");
                    if !piece.is_empty() && self.text_width(fonts, &next, style) > max_width {
                        lines.push(std::mem::take(&mut piece));
                    } else {
                        piece = next;
                    }
                }
                current = piece;
            } else {
                current = word.to_string();
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
        if lines.is_empty() {
            lines.push(String::new());
        }
        lines
    }

    /// Draw text with its top-left at (`x`, `y`), in logical pixels.
    pub fn text(&mut self, fonts: &Fonts, text: &str, x: f32, y: f32, style: TextStyle) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let font = self.font(fonts, style);
        let px = self.pixel_scale(font, style);
        let scaled = font.as_scaled(px);
        let start_x = self.physical(x);
        let baseline = self.physical(y) + scaled.ascent();
        let mut pen_x = start_x;
        for ch in text.chars() {
            let id = scaled.glyph_id(ch);
            let advance = scaled.h_advance(id);
            let glyph = id.with_scale_and_position(px, point(pen_x, baseline));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                let origin_x = bounds.min.x.floor() as i32;
                let origin_y = bounds.min.y.floor() as i32;
                outlined.draw(|gx, gy, coverage| {
                    self.blend_pixel(
                        origin_x + gx as i32,
                        origin_y + gy as i32,
                        style.color,
                        coverage,
                    );
                });
            }
            pen_x += advance;
        }
        (pen_x - start_x) / self.scale
    }

    /// Draw text with extra space after each glyph, in logical pixels.
    pub fn spaced_text(
        &mut self,
        fonts: &Fonts,
        text: &str,
        x: f32,
        y: f32,
        style: TextStyle,
        spacing: f32,
    ) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let font = self.font(fonts, style);
        let px = self.pixel_scale(font, style);
        let scaled = font.as_scaled(px);
        let start_x = self.physical(x);
        let baseline = self.physical(y) + scaled.ascent();
        let mut pen_x = start_x;
        for ch in text.chars() {
            let id = scaled.glyph_id(ch);
            let advance = scaled.h_advance(id);
            let glyph = id.with_scale_and_position(px, point(pen_x, baseline));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                let origin_x = bounds.min.x.floor() as i32;
                let origin_y = bounds.min.y.floor() as i32;
                outlined.draw(|gx, gy, coverage| {
                    self.blend_pixel(
                        origin_x + gx as i32,
                        origin_y + gy as i32,
                        style.color,
                        coverage,
                    );
                });
            }
            pen_x += advance + self.physical(spacing);
        }
        (pen_x - start_x) / self.scale - spacing
    }

    pub fn spaced_text_width(
        &self,
        fonts: &Fonts,
        text: &str,
        style: TextStyle,
        spacing: f32,
    ) -> f32 {
        let count = text.chars().count();
        if count == 0 {
            return 0.0;
        }
        self.text_width(fonts, text, style) + spacing * count.saturating_sub(1) as f32
    }

    pub fn centered_text(&mut self, fonts: &Fonts, text: &str, rect: Rect, style: TextStyle) {
        let text = self.fit_text(fonts, text, style, rect.w);
        let width = self.text_width(fonts, &text, style);
        // Browsers centre the font's content area inside the line box. Using
        // that same height keeps centred labels aligned at every font size.
        let height = self.glyph_height(fonts, style);
        let x = rect.x + (rect.w - width) / 2.0;
        let y = rect.y + (rect.h - height) / 2.0;
        self.text(fonts, &text, x, y, style);
    }

    pub fn button(
        &mut self,
        fonts: &Fonts,
        rect: Rect,
        label: &str,
        kind: ButtonKind,
        focused: bool,
    ) {
        let size = if matches!(kind, ButtonKind::Primary) {
            14.0
        } else {
            13.0
        };
        self.button_with_size(fonts, rect, label, kind, focused, size);
    }

    fn button_with_size(
        &mut self,
        fonts: &Fonts,
        rect: Rect,
        label: &str,
        kind: ButtonKind,
        focused: bool,
        size: f32,
    ) {
        debug_assert!(rect.w >= MIN_TARGET && rect.h >= MIN_TARGET);
        let (fill, text) = match kind {
            ButtonKind::Primary => (self.theme.primary, self.theme.primary_text),
            ButtonKind::Secondary | ButtonKind::Quiet => {
                (self.theme.background, self.theme.heading)
            }
        };
        if !matches!(kind, ButtonKind::Quiet) {
            self.rounded(rect, 8.0, fill);
        }
        if matches!(kind, ButtonKind::Secondary) {
            self.stroke_round(rect, 8.0, 1.0, self.theme.switch_off_border);
        }
        if focused {
            self.focus_ring(rect);
        }
        let style = TextStyle::new(size, text).weight(if matches!(kind, ButtonKind::Primary) {
            600
        } else {
            500
        });
        if matches!(kind, ButtonKind::Quiet) {
            self.underlined_text(fonts, label, rect, style);
        } else {
            self.centered_text(fonts, label, rect, style);
        }
    }

    /// A quiet action is visible through its underline, not a filled box.
    fn underlined_text(&mut self, fonts: &Fonts, text: &str, rect: Rect, style: TextStyle) {
        let text = self.fit_text(fonts, text, style, rect.w);
        let width = self.text_width(fonts, &text, style);
        // Browsers centre the font's content area inside the line box. Using
        // that same height keeps centred labels aligned at every font size.
        let height = self.glyph_height(fonts, style);
        let x = rect.x + (rect.w - width) / 2.0;
        let y = rect.y + (rect.h - height) / 2.0;
        self.text(fonts, &text, x, y, style);
        let underline_y = y + height + 1.0;
        self.stroke_segment((x, underline_y), (x + width, underline_y), 1.0, style.color);
    }

    /// The 38 by 22 px switch from the drawing, centred in its hit rectangle.
    pub fn switch(&mut self, rect: Rect, on: bool, focused: bool) {
        debug_assert!(rect.w >= 38.0 && rect.h >= 22.0);
        let track = rect;
        let track_color = if on {
            self.theme.primary
        } else {
            self.theme.switch_off_border
        };
        self.rounded(track, 11.0, track_color);
        let thumb_x = if on {
            track.right() - 20.0
        } else {
            track.x + 2.0
        };
        let thumb = Rect::new(thumb_x, track.y + 2.0, 18.0, 18.0);
        self.rounded(
            thumb,
            9.0,
            if on {
                self.theme.background
            } else {
                0x00FF_FFFF
            },
        );
        if focused {
            self.focus_ring(track);
        }
    }

    #[cfg(test)]
    pub fn choice(&mut self, fonts: &Fonts, rect: Rect, value: &str, focused: bool) {
        let style = TextStyle::new(14.0, self.theme.muted);
        let value = self.fit_text(fonts, value, style, rect.w - 24.0);
        let text_width = self.text_width(fonts, &value, style);
        let text_y = rect.y + (rect.h - self.line_height(fonts, style)) / 2.0;
        self.text(
            fonts,
            &value,
            rect.right() - 22.0 - text_width,
            text_y,
            style,
        );
        self.chevron_down(rect.right() - 8.0, rect.y + rect.h / 2.0, self.theme.muted);
        if focused {
            self.focus_ring(rect);
        }
    }

    pub fn chevron_down(&mut self, x: f32, y: f32, color: u32) {
        self.stroke_segment((x - 4.0, y - 2.0), (x, y + 3.0), 1.5, color);
        self.stroke_segment((x, y + 3.0), (x + 4.0, y - 2.0), 1.5, color);
    }

    /// Draw the same open chevron used by choice steppers.
    pub fn chevron(&mut self, x: f32, y: f32, direction: f32, color: u32) {
        let points = [
            (x - direction * 3.0, y - 6.0),
            (x + direction * 3.0, y),
            (x - direction * 3.0, y + 6.0),
        ];
        self.stroke_segment(points[0], points[1], 1.8, color);
        self.stroke_segment(points[1], points[2], 1.8, color);
    }

    pub(crate) fn stroke_segment(
        &mut self,
        from: (f32, f32),
        to: (f32, f32),
        width: f32,
        color: u32,
    ) {
        let min_x = from.0.min(to.0) - width - 1.0;
        let max_x = from.0.max(to.0) + width + 1.0;
        let min_y = from.1.min(to.1) - width - 1.0;
        let max_y = from.1.max(to.1) + width + 1.0;
        let scale = self.scale;
        let half = self.physical(width) / 2.0;
        let ax = self.physical(from.0);
        let ay = self.physical(from.1);
        let bx = self.physical(to.0);
        let by = self.physical(to.1);
        let dx = bx - ax;
        let dy = by - ay;
        let length_sq = dx * dx + dy * dy;
        for y in (self.physical(min_y).floor() as i32)..=(self.physical(max_y).ceil() as i32) {
            for x in (self.physical(min_x).floor() as i32)..=(self.physical(max_x).ceil() as i32) {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let t = if length_sq == 0.0 {
                    0.0
                } else {
                    (((px - ax) * dx + (py - ay) * dy) / length_sq).clamp(0.0, 1.0)
                };
                let dist = ((px - (ax + t * dx)).powi(2) + (py - (ay + t * dy)).powi(2)).sqrt();
                self.blend_pixel(x, y, color, (half + 0.5 - dist).clamp(0.0, 1.0));
            }
        }
        let _ = scale;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TitleBar {
    pub close: Rect,
    pub back: Option<Rect>,
}

pub fn title_close_rect() -> Rect {
    Rect::new(WINDOW_WIDTH - 48.0, 4.0, 32.0, 32.0)
}

pub fn title_back_rect() -> Rect {
    Rect::new(8.0, 4.0, 64.0, 32.0)
}

pub fn paint_title_bar(
    canvas: &mut Canvas<'_>,
    fonts: &Fonts,
    title: &str,
    back: bool,
) -> TitleBar {
    let title_style = TextStyle::new(13.0, canvas.theme.heading).weight(600);
    let quiet = TextStyle::new(13.0, canvas.theme.muted);
    canvas.centered_text(
        fonts,
        title,
        Rect::new(64.0, 0.0, WINDOW_WIDTH - 128.0, TITLE_HEIGHT),
        title_style,
    );
    if back {
        let back_style = quiet.weight(500);
        let back_y = (TITLE_HEIGHT - canvas.line_height(fonts, back_style)) / 2.0;
        canvas.text(fonts, "‹ Back", 16.0, back_y, back_style);
    }
    canvas.text(
        fonts,
        "×",
        WINDOW_WIDTH - 26.15625,
        10.0,
        TextStyle::new(18.0, canvas.theme.muted),
    );
    TitleBar {
        close: title_close_rect(),
        back: back.then(title_back_rect),
    }
}

#[cfg(test)]
pub fn contrast_ratio(first: u32, second: u32) -> f32 {
    fn channel(value: u32) -> f32 {
        let value = (value & 0xFF) as f32 / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    }
    fn luminance(color: u32) -> f32 {
        0.2126 * channel(color >> 16) + 0.7152 * channel(color >> 8) + 0.0722 * channel(color)
    }
    let (first, second) = (luminance(first), luminance(second));
    let (high, low) = if first >= second {
        (first, second)
    } else {
        (second, first)
    };
    (high + 0.05) / (low + 0.05)
}

#[cfg(test)]
mod tests {
    use super::{ButtonKind, Canvas, Fonts, Rect, TextStyle, DARK, LIGHT, MIN_TARGET};

    fn canvas(pixels: &mut [u32], width: u32, height: u32, scale: f32) -> Canvas<'_> {
        Canvas::new(pixels, width, height, scale, LIGHT)
    }

    #[test]
    fn geist_uses_the_same_css_pixel_size_as_the_site() {
        use ab_glyph::Font;

        let fonts = Fonts::new();
        let mut pixel = [0u32; 1];
        let canvas = Canvas::new(&mut pixel, 1, 1, 1.0, LIGHT);
        let style = TextStyle::new(20.0, LIGHT.heading).weight(600);
        let units_per_em = fonts.semibold.units_per_em().unwrap();
        let expected_width = "Settings"
            .chars()
            .map(|ch| {
                let id = fonts.semibold.glyph_id(ch);
                fonts.semibold.h_advance_unscaled(id)
            })
            .sum::<f32>()
            * 20.0
            / units_per_em;
        assert!((canvas.text_width(&fonts, "Settings", style) - expected_width).abs() < 0.01);
        assert!((canvas.line_height(&fonts, style) - 26.0).abs() < 0.01);
        assert!((canvas.glyph_height(&fonts, style) - 26.0).abs() < 0.01);
    }

    #[test]
    fn fonts_have_real_antialiased_edges() {
        let fonts = Fonts::new();
        let (width, height) = (300, 80);
        let mut pixels = vec![LIGHT.background; (width * height) as usize];
        let mut canvas = canvas(&mut pixels, width, height, 1.5);
        canvas.clear();
        canvas.text(
            &fonts,
            "Settings",
            4.0,
            4.0,
            TextStyle::new(24.0, LIGHT.text),
        );
        assert!(pixels.iter().any(|pixel| *pixel != LIGHT.background));
        assert!(pixels
            .iter()
            .any(|pixel| { *pixel != LIGHT.background && *pixel != LIGHT.text && *pixel != 0 }));
    }

    #[test]
    fn a_control_never_needs_a_target_smaller_than_32_logical_pixels() {
        let rect = Rect::new(0.0, 0.0, MIN_TARGET, MIN_TARGET);
        assert!(rect.w >= MIN_TARGET && rect.h >= MIN_TARGET);
        assert!(rect.contains(31.9, 31.9));
        assert!(!rect.contains(32.0, 10.0));
    }

    #[test]
    fn switch_choices_and_buttons_show_their_state_and_focus() {
        let fonts = Fonts::new();
        let (width, height) = (500, 180);
        let mut pixels = vec![0; (width * height) as usize];
        let mut canvas = canvas(&mut pixels, width, height, 2.0);
        canvas.clear();
        canvas.switch(Rect::new(10.0, 10.0, 48.0, 32.0), true, false);
        canvas.switch(Rect::new(70.0, 10.0, 48.0, 32.0), false, true);
        canvas.choice(
            &fonts,
            Rect::new(10.0, 60.0, 190.0, 38.0),
            "30 minutes",
            true,
        );
        canvas.button(
            &fonts,
            Rect::new(220.0, 10.0, 120.0, 44.0),
            "Done",
            ButtonKind::Primary,
            false,
        );
        canvas.button(
            &fonts,
            Rect::new(220.0, 70.0, 120.0, 44.0),
            "Copy code",
            ButtonKind::Secondary,
            true,
        );
        assert!(pixels.contains(&LIGHT.primary));
        assert!(
            pixels.contains(&0x00FF_FFFF),
            "the switch draws its white thumb"
        );
        assert!(pixels.contains(&LIGHT.focus));
    }

    #[test]
    fn quiet_buttons_are_underlined_text_without_a_filled_box() {
        let fonts = Fonts::new();
        let (width, height) = (240usize, 90usize);
        let rect = Rect::new(20.0, 20.0, 180.0, 44.0);
        let style = TextStyle::new(13.0, LIGHT.heading).weight(500);
        let (line_h, text_w) = {
            let mut pixel = [0u32; 1];
            let canvas = Canvas::new(&mut pixel, 1, 1, 1.0, LIGHT);
            (
                canvas.glyph_height(&fonts, style),
                canvas.text_width(&fonts, "Cancel", style),
            )
        };
        let mut pixels = vec![LIGHT.background; width * height];
        let mut canvas = Canvas::new(&mut pixels, width as u32, height as u32, 1.0, LIGHT);
        canvas.clear();
        canvas.button(&fonts, rect, "Cancel", ButtonKind::Quiet, false);
        assert_eq!(pixels[22 * width + 22], LIGHT.background);
        let text_x = rect.x + (rect.w - text_w) / 2.0;
        let text_y = rect.y + (rect.h - line_h) / 2.0;
        let underline_y = (text_y + line_h + 1.0).round() as usize;
        let found = (text_x.floor() as usize..=(text_x + text_w).ceil() as usize).any(|x| {
            (underline_y.saturating_sub(1)..=underline_y + 1)
                .any(|y| pixels[y * width + x] != LIGHT.background)
        });
        assert!(found, "the quiet label has an underline");
    }

    #[test]
    fn the_dark_off_switch_has_a_visible_border() {
        // The web control border is #7e7c76 against the dark #15171a.
        assert_eq!(DARK.switch_off_border, 0x007E_7C76);
        let (width, height) = (80usize, 60usize);
        let mut pixels = vec![DARK.background; width * height];
        let mut canvas = Canvas::new(&mut pixels, width as u32, height as u32, 1.0, DARK);
        canvas.clear();
        canvas.switch(Rect::new(10.0, 10.0, 38.0, 22.0), false, false);
        assert_eq!(pixels[12 * width + 34], DARK.switch_off_border);
    }

    #[test]
    fn dark_theme_keeps_text_and_primary_button_distinct() {
        assert_ne!(DARK.background, DARK.text);
        assert_ne!(DARK.primary, DARK.primary_text);
        assert_ne!(DARK.background, LIGHT.background);
    }

    #[test]
    fn text_is_measured_and_shortened_to_the_space_available() {
        let fonts = Fonts::new();
        let mut pixels = vec![0; 400];
        let canvas = Canvas::new(&mut pixels, 20, 20, 1.0, LIGHT);
        let style = TextStyle::new(16.0, LIGHT.text);
        let short = canvas.fit_text(&fonts, "A very long account status line", style, 90.0);
        assert!(short.ends_with("..."));
        assert!(canvas.text_width(&fonts, &short, style) <= 90.0);
        let lines = canvas.wrap_text(&fonts, "one two three four", style, 70.0);
        assert!(lines.len() > 1);
        assert!(lines
            .iter()
            .all(|line| canvas.text_width(&fonts, line, style) <= 70.0));
    }
}
