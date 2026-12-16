//! Shared drawing primitives and design tokens for the native Wayland surfaces.
//! Pixel colors are BGRA because the layer-shell buffers use ARGB8888 on little-endian Linux.

use fontdue::Font;
use image::imageops::FilterType;

pub type Color = [u8; 4];
pub const COVER_CACHE_SIZE: u32 = 96;

const fn bgra(r: u8, g: u8, b: u8) -> Color { [b, g, r, 255] }

pub const ACCENT_FALLBACK: Color = bgra(0xC9, 0xC4, 0xB8);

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
    pub error: Color,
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
            error: bgra(0xD9, 0x57, 0x3F),
        }
    }

    pub fn light(accent: Color) -> Self {
        Self {
            background: bgra(0xF3, 0xF4, 0xF6),
            surface: bgra(0xFF, 0xFF, 0xFF),
            elevated: bgra(0xF8, 0xF9, 0xFA),
            hover: bgra(0xEA, 0xEC, 0xEF),
            selected: bgra(0xE2, 0xE5, 0xEA),
            border: bgra(0xD5, 0xD8, 0xDF),
            border_strong: bgra(0xB7, 0xBC, 0xC6),
            text: bgra(0x16, 0x18, 0x1D),
            text_dim: bgra(0x62, 0x67, 0x73),
            text_muted: bgra(0x8B, 0x8E, 0x94),
            accent: darken_for_light(accent),
            error: bgra(0xD9, 0x57, 0x3F),
        }
    }
}

/// Choose a restrained accent from the most chromatic cover pixels. Flat, grayscale,
/// transparent, or unusable artwork uses the specified warm-neutral fallback.
pub fn accent_from_cover(rgba: Option<&[u8]>) -> Color {
    let Some(bytes) = rgba else { return ACCENT_FALLBACK; };
    let mut candidates = Vec::new();
    for pixel in bytes.chunks_exact(4).step_by(4) {
        if pixel[3] < 160 { continue; }
        let max = pixel[0].max(pixel[1]).max(pixel[2]);
        let min = pixel[0].min(pixel[1]).min(pixel[2]);
        let brightness = (max as u16 + min as u16) / 2;
        let saturation = max.saturating_sub(min);
        if saturation >= 28 && (36..=228).contains(&brightness) {
            candidates.push((saturation, [pixel[0], pixel[1], pixel[2]]));
        }
    }
    if candidates.len() < 8 { return ACCENT_FALLBACK; }
    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    let take = (candidates.len() / 5).clamp(8, 256).min(candidates.len());
    let mut rgb = [0.0_f32; 3];
    for (_, sample) in candidates.iter().take(take) {
        for channel in 0..3 { rgb[channel] += sample[channel] as f32 / take as f32; }
    }
    // Blend a little toward the token fallback so varied covers produce calm accents.
    let fallback_rgb = [0xC9 as f32, 0xC4 as f32, 0xB8 as f32];
    for channel in 0..3 { rgb[channel] = rgb[channel] * 0.78 + fallback_rgb[channel] * 0.22; }
    while relative_luminance(rgb) < 0.34 {
        for channel in &mut rgb { *channel = *channel * 0.82 + 255.0 * 0.18; }
    }
    bgra(rgb[0].round().clamp(0.0, 255.0) as u8, rgb[1].round().clamp(0.0, 255.0) as u8, rgb[2].round().clamp(0.0, 255.0) as u8)
}

