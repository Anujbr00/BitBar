//! Shared drawing primitives and design tokens for the native Wayland surfaces.
//! Pixel buffers are premultiplied BGRA for Wayland `wl_shm::Format::Argb8888`
//! so rounded corners stay cleanly transparent and `Theme::glass` supports
//! real translucent compositor blur and Liquid Glass optical rim/dispersion effects.

use fontdue::Font;
use image::imageops::FilterType;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

pub type Color = [u8; 4];
pub const COVER_CACHE_SIZE: u32 = 160;

pub const fn bgra(r: u8, g: u8, b: u8) -> Color {
    [b, g, r, 255]
}
pub const fn bgra_a(r: u8, g: u8, b: u8, a: u8) -> Color {
    [b, g, r, a]
}

pub const ACCENT_FALLBACK: Color = bgra(0xC9, 0xC4, 0xB8);
pub const ACCENT_LIGHT_FALLBACK: Color = bgra(0x7E, 0x5F, 0x2A);
pub const ACCENT_GLASS_FALLBACK: Color = bgra(0xD8, 0xE2, 0xEE);

#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub background: Color,
    pub surface: Color,
    pub elevated: Color,
    pub hover: Color,
    pub selected: Color,
    pub border: Color,
    pub border_strong: Color,
    pub text: Color,
    pub text_dim: Color,
    pub text_muted: Color,
    pub accent: Color,
    pub accent_on: Color,
    pub error: Color,
    pub is_light: bool,
    pub is_glass: bool,
}

impl Theme {
    pub fn dark(accent: Color) -> Self {
        Self {
            background: bgra(0x16, 0x17, 0x1A),
            surface: bgra(0x1E, 0x20, 0x24),
            elevated: bgra(0x22, 0x24, 0x29),
            hover: bgra(0x26, 0x29, 0x2F),
            selected: bgra(0x2C, 0x30, 0x37),
            border: bgra(0x2C, 0x2F, 0x35),
            border_strong: bgra(0x3B, 0x3F, 0x47),
            text: bgra(0xE8, 0xE6, 0xE3),
            text_dim: bgra(0x8B, 0x8E, 0x94),
            text_muted: bgra(0x6D, 0x70, 0x77),
            accent,
            accent_on: bgra(0x1E, 0x20, 0x24),
            error: bgra(0xD9, 0x57, 0x3F),
            is_light: false,
            is_glass: false,
        }
    }

    pub fn light(accent: Color) -> Self {
        Self {
            background: bgra(0xE8, 0xE6, 0xE1),
            surface: bgra(0xFA, 0xF9, 0xF6),
            elevated: bgra(0xF2, 0xF0, 0xEB),
            hover: bgra(0xEF, 0xED, 0xE8),
            selected: bgra(0xEA, 0xE7, 0xE0),
            border: bgra(0xDC, 0xD9, 0xD2),
            border_strong: bgra(0xC2, 0xBE, 0xB5),
            text: bgra(0x1B, 0x1A, 0x18),
            text_dim: bgra(0x55, 0x52, 0x4C),
            text_muted: bgra(0x76, 0x72, 0x68),
            accent: clamp_for_light(accent),
            accent_on: bgra(0xFA, 0xF9, 0xF6),
            error: bgra(0xB2, 0x3A, 0x22),
            is_light: true,
            is_glass: false,
        }
    }

    /// Translucent Liquid Glass theme modeled after `MasterKPG/rust-glass`
    /// (`Surface::Glass`, `Material::THICK` / `BLOB` refraction, rim light & dispersion).
    pub fn glass(accent: Color) -> Self {
        let glass_accent = if accent == ACCENT_FALLBACK {
            ACCENT_GLASS_FALLBACK
        } else {
            accent
        };
        Self {
            background: bgra_a(0x14, 0x18, 0x22, 0x90),
            surface: bgra_a(0x18, 0x1C, 0x26, 0x88),
            elevated: bgra_a(0xFF, 0xFF, 0xFF, 0x22),
            hover: bgra_a(0xFF, 0xFF, 0xFF, 0x1A),
            selected: bgra_a(0xFF, 0xFF, 0xFF, 0x2E),
            border: bgra_a(0xFF, 0xFF, 0xFF, 0x38),
            border_strong: bgra_a(0xFF, 0xFF, 0xFF, 0x58),
            text: bgra(0xFA, 0xFB, 0xFD),
            text_dim: bgra_a(0xEB, 0xEF, 0xF7, 0xCC),
            text_muted: bgra_a(0xCE, 0xD7, 0xE6, 0x98),
            accent: glass_accent,
            accent_on: bgra(0x14, 0x18, 0x22),
            error: bgra(0xFF, 0x6B, 0x57),
            is_light: false,
            is_glass: true,
        }
    }

    pub fn from_name(name: &str, accent: Color) -> Self {
        match name {
            "light" => Self::light(accent),
            "glass" => Self::glass(accent),
            _ => Self::dark(accent),
        }
    }

    pub fn ghost_text(&self) -> Color {
        let alpha = if self.is_light { 140 } else { 115 };
        bgra_a(self.text[2], self.text[1], self.text[0], alpha)
    }
}

