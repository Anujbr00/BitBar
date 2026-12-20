//! Shared drawing primitives and design tokens for the native Wayland surfaces.
//! Pixel buffers are premultiplied BGRA for Wayland `wl_shm::Format::Argb8888`
//! so rounded corners stay cleanly transparent and `Theme::glass` supports
//! real translucent compositor blur and Liquid Glass optical rim/dispersion effects.

pub use fontdue::Font;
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

pub const ACCENT_FALLBACK: Color = bgra(0xE2, 0x34, 0x2A);
pub const ACCENT_LIGHT_FALLBACK: Color = bgra(0xC9, 0x2D, 0x24);
pub const ACCENT_GLASS_FALLBACK: Color = bgra(0xFF, 0x6B, 0x4A);

fn blend_color(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (f32::from(x) * (1.0 - t) + f32::from(y) * t).round() as u8;
    [
        mix(a[0], b[0]),
        mix(a[1], b[1]),
        mix(a[2], b[2]),
        a[3].max(b[3]),
    ]
}

fn with_alpha(color: Color, alpha: u8) -> Color {
    [color[0], color[1], color[2], alpha]
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub background: Color,
    pub surface: Color,
    pub drawer: Color,
    pub elevated: Color,
    pub hover: Color,
    pub selected: Color,
    pub border: Color,
    pub border_strong: Color,
    pub text: Color,
    pub text_dim: Color,
    pub text_muted: Color,
    pub accent: Color,
    pub accent_lit: Color,
    pub accent_bg: Color,
    pub accent_on: Color,
    pub error: Color,
    pub is_light: bool,
    pub is_glass: bool,
}

impl Theme {
    pub fn dark(accent: Color) -> Self {
        let accent_lit = if accent == ACCENT_FALLBACK {
            bgra(0xF0, 0x5A, 0x4D)
        } else {
            blend_color(accent, bgra(255, 255, 255), 0.16)
        };
        let accent_bg = with_alpha(accent, 42);
        Self {
            background: bgra(0x16, 0x11, 0x0B),
            surface: bgra(0x16, 0x11, 0x0B),
            drawer: bgra(0x1C, 0x16, 0x0F),
            elevated: bgra(0x21, 0x1A, 0x12),
            hover: bgra_a(0xF3, 0xED, 0xE1, 13),
            selected: accent_bg,
            border: bgra_a(0xF3, 0xED, 0xE1, 33),
            border_strong: bgra_a(0xEC, 0xE2, 0xCD, 102),
            text: bgra(0xF3, 0xED, 0xE1),
            text_dim: bgra_a(0xF3, 0xED, 0xE1, 184),
            text_muted: bgra_a(0xF3, 0xED, 0xE1, 122),
            accent,
            accent_lit,
            accent_bg,
            accent_on: bgra(0x16, 0x11, 0x0B),
            error: bgra(0xEF, 0x5B, 0x4F),
            is_light: false,
            is_glass: false,
        }
    }