fn relative_luminance(rgb: [f32; 3]) -> f32 {
    let linear = |value: f32| {
        let channel = value / 255.0;
        if channel <= 0.04045 { channel / 12.92 } else { ((channel + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * linear(rgb[0]) + 0.7152 * linear(rgb[1]) + 0.0722 * linear(rgb[2])
}

fn darken_for_light(color: Color) -> Color {
    let factor = 0.72;
    bgra((color[2] as f32 * factor) as u8, (color[1] as f32 * factor) as u8, (color[0] as f32 * factor) as u8)
}

#[allow(dead_code)] // Additional transport icons are used by the Phase 6 mini-player refresh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon { Search, Play, Pause, Previous, Next, Close, Terminal, Equalizer, Shuffle, Repeat, Volume, Note }

/// Paint a monochrome vector icon into the high-resolution BGRA surface buffer.
pub fn draw_icon(canvas: &mut [u8], width: usize, height: usize, x: i32, y: i32, size: i32, icon: Icon, color: Color) {
    if size < 4 { return; }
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
                        fill_rect(canvas, width, height, px, py, t, t, color);
                    }
                }
            }
            line(canvas, width, height, cx + radius / 2, cy + radius / 2, right, bottom, t, color);
        }
        Icon::Play => {
            line(canvas, width, height, left, top, right, mid, t, color);
            line(canvas, width, height, right, mid, left, bottom, t, color);
            line(canvas, width, height, left, bottom, left, top, t, color);
        }
        Icon::Pause => {
            fill_rect(canvas, width, height, x + size / 3, top, t * 2, bottom - top, color);
            fill_rect(canvas, width, height, x + size * 2 / 3 - t, top, t * 2, bottom - top, color);
        }
        Icon::Previous => {
            line(canvas, width, height, x + size / 4, top, x + size / 4, bottom, t, color);
            line(canvas, width, height, right, top, x + size / 2, mid, t, color);
            line(canvas, width, height, x + size / 2, mid, right, bottom, t, color);
        }
        Icon::Next => {
            line(canvas, width, height, right, top, right, bottom, t, color);
            line(canvas, width, height, x + size / 4, top, x + size * 3 / 5, mid, t, color);
            line(canvas, width, height, x + size * 3 / 5, mid, x + size / 4, bottom, t, color);
        }
        Icon::Close => {
            line(canvas, width, height, left, top, right, bottom, t, color);
            line(canvas, width, height, right, top, left, bottom, t, color);
        }
        Icon::Terminal => {
            line(canvas, width, height, left, top, x + size / 2, mid, t, color);
            line(canvas, width, height, x + size / 2, mid, left, bottom, t, color);
            line(canvas, width, height, x + size * 3 / 5, bottom, right, bottom, t, color);
        }
        Icon::Equalizer => {
            for (index, knob_y) in [top + size / 5, bottom - size / 5, mid].into_iter().enumerate() {
                let bar_x = x + size / 4 + index as i32 * size / 4;
                line(canvas, width, height, bar_x, top, bar_x, bottom, t, color);
                fill_rect(canvas, width, height, bar_x - t, knob_y - t, t * 3, t * 3, color);
            }
        }
        Icon::Shuffle => {
            line(canvas, width, height, left, top, x + size * 3 / 5, bottom, t, color);
            line(canvas, width, height, left, bottom, x + size * 3 / 5, top, t, color);
            line(canvas, width, height, x + size * 3 / 5, top, right, top, t, color);
            line(canvas, width, height, x + size * 3 / 5, bottom, right, bottom, t, color);
            line(canvas, width, height, right - size / 5, top - t, right, top, t, color);
            line(canvas, width, height, right - size / 5, top + t, right, top, t, color);
            line(canvas, width, height, right - size / 5, bottom - t, right, bottom, t, color);
            line(canvas, width, height, right - size / 5, bottom + t, right, bottom, t, color);
        }
        Icon::Repeat => {
            line(canvas, width, height, left, top, right, top, t, color);
            line(canvas, width, height, right, top, right, mid - t, t, color);
            line(canvas, width, height, right, mid - t, right - size / 5, mid - size / 4, t, color);
            line(canvas, width, height, left, bottom, right, bottom, t, color);
            line(canvas, width, height, left, mid + t, left, bottom, t, color);
            line(canvas, width, height, left, mid + t, left + size / 5, mid + size / 4, t, color);
        }
        Icon::Volume => {
            fill_rect(canvas, width, height, left, y + size * 2 / 5, t * 2, size / 5, color);
            line(canvas, width, height, left + t * 2, y + size * 2 / 5, x + size * 3 / 5, top, t, color);
            line(canvas, width, height, x + size * 3 / 5, top, x + size * 3 / 5, bottom, t, color);
            line(canvas, width, height, x + size * 3 / 5, bottom, left + t * 2, y + size * 3 / 5, t, color);
            line(canvas, width, height, x + size * 2 / 3, y + size / 3, right, mid, t, color);
            line(canvas, width, height, right, mid, x + size * 2 / 3, y + size * 2 / 3, t, color);
        }
        Icon::Note => {
            line(canvas, width, height, x + size * 3 / 5, top, x + size * 3 / 5, y + size * 3 / 5, t, color);
            line(canvas, width, height, x + size * 3 / 5, top, right, y + size / 4, t, color);
            line(canvas, width, height, right, y + size / 4, right, y + size * 3 / 5, t, color);
            fill_rounded(canvas, width, height, left, y + size * 3 / 5, size / 3, size / 5, size / 10, color);
            fill_rounded(canvas, width, height, x + size / 2, y + size * 3 / 5, size / 3, size / 5, size / 10, color);
        }
    }
}