/// Choose a restrained accent from the most chromatic cover pixels. Flat, grayscale,
/// transparent, or unusable artwork uses the specified warm-neutral fallback.
pub fn accent_from_cover(rgba: Option<&[u8]>) -> Color {
    let Some(bytes) = rgba else {
        return ACCENT_FALLBACK;
    };
    let mut candidates = Vec::new();
    for pixel in bytes.as_chunks::<4>().0.iter().step_by(4) {
        if pixel[3] < 160 {
            continue;
        }
        let max = pixel[0].max(pixel[1]).max(pixel[2]);
        let min = pixel[0].min(pixel[1]).min(pixel[2]);
        let brightness = (max as u16 + min as u16) / 2;
        let saturation = max.saturating_sub(min);
        if saturation >= 28 && (36..=228).contains(&brightness) {
            candidates.push((saturation, [pixel[0], pixel[1], pixel[2]]));
        }
    }
    if candidates.len() < 8 {
        return ACCENT_FALLBACK;
    }
    candidates.sort_by_key(|c| std::cmp::Reverse(c.0));
    let take = (candidates.len() / 5).clamp(8, 256).min(candidates.len());
    let mut rgb = [0.0_f32; 3];
    for (_, sample) in candidates.iter().take(take) {
        for channel in 0..3 {
            rgb[channel] += sample[channel] as f32 / take as f32;
        }
    }
    let fallback_rgb = [0xC9 as f32, 0xC4 as f32, 0xB8 as f32];
    for channel in 0..3 {
        rgb[channel] = rgb[channel] * 0.78 + fallback_rgb[channel] * 0.22;
    }
    while relative_luminance(rgb) < 0.34 {
        for channel in &mut rgb {
            *channel = *channel * 0.82 + 255.0 * 0.18;
        }
    }
    bgra(
        rgb[0].round().clamp(0.0, 255.0) as u8,
        rgb[1].round().clamp(0.0, 255.0) as u8,
        rgb[2].round().clamp(0.0, 255.0) as u8,
    )
}

fn relative_luminance(rgb: [f32; 3]) -> f32 {
    let linear = |value: f32| {
        let channel = value / 255.0;
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(rgb[0]) + 0.7152 * linear(rgb[1]) + 0.0722 * linear(rgb[2])
}

/// Clamp any cover accent on light theme so contrast against `#FAF9F6` is at least 4.5:1
/// while keeping warm bronze (`#7E5F2A`) for the neutral fallback.
fn clamp_for_light(color: Color) -> Color {
    if color == ACCENT_FALLBACK {
        return ACCENT_LIGHT_FALLBACK;
    }
    let mut rgb = [color[2] as f32, color[1] as f32, color[0] as f32];
    let surface_l = relative_luminance([0xFA as f32, 0xF9 as f32, 0xF6 as f32]);
    for _ in 0..24 {
        let contrast = (surface_l + 0.05) / (relative_luminance(rgb) + 0.05);
        if contrast >= 5.0 {
            break;
        }
        for ch in &mut rgb {
            *ch *= 0.86;
        }
    }
    bgra(
        rgb[0].round().clamp(0.0, 255.0) as u8,
        rgb[1].round().clamp(0.0, 255.0) as u8,
        rgb[2].round().clamp(0.0, 255.0) as u8,
    )
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Search,
    Play,
    Pause,
    Previous,
    Next,
    Close,
    Terminal,
    Equalizer,
    Shuffle,
    Repeat,
    Volume,
    Note,
    Plus,
}

/// Composite straight-alpha BGRA color over premultiplied BGRA canvas pixel at `offset`.
#[inline]
pub fn blend_pixel(canvas: &mut [u8], offset: usize, color: Color) {
    let sa = color[3] as u32;
    if sa == 0 {
        return;
    }
    if sa == 255 {
        canvas[offset..offset + 4].copy_from_slice(&color);
        return;
    }
    let inv = 255 - sa;
    canvas[offset] = ((color[0] as u32 * sa + canvas[offset] as u32 * inv) / 255) as u8;
    canvas[offset + 1] = ((color[1] as u32 * sa + canvas[offset + 1] as u32 * inv) / 255) as u8;
    canvas[offset + 2] = ((color[2] as u32 * sa + canvas[offset + 2] as u32 * inv) / 255) as u8;
    canvas[offset + 3] = (sa + (canvas[offset + 3] as u32 * inv) / 255).min(255) as u8;
}

/// Borrowed BGRA pixel surface with vertical clip bounds for popup rendering.
pub struct Canvas<'a> {
    pub pixels: &'a mut [u8],
    pub width: usize,
    pub height: usize,
    pub clip_top: i32,
    pub clip_bottom: i32,
}

#[derive(Clone, Copy, Debug)]
pub struct DiscLayout {
    pub cx: i32,
    pub cy: i32,
    pub diameter: i32,
    pub groove_d: i32,
    pub hole_d: i32,
    pub angle_rad: f32,
}

impl<'a> Canvas<'a> {
    pub fn new(pixels: &'a mut [u8], width: usize, height: usize) -> Self {
        Self {
            pixels,
            width,
            height,
            clip_top: 0,
            clip_bottom: height as i32,
        }
    }