    pub fn light(accent: Color) -> Self {
        let accent = clamp_for_light(accent);
        let accent_lit = if accent == ACCENT_LIGHT_FALLBACK {
            bgra(0xB0, 0x20, 0x18)
        } else {
            blend_color(accent, bgra(0, 0, 0), 0.12)
        };
        let accent_bg = with_alpha(accent, 31);
        Self {
            background: bgra(0xF5, 0xF0, 0xE6),
            surface: bgra(0xF5, 0xF0, 0xE6),
            drawer: bgra(0xEC, 0xE5, 0xD8),
            elevated: bgra(0xE2, 0xD9, 0xC8),
            hover: bgra_a(0x1A, 0x15, 0x10, 13),
            selected: accent_bg,
            border: bgra_a(0x1A, 0x15, 0x10, 31),
            border_strong: bgra_a(0x1A, 0x15, 0x10, 107),
            text: bgra(0x1A, 0x15, 0x10),
            text_dim: bgra_a(0x1A, 0x15, 0x10, 179),
            text_muted: bgra_a(0x1A, 0x15, 0x10, 122),
            accent,
            accent_lit,
            accent_bg,
            accent_on: bgra(0xF5, 0xF0, 0xE6),
            error: bgra(0xB4, 0x23, 0x18),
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
        let accent_lit = blend_color(glass_accent, bgra(255, 255, 255), 0.15);
        let accent_bg = with_alpha(glass_accent, 56);
        Self {
            background: bgra_a(0x18, 0x14, 0x12, 143),
            surface: bgra_a(0x18, 0x14, 0x12, 143),
            drawer: bgra_a(255, 255, 255, 15),
            elevated: bgra_a(255, 255, 255, 20),
            hover: bgra_a(255, 255, 255, 20),
            selected: accent_bg,
            border: bgra_a(255, 255, 255, 36),
            border_strong: bgra_a(255, 255, 255, 112),
            text: bgra(0xFA, 0xFB, 0xFD),
            text_dim: bgra_a(0xFF, 0xFF, 0xFF, 204),
            text_muted: bgra_a(0xFF, 0xFF, 255, 140),
            accent: glass_accent,
            accent_lit,
            accent_bg,
            accent_on: bgra(0x18, 0x14, 0x12),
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
    /// Command logos — one per palette command.
    Theme,
    Quality,
    Playlist,
    Scrobble,
    Update,
    Login,
    Addons,
    Settings,
    Queue,
    Mini,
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
                // Speaker body + cone.
                let body_w = (size * 16 / 100).max(t * 2);
                self.fill_rounded(
                    x + size * 16 / 100,
                    y + size * 38 / 100,
                    body_w,
                    size * 24 / 100,
                    t,
                    color,
                );
                let cone_tip = x + size * 46 / 100;
                for row in (size * 24 / 100)..=(size * 76 / 100) {
                    let dist = (row - size / 2).abs() as f32 / (size as f32 * 0.26);
                    let reach =
                        ((1.0 - dist).clamp(0.0, 1.0) * (size as f32 * 0.18)).round() as i32;
                    let start = (x + size * 24 / 100).min(cone_tip - reach);
                    self.fill_rect(start, y + row, cone_tip - start + 1, 1, color);
                }
                for (idx, radius) in [size * 20 / 100, size * 36 / 100].into_iter().enumerate() {
                    let cx = x + size * 48 / 100;
                    let cy = y + size / 2;
                    let start = if idx == 0 { -0.82 } else { -0.72 };
                    let end = -start;
                    let steps = 14;
                    for step in 0..=steps {
                        let angle = start + (end - start) * step as f32 / steps as f32;
                        let px = cx + (angle.cos() * radius as f32).round() as i32;
                        let py = cy + (angle.sin() * radius as f32).round() as i32;
                        self.fill_rounded(
                            px,
                            py,
                            t.max(1),
                            t.max(1),
                            1,
                            with_alpha(
                                color,
                                if idx == 0 {
                                    color[3]
                                } else {
                                    (color[3] as u16 * 2 / 3) as u8
                                },
                            ),
                        );
                    }
                }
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
            // /theme — contrast circle: outline with the right half filled.
            Icon::Theme => {
                let cx = x + size / 2;
                let cy = y + size / 2;
                let radius = (size * 3 / 10).max(3);
                for iy in (cy - radius)..=(cy + radius) {
                    for ix in (cx - radius)..=(cx + radius) {
                        let dx = ix - cx;
                        let dy = iy - cy;
                        let d2 = dx * dx + dy * dy;
                        let in_ring = ((radius - t).pow(2)..=(radius + t).pow(2)).contains(&d2);
                        let in_half = d2 <= radius * radius && dx >= 0;
                        if in_ring || in_half {
                            self.fill_rect(ix, iy, t, t, color);
                        }
                    }
                }
            }
            // /quality — ascending signal bars.
            Icon::Quality => {
                for (index, bar_h) in [size / 4, size * 2 / 5, size * 3 / 5, size * 3 / 4]
                    .into_iter()
                    .enumerate()
                {
                    let bx = x + size / 5 + index as i32 * size / 5;
                    self.fill_rounded(bx, bottom - bar_h, (t * 2).max(1), bar_h + 1, 1, color);
                }
            }
            // /playlist — bulleted list lines.
            Icon::Playlist => {
                let dot = (t * 2).max(2);
                for ly in [top + size / 6, mid, bottom - size / 6] {
                    self.fill_rounded(left, ly - dot / 2, dot, dot, 1, color);
                    self.fill_rect(
                        left + dot * 2,
                        ly - t / 2,
                        (right - (left + dot * 2)).max(1),
                        t.max(1),
                        color,
                    );
                }
            }
            // /scrobble — broadcast: center dot with radiating side arcs.
            Icon::Scrobble => {
                let cx = x + size / 2;
                let cy = y + size / 2;
                let dot = (t * 2).max(2);
                self.fill_rounded(cx - dot / 2, cy - dot / 2, dot, dot, dot / 2 + 1, color);
                for radius in [size * 3 / 10, size * 2 / 5] {
                    for iy in (cy - radius)..=(cy + radius) {
                        for ix in (cx - radius)..=(cx + radius) {
                            let dx = ix - cx;
                            let dy = iy - cy;
                            let d2 = dx * dx + dy * dy;
                            if ((radius - t).pow(2)..=(radius + t).pow(2)).contains(&d2)
                                && dx.abs() >= dy.abs()
                            {
                                self.fill_rect(ix, iy, t, t, color);
                            }
                        }
                    }
                }
            }
            // /update — download into tray.
            Icon::Update => {
                let cx = x + size / 2;
                self.line(cx, top + size / 12, cx, mid + size / 10, t, color);
                self.line(
                    cx - size / 5,
                    mid - size / 12,
                    cx,
                    mid + size / 10,
                    t,
                    color,
                );
                self.line(
                    cx + size / 5,
                    mid - size / 12,
                    cx,
                    mid + size / 10,
                    t,
                    color,
                );
                self.line(left, bottom - size / 5, left, bottom - size / 10, t, color);
                self.line(
                    left,
                    bottom - size / 10,
                    right,
                    bottom - size / 10,
                    t,
                    color,
                );
                self.line(
                    right,
                    bottom - size / 5,
                    right,
                    bottom - size / 10,
                    t,
                    color,
                );
            }
            // /login — person: head + shoulders.
            Icon::Login => {
                let cx = x + size / 2;
                let head_cy = top + size / 4;
                let head_r = (size / 5).max(2);
                for iy in (head_cy - head_r)..=(head_cy + head_r) {
                    for ix in (cx - head_r)..=(cx + head_r) {
                        let dx = ix - cx;
                        let dy = iy - head_cy;
                        if dx * dx + dy * dy <= head_r * head_r {
                            self.fill_rect(ix, iy, t, t, color);
                        }
                    }
                }
                let sh_r = (size * 2 / 5).max(2);
                for h in 0..=sh_r {
                    let span = (((sh_r * sh_r - h * h) as f32).sqrt() as i32).min(sh_r);
                    if span > 0 {
                        self.fill_rect(cx - span, bottom - h, span * 2, t.max(1), color);
                    }
                }
            }
            // /addons — package box with a band.
            Icon::Addons => {
                let rect = (left, top + size / 10, right - left, bottom - top - size / 5);
                self.stroke_rounded(rect, size / 10, t, color);
                let band_y = y + size / 2;
                self.fill_rect(left, band_y, right - left, t.max(1), color);
                self.fill_rect(x + size / 2 - t, band_y, (t * 2).max(1), size / 4, color);
            }
            // /settings — horizontal slider rails with knobs.
            Icon::Settings => {
                for (index, ly) in [top + size / 6, mid, bottom - size / 6]
                    .into_iter()
                    .enumerate()
                {
                    self.fill_rect(left, ly, right - left, t.max(1), color);
                    let knob_x = match index {
                        0 => x + size / 3,
                        1 => x + size * 3 / 5,
                        _ => x + size / 4,
                    };
                    self.fill_rounded(knob_x, ly - t, (t * 2).max(2), (t * 3).max(3), 1, color);
                }
            }
            // /queue — list lines with a play triangle.
            Icon::Queue => {
                for ly in [top + size / 6, mid, bottom - size / 6] {
                    self.fill_rect(left, ly, size * 3 / 5, t.max(1), color);
                }
                let tx0 = x + size * 3 / 4;
                let tx1 = right;
                let half_h = (size / 5).max(1);
                for iy in (mid - half_h)..=(mid + half_h) {
                    let frac = 1.0 - ((iy - mid).abs() as f32 / half_h as f32);
                    let row_end = tx0 + ((tx1 - tx0) as f32 * frac) as i32;
                    if row_end >= tx0 {
                        self.fill_rect(tx0, iy, row_end - tx0 + 1, t.max(1), color);
                    }
                }
            }
            // /mini — mini-player window with a titlebar rule.
            Icon::Mini => {
                let rect = (left, top + size / 8, right - left, bottom - top - size / 4);
                self.stroke_rounded(rect, size / 10, t, color);
                self.fill_rect(
                    left + t,
                    top + size / 3,
                    right - left - t * 2,
                    t.max(1),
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

    /// BitBar mark: rounded-square outline with three accent waveform bars.
    pub fn draw_bitbar_logo(
        &mut self,
        x: i32,
        y: i32,
        size: i32,
        color: Color,
        accent: Color,
        scale: f32,
    ) {
        let stroke = (1.8 * scale).round().max(1.0) as i32;
        let radius = (size as f32 * 0.25).round() as i32;
        self.stroke_rounded((x, y, size, size), radius, stroke, color);
        let unit = size as f32 / 24.0;
        let bars = [
            (6.2, 12.4, 2.6, 5.4),
            (10.7, 6.2, 2.6, 11.6),
            (15.2, 9.6, 2.6, 8.2),
        ];
        for (bx, by, bw, bh) in bars {
            let rx = x + (bx * unit).round() as i32;
            let ry = y + (by * unit).round() as i32;
            let rw = ((bw * unit).round() as i32).max(1);
            let rh = ((bh * unit).round() as i32).max(1);
            self.fill_rounded(rx, ry, rw, rh, (rw / 2).max(1), accent);
        }
    }

    /// 3x3 grid icon used in the search header.
    pub fn draw_grid_icon(&mut self, x: i32, y: i32, size: i32, color: Color, scale: f32) {
        let dot = (3.5 * scale).round().max(1.5) as i32;
        let gap = (2.5 * scale).round().max(1.5) as i32;
        let total = dot * 3 + gap * 2;
        let ox = x + (size - total) / 2;
        let oy = y + (size - total) / 2;
        for row in 0..3 {
            for col in 0..3 {
                self.fill_rounded(
                    ox + col * (dot + gap),
                    oy + row * (dot + gap),
                    dot,
                    dot,
                    1,
                    color,
                );
            }
        }
    }

    /// Rest-dashboard horizon wave across the bottom of the hero card.
    pub fn draw_horizon_wave(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        phase: f32,
        theme: &Theme,
        scale: f32,
    ) {
        if w <= 2 || h <= 10 {
            return;
        }
        let base = y as f32 + h as f32 * 0.66;
        let amp = 4.8 * scale;
        let node_x = x as f32 + w as f32 * 0.67;
        let ridge = |px: f32| {
            base + amp * ((px - x as f32) / w as f32 * std::f32::consts::PI * 3.0 + phase).sin()
                + amp
                    * 0.4
                    * ((px - x as f32) / w as f32 * std::f32::consts::PI * 7.0 - phase * 0.7).sin()
        };
        let sun = bgra(0xFF, 0xC7, 0x77);
        let fill = if theme.is_light {
            theme.text
        } else {
            theme.text
        };
        let steps = 3;
        let col_w = (w / steps).max(1);
        for col in 0..steps {
            let sx = x + col * col_w;
            let sw = if col == steps - 1 { x + w - sx } else { col_w };
            let alpha = (60.0 * (col as f32 + 1.0) / steps as f32).round() as u8;
            for px in sx..sx + sw {
                let ry = ridge(px as f32 + 0.5) as i32;
                if px as f32 <= node_x {
                    self.fill_rect(px, ry, 1, y + h - ry, with_alpha(sun, alpha));
                } else {
                    self.fill_rect(px, ry, 1, y + h - ry, with_alpha(fill, 22));
                }
            }
        }
        // Ridge strokes.
        let stroke_w = scale.round().max(1.0) as i32;
        let mut px = x;
        while px < x + w {
            let frac = (px - x) as f32 / w as f32;
            let left = frac <= 0.67;
            let ry = ridge(px as f32 + 0.5).round() as i32;
            let col = if left {
                with_alpha(sun, 235)
            } else {
                with_alpha(fill, 90)
            };
            self.fill_rounded(
                px,
                ry - stroke_w / 2,
                (w / 220).clamp(1, 4),
                stroke_w,
                1,
                col,
            );
            px += (w / 180).max(1);
        }
        let ny = ridge(node_x).round() as i32;
        let r = (13.0 * scale).round() as i32;
        for ring in (2..=r).rev() {
            let a = ((1.0 - ring as f32 / r as f32) * 74.0).round() as u8;
            self.fill_rounded(
                node_x.round() as i32 - ring,
                ny - ring,
                ring * 2,
                ring * 2,
                ring,
                with_alpha(sun, a),
            );
        }
        let dot = (5.0 * scale).round().max(2.0) as i32;
        self.fill_rounded(
            node_x.round() as i32 - dot / 2,
            ny - dot / 2,
            dot,
            dot,
            dot / 2,
            sun,
        );
    }

    /// Wavy seek bar inside the Now Playing card.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_wave_seek(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        ratio: f32,
        playing: bool,
        phase: f32,
        accent: Color,
        muted: Color,
        thumb: Color,
        scale: f32,
    ) {
        if w <= 2 {
            return;
        }
        let ratio = ratio.clamp(0.0, 1.0);
        let mid = y as f32 + h as f32 / 2.0;
        let nx = x as f32 + w as f32 * ratio;
        let amp = if playing { 2.6 * scale } else { 0.0 };
        let wave_y = |px: f32| mid + amp * ((px - x as f32) * 0.14 - phase).sin();
        let thickness = (2.2 * scale).round().max(1.0) as i32;
        let mut px = x;
        while px as f32 <= nx {
            let py = wave_y(px as f32 + 0.5).round() as i32;
            self.fill_rounded(px, py - thickness / 2, 1, thickness, 1, accent);
            px += 1;
        }
        let rest_x = (nx.round() as i32).max(x);
        self.fill_rounded(
            rest_x,
            mid.round() as i32 - thickness / 2,
            (x + w - rest_x).max(0),
            thickness,
            1,
            muted,
        );
        let thumb_r = (4.2 * scale).round().max(2.0) as i32;
        let ty = if ratio > 0.0 {
            wave_y(nx).round() as i32
        } else {
            mid.round() as i32
        };
        self.fill_rounded(
            nx.round() as i32 - thumb_r,
            ty - thumb_r,
            thumb_r * 2,
            thumb_r * 2,
            thumb_r,
            thumb,
        );
    }

    /// Fill a rounded rectangle with a per-pixel straight-alpha color function,
    /// compositing over the existing canvas content.
    pub fn fill_rounded_fn(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        radius: i32,
        mut color_at: impl FnMut(i32, i32) -> Option<Color>,
    ) {
        if w <= 0 || h <= 0 {
            return;
        }
        let radius = radius.clamp(0, w.min(h) / 2);
        for row in 0..h {
            let py = y + row;
            if py < self.clip_top || py >= self.clip_bottom || py < 0 || py >= self.height as i32 {
                continue;
            }
            let inset = rounded_inset(row, h, radius);
            for col in inset..(w - inset) {
                let px = x + col;
                if px < 0 || px >= self.width as i32 {
                    continue;
                }
                if let Some(color) = color_at(px, py) {
                    if color[3] == 0 {
                        continue;
                    }
                    blend_pixel(
                        self.pixels,
                        (py as usize * self.width + px as usize) * 4,
                        color,
                    );
                }
            }
        }
    }

    /// Rest-dashboard hero glow (prototype `.hero::before` + `.hero::after`):
    /// warm sun bloom top-left, accent bloom top-right, diagonal sheen and a top hairline.
    pub fn draw_hero_glow(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, theme: &Theme) {
        if w <= 0 || h <= 0 {
            return;
        }
        let wf = w as f32;
        let hf = h as f32;
        // Farthest-corner radii for the two radial blooms (CSS default sizing).
        let sun_c = (0.20 * wf, 0.20 * hf);
        let acc_c = (0.82 * wf, 0.18 * hf);
        let far = |cx: f32, cy: f32| {
            let dx = (wf - cx).max(cx);
            let dy = (hf - cy).max(cy);
            (dx * dx + dy * dy).sqrt().max(1.0)
        };
        let sun_r = far(sun_c.0, sun_c.1);
        let acc_r = far(acc_c.0, acc_c.1);
        // 125deg gradient axis (CSS angles: 0deg = up, clockwise).
        let ang = 125.0f32.to_radians();
        let (ax, ay) = (ang.sin(), -ang.cos());
        let axis_len = (wf * ax.abs() + hf * ay.abs()).max(1.0);
        let sun_rgb = [255.0f32, 199.0, 119.0];
        let acc = theme.accent;
        let acc_rgb = [f32::from(acc[2]), f32::from(acc[1]), f32::from(acc[0])];
        let ink = theme.text;
        let ink_rgb = [f32::from(ink[2]), f32::from(ink[1]), f32::from(ink[0])];

        self.fill_rounded_fn(x, y, w, h, radius, |px, py| {
            let u = (px - x) as f32;
            let v = (py - y) as f32;
            // Layers bottom -> top: linear sheen, accent bloom, sun bloom.
            let t = ((u * ax + v * ay) / axis_len).clamp(0.0, 1.0);
            let a_lin = 0.06 * (1.0 - (t / 0.55).min(1.0));
            let d_acc = (((u - acc_c.0).powi(2) + (v - acc_c.1).powi(2)).sqrt() / acc_r) as f32;
            let a_acc = 0.16 * (1.0 - (d_acc / 0.50).min(1.0));
            let d_sun = (((u - sun_c.0).powi(2) + (v - sun_c.1).powi(2)).sqrt() / sun_r) as f32;
            let a_sun = 0.20 * (1.0 - (d_sun / 0.55).min(1.0));
            // Composite the three premultiplied layers bottom -> top.
            let mut rgb = [0.0f32; 3];
            let mut alpha = 0.0f32;
            for (layer_rgb, layer_a) in [(ink_rgb, a_lin), (acc_rgb, a_acc), (sun_rgb, a_sun)] {
                for i in 0..3 {
                    rgb[i] = layer_rgb[i] * layer_a + rgb[i] * (1.0 - layer_a);
                }
                alpha = layer_a + alpha * (1.0 - layer_a);
            }
            if alpha <= 0.002 {
                return None;
            }
            Some(bgra_a(
                (rgb[0] / alpha).round().clamp(0.0, 255.0) as u8,
                (rgb[1] / alpha).round().clamp(0.0, 255.0) as u8,
                (rgb[2] / alpha).round().clamp(0.0, 255.0) as u8,
                (alpha * 255.0).round().clamp(0.0, 255.0) as u8,
            ))
        });

        // Top sheen hairline (`.hero::after`).
        let sheen = if theme.is_light {
            bgra_a(255, 255, 255, 191)
        } else {
            with_alpha(ink, 20)
        };
        let inset = (12.0 * (wf / 528.0).max(1.0)).round() as i32;
        self.fill_rect(x + inset, y, (w - 2 * inset).max(0), 1, sheen);
    }

    /// Now Playing card ambience (prototype `.np-bleed` + `.np-veil`):
    /// cover-tinted blurred color bleed under a readability veil.
    pub fn draw_np_bleed_veil(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        radius: i32,
        theme: &Theme,
        accent: Color,
    ) {
        if w <= 0 || h <= 0 {
            return;
        }
        let wf = w as f32;
        let hf = h as f32;
        // Bleed box is inset -16px in the prototype; gradient stops are relative to it.
        let bleed = 16.0f32;
        let bw = wf + 2.0 * bleed;
        let bh = hf + 2.0 * bleed;
        let blob1_c = (0.22 * bw - bleed, 0.40 * bh - bleed);
        let blob2_c = (0.75 * bw - bleed, 0.65 * bh - bleed);
        // Blur(28px) softening: smoothstep falloff, radius ~55% of the bleed box.
        let blob_r = 0.55 * bw.max(bh);
        let blob1_rgb = [
            f32::from(accent[2]),
            f32::from(accent[1]),
            f32::from(accent[0]),
        ];
        let blob2_rgb = [61.0f32, 53.0, 96.0]; // #3d3560
        let (veil_rgb, veil_a0, veil_a1): ([f32; 3], f32, f32) = if theme.is_light {
            ([236.0, 229.0, 216.0], 0.50, 0.84)
        } else {
            ([22.0, 17.0, 11.0], 0.55, 0.82)
        };

        self.fill_rounded_fn(x, y, w, h, radius, |px, py| {
            let u = (px - x) as f32;
            let v = (py - y) as f32;
            let smooth = |d: f32| -> f32 {
                let t = (1.0 - (d / blob_r).min(1.0)).max(0.0);
                t * t * (3.0 - 2.0 * t)
            };
            let d1 = ((u - blob1_c.0).powi(2) + (v - blob1_c.1).powi(2)).sqrt();
            let d2 = ((u - blob2_c.0).powi(2) + (v - blob2_c.1).powi(2)).sqrt();
            let veil_a = veil_a0 + (veil_a1 - veil_a0) * (u / wf).clamp(0.0, 1.0);
            // Composite bottom -> top: bleed blob2, bleed blob1 (overall 0.42), veil.
            let mut rgb = [0.0f32; 3];
            let mut alpha = 0.0f32;
            for (layer_rgb, layer_a) in [
                (blob2_rgb, smooth(d2) * 0.42),
                (blob1_rgb, smooth(d1) * 0.42),
                (veil_rgb, veil_a),
            ] {
                for i in 0..3 {
                    rgb[i] = layer_rgb[i] * layer_a + rgb[i] * (1.0 - layer_a);
                }
                alpha = layer_a + alpha * (1.0 - layer_a);
            }
            if alpha <= 0.002 {
                return None;
            }
            Some(bgra_a(
                (rgb[0] / alpha).round().clamp(0.0, 255.0) as u8,
                (rgb[1] / alpha).round().clamp(0.0, 255.0) as u8,
                (rgb[2] / alpha).round().clamp(0.0, 255.0) as u8,
                (alpha * 255.0).round().clamp(0.0, 255.0) as u8,
            ))
        });
    }
}

pub fn with_color_alpha(color: Color, alpha: u8) -> Color {
    with_alpha(color, alpha)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTimeParts {
    pub hour: u32,
    pub minute: u32,
    pub weekday: usize,
    pub month: u32,
    pub day: u32,
}

pub fn local_time_parts() -> Option<LocalTimeParts> {
    #[cfg(unix)]
    unsafe {
        let mut now: libc::time_t = 0;
        if libc::time(&mut now) == -1 {
            return None;
        }
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut tm).is_null() {
            return None;
        }
        Some(LocalTimeParts {
            hour: tm.tm_hour.clamp(0, 23) as u32,
            minute: tm.tm_min.clamp(0, 59) as u32,
            weekday: tm.tm_wday.clamp(0, 6) as usize,
            month: (tm.tm_mon + 1).clamp(1, 12) as u32,
            day: tm.tm_mday.clamp(1, 31) as u32,
        })
    }
    #[cfg(not(unix))]
    {
        use std::time::{SystemTime, UNIX_EPOCH};
        let secs = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        let days = (secs / 86_400) as i64;
        let hour = ((secs % 86_400) / 3_600) as u32;
        let minute = ((secs % 3_600) / 60) as u32;
        let weekday = ((days + 4).rem_euclid(7)) as usize;
        // Civil-from-days conversion (Howard Hinnant).
        let z = days + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let month = (mp + if mp < 10 { 3 } else { -9 }) as u32;
        Some(LocalTimeParts {
            hour,
            minute,
            weekday,
            month,
            day,
        })
    }
}

pub fn greeting_for_hour(hour: u32) -> &'static str {
    match hour {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        18..=21 => "Good evening",
        _ => "Good night",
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