fn line(canvas: &mut [u8], width: usize, height: usize, x0: i32, y0: i32, x1: i32, y1: i32, thickness: i32, color: Color) {
    let dx = (x1 - x0).abs();
    let dy = -(y1 - y0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut error = dx + dy;
    let (mut x, mut y) = (x0, y0);
    loop {
        fill_rect(canvas, width, height, x, y, thickness, thickness, color);
        if x == x1 && y == y1 { break; }
        let twice = 2 * error;
        if twice >= dy { error += dy; x += sx; }
        if twice <= dx { error += dx; y += sy; }
    }
}

pub fn scaled_dimension(logical: u32, scale_120: u32) -> u32 {
    ((logical as u64 * scale_120.max(1) as u64 + 119) / 120).max(1) as u32
}

pub fn initials(title: &str) -> String {
    let mut chars = title.split_whitespace().filter_map(|word| word.chars().next());
    let first = chars.next().unwrap_or('B');
    let second = chars.next().unwrap_or(first);
    format!("{}{}", first.to_ascii_uppercase(), second.to_ascii_uppercase())
}

pub fn format_clock(seconds: f64) -> String {
    let total = if seconds.is_finite() { seconds.max(0.0) as u64 } else { 0 };
    format!("{}:{:02}", total / 60, total % 60)
}

pub fn text_width(font: &Font, text: &str, size: f32) -> f32 {
    text.chars().map(|ch| font.metrics(ch, size).advance_width).sum()
}

pub fn draw_text(canvas: &mut [u8], width: usize, height: usize, font: &Font, text: &str, x: i32, baseline: i32, size: f32, color: Color, max_width: i32) {
    let mut pen = x as f32;
    for ch in text.chars() {
        if pen - x as f32 > max_width as f32 { break; }
        let (metrics, bitmap) = font.rasterize(ch, size);
        let left = pen as i32 + metrics.xmin;
        let top = baseline - metrics.ymin - metrics.height as i32;
        for gy in 0..metrics.height {
            for gx in 0..metrics.width {
                let px = left + gx as i32;
                let py = top + gy as i32;
                if px < 0 || py < 0 || px >= width as i32 || py >= height as i32 { continue; }
                let alpha = bitmap[gy * metrics.width + gx] as u32;
                let offset = (py as usize * width + px as usize) * 4;
                for channel in 0..3 {
                    canvas[offset + channel] = ((color[channel] as u32 * alpha + canvas[offset + channel] as u32 * (255 - alpha)) / 255) as u8;
                }
                canvas[offset + 3] = 255;
            }
        }
        pen += metrics.advance_width;
    }
}

pub fn fill_rect(canvas: &mut [u8], width: usize, height: usize, x: i32, y: i32, w: i32, h: i32, color: Color) {
    for py in y.max(0)..(y + h).min(height as i32) {
        for px in x.max(0)..(x + w).min(width as i32) {
            let offset = (py as usize * width + px as usize) * 4;
            canvas[offset..offset + 4].copy_from_slice(&color);
        }
    }
}

/// Horizontal inset of a rounded rectangle at the center of a pixel row.
fn rounded_inset(row: i32, h: i32, radius: i32) -> i32 {
    let distance = row.min(h - row - 1);
    if distance >= radius { return 0; }
    let r = f64::from(radius);
    let dy = r - f64::from(distance) - 0.5;
    (r - (r * r - dy * dy).sqrt() - 0.5).ceil().max(0.0) as i32
}

pub fn fill_rounded(canvas: &mut [u8], width: usize, height: usize, x: i32, y: i32, w: i32, h: i32, radius: i32, color: Color) {
    if w <= 0 || h <= 0 { return; }
    let radius = radius.clamp(0, w.min(h) / 2);
    for row in 0..h {
        let inset = rounded_inset(row, h, radius);
        fill_rect(canvas, width, height, x + inset, y + row, w - 2 * inset, 1, color);
    }
}

pub fn stroke_rounded(canvas: &mut [u8], width: usize, height: usize, x: i32, y: i32, w: i32, h: i32, radius: i32, thickness: i32, color: Color) {
    if w <= 0 || h <= 0 || thickness <= 0 { return; }
    if thickness >= (w.min(h) + 1) / 2 { return fill_rounded(canvas, width, height, x, y, w, h, radius, color); }
    let radius = radius.clamp(0, w.min(h) / 2);
    let inner_radius = (radius - thickness).max(0);
    for row in 0..h {
        let outer = rounded_inset(row, h, radius);
        if row < thickness || row >= h - thickness {
            fill_rect(canvas, width, height, x + outer, y + row, w - 2 * outer, 1, color);
        } else {
            let inner = thickness + rounded_inset(row - thickness, h - 2 * thickness, inner_radius);
            fill_rect(canvas, width, height, x + outer, y + row, inner - outer, 1, color);
            fill_rect(canvas, width, height, x + w - inner, y + row, inner - outer, 1, color);
        }
    }
}

pub fn draw_cover(canvas: &mut [u8], width: usize, height: usize, x: i32, y: i32, size: i32, rgba: &[u8]) {
    if rgba.len() != (COVER_CACHE_SIZE * COVER_CACHE_SIZE * 4) as usize || size <= 0 { return; }
    let Some(source) = image::RgbaImage::from_raw(COVER_CACHE_SIZE, COVER_CACHE_SIZE, rgba.to_vec()) else { return; };
    let cover = image::imageops::resize(&source, size as u32, size as u32, FilterType::Triangle);
    for row in 0..size {
        for col in 0..size {
            let px = x + col;
            let py = y + row;
            if px < 0 || py < 0 || px >= width as i32 || py >= height as i32 { continue; }
            let rgba = cover.get_pixel(col as u32, row as u32).0;
            let target = (py as usize * width + px as usize) * 4;
            canvas[target..target + 4].copy_from_slice(&[rgba[2], rgba[1], rgba[0], rgba[3]]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{accent_from_cover, stroke_rounded, ACCENT_FALLBACK, Theme};

    #[test]
    fn fully_rounded_stroke_draws_a_ring_without_filling_its_center() {
        let mut pixels = vec![0; 34 * 34 * 4];
        stroke_rounded(&mut pixels, 34, 34, 0, 0, 34, 34, 17, 1, ACCENT_FALLBACK);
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
    }

    #[test]
    fn saturated_art_produces_a_readable_cover_accent() {
        let mut pixels = Vec::with_capacity(96 * 96 * 4);
        for _ in 0..96 * 96 { pixels.extend_from_slice(&[220, 70, 50, 255]); }
        let accent = accent_from_cover(Some(&pixels));
        assert_ne!(accent, ACCENT_FALLBACK);
        assert_ne!(accent, [50, 70, 220, 255]); // result remains BGRA for the Wayland buffer.
        assert_ne!(Theme::dark(accent).background, Theme::dark(accent).accent);
    }
}