    pub fn clipped(&mut self, clip_top: i32, clip_bottom: i32) -> Canvas<'_> {
        Canvas {
            pixels: self.pixels,
            width: self.width,
            height: self.height,
            clip_top,
            clip_bottom,
        }
    }

    pub fn draw_icon(&mut self, x: i32, y: i32, size: i32, icon: Icon, color: Color) {
        if size < 4 {
            return;
        }
        let t = (size / 12).max(1);
        let left = x + size / 5;
        let right = x + size * 4 / 5;
        let top = y + size / 5;
        let bottom = y + size * 4 / 5;
        let mid = y + size / 2;
        match icon {
            Icon::Search => {
                let cx = x + size * 2 / 5;
                let cy = y + size * 2 / 5;
                let radius = size * 3 / 10;
                for py in (cy - radius)..=(cy + radius) {
                    for px in (cx - radius)..=(cx + radius) {
                        let d = (px - cx) * (px - cx) + (py - cy) * (py - cy);
                        if (radius - t).pow(2) <= d && d <= (radius + t).pow(2) {
                            self.fill_rect(px, py, t, t, color);
                        }
                    }
                }
                self.line(cx + radius / 2, cy + radius / 2, right, bottom, t, color);
            }
            Icon::Play => {
                let x0 = x + (size * 28) / 100;
                let x1 = x + (size * 80) / 100;
                let y0 = y + (size * 18) / 100;
                let y1 = y + (size * 82) / 100;
                let cy = (y0 + y1) as f32 / 2.0;
                let half_h = ((y1 - y0) as f32 / 2.0).max(1.0);
                let span_x = (x1 - x0).max(1) as f32;
                for py in y0..=y1 {
                    let frac = 1.0 - ((py as f32 - cy).abs() / half_h).min(1.0);
                    let row_end = x0 + (span_x * frac).round() as i32;
                    if row_end >= x0 {
                        self.fill_rect(x0, py, row_end - x0 + 1, 1, color);
                    }
                }
            }
            Icon::Pause => {
                let bar_w = (size / 6).max(t * 2);
                self.fill_rounded(x + size * 26 / 100, top, bar_w, bottom - top + 1, 1, color);
                self.fill_rounded(
                    x + size * 74 / 100 - bar_w,
                    top,
                    bar_w,
                    bottom - top + 1,
                    1,
                    color,
                );
            }
            Icon::Previous => {
                let bar_w = (size / 9).max(t);
                self.fill_rounded(x + size * 18 / 100, top, bar_w, bottom - top + 1, 1, color);
                let tx0 = x + size * 34 / 100;
                let tx1 = x + size * 84 / 100;
                let cy = (top + bottom) as f32 / 2.0;
                let half_h = ((bottom - top) as f32 / 2.0).max(1.0);
                let span = (tx1 - tx0).max(1) as f32;
                for py in top..=bottom {
                    let frac = 1.0 - ((py as f32 - cy).abs() / half_h).min(1.0);
                    let row_start = tx1 - (span * frac).round() as i32;
                    self.fill_rect(row_start, py, tx1 - row_start + 1, 1, color);
                }
            }
            Icon::Next => {
                let bar_w = (size / 9).max(t);
                self.fill_rounded(
                    x + size * 82 / 100 - bar_w,
                    top,
                    bar_w,
                    bottom - top + 1,
                    1,
                    color,
                );
                let tx0 = x + size * 16 / 100;
                let tx1 = x + size * 66 / 100;
                let cy = (top + bottom) as f32 / 2.0;
                let half_h = ((bottom - top) as f32 / 2.0).max(1.0);
                let span = (tx1 - tx0).max(1) as f32;
                for py in top..=bottom {
                    let frac = 1.0 - ((py as f32 - cy).abs() / half_h).min(1.0);
                    let row_end = tx0 + (span * frac).round() as i32;
                    self.fill_rect(tx0, py, row_end - tx0 + 1, 1, color);
                }
            }
            Icon::Close => {
                self.line(left, top, right, bottom, t, color);
                self.line(right, top, left, bottom, t, color);
            }
            Icon::Plus => {
                let cx = x + size / 2;
                let cy = y + size / 2;
                let arm = (size * 3 / 10).max(2);
                let th = (size / 9).max(1);
                self.fill_rect(cx - arm, cy - th / 2, arm * 2 + 1, th, color);
                self.fill_rect(cx - th / 2, cy - arm, th, arm * 2 + 1, color);
            }
            Icon::Terminal => {
                self.line(left, top, x + size / 2, mid, t, color);
                self.line(x + size / 2, mid, left, bottom, t, color);
                self.line(x + size * 3 / 5, bottom, right, bottom, t, color);
            }
            Icon::Equalizer => {
                for (index, knob_y) in [top + size / 5, bottom - size / 5, mid]
                    .into_iter()
                    .enumerate()
                {
                    let bar_x = x + size / 4 + index as i32 * size / 4;
                    self.line(bar_x, top, bar_x, bottom, t, color);
                    self.fill_rect(bar_x - t, knob_y - t, t * 3, t * 3, color);
                }
            }
            Icon::Shuffle => {
                self.line(left, top, x + size * 3 / 5, bottom, t, color);
                self.line(left, bottom, x + size * 3 / 5, top, t, color);
                self.line(x + size * 3 / 5, top, right, top, t, color);
                self.line(x + size * 3 / 5, bottom, right, bottom, t, color);
                self.line(right - size / 5, top - t, right, top, t, color);
                self.line(right - size / 5, top + t, right, top, t, color);
                self.line(right - size / 5, bottom - t, right, bottom, t, color);
                self.line(right - size / 5, bottom + t, right, bottom, t, color);
            }
            Icon::Repeat => {
                self.line(left, top, right, top, t, color);
                self.line(right, top, right, mid - t, t, color);
                self.line(right, mid - t, right - size / 5, mid - size / 4, t, color);
                self.line(left, bottom, right, bottom, t, color);
                self.line(left, mid + t, left, bottom, t, color);
                self.line(left, mid + t, left + size / 5, mid + size / 4, t, color);
            }
            Icon::Volume => {
                self.fill_rect(left, y + size * 2 / 5, t * 2, size / 5, color);
                self.line(
                    left + t * 2,
                    y + size * 2 / 5,
                    x + size * 3 / 5,
                    top,
                    t,
                    color,
                );
                self.line(x + size * 3 / 5, top, x + size * 3 / 5, bottom, t, color);
                self.line(
                    x + size * 3 / 5,
                    bottom,
                    left + t * 2,
                    y + size * 3 / 5,
                    t,
                    color,
                );
                self.line(x + size * 2 / 3, y + size / 3, right, mid, t, color);
                self.line(right, mid, x + size * 2 / 3, y + size * 2 / 3, t, color);
            }
            Icon::Note => {
                self.line(
                    x + size * 3 / 5,
                    top,
                    x + size * 3 / 5,
                    y + size * 3 / 5,
                    t,
                    color,
                );
                self.line(x + size * 3 / 5, top, right, y + size / 4, t, color);
                self.line(right, y + size / 4, right, y + size * 3 / 5, t, color);
                self.fill_rounded(left, y + size * 3 / 5, size / 3, size / 5, size / 10, color);
                self.fill_rounded(
                    x + size / 2,
                    y + size * 3 / 5,
                    size / 3,
                    size / 5,
                    size / 10,
                    color,
                );
            }
        }
    }

    fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, thickness: i32, color: Color) {
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut error = dx + dy;
        let (mut x, mut y) = (x0, y0);
        loop {
            self.fill_rect(x, y, thickness, thickness, color);
            if x == x1 && y == y1 {
                break;
            }
            let twice = 2 * error;
            if twice >= dy {
                error += dy;
                x += sx;
            }
            if twice <= dx {
                error += dx;
                y += sy;
            }
        }
    }

    pub fn draw_text(
        &mut self,
        font: &Font,
        text: &str,
        pos: (i32, i32),
        size: f32,
        color: Color,
        max_width: i32,
    ) {
        let (x, baseline) = pos;
        if max_width <= 0 || color[3] == 0 {
            return;
        }
        let min_y = self.clip_top.max(0);
        let max_y = self.clip_bottom.min(self.height as i32);
        if min_y >= max_y {
            return;
        }
        let mut pen = x as f32;
        let color_alpha = color[3] as u32;
        for ch in text.chars() {
            let metrics = font.metrics(ch, size);
            if pen - x as f32 + metrics.advance_width * 0.4 > max_width as f32 {
                break;
            }
            let (metrics, bitmap) = font.rasterize(ch, size);
            let left = pen as i32 + metrics.xmin;
            let top = baseline - metrics.ymin - metrics.height as i32;
            for gy in 0..metrics.height {
                let py = top + gy as i32;
                if py < min_y || py >= max_y {
                    continue;
                }
                for gx in 0..metrics.width {
                    let px = left + gx as i32;
                    if px < 0 || px >= self.width as i32 {
                        continue;
                    }
                    let glyph_alpha = bitmap[gy * metrics.width + gx] as u32;
                    if glyph_alpha == 0 {
                        continue;
                    }
                    let sa = (glyph_alpha * color_alpha) / 255;
                    if sa == 0 {
                        continue;
                    }
                    let inv = 255 - sa;
                    let offset = (py as usize * self.width + px as usize) * 4;
                    for channel in 0..3 {
                        self.pixels[offset + channel] = ((color[channel] as u32 * sa
                            + self.pixels[offset + channel] as u32 * inv)
                            / 255) as u8;
                    }
                    self.pixels[offset + 3] =
                        (sa + (self.pixels[offset + 3] as u32 * inv) / 255).min(255) as u8;
                }
            }
            pen += metrics.advance_width;
        }
    }

    /// Draw text with single-line ellipsis (`…`) when overflowing `max_width`.
    pub fn draw_text_ellipsis(
        &mut self,
        font: &Font,
        text: &str,
        pos: (i32, i32),
        size: f32,
        color: Color,
        max_width: i32,
    ) {
        if max_width <= 0 || text.is_empty() {
            return;
        }
        if text_width(font, text, size) <= max_width as f32 {
            self.draw_text(font, text, pos, size, color, max_width);
            return;
        }
        let ell_w = text_width(font, "…", size);
        let budget = (max_width as f32 - ell_w).max(0.0);
        let mut end = 0usize;
        let mut acc = 0.0_f32;
        for (idx, ch) in text.char_indices() {
            let w = font.metrics(ch, size).advance_width;
            if acc + w > budget {
                break;
            }
            acc += w;
            end = idx + ch.len_utf8();
        }
        let mut truncated = text[..end].trim_end().to_owned();
        truncated.push('…');
        self.draw_text(font, &truncated, pos, size, color, max_width + 4);
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: Color) {
        if color[3] == 0 {
            return;
        }
        let x0 = x.max(0);
        let y0 = y.max(self.clip_top).max(0);
        let x1 = (x + w).min(self.width as i32);
        let y1 = (y + h).min(self.clip_bottom).min(self.height as i32);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        if color[3] == 255 {
            for py in y0..y1 {
                for px in x0..x1 {
                    let offset = (py as usize * self.width + px as usize) * 4;
                    self.pixels[offset..offset + 4].copy_from_slice(&color);
                }
            }
        } else {
            for py in y0..y1 {
                for px in x0..x1 {
                    blend_pixel(
                        self.pixels,
                        (py as usize * self.width + px as usize) * 4,
                        color,
                    );
                }
            }
        }
    }

    pub fn fill_rounded(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, color: Color) {
        if w <= 0 || h <= 0 || color[3] == 0 {
            return;
        }
        let radius = radius.clamp(0, w.min(h) / 2);
        for row in 0..h {
            let py = y + row;
            if py < self.clip_top || py >= self.clip_bottom {
                continue;
            }
            let inset = rounded_inset(row, h, radius);
            self.fill_rect(x + inset, py, w - 2 * inset, 1, color);
        }
    }

    pub fn stroke_rounded(
        &mut self,
        rect: (i32, i32, i32, i32),
        radius: i32,
        thickness: i32,
        color: Color,
    ) {
        let (x, y, w, h) = rect;
        if w <= 0 || h <= 0 || thickness <= 0 || color[3] == 0 {
            return;
        }
        if thickness >= (w.min(h) + 1) / 2 {
            return self.fill_rounded(x, y, w, h, radius, color);
        }
        let radius = radius.clamp(0, w.min(h) / 2);
        let inner_radius = (radius - thickness).max(0);
        for row in 0..h {
            let py = y + row;
            if py < self.clip_top || py >= self.clip_bottom {
                continue;
            }
            let outer = rounded_inset(row, h, radius);
            if row < thickness || row >= h - thickness {
                self.fill_rect(x + outer, py, w - 2 * outer, 1, color);
            } else {
                let inner =
                    thickness + rounded_inset(row - thickness, h - 2 * thickness, inner_radius);
                self.fill_rect(x + outer, py, inner - outer, 1, color);
                self.fill_rect(x + w - inner, py, inner - outer, 1, color);
            }
        }
    }

    /// Render a surface panel frame: rounded `surface` fill + subtle Liquid Glass optical
    /// edge refraction/dispersion/rim pass when `theme.is_glass` is true, cached per size/theme.
    pub fn draw_panel_frame(
        &mut self,
        radius: i32,
        border_w: i32,
        theme: &Theme,
        cover: Option<&[u8]>,
    ) {
        let key = PanelCacheKey {
            width: self.width,
            height: self.height,
            radius,
            border_w,
            is_light: theme.is_light,
            is_glass: theme.is_glass,
            surface: theme.surface,
            border: theme.border,
            accent: theme.accent,
            has_cover: cover.is_some(),
        };
        if let Ok(guard) = panel_cache().lock() {
            if let Some((cached_key, bytes)) = guard.as_ref() {
                if cached_key == &key && bytes.len() == self.pixels.len() {
                    self.pixels.copy_from_slice(bytes);
                    return;
                }
            }
        }
        self.pixels.fill(0);
        let w = self.width as i32;
        let h = self.height as i32;
        if theme.is_glass {
            self.draw_liquid_glass_panel(radius, border_w, theme, cover);
        } else {
            self.fill_rounded(0, 0, w, h, radius, theme.surface);
            if !theme.is_light && w > radius * 2 {
                self.fill_rect(
                    radius.max(2),
                    border_w,
                    w - 2 * radius.max(2),
                    1,
                    bgra_a(255, 255, 255, 13),
                );
            }
            self.stroke_rounded((0, 0, w, h), radius, border_w, theme.border);
        }
        if let Ok(mut guard) = panel_cache().lock() {
            *guard = Some((key, self.pixels.to_vec()));
        }
    }

    /// Liquid Glass panel renderer following `MasterKPG/rust-glass` optical parameters:
    /// translucent dark/cool obsidian base, cover-tinted refraction sheen, chromatic
    /// edge dispersion near curved corners, bright directional top-left rim light, and crisp border.
    fn draw_liquid_glass_panel(
        &mut self,
        radius: i32,
        border_w: i32,
        theme: &Theme,
        cover: Option<&[u8]>,
    ) {
        let w = self.width as i32;
        let h = self.height as i32;
        let r = radius.clamp(0, w.min(h) / 2);
        let accent_r = theme.accent[2] as f32;
        let accent_g = theme.accent[1] as f32;
        let accent_b = theme.accent[0] as f32;
        let base_r = theme.surface[2] as f32;
        let base_g = theme.surface[1] as f32;
        let base_b = theme.surface[0] as f32;
        let base_a = theme.surface[3] as f32;
        let has_cover = cover.is_some();

        for row in 0..h {
            let inset = rounded_inset(row, h, r);
            let row_t = row as f32 / (h.max(1) as f32);
            let top_sheen = ((1.0 - row_t * 2.2).max(0.0)).powf(2.0) * 34.0;
            let cover_glow = if has_cover {
                ((1.0 - (row_t - 0.18).abs() * 2.2).max(0.0)) * 0.18
            } else {
                0.08 * (1.0 - row_t)
            };
            for px in inset..(w - inset) {
                let col_t = px as f32 / (w.max(1) as f32);
                let diag = (1.0 - (col_t * 0.65 + row_t * 0.35)).clamp(0.0, 1.0);
                let tint_r =
                    base_r * (1.0 - cover_glow) + accent_r * cover_glow + top_sheen + diag * 14.0;
                let tint_g =
                    base_g * (1.0 - cover_glow) + accent_g * cover_glow + top_sheen + diag * 16.0;
                let tint_b =
                    base_b * (1.0 - cover_glow) + accent_b * cover_glow + top_sheen + diag * 22.0;
                let a = (base_a + top_sheen * 0.4).min(176.0) as u8;
                let c = bgra_a(
                    tint_r.round().clamp(0.0, 255.0) as u8,
                    tint_g.round().clamp(0.0, 255.0) as u8,
                    tint_b.round().clamp(0.0, 255.0) as u8,
                    a,
                );
                blend_pixel(
                    self.pixels,
                    (row as usize * self.width + px as usize) * 4,
                    c,
                );
            }
        }

        let inner_rim = (border_w + 1).max(2);
        for row in 0..h {
            let outer = rounded_inset(row, h, r);
            let top_bias = 1.0 - (row as f32 / h.max(1) as f32);
            let is_corner_band = row < r || row >= h - r;
            let left_bound = (outer + inner_rim).min(w / 2);
            let right_bound = (w - outer - inner_rim).max(w / 2);
            let spans = if row < inner_rim || row >= h - inner_rim {
                vec![(outer, w - outer)]
            } else {
                vec![(outer, left_bound), (right_bound, w - outer)]
            };
            for (sx, ex) in spans {
                for px in sx..ex {
                    let left_bias = 1.0 - (px as f32 / w.max(1) as f32);
                    let rim_strength =
                        (0.36 + 0.58 * (top_bias * 0.65 + left_bias * 0.35)).clamp(0.26, 0.94);
                    let alpha = (rim_strength * 135.0).round() as u8;
                    let (dr, dg, db) = if is_corner_band && top_bias > 0.5 {
                        (222, 245, 255)
                    } else if is_corner_band {
                        (255, 232, 224)
                    } else {
                        (244, 248, 255)
                    };
                    blend_pixel(
                        self.pixels,
                        (row as usize * self.width + px as usize) * 4,
                        bgra_a(dr, dg, db, alpha),
                    );
                }
            }
        }
        self.stroke_rounded((0, 0, w, h), r, border_w.max(1), bgra_a(255, 255, 255, 76));
    }

    pub fn draw_cover(
        &mut self,
        pos: (i32, i32),
        size: i32,
        radius: i32,
        opacity: u8,
        rgba: &[u8],
    ) {
        let (x, y) = pos;
        if rgba.len() != (COVER_CACHE_SIZE * COVER_CACHE_SIZE * 4) as usize
            || size <= 0
            || opacity == 0
        {
            return;
        }
        let key = (bytes_hash(rgba), size);
        let resized = {
            let mut cache = resized_cover_cache().lock().ok();
            if let Some(ref mut map) = cache {
                if let Some(hit) = map.get(&key) {
                    hit.clone()
                } else {
                    let Some(source) = image::RgbaImage::from_raw(
                        COVER_CACHE_SIZE,
                        COVER_CACHE_SIZE,
                        rgba.to_vec(),
                    ) else {
                        return;
                    };
                    let out = image::imageops::resize(
                        &source,
                        size as u32,
                        size as u32,
                        FilterType::Triangle,
                    )
                    .into_raw();
                    if map.len() >= 96 {
                        map.clear();
                    }
                    map.insert(key, out.clone());
                    out
                }
            } else {
                let Some(source) =
                    image::RgbaImage::from_raw(COVER_CACHE_SIZE, COVER_CACHE_SIZE, rgba.to_vec())
                else {
                    return;
                };
                image::imageops::resize(&source, size as u32, size as u32, FilterType::Triangle)
                    .into_raw()
            }
        };
        let r = radius.clamp(0, size / 2);
        let stride = size as usize;
        for row in 0..size {
            let py = y + row;
            if py < self.clip_top || py >= self.clip_bottom || py < 0 || py >= self.height as i32 {
                continue;
            }
            let inset = if r > 0 {
                rounded_inset(row, size, r)
            } else {
                0
            };
            for col in inset..(size - inset) {
                let px = x + col;
                if px < 0 || px >= self.width as i32 {
                    continue;
                }
                let src_i = (row as usize * stride + col as usize) * 4;
                let eff_a = ((resized[src_i + 3] as u32 * opacity as u32) / 255) as u8;
                blend_pixel(
                    self.pixels,
                    (py as usize * self.width + px as usize) * 4,
                    bgra_a(
                        resized[src_i],
                        resized[src_i + 1],
                        resized[src_i + 2],
                        eff_a,
                    ),
                );
            }
        }
    }

    /// Render the circular rotating vinyl disc artwork with static groove ring and center hole
    /// per DESIGN.md Section 5.5 (120px disc, 44px 55% groove ring, 14px surface hole).
    pub fn draw_disc_cover(
        &mut self,
        disc: DiscLayout,
        rgba: Option<&[u8]>,
        fallback_initials: &str,
        mono_font: &Font,
        scale: f32,
        theme: &Theme,
    ) {
        let radius = disc.diameter as f32 / 2.0;
        let r_sq = radius * radius;
        let hole_r = disc.hole_d as f32 / 2.0;
        let groove_r = disc.groove_d as f32 / 2.0;
        let left = disc.cx - disc.diameter / 2;
        let top = disc.cy - disc.diameter / 2;

        self.fill_rounded(
            left,
            top,
            disc.diameter,
            disc.diameter,
            disc.diameter / 2,
            theme.elevated,
        );

        if let Some(bytes) =
            rgba.filter(|b| b.len() == (COVER_CACHE_SIZE * COVER_CACHE_SIZE * 4) as usize)
        {
            let cos_a = disc.angle_rad.cos();
            let sin_a = disc.angle_rad.sin();
            // Scale cover so corners never expose inside circle (`sqrt(2)` overscale = ~172/120).
            let span = disc.diameter as f32 * 1.15;
            let tex_scale = (COVER_CACHE_SIZE as f32) / span;
            let half_tex = COVER_CACHE_SIZE as f32 * 0.5;
            for py in (top.max(0))..(top + disc.diameter).min(self.height as i32) {
                let dy = (py - disc.cy) as f32 + 0.5;
                for px in (left.max(0))..(left + disc.diameter).min(self.width as i32) {
                    let dx = (px - disc.cx) as f32 + 0.5;
                    let dist_sq = dx * dx + dy * dy;
                    if dist_sq > r_sq {
                        continue;
                    }
                    let rx = dx * cos_a + dy * sin_a;
                    let ry = -dx * sin_a + dy * cos_a;
                    let sx = (rx * tex_scale + half_tex).clamp(0.0, (COVER_CACHE_SIZE - 1) as f32)
                        as usize;
                    let sy = (ry * tex_scale + half_tex).clamp(0.0, (COVER_CACHE_SIZE - 1) as f32)
                        as usize;
                    let idx = (sy * COVER_CACHE_SIZE as usize + sx) * 4;
                    let edge_alpha = if dist_sq > (radius - 1.0).powi(2) {
                        ((radius - dist_sq.sqrt()).clamp(0.0, 1.0) * 255.0).round() as u8
                    } else {
                        255
                    };
                    let c = bgra_a(bytes[idx], bytes[idx + 1], bytes[idx + 2], edge_alpha);
                    blend_pixel(self.pixels, (py as usize * self.width + px as usize) * 4, c);
                }
            }
        } else {
            let label_w = text_width(mono_font, fallback_initials, 22.0 * scale) as i32;
            self.draw_text(
                mono_font,
                fallback_initials,
                (disc.cx - label_w / 2, disc.cy - (disc.diameter / 5)),
                22.0 * scale,
                theme.accent,
                disc.diameter - 16,
            );
        }

        let groove_color = bgra_a(
            theme.border_strong[2],
            theme.border_strong[1],
            theme.border_strong[0],
            140,
        );
        self.stroke_ring_aa(
            disc.cx as f32,
            disc.cy as f32,
            groove_r,
            scale.max(1.0),
            groove_color,
        );
        self.stroke_rounded(
            (left, top, disc.diameter, disc.diameter),
            disc.diameter / 2,
            (scale.round() as i32).max(1),
            theme.border,
        );
        self.fill_rounded(
            disc.cx - disc.hole_d / 2,
            disc.cy - disc.hole_d / 2,
            disc.hole_d,
            disc.hole_d,
            disc.hole_d / 2,
            theme.surface,
        );
        self.stroke_ring_aa(
            disc.cx as f32,
            disc.cy as f32,
            hole_r,
            scale.max(1.0),
            theme.border_strong,
        );
    }

    fn stroke_ring_aa(&mut self, cx: f32, cy: f32, radius: f32, thickness: f32, color: Color) {
        let reach = (radius + thickness + 2.0).ceil() as i32;
        let x0 = (cx as i32 - reach).max(0);
        let x1 = (cx as i32 + reach).min(self.width as i32 - 1);
        let y0 = (cy as i32 - reach).max(0);
        let y1 = (cy as i32 + reach).min(self.height as i32 - 1);
        let half_t = thickness * 0.5;
        for py in y0..=y1 {
            let dy = py as f32 + 0.5 - cy;
            for px in x0..=x1 {
                let dx = px as f32 + 0.5 - cx;
                let dist = (dx * dx + dy * dy).sqrt();
                let delta = (dist - radius).abs();
                if delta <= half_t + 0.75 {
                    let cov = (1.0 - (delta - half_t).max(0.0) / 0.75).clamp(0.0, 1.0);
                    let alpha = ((cov * color[3] as f32).round()) as u8;
                    if alpha > 0 {
                        blend_pixel(
                            self.pixels,
                            (py as usize * self.width + px as usize) * 4,
                            bgra_a(color[2], color[1], color[0], alpha),
                        );
                    }
                }
            }
        }
    }
}

pub fn scaled_dimension(logical: u32, scale_120: u32) -> u32 {
    (u64::from(logical) * u64::from(scale_120.max(1)))
        .div_ceil(120)
        .max(1) as u32
}

pub fn initials(title: &str) -> String {
    let mut chars = title
        .split_whitespace()
        .filter_map(|word| word.chars().next());
    let first = chars.next().unwrap_or('B');
    let second = chars.next().unwrap_or(first);
    format!(
        "{}{}",
        first.to_ascii_uppercase(),
        second.to_ascii_uppercase()
    )
}

pub fn format_clock(seconds: f64) -> String {
    let total = if seconds.is_finite() {
        seconds.max(0.0) as u64
    } else {
        0
    };
    format!("{}:{:02}", total / 60, total % 60)
}

pub fn text_width(font: &Font, text: &str, size: f32) -> f32 {
    text.chars()
        .map(|ch| font.metrics(ch, size).advance_width)
        .sum()
}

/// Horizontal inset of a rounded rectangle at the center of a pixel row.
fn rounded_inset(row: i32, h: i32, radius: i32) -> i32 {
    let distance = row.min(h - row - 1);
    if distance >= radius {
        return 0;
    }
    let r = f64::from(radius);
    let dy = r - f64::from(distance) - 0.5;
    (r - (r * r - dy * dy).sqrt() - 0.5).ceil().max(0.0) as i32
}

#[derive(Clone, PartialEq, Eq)]
struct PanelCacheKey {
    width: usize,
    height: usize,
    radius: i32,
    border_w: i32,
    is_light: bool,
    is_glass: bool,
    surface: Color,
    border: Color,
    accent: Color,
    has_cover: bool,
}

type PanelCache = Mutex<Option<(PanelCacheKey, Vec<u8>)>>;
type CoverCache = Mutex<HashMap<(u64, i32), Vec<u8>>>;

fn panel_cache() -> &'static PanelCache {
    static CACHE: OnceLock<PanelCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn bytes_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes.iter().step_by(3) {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn resized_cover_cache() -> &'static CoverCache {
    static CACHE: OnceLock<CoverCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

#[cfg(test)]
mod tests {
    use super::{accent_from_cover, Canvas, Theme, ACCENT_FALLBACK, ACCENT_LIGHT_FALLBACK};

    #[test]
    fn fully_rounded_stroke_draws_a_ring_without_filling_its_center() {
        let mut pixels = vec![0; 34 * 34 * 4];
        Canvas::new(&mut pixels, 34, 34).stroke_rounded((0, 0, 34, 34), 17, 1, ACCENT_FALLBACK);
        let alpha = |x: usize, y: usize| pixels[(y * 34 + x) * 4 + 3];
        assert_eq!(alpha(17, 0), 255);
        assert_eq!(alpha(0, 17), 255);
        assert_eq!(alpha(17, 17), 0);
        assert_eq!(alpha(0, 0), 0);
        assert!((1..16).any(|y| (1..16).any(|x| alpha(x, y) == 255)));
    }

    #[test]
    fn grayscale_art_uses_the_warm_neutral_fallback() {
        let pixels = vec![96_u8; 96 * 96 * 4];
        assert_eq!(accent_from_cover(Some(&pixels)), ACCENT_FALLBACK);
        assert_eq!(accent_from_cover(None), ACCENT_FALLBACK);
        assert_eq!(Theme::light(ACCENT_FALLBACK).accent, ACCENT_LIGHT_FALLBACK);
    }

    #[test]
    fn saturated_art_produces_a_readable_cover_accent() {
        let mut pixels = Vec::with_capacity(96 * 96 * 4);
        for _ in 0..96 * 96 {
            pixels.extend_from_slice(&[220, 70, 50, 255]);
        }
        let accent = accent_from_cover(Some(&pixels));
        assert_ne!(accent, ACCENT_FALLBACK);
        assert_ne!(accent, [50, 70, 220, 255]);
        assert_ne!(Theme::dark(accent).background, Theme::dark(accent).accent);
        assert!(Theme::glass(accent).is_glass);
    }
}
