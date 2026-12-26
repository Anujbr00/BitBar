use super::layout::MINI_RADIUS;
use super::*;
use crate::ui::{greeting_for_hour, local_time_parts};

fn format_mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

impl PopupCore {
    #[allow(dead_code)]
    pub fn has_active_scroll(&self) -> bool {
        self.search_scroll.animating() || self.command_scroll.animating()
    }

    #[allow(dead_code)]
    pub fn has_active_animation(&self) -> bool {
        let dashboard = self.mode == PopupMode::Search && !self.command_palette;
        let mini_playing = self.mode == PopupMode::Mini
            && self.status.as_ref().is_some_and(|s| s.playing && !s.paused);
        self.has_active_scroll() || dashboard || mini_playing
    }

    pub fn step_animations(&mut self) -> bool {
        let dt = self.last_anim_tick.elapsed().as_secs_f64();
        self.last_anim_tick = Instant::now();
        let dt32 = dt as f32;
        // Prototype animations: horizon wave `ts / 900`, colon breathe 2.4s cycle.
        self.horizon_phase = (self.horizon_phase + dt32 * (1000.0 / 900.0)) % std::f32::consts::TAU;
        self.breath_phase = (self.breath_phase + dt32 / 2.4) % 1.0;
        let a = self.search_scroll.step(dt);
        let b = self.command_scroll.step(dt);
        let dashboard = self.mode == PopupMode::Search && !self.command_palette;
        let mini_playing = self.mode == PopupMode::Mini
            && self.status.as_ref().is_some_and(|s| s.playing && !s.paused);
        a || b || dashboard || mini_playing
    }

    pub fn paint(&self, canvas: &mut [u8], buffer_width: u32, buffer_height: u32, scale_120: u32) {
        let (base_w, base_h) = self.desired_base_size();
        let scale = if self.mode == PopupMode::Mini {
            (scale_120.max(120) * MINI_SCALE_NUM) / MINI_SCALE_DEN
        } else {
            scale_120.max(120)
        };
        let cover = if self.mode == PopupMode::Mini {
            self.status
                .as_ref()
                .and_then(|s| s.track.as_ref())
                .and_then(|t| cached_cover(&t.thumbnail))
                .or_else(|| self.covers.first().and_then(Option::as_ref).cloned())
        } else {
            self.covers
                .get(self.selected)
                .and_then(Option::as_ref)
                .cloned()
                .or_else(|| {
                    self.status
                        .as_ref()
                        .and_then(|s| s.track.as_ref())
                        .and_then(|t| cached_cover(&t.thumbnail))
                })
        };
        let accent = cover
            .as_ref()
            .map_or(ui::ACCENT_FALLBACK, |cover| cover.accent);
        let theme = Theme::from_name(&self.settings.theme, accent);
        let show_strip = self.mode == PopupMode::Search && self.has_update_strip();

        let frame = FrameMetrics {
            buffer_width,
            buffer_height,
            logical_width: base_w,
            logical_height: base_h,
            scale_120: scale,
        };
        let mut cv = Canvas::new(canvas, buffer_width as usize, buffer_height as usize);
        if self.mode == PopupMode::Mini {
            let flash_msg = self
                .mini_added_flash
                .as_ref()
                .and_then(|(m, t)| (t.elapsed() < Duration::from_secs(3)).then_some(m.as_str()));
            let playing_cover = self
                .status
                .as_ref()
                .and_then(|s| s.track.as_ref())
                .and_then(|t| cached_cover(&t.thumbnail))
                .or_else(|| cover.clone());
            render_mini(
                &mut cv,
                frame,
                &self.font,
                &self.mono_font,
                &theme,
                self,
                playing_cover.as_ref(),
                flash_msg.unwrap_or(&self.message),
            );
        } else if self.command_palette {
            render_commands(
                &mut cv,
                frame,
                &theme,
                PaletteRender {
                    ui_font: &self.font,
                    mono_font: &self.mono_font,
                    query: &self.command_query,
                    selected: self.command_selected,
                    hover_row: self.palette_hover_row,
                    scroll_px: self.command_scroll.current,
                    message: &self.message,
                    settings: &self.settings,
                    view: self.palette_view,
                    items: &self.palette_items,
                    eq_band: self.eq_band,
                    filter: self.page_filter.as_deref(),
                    input: self.palette_input.as_ref(),
                    available_update: self.available_update.as_ref(),
                    update_state: self.update_state.as_ref(),
                    cover: cover.as_ref(),
                },
            );
        } else {
            let playing_cover = self
                .status
                .as_ref()
                .and_then(|s| s.track.as_ref())
                .and_then(|t| cached_cover(&t.thumbnail));
            render_search(
                &mut cv,
                frame,
                &self.font,
                &self.mono_font,
                &theme,
                self,
                cover.as_ref(),
                playing_cover.as_ref(),
                show_strip,
            );
        }
    }
}

#[derive(Clone, Copy)]
struct FrameMetrics {
    buffer_width: u32,
    buffer_height: u32,
    logical_width: u32,
    logical_height: u32,
    scale_120: u32,
}

impl FrameMetrics {
    fn scale(self) -> f32 {
        self.scale_120.max(1) as f32 / 120.0
    }

    fn px(self, value: i32) -> i32 {
        (value as f32 * self.scale()).round() as i32
    }
}

struct ScrollbarTrack {
    right_edge_px: i32,
    top_px: i32,
    track_h_px: i32,
    total: usize,
    visible: usize,
    row_h: u32,
    scroll_px: f64,
}

fn draw_field_hints(
    cv: &mut Canvas<'_>,
    mono_font: &Font,
    theme: &Theme,
    right_edge_px: i32,
    field_top_px: i32,
    scale: f32,
    hints: &[(&str, &str)],
) -> i32 {
    let px = |value: i32| (value as f32 * scale).round() as i32;
    let size = 10.0 * scale;
    let baseline = field_top_px + px(27);
    let key_gap = px(4);
    let item_gap = px(14);
    let mut widths = Vec::with_capacity(hints.len());
    let mut total_w = 0;
    for (idx, &(key, label)) in hints.iter().enumerate() {
        let kw = text_width(mono_font, key, size).ceil() as i32;
        let lw = text_width(mono_font, label, size).ceil() as i32;
        widths.push((kw, lw));
        total_w += kw + key_gap + lw;
        if idx + 1 < hints.len() {
            total_w += item_gap;
        }
    }
    let start_x = right_edge_px - total_w;
    let rule_x = start_x - px(14);
    cv.fill_rect(
        rule_x,
        field_top_px + px(15),
        px(1).max(1),
        px(16),
        theme.border_strong,
    );

    let mut x = start_x;
    for (idx, &(key, label)) in hints.iter().enumerate() {
        let (kw, lw) = widths[idx];
        cv.draw_text(mono_font, key, (x, baseline), size, theme.text_dim, kw + 4);
        cv.draw_text(
            mono_font,
            label,
            (x + kw + key_gap, baseline),
            size,
            theme.text_muted,
            lw + 4,
        );
        x += kw + key_gap + lw + item_gap;
    }
    rule_x
}

fn draw_scrollbar(
    cv: &mut Canvas<'_>,
    track: ScrollbarTrack,
    theme: &Theme,
    scale: f32,
    thumb_color: ui::Color,
) {
    if track.total <= track.visible || track.track_h_px <= 16 {
        return;
    }
    let px = |value: i32| (value as f32 * scale).round() as i32;
    let bar_w = px(2).max(2);
    let bar_x = track.right_edge_px - px(6);
    let inset_top = track.top_px + px(6);
    let inset_h = track.track_h_px - px(12);
    cv.fill_rounded(bar_x, inset_top, bar_w, inset_h, 1, theme.border);
    let thumb_h = ((inset_h as f64 * track.visible as f64 / track.total as f64).round() as i32)
        .max(px(16))
        .min(inset_h);
    let max_px = ScrollState::max_px(track.total, track.visible, track.row_h);
    let ratio = if max_px <= 0.0 {
        0.0
    } else {
        (track.scroll_px / max_px).clamp(0.0, 1.0)
    };
    let thumb_y = inset_top + ((inset_h - thumb_h) as f64 * ratio).round() as i32;
    cv.fill_rounded(bar_x, thumb_y, bar_w, thumb_h, 1, thumb_color);
}

/// Draw a row title with the first case-insensitive needle match in the
/// highlight color (prototype `.row-title mark`). Falls back to plain ellipsis
/// when the title does not fit the budget.
#[allow(clippy::too_many_arguments)]
fn draw_title_highlight(
    cv: &mut Canvas<'_>,
    ui_font: &Font,
    title: &str,
    needle: &str,
    (x, y): (i32, i32),
    size: f32,
    budget: i32,
    base: crate::ui::Color,
    highlight: crate::ui::Color,
) {
    let Some((start, len)) = find_case_insensitive(title, needle) else {
        cv.draw_text_ellipsis(ui_font, title, (x, y), size, base, budget);
        return;
    };
    let parts: [(&str, crate::ui::Color); 3] = [
        (&title[..start], base),
        (&title[start..start + len], highlight),
        (&title[start + len..], base),
    ];
    let total: i32 = parts
        .iter()
        .map(|(seg, _)| text_width(ui_font, seg, size).ceil() as i32)
        .sum();
    if total > budget {
        cv.draw_text_ellipsis(ui_font, title, (x, y), size, base, budget);
        return;
    }
    let mut cursor = x;
    for (seg, color) in parts {
        if seg.is_empty() {
            continue;
        }
        let w = text_width(ui_font, seg, size).ceil() as i32;
        cv.draw_text(ui_font, seg, (cursor, y), size, color, w + 4);
        cursor += w;
    }
}

/// Byte range of the first case-insensitive `needle` occurrence in `text`.
fn find_case_insensitive(text: &str, needle: &str) -> Option<(usize, usize)> {
    if needle.is_empty() {
        return None;
    }
    let hay: Vec<char> = text.chars().collect();
    let pat: Vec<char> = needle.chars().collect();
    if pat.len() > hay.len() {
        return None;
    }
    'outer: for start in 0..=(hay.len() - pat.len()) {
        for (j, pc) in pat.iter().enumerate() {
            let hc = hay[start + j];
            if hc != *pc && !hc.eq_ignore_ascii_case(pc) && hc.to_lowercase().ne(pc.to_lowercase())
            {
                continue 'outer;
            }
        }
        let byte_start = hay[..start].iter().map(|c| c.len_utf8()).sum();
        let byte_len = hay[start..start + pat.len()]
            .iter()
            .map(|c| c.len_utf8())
            .sum();
        return Some((byte_start, byte_len));
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn draw_section_head(
    cv: &mut Canvas<'_>,
    mono_font: &Font,
    theme: &Theme,
    x: i32,
    right: i32,
    y: i32,
    label: &str,
    scale: f32,
    px: &dyn Fn(i32) -> i32,
) {
    let upper = label.to_ascii_uppercase();
    let size = 8.5 * scale;
    let tw = text_width(mono_font, &upper, size).ceil() as i32;
    cv.draw_text(
        mono_font,
        &upper,
        (px(x), px(y + 13)),
        size,
        theme.text_muted,
        tw + 8,
    );
    let line_x = px(x) + tw + px(10);
    let line_w = (px(right) - line_x).max(0);
    if line_w > 0 {
        cv.fill_rect(line_x, px(y + 9), line_w, px(1).max(1), theme.border);
    }
}

/// Gradient + centred initials for a cover slot with no image, so rows never show an
/// empty gray box.
#[allow(clippy::too_many_arguments)]
fn draw_cover_placeholder(
    cv: &mut Canvas<'_>,
    mono_font: &Font,
    theme: &Theme,
    (x, y): (i32, i32),
    size: i32,
    radius: i32,
    seed: &str,
    text_px: f32,
) {
    let (c0, c1) = crate::ui::placeholder_gradient(seed);
    cv.fill_rounded_fn(x, y, size, size, radius, |px, py| {
        let tx = (px - x) as f32 / size.max(1) as f32;
        let ty = (py - y) as f32 / size.max(1) as f32;
        Some(crate::ui::lerp_color(
            c0,
            c1,
            ((tx + ty) / 2.0).clamp(0.0, 1.0),
        ))
    });
    let init = initials(seed);
    let tw = text_width(mono_font, &init, text_px).ceil() as i32;
    cv.draw_text(
        mono_font,
        &init,
        (
            x + (size - tw) / 2,
            y + size / 2 + (text_px * 0.35).round() as i32,
        ),
        text_px,
        crate::ui::with_color_alpha(theme.text, 215),
        tw + 4,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_now_playing(
    cv: &mut Canvas<'_>,
    geom: &NowPlayingGeometry,
    theme: &Theme,
    ui_font: &Font,
    mono_font: &Font,
    scale: f32,
    core: &PopupCore,
    playing_cover: Option<&Cover>,
) {
    let px = |value: i32| (value as f32 * scale).round() as i32;
    let status = core.status.as_ref();
    let track = status.and_then(|s| s.track.as_ref());
    let card = geom.card;
    cv.fill_rounded(
        px(card.x),
        px(card.y),
        px(card.w),
        px(card.h),
        px(9),
        theme.drawer,
    );
    cv.draw_np_bleed_veil(
        px(card.x),
        px(card.y),
        px(card.w),
        px(card.h),
        px(9),
        theme,
        theme.accent,
    );
    cv.stroke_rounded(
        (px(card.x), px(card.y), px(card.w), px(card.h)),
        px(9),
        px(1).max(1),
        theme.border,
    );

    let cover = geom.cover;
    cv.fill_rounded(
        px(cover.x),
        px(cover.y),
        px(cover.w),
        px(cover.h),
        px(8),
        theme.elevated,
    );
    if let Some(bytes) = playing_cover {
        cv.draw_cover((px(cover.x), px(cover.y)), px(cover.w), px(8), 255, bytes);
    } else {
        let seed = track.map(|t| t.title.as_str()).unwrap_or("BitBar");
        let (c0, c1) = crate::ui::placeholder_gradient(seed);
        let (cx0, cy0, cw, ch) = (px(cover.x), px(cover.y), px(cover.w), px(cover.h));
        cv.fill_rounded_fn(cx0, cy0, cw, ch, px(8), |x, y| {
            let tx = (x - cx0) as f32 / cw.max(1) as f32;
            let ty = (y - cy0) as f32 / ch.max(1) as f32;
            Some(crate::ui::lerp_color(
                c0,
                c1,
                ((tx + ty) / 2.0).clamp(0.0, 1.0),
            ))
        });
        let init = initials(seed);
        let size = 18.0 * scale;
        let tw = text_width(mono_font, &init, size).ceil() as i32;
        cv.draw_text(
            mono_font,
            &init,
            (
                px(cover.x) + (px(cover.w) - tw) / 2,
                px(cover.y + cover.h / 2 + 6),
            ),
            size,
            crate::ui::with_color_alpha(theme.text, 210),
            tw + 4,
        );
    }

    let playing = status.is_some_and(|s| s.playing && !s.paused);
    let eyebrow = if playing {
        "NOW PLAYING"
    } else if track.is_some() {
        "PAUSED"
    } else {
        "IDLE"
    };
    // Prototype eyebrow: "NOW PLAYING · SOURCE".
    let source_label = status
        .map(|s| s.pipeline.as_str())
        .filter(|label| !label.is_empty())
        .or_else(|| track.map(|t| t.source.as_str()))
        .unwrap_or("");
    let eyebrow_text = if source_label.is_empty() {
        eyebrow.to_string()
    } else {
        format!("{} · {}", eyebrow, source_label.to_ascii_uppercase())
    };
    let meta_w = px(geom.meta_right - geom.meta_x);
    let eyebrow_size = if geom.style == NowPlayingStyle::Search {
        9.0
    } else {
        7.0
    } * scale;
    cv.draw_text(
        mono_font,
        &eyebrow_text,
        (px(geom.meta_x), px(geom.eyebrow_baseline)),
        eyebrow_size,
        theme.text_muted,
        (meta_w - px(64)).max(0),
    );

    let quality = status.map(|s| s.quality.as_str()).unwrap_or("");
    let qlabel = if quality.is_empty() {
        "AUTO".to_string()
    } else {
        quality.to_ascii_uppercase()
    };
    let qsize = if geom.style == NowPlayingStyle::Search {
        9.0
    } else {
        7.5
    } * scale;
    let qtw = text_width(mono_font, &qlabel, qsize).ceil() as i32;
    let qw = qtw + px(12);
    let qh = px(geom.quality_h);
    let qx = px(geom.meta_right) - qw;
    let qy = px(geom.quality_top);
    cv.fill_rounded(qx, qy, qw, qh, px(4), theme.accent_bg);
    cv.stroke_rounded((qx, qy, qw, qh), px(4), px(1).max(1), theme.border);
    cv.draw_text(
        mono_font,
        &qlabel,
        (qx + px(6), qy + qh - px(4)),
        qsize,
        theme.accent_lit,
        qtw + 4,
    );

    let title = track.map(|t| t.title.as_str()).unwrap_or("Nothing playing");
    cv.draw_text_ellipsis(
        ui_font,
        title,
        (px(geom.meta_x), px(geom.title_baseline)),
        geom.title_size * scale,
        theme.text,
        meta_w,
    );
    let artist_line = match track {
        Some(t) if !t.album.is_empty() => format!("{} — {}", t.artist, t.album),
        Some(t) => t.artist.clone(),
        None => "Search to play music".to_string(),
    };
    cv.draw_text_ellipsis(
        ui_font,
        &artist_line,
        (px(geom.meta_x), px(geom.artist_baseline)),
        geom.artist_size * scale,
        theme.text_dim,
        meta_w,
    );

    let duration = status.map(|s| s.duration).unwrap_or(0.0).max(0.0);
    let pos = if core.drag_target == Some(MiniDrag::Scrub) {
        core.drag_value
    } else {
        status.map(|s| s.position).unwrap_or(0.0).max(0.0)
    };
    let ratio = if duration > 0.0 {
        ((pos / duration).clamp(0.0, 1.0)) as f32
    } else {
        0.0
    };
    let seek = geom.seek;
    cv.draw_wave_seek(
        px(seek.x),
        px(seek.y),
        px(seek.w),
        px(seek.h),
        ratio,
        playing,
        core.disc_angle,
        theme.accent_lit,
        theme.border_strong,
        theme.text,
        scale,
    );

    let time_label = format!("{} / {}", format_clock(pos), format_clock(duration));
    let tsize = if geom.style == NowPlayingStyle::Search {
        10.0
    } else {
        9.0
    } * scale;
    let tw = text_width(mono_font, &time_label, tsize).ceil() as i32;
    cv.draw_text(
        mono_font,
        &time_label,
        (px(geom.meta_right) - tw, px(geom.time_baseline)),
        tsize,
        theme.text_muted,
        tw + 4,
    );

    let hover = if core.mode == PopupMode::Mini {
        core.mini_hover
    } else {
        match core.search_hover {
            Some(SearchHover::Transport(button)) => Some(button),
            _ => None,
        }
    };
    let volume_open = core.volume_pop_open();
    let play_icon = if playing { Icon::Pause } else { Icon::Play };
    let icon_base = match geom.style {
        NowPlayingStyle::Search => 16,
        NowPlayingStyle::Mini => 12,
    };
    for button in [
        TransportButton::Prev,
        TransportButton::Toggle,
        TransportButton::Next,
        TransportButton::Add,
        TransportButton::Volume,
    ] {
        let r = geom.transport_rect(button);
        let hovered = hover == Some(button);
        let active = button == TransportButton::Volume && volume_open;
        let is_play = button == TransportButton::Toggle;
        if is_play {
            cv.fill_rounded(px(r.x), px(r.y), px(r.w), px(r.h), px(8), theme.text);
        } else if hovered || active {
            cv.fill_rounded(px(r.x), px(r.y), px(r.w), px(r.h), px(7), theme.hover);
        }
        let icon = match button {
            TransportButton::Prev => Icon::Previous,
            TransportButton::Toggle => play_icon,
            TransportButton::Next => Icon::Next,
            TransportButton::Add => Icon::Plus,
            TransportButton::Volume => Icon::Volume,
        };
        let col = if is_play {
            theme.accent_on
        } else if hovered || active {
            theme.text
        } else {
            theme.text_dim
        };
        let draw_sz = if is_play {
            px(if geom.style == NowPlayingStyle::Search {
                13
            } else {
                10
            })
        } else {
            px(icon_base)
        };
        cv.draw_icon(
            px(r.x) + (px(r.w) - draw_sz) / 2,
            px(r.y) + (px(r.h) - draw_sz) / 2,
            draw_sz,
            icon,
            col,
        );
    }

    if volume_open {
        draw_volume_pop(
            cv,
            geom,
            theme,
            mono_font,
            scale,
            core.volume_slider_value(),
        );
    }
}

fn draw_volume_pop(
    cv: &mut Canvas<'_>,
    geom: &NowPlayingGeometry,
    theme: &Theme,
    mono_font: &Font,
    scale: f32,
    value: f64,
) {
    let px = |v: i32| (v as f32 * scale).round() as i32;
    let pop = geom.volume_pop;
    cv.fill_rounded(
        px(pop.x),
        px(pop.y),
        px(pop.w),
        px(pop.h),
        px(9),
        theme.drawer,
    );
    cv.stroke_rounded(
        (px(pop.x), px(pop.y), px(pop.w), px(pop.h)),
        px(9),
        px(1).max(1),
        theme.border_strong,
    );
    cv.draw_text(
        mono_font,
        "VOL",
        (px(pop.x + 10), px(pop.y + 21)),
        8.0 * scale,
        theme.text_muted,
        px(24),
    );
    let slider = geom.volume_slider;
    let mid = px(slider.y + slider.h / 2);
    let th = px(4).max(2);
    cv.fill_rounded(
        px(slider.x),
        mid - th / 2,
        px(slider.w),
        th,
        px(2),
        theme.border_strong,
    );
    let ratio = (value.clamp(0.0, 100.0) / 100.0) as f32;
    let fillw = (px(slider.w) as f32 * ratio).round() as i32;
    if fillw > 0 {
        cv.fill_rounded(
            px(slider.x),
            mid - th / 2,
            fillw,
            th,
            px(2),
            theme.accent_lit,
        );
    }
    let thumb_r = px(5).max(2);
    let tx = px(slider.x) + fillw;
    cv.fill_rounded(
        tx - thumb_r,
        mid - thumb_r,
        thumb_r * 2,
        thumb_r * 2,
        thumb_r,
        theme.text,
    );
    let label = format!("{:.0}%", value.clamp(0.0, 100.0));
    let lw = text_width(mono_font, &label, 9.0 * scale).ceil() as i32;
    cv.draw_text(
        mono_font,
        &label,
        (px(pop.right() - 8) - lw, px(pop.y + 21)),
        9.0 * scale,
        theme.text_dim,
        lw + 4,
    );
}

fn draw_picker_popup(
    cv: &mut Canvas<'_>,
    pop: Rect,
    playlists: &[playlist::Playlist],
    theme: &Theme,
    ui_font: &Font,
    mono_font: &Font,
    scale: f32,
) {
    let px = |v: i32| (v as f32 * scale).round() as i32;
    cv.fill_rounded(
        px(pop.x),
        px(pop.y),
        px(pop.w),
        px(pop.h),
        px(9),
        theme.drawer,
    );
    cv.stroke_rounded(
        (px(pop.x), px(pop.y), px(pop.w), px(pop.h)),
        px(9),
        px(1).max(1),
        theme.border_strong,
    );
    cv.draw_text(
        mono_font,
        "ADD TO PLAYLIST",
        (px(pop.x + 10), px(pop.y + 16)),
        8.0 * scale,
        theme.text_muted,
        px(pop.w - 20),
    );
    for (index, item) in playlists.iter().take(SEARCH_PICKER_MAX_ROWS).enumerate() {
        let row = search_picker_row_rect(pop, index);
        cv.fill_rounded(
            px(row.x),
            px(row.y),
            px(row.w),
            px(row.h),
            px(5),
            theme.elevated,
        );
        cv.draw_text_ellipsis(
            ui_font,
            &item.name,
            (px(row.x + 8), px(row.y + 17)),
            11.0 * scale,
            theme.text,
            px(row.w - 16),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_search(
    cv: &mut Canvas<'_>,
    frame: FrameMetrics,
    ui_font: &Font,
    mono_font: &Font,
    theme: &Theme,
    core: &PopupCore,
    cover_bg: Option<&Cover>,
    playing_cover: Option<&Cover>,
    show_strip: bool,
) {
    let scale = frame.scale();
    let px = |value: i32| frame.px(value);
    let bw = px(1).max(1);
    let logical_width = frame.logical_width as i32;

    cv.draw_panel_frame(px(POPUP_RADIUS), bw, theme, cover_bg);

    // Header: logo, search field, "?" help, and playlists grid.
    let logo = search_logo_rect();
    cv.draw_bitbar_logo(
        px(logo.x),
        px(logo.y),
        px(logo.w),
        theme.text,
        theme.accent_lit,
        scale,
    );
    let grid_rect = search_grid_button_rect();
    let help_rect = search_help_button_rect();
    let hover_help = matches!(core.search_hover, Some(SearchHover::Help));
    let hover_grid = matches!(core.search_hover, Some(SearchHover::Grid));
    for (rect, hovered, active) in [
        (help_rect, hover_help, core.search_help_open),
        (grid_rect, hover_grid, core.search_grid_open),
    ] {
        if active {
            cv.fill_rounded(
                px(rect.x),
                px(rect.y),
                px(rect.w),
                px(rect.h),
                px(7),
                theme.accent_bg,
            );
        } else if hovered {
            cv.fill_rounded(
                px(rect.x),
                px(rect.y),
                px(rect.w),
                px(rect.h),
                px(7),
                theme.hover,
            );
        }
    }
    let btn_col = |active: bool, hovered: bool| {
        if active || hovered {
            theme.accent_lit
        } else {
            theme.text_muted
        }
    };
    let q_size = 14.0 * scale;
    let q_mark = "?";
    let qw = text_width(ui_font, q_mark, 13.0 * scale).ceil() as i32;
    cv.draw_text(
        ui_font,
        q_mark,
        (
            px(help_rect.x) + (px(help_rect.w) - qw) / 2,
            px(help_rect.y + help_rect.h / 2 + 5),
        ),
        13.0 * scale,
        btn_col(core.search_help_open, hover_help),
        qw + 4,
    );
    cv.draw_grid_icon(
        px(grid_rect.x) + px(10),
        px(grid_rect.y) + px(10),
        px(11),
        btn_col(core.search_grid_open, hover_grid),
        scale,
    );

    let input_left = logo.right() + 10;
    let input_right = help_rect.x - 8;
    let baseline = px(SEARCH_HEADER_TOP + 29);
    let query = core.query.as_str();
    let total_results = core.visible_search_count();
    let counter_text = if query.is_empty() {
        String::new()
    } else if total_results == 0 {
        "0 / 0".to_owned()
    } else {
        format!("{} / {}", core.selected + 1, total_results)
    };
    let csize = 9.5 * scale;
    let counter_w = if counter_text.is_empty() {
        0
    } else {
        text_width(mono_font, &counter_text, csize).ceil() as i32 + px(10)
    };
    // Prototype mode chip (SONGS / COMMANDS) sits between the field and the counter.
    let mode_text: &str = if query.trim().is_empty() {
        ""
    } else if query.trim_start().starts_with('/') {
        "COMMANDS"
    } else {
        "SONGS"
    };
    let chip_size = 9.0 * scale;
    let chip_text_w = if mode_text.is_empty() {
        0
    } else {
        text_width(mono_font, mode_text, chip_size).ceil() as i32
    };
    let chip_w = if mode_text.is_empty() {
        0
    } else {
        chip_text_w + px(16)
    };
    let chip_gap = if mode_text.is_empty() { 0 } else { px(8) };
    let field_max_w =
        (px(input_right) - px(input_left) - counter_w - chip_w - chip_gap).max(px(40));
    let caret_w = (1.5 * scale).ceil().max(1.0) as i32;
    if query.is_empty() {
        cv.fill_rect(
            px(input_left),
            px(SEARCH_HEADER_TOP + 16),
            caret_w,
            px(16),
            theme.accent_lit,
        );
        cv.draw_text(
            ui_font,
            "Search music, type / for commands",
            (px(input_left) + caret_w + px(2), baseline),
            q_size,
            theme.text_muted,
            field_max_w,
        );
    } else {
        let q_w = text_width(ui_font, query, q_size).ceil() as i32;
        cv.draw_text(
            ui_font,
            query,
            (px(input_left), baseline),
            q_size,
            theme.text,
            field_max_w,
        );
        if q_w < field_max_w - px(6) {
            let caret_x = px(input_left) + q_w + px(2);
            cv.fill_rect(
                caret_x,
                px(SEARCH_HEADER_TOP + 16),
                caret_w,
                px(16),
                theme.accent_lit,
            );
            if let Some(suffix) = core.ghost_suffix() {
                let ghost_x = caret_x + caret_w + px(1);
                let ghost_budget = px(input_left) + field_max_w - ghost_x;
                if ghost_budget > px(8) {
                    cv.draw_text(
                        ui_font,
                        &suffix,
                        (ghost_x, baseline),
                        q_size,
                        theme.ghost_text(),
                        ghost_budget,
                    );
                }
            }
        }
        if !counter_text.is_empty() {
            cv.draw_text(
                mono_font,
                &counter_text,
                (px(input_right) - counter_w + px(6), baseline - px(1)),
                csize,
                theme.text_muted,
                counter_w,
            );
        }
        if !mode_text.is_empty() {
            let chip_h = px(20);
            let chip_y = px(SEARCH_HEADER_TOP + (SEARCH_HEADER_H - 20) / 2);
            let chip_x = px(input_right) - counter_w - chip_w - chip_gap;
            cv.fill_rounded(chip_x, chip_y, chip_w, chip_h, px(6), theme.accent_bg);
            cv.stroke_rounded(
                (chip_x, chip_y, chip_w, chip_h),
                px(6),
                bw,
                theme.border_strong,
            );
            cv.draw_text(
                mono_font,
                mode_text,
                (chip_x + px(8), chip_y + px(14)),
                chip_size,
                theme.accent_lit,
                chip_text_w + 4,
            );
        }
    }
    cv.fill_rect(
        px(SEARCH_PAD_X),
        px(SEARCH_DIVIDER_Y),
        px(logical_width - 2 * SEARCH_PAD_X),
        bw,
        theme.border,
    );

    // Update strip.
    if show_strip {
        let strip_top = SEARCH_DIVIDER_Y + 1;
        let available_update = core.available_update.as_ref();
        let update_state = core.update_state.as_ref();
        let strip_hover = core.search_strip_hover;
        cv.fill_rect(
            bw,
            px(strip_top),
            px(logical_width) - bw * 2,
            bw,
            theme.border,
        );
        let strip_base = px(strip_top + 20);
        let ready = update_state.and_then(|s| s.ready_exe.as_ref()).is_some();
        let err_msg = update_state.and_then(|s| s.error.as_deref());
        let downloading =
            update_state.is_some_and(|s| !ready && err_msg.is_none() && !s.up_to_date);
        if let Some(err) = err_msg {
            cv.draw_text_ellipsis(
                ui_font,
                err,
                (px(12), strip_base),
                11.5 * scale,
                theme.error,
                px(logical_width - 60),
            );
        } else if ready {
            let tag = update_state.map(|s| s.ready_tag.as_str()).unwrap_or("");
            let line = format!("Updated to {tag} · restart to apply");
            cv.draw_text_ellipsis(
                ui_font,
                &line,
                (px(SEARCH_PAD_X), strip_base),
                11.5 * scale,
                theme.text_dim,
                px(logical_width - 60),
            );
        } else if downloading {
            let st = update_state.unwrap();
            let pct = st
                .total
                .filter(|t| *t > 0)
                .map(|t| format!(" · {:.0}%", (st.downloaded as f64 / t as f64) * 100.0))
                .unwrap_or_default();
            let line = format!("{}{pct}", st.stage);
            cv.draw_text_ellipsis(
                ui_font,
                &line,
                (px(SEARCH_PAD_X), strip_base),
                11.5 * scale,
                theme.text_dim,
                px(logical_width - 60),
            );
        } else if let Some(info) = available_update {
            let line = format!("Update available · {}", info.tag);
            cv.draw_text_ellipsis(
                ui_font,
                &line,
                (px(SEARCH_PAD_X), strip_base),
                11.5 * scale,
                theme.text_dim,
                px(logical_width - 60),
            );
        }
        let x_box_x = px(logical_width - 28);
        cv.draw_icon(
            x_box_x + px(3),
            px(strip_top + 11),
            px(10),
            Icon::Close,
            theme.text_dim,
        );
        if !downloading && err_msg.is_none() {
            let act_label = if ready { "restart" } else { "install" };
            let key_label = "ctrl+↵";
            let kw = text_width(mono_font, key_label, 10.0 * scale).ceil() as i32;
            let aw = text_width(mono_font, act_label, 10.0 * scale).ceil() as i32;
            let cluster_w = kw + px(5) + aw + px(12);
            let cluster_x = x_box_x - px(10) - cluster_w;
            let hovered = strip_hover == Some(StripHit::Action);
            if hovered {
                cv.fill_rounded(
                    cluster_x,
                    px(strip_top + 6),
                    cluster_w,
                    px(20),
                    px(4),
                    theme.hover,
                );
            }
            let k_col = if hovered { theme.text } else { theme.text_dim };
            let l_col = if hovered {
                theme.text
            } else {
                theme.text_muted
            };
            cv.draw_text(
                mono_font,
                key_label,
                (cluster_x + px(6), px(strip_top + 19)),
                10.0 * scale,
                k_col,
                kw + 4,
            );
            cv.draw_text(
                mono_font,
                act_label,
                (cluster_x + px(6) + kw + px(5), px(strip_top + 19)),
                10.0 * scale,
                l_col,
                aw + 4,
            );
        }
        cv.fill_rect(
            px(SEARCH_PAD_X),
            px(strip_top + STRIP_HEIGHT as i32),
            px(logical_width - 2 * SEARCH_PAD_X),
            bw,
            theme.border,
        );
    }

    let content_top = core.search_content_top();
    let content_bottom = core.search_content_bottom();
    let tracks = core.visible_search_tracks();

    if core.search_help_open {
        draw_section_head(
            cv,
            mono_font,
            theme,
            SEARCH_PAD_X + 2,
            logical_width - SEARCH_PAD_X,
            (content_top + SEARCH_SECTION_MT) as i32,
            "Keyboard shortcuts",
            scale,
            &px,
        );
        let entries = [
            ("Enter", "Play selected / run"),
            ("Ctrl+K", "Track actions menu"),
            ("/", "Slash command palette"),
            ("Tab", "Accept autocomplete"),
            ("↑ / ↓", "Move selection"),
            ("Esc", "Back / close popup"),
        ];
        let col_w = (logical_width - 2 * SEARCH_PAD_X - 16) / 2;
        let rows_top = search_rows_top(content_top);
        for (i, (key, label)) in entries.iter().enumerate() {
            let col = i % 2;
            let row = i / 2;
            let x = SEARCH_PAD_X + col as i32 * col_w;
            let y = rows_top + row as i32 * 40;
            let ksize = 8.5 * scale;
            let kw = text_width(mono_font, key, ksize).ceil() as i32;
            let cap_w = (kw + px(12)).max(px(40));
            cv.fill_rounded(px(x), px(y), cap_w, px(22), px(5), theme.drawer);
            cv.stroke_rounded((px(x), px(y), cap_w, px(22)), px(5), bw, theme.border);
            cv.draw_text(
                mono_font,
                key,
                (px(x) + (cap_w - kw) / 2, px(y + 15)),
                ksize,
                theme.text,
                kw + 4,
            );
            cv.draw_text_ellipsis(
                ui_font,
                label,
                (px(x) + cap_w + px(10), px(y + 16)),
                11.0 * scale,
                theme.text_dim,
                px(col_w) - cap_w - px(20),
            );
        }
    } else if core.search_grid_open {
        draw_section_head(
            cv,
            mono_font,
            theme,
            SEARCH_PAD_X + 2,
            logical_width - SEARCH_PAD_X,
            (content_top + SEARCH_SECTION_MT) as i32,
            "Playlists",
            scale,
            &px,
        );
        if core.search_playlists.is_empty() {
            cv.draw_text_ellipsis(
                ui_font,
                "No saved playlists yet · use /playlist save",
                (px(SEARCH_PAD_X + 2), px(search_rows_top(content_top) + 20)),
                11.5 * scale,
                theme.text_muted,
                px(logical_width - 2 * SEARCH_PAD_X - 4),
            );
        } else {
            for (i, item) in core.search_playlists.iter().take(6).enumerate() {
                let tile = search_grid_tile_rect(content_top, i);
                let hovered = matches!(core.search_hover, Some(SearchHover::GridTile(t)) if t == i);
                cv.fill_rounded(
                    px(tile.x),
                    px(tile.y),
                    px(tile.w),
                    px(tile.h),
                    px(10),
                    if hovered { theme.hover } else { theme.drawer },
                );
                cv.stroke_rounded(
                    (px(tile.x), px(tile.y), px(tile.w), px(tile.h)),
                    px(10),
                    bw,
                    if hovered {
                        theme.border_strong
                    } else {
                        theme.border
                    },
                );
                // Full-width swatch (prototype `.pl-swatch`) with an accent wash + initials.
                let sw = px(tile.w - 20);
                let sh = px(48);
                let sx = px(tile.x + 10);
                let sy = px(tile.y + 10);
                cv.fill_rounded(sx, sy, sw, sh, px(6), theme.elevated);
                let accent = theme.accent;
                cv.fill_rounded_fn(sx, sy, sw, sh, px(6), |pxx, pyy| {
                    let t = 1.0
                        - ((pxx - sx) as f32 / sw.max(1) as f32
                            + (pyy - sy) as f32 / sh.max(1) as f32)
                            / 2.0;
                    let a = (0.30 * t * 255.0).round().clamp(0.0, 255.0) as u8;
                    (a > 0).then(|| crate::ui::with_color_alpha(accent, a))
                });
                let init = initials(&item.name);
                let isz = 11.0 * scale;
                let iw = text_width(mono_font, &init, isz).ceil() as i32;
                cv.draw_text(
                    mono_font,
                    &init,
                    (sx + (sw - iw) / 2, sy + sh / 2 + px(4)),
                    isz,
                    theme.text,
                    iw + 4,
                );
                cv.draw_text_ellipsis(
                    ui_font,
                    &item.name,
                    (px(tile.x + 10), px(tile.y + 72)),
                    12.0 * scale,
                    theme.text,
                    px(tile.w - 20),
                );
                let count_label = format!("{} tracks", item.tracks.len());
                cv.draw_text(
                    mono_font,
                    &count_label,
                    (px(tile.x + 10), px(tile.y + 88)),
                    10.0 * scale,
                    theme.text_muted,
                    px(tile.w - 20),
                );
            }
        }
    } else if query.trim().is_empty() {
        let hero = search_hero_rect(content_top);
        cv.fill_rounded(
            px(hero.x),
            px(hero.y),
            px(hero.w),
            px(hero.h),
            px(12),
            theme.drawer,
        );
        cv.draw_hero_glow(
            px(hero.x),
            px(hero.y),
            px(hero.w),
            px(hero.h),
            px(12),
            theme,
        );
        cv.stroke_rounded(
            (px(hero.x), px(hero.y), px(hero.w), px(hero.h)),
            px(12),
            bw,
            theme.border,
        );
        cv.draw_horizon_wave(
            px(hero.x) + bw,
            px(hero.y + hero.h - 42),
            px(hero.w) - 2 * bw,
            px(42) - bw,
            px(12) - bw,
            core.horizon_phase,
            theme,
            scale,
        );
        if let Some(parts) = local_time_parts() {
            let weekdays = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
            let months = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ];
            let weekday = weekdays.get(parts.weekday).copied().unwrap_or("Sun");
            let month = months
                .get((parts.month as usize).saturating_sub(1))
                .copied()
                .unwrap_or("Jan");
            // Greeting and date share one line, so nothing is left to collide with the wave.
            let greeting = format!(
                "{} \u{b7} {weekday}, {month} {}",
                greeting_for_hour(parts.hour),
                parts.day
            );
            cv.draw_text(
                ui_font,
                &greeting,
                (px(hero.x + 16), px(hero.y + 26)),
                11.0 * scale,
                theme.text_dim,
                px(hero.w / 2 + 40),
            );
            // Clock with the prototype's breathing sun-colored colon.
            let csize = 38.0 * scale;
            let hour_text = format!("{:02}", parts.hour);
            let minute_text = format!("{:02}", parts.minute);
            let hw = text_width(ui_font, &hour_text, csize).ceil() as i32;
            let colon_w = text_width(ui_font, ":", csize).ceil() as i32;
            let mw = text_width(ui_font, &minute_text, csize).ceil() as i32;
            let clock_x = px(hero.x + 16);
            let clock_base = px(hero.y + 64);
            cv.draw_text(
                ui_font,
                &hour_text,
                (clock_x, clock_base),
                csize,
                theme.text,
                hw + 4,
            );
            let breath = 0.66 + 0.34 * (core.breath_phase * std::f32::consts::TAU).cos();
            let colon_col = crate::ui::with_color_alpha(
                crate::ui::bgra(0xFF, 0xC7, 0x77),
                (breath * 255.0).round().clamp(0.0, 255.0) as u8,
            );
            cv.draw_text(
                ui_font,
                ":",
                (clock_x + hw, clock_base),
                csize,
                colon_col,
                colon_w + 4,
            );
            cv.draw_text(
                ui_font,
                &minute_text,
                (clock_x + hw + colon_w, clock_base),
                csize,
                theme.text,
                mw + 4,
            );
            // Right-top status block: drawn note icon (the U+266B glyph is missing from
            // Inter and rendered as a "no glyph" box) + queue count.
            let queue_len = core.status.as_ref().map(|s| s.queue_length).unwrap_or(0);
            let count = queue_len.to_string();
            let tsize = 18.0 * scale;
            let tw = text_width(ui_font, &count, tsize).ceil() as i32;
            let icon_sz = px(17);
            let right = px(hero.right() - 16);
            cv.draw_text(
                ui_font,
                &count,
                (right - tw, px(hero.y + 30)),
                tsize,
                theme.text,
                tw + 4,
            );
            cv.draw_icon(
                right - tw - px(6) - icon_sz,
                px(hero.y + 30) - icon_sz + px(2),
                icon_sz,
                Icon::Note,
                theme.accent_lit,
            );
            let stat_sub = if queue_len == 0 {
                "Queue empty"
            } else {
                "In queue"
            };
            let ssize = 11.0 * scale;
            let sw = text_width(ui_font, stat_sub, ssize).ceil() as i32;
            cv.draw_text(
                ui_font,
                stat_sub,
                (right - sw, px(hero.y + 46)),
                ssize,
                theme.text_dim,
                sw + 4,
            );
        }
        let geom = now_playing_geometry(NowPlayingStyle::Search, search_np_rect(content_top));
        draw_now_playing(
            cv,
            &geom,
            theme,
            ui_font,
            mono_font,
            scale,
            core,
            playing_cover,
        );
    } else {
        let section = "Songs";
        draw_section_head(
            cv,
            mono_font,
            theme,
            SEARCH_PAD_X + 2,
            logical_width - SEARCH_PAD_X,
            (content_top + SEARCH_SECTION_MT) as i32,
            section,
            scale,
            &px,
        );
        let rows_top = search_rows_top(content_top);
        if tracks.is_empty() {
            let msg = if !core.message.is_empty() {
                core.message.as_str()
            } else {
                "No results"
            };
            let lower = msg.to_ascii_lowercase();
            let color =
                if lower.contains("error") || lower.contains("failed") || lower.contains("offline")
                {
                    theme.error
                } else {
                    theme.text_muted
                };
            cv.draw_text_ellipsis(
                ui_font,
                msg,
                (px(SEARCH_PAD_X + 2), px(rows_top + 22)),
                12.0 * scale,
                color,
                px(logical_width - 2 * SEARCH_PAD_X - 4),
            );
        } else {
            let visible = tracks.len().min(VISIBLE_ROWS);
            let scroll_px = core.search_scroll.current;
            let clip_top = px(rows_top);
            let clip_bottom = clip_top + px(search_rows_height(visible) as i32);
            let scroll_scaled = (scroll_px.max(0.0) * f64::from(scale)).round() as i32;
            {
                let mut list_cv = cv.clipped(clip_top, clip_bottom);
                for (idx, track) in tracks.iter().enumerate() {
                    let rect = search_row_rect(content_top, idx);
                    let row_y = px(rect.y) - scroll_scaled;
                    let row_h = px(rect.h);
                    if row_y + row_h <= clip_top {
                        continue;
                    }
                    if row_y >= clip_bottom {
                        break;
                    }
                    let is_sel = idx == core.selected;
                    let is_hov = core.search_hover_row == Some(idx);
                    if is_sel {
                        list_cv.fill_rounded(
                            px(rect.x),
                            row_y,
                            px(rect.w),
                            row_h,
                            px(9),
                            theme.selected,
                        );
                        list_cv.stroke_rounded(
                            (px(rect.x), row_y, px(rect.w), row_h),
                            px(9),
                            bw,
                            theme.border_strong,
                        );
                    } else if is_hov {
                        list_cv.fill_rounded(
                            px(rect.x),
                            row_y,
                            px(rect.w),
                            row_h,
                            px(9),
                            theme.hover,
                        );
                    }
                    let art_x = px(rect.x + 10);
                    let art_y = row_y + px((rect.h - 26) / 2);
                    let art_sz = px(26);
                    list_cv.fill_rounded(art_x, art_y, art_sz, art_sz, px(6), theme.elevated);
                    if let Some(bytes) = cached_cover(&track.thumbnail) {
                        list_cv.draw_cover(
                            (art_x, art_y),
                            art_sz,
                            px(6),
                            if is_sel { 255 } else { 230 },
                            &bytes,
                        );
                    } else {
                        draw_cover_placeholder(
                            &mut list_cv,
                            mono_font,
                            theme,
                            (art_x, art_y),
                            art_sz,
                            px(6),
                            &track.title,
                            9.5 * scale,
                        );
                    }
                    // Right-side meta: quality · duration · verb pill (selected rows).
                    let mut right_x = px(rect.right()) - px(10);
                    let msize = 10.0 * scale;
                    if is_sel {
                        let verb = "PLAY";
                        let vw = text_width(mono_font, verb, 9.0 * scale).ceil() as i32;
                        let pill_w = vw + px(12);
                        let pill_h = px(16);
                        let pill_x = right_x - pill_w;
                        let pill_y = row_y + (row_h - pill_h) / 2;
                        list_cv.fill_rounded(pill_x, pill_y, pill_w, pill_h, px(5), theme.text);
                        list_cv.draw_text(
                            mono_font,
                            verb,
                            (pill_x + px(6), pill_y + pill_h - px(4)),
                            9.0 * scale,
                            theme.accent_on,
                            vw + 4,
                        );
                        right_x = pill_x - px(8);
                    }
                    let dur = format_clock(track.duration.map_or(0.0, |d| d as f64));
                    let dw = text_width(mono_font, &dur, msize).ceil() as i32;
                    list_cv.draw_text(
                        mono_font,
                        &dur,
                        (right_x - dw, row_y + px(25)),
                        msize,
                        theme.text_muted,
                        dw + 4,
                    );
                    right_x -= dw + px(8);
                    if !track.quality.is_empty() {
                        let q = track.quality.to_ascii_uppercase();
                        let qw = text_width(mono_font, &q, msize).ceil() as i32;
                        if qw + px(8) < right_x - px(120) {
                            list_cv.draw_text(
                                mono_font,
                                &q,
                                (right_x - qw, row_y + px(25)),
                                msize,
                                theme.text_muted,
                                qw + 4,
                            );
                            right_x -= qw + px(8);
                        }
                    }
                    let text_x = art_x + art_sz + px(11);
                    let text_w = (right_x - text_x).max(px(20));
                    draw_title_highlight(
                        &mut list_cv,
                        ui_font,
                        &track.title,
                        query.trim().trim_start_matches('/'),
                        (text_x, row_y + px(18)),
                        13.0 * scale,
                        text_w,
                        theme.text,
                        theme.accent_lit,
                    );
                    let sub = if track.album.is_empty() {
                        track.artist.clone()
                    } else {
                        format!("{} · {}", track.artist, track.album)
                    };
                    list_cv.draw_text_ellipsis(
                        ui_font,
                        &sub,
                        (text_x, row_y + px(33)),
                        11.0 * scale,
                        if is_sel {
                            theme.text_dim
                        } else {
                            theme.text_muted
                        },
                        text_w,
                    );
                }
            }
            draw_scrollbar(
                cv,
                ScrollbarTrack {
                    right_edge_px: px(logical_width),
                    top_px: clip_top,
                    track_h_px: clip_bottom - clip_top,
                    total: tracks.len(),
                    visible: VISIBLE_ROWS,
                    row_h: SONG_ROW_HEIGHT,
                    scroll_px,
                },
                theme,
                scale,
                theme.text_muted,
            );
        }
    }

    // Footer hint line (prototype `.footer`): hairline + key caps + results count.
    let foot_base = px(content_bottom + 31);
    cv.fill_rect(
        px(SEARCH_PAD_X),
        px(content_bottom + 10),
        px(logical_width - 2 * SEARCH_PAD_X),
        bw,
        theme.border,
    );
    let fsize = 9.0 * scale;
    let hints: &[(&str, &str)] = &[
        ("Enter", "Play"),
        ("Ctrl+K", "Actions"),
        ("/", "Commands"),
        ("Esc", "Close"),
    ];
    let mut hx = px(SEARCH_PAD_X + 2);
    let chip_top = px(content_bottom + 18);
    for (key, label) in hints {
        let kw = text_width(mono_font, key, fsize).ceil() as i32;
        let chip_w = kw + px(10);
        cv.stroke_rounded((hx, chip_top, chip_w, px(18)), px(3), bw, theme.border);
        cv.draw_text(
            mono_font,
            key,
            (hx + px(5), foot_base),
            fsize,
            theme.text_dim,
            kw + 4,
        );
        hx += chip_w + px(5);
        let lw = text_width(ui_font, label, 10.0 * scale).ceil() as i32;
        cv.draw_text(
            ui_font,
            label,
            (hx, foot_base),
            10.0 * scale,
            theme.text_muted,
            lw + 4,
        );
        hx += lw + px(12);
    }
    if !core.message.is_empty() && query.trim().is_empty() {
        // Transient status in the dashboard (rows area shows messages while searching).
        let msg = core.message.as_str();
        let lower = msg.to_ascii_lowercase();
        let is_err = lower.contains("error")
            || lower.contains("failed")
            || lower.contains("offline")
            || lower.contains("could not");
        let msize = 10.0 * scale;
        let budget = px(230);
        let mw = text_width(ui_font, msg, msize).ceil() as i32;
        let draw_w = mw.min(budget);
        cv.draw_text_ellipsis(
            ui_font,
            msg,
            (px(logical_width - SEARCH_PAD_X - 2) - draw_w, foot_base),
            msize,
            if is_err { theme.error } else { theme.text_dim },
            draw_w,
        );
    } else {
        let count_label = if query.trim().is_empty() {
            let n = core.status.as_ref().map_or(0, |s| s.queue_length);
            format!("{} IN QUEUE", n)
        } else {
            format!("{} RESULTS", tracks.len())
        };
        let csize = 10.0 * scale;
        let cw = text_width(mono_font, &count_label, csize).ceil() as i32;
        cv.draw_text(
            mono_font,
            &count_label,
            (px(logical_width - SEARCH_PAD_X - 2) - cw, foot_base),
            csize,
            theme.text_muted,
            cw + 4,
        );
    }

    if core.search_actions_open {
        let pop = search_actions_rect(content_bottom);
        cv.fill_rounded(
            px(pop.x),
            px(pop.y),
            px(pop.w),
            px(pop.h),
            px(10),
            theme.drawer,
        );
        cv.stroke_rounded(
            (px(pop.x), px(pop.y), px(pop.w), px(pop.h)),
            px(10),
            bw,
            theme.border_strong,
        );
        // Header: "ACTIONS · {item}" (prototype `.actions-popover h4`).
        let item_title = core
            .selected_search_track()
            .map(|t| t.title)
            .unwrap_or_default();
        let head = if item_title.is_empty() {
            "ACTIONS".to_string()
        } else {
            format!("ACTIONS · {}", item_title.to_ascii_uppercase())
        };
        cv.draw_text(
            mono_font,
            &head,
            (px(pop.x + 12), px(pop.y + 20)),
            9.0 * scale,
            theme.text_muted,
            px(pop.w - 24),
        );
        let entries = [
            ("Play now", "Enter"),
            ("Play next", "Shift+↵"),
            ("Add to queue", "Q"),
            ("Add to playlist…", "P"),
        ];
        for (i, (label, key)) in entries.iter().enumerate() {
            let row = search_action_row_rect(content_bottom, i);
            let active = i == core.search_action_selected
                || matches!(core.search_hover, Some(SearchHover::Action(a)) if a == i);
            if active {
                cv.fill_rounded(
                    px(row.x),
                    px(row.y),
                    px(row.w),
                    px(row.h),
                    px(6),
                    theme.accent_bg,
                );
            }
            cv.draw_text(
                ui_font,
                label,
                (px(row.x + 8), px(row.y + 20)),
                12.0 * scale,
                if active { theme.accent_lit } else { theme.text },
                px(row.w - 70),
            );
            let ks = 10.0 * scale;
            let kw = text_width(mono_font, key, ks).ceil() as i32;
            let chip_w = kw + px(12);
            let chip_x = px(row.right() - 8) - chip_w;
            cv.stroke_rounded(
                (chip_x, px(row.y + 7), chip_w, px(16)),
                px(4),
                bw,
                theme.border,
            );
            cv.draw_text(
                mono_font,
                key,
                (chip_x + px(6), px(row.y + 19)),
                ks,
                theme.text_muted,
                kw + 4,
            );
        }
    }

    if let Some(pop) = core.picker_pop_rect() {
        draw_picker_popup(
            cv,
            pop,
            &core.picker_playlists,
            theme,
            ui_font,
            mono_font,
            scale,
        );
    }
}

struct PaletteRender<'a> {
    ui_font: &'a Font,
    mono_font: &'a Font,
    query: &'a str,
    selected: usize,
    /// Row under the mouse cursor (palette rows highlight on hover).
    hover_row: Option<usize>,
    scroll_px: f64,
    message: &'a str,
    settings: &'a Settings,
    view: PaletteView,
    items: &'a [Row],
    eq_band: Option<usize>,
    filter: Option<&'a str>,
    input: Option<&'a Input>,
    available_update: Option<&'a ReleaseInfo>,
    update_state: Option<&'a UpdateUiState>,
    cover: Option<&'a Cover>,
}

/// One logo per slash command — mirrors the prototype's per-command `.row-art`.
fn command_icon(name: &str) -> crate::ui::Icon {
    match name {
        "/theme" => crate::ui::Icon::Theme,
        "/quality" => crate::ui::Icon::Quality,
        "/eq" => crate::ui::Icon::Equalizer,
        "/playlist" => crate::ui::Icon::Playlist,
        "/scrobble" => crate::ui::Icon::Scrobble,
        "/update" => crate::ui::Icon::Update,
        "/login" => crate::ui::Icon::Login,
        "/addons" => crate::ui::Icon::Addons,
        "/settings" => crate::ui::Icon::Settings,
        "/queue" => crate::ui::Icon::Queue,
        "/mini" => crate::ui::Icon::Mini,
        _ => crate::ui::Icon::Terminal,
    }
}

fn render_commands(
    cv: &mut Canvas<'_>,
    frame: FrameMetrics,
    theme: &Theme,
    app: PaletteRender<'_>,
) {
    let PaletteRender {
        ui_font,
        mono_font,
        query,
        selected,
        scroll_px,
        message,
        settings,
        ..
    } = app;
    let eq_preset = settings.preset_index();
    let scale = frame.scale();
    let px = |value: i32| frame.px(value);
    let bw = px(1).max(1);
    let logical_width = frame.logical_width;
    let logical_height = frame.logical_height;
    let _ = frame.buffer_height;
    let _ = frame.buffer_width;

    cv.draw_panel_frame(px(POPUP_RADIUS), bw, theme, app.cover);

    let hints: &[(&str, &str)] = if app.input.is_some() {
        &[("enter", "save"), ("ctrl+v", "paste"), ("esc", "cancel")]
    } else if app.view == PaletteView::Eq {
        &[
            ("←→", "preset"),
            ("tab", "band"),
            ("↑↓", "gain"),
            ("esc", "back"),
        ]
    } else if app.view == PaletteView::Update {
        if app
            .update_state
            .as_ref()
            .is_some_and(|s| s.ready_exe.is_some())
        {
            &[("enter", "restart"), ("esc", "later")]
        } else {
            &[("esc", "back")]
        }
    } else if app.view == PaletteView::Commands {
        &[("enter", "open"), ("esc", "close")]
    } else {
        &[("enter", "open"), ("/", "filter"), ("esc", "back")]
    };
    let rule_x = draw_field_hints(
        cv,
        mono_font,
        theme,
        px(logical_width as i32 - 12),
        px(1),
        scale,
        hints,
    );
    let field_max_w = (rule_x - px(24)).max(px(40));

    let title = if let Some(input) = app.input {
        input.field.title().into()
    } else if let Some(filter) = app.filter {
        let scope = app
            .view
            .title()
            .unwrap_or_default()
            .split(' ')
            .next()
            .unwrap_or_default();
        format!("{scope} › /{}", filter.trim_start_matches('/'))
    } else if app.view == PaletteView::Eq {
        "/eq · Equalizer".into()
    } else if let Some(title) = app.view.title() {
        title.into()
    } else {
        palette_input_label(query)
    };
    cv.draw_text_ellipsis(
        mono_font,
        &title,
        (px(12), px(29)),
        14.0 * scale,
        theme.text,
        field_max_w,
    );
    let tw = text_width(mono_font, &title, 14.0 * scale).ceil() as i32;
    if tw + px(4) < field_max_w {
        cv.fill_rect(
            px(12) + tw + px(2),
            px(16),
            (1.5 * scale).ceil().max(1.0) as i32,
            px(16),
            theme.accent,
        );
    }

    let body_top = 1 + INPUT_HEIGHT as i32;
    cv.fill_rect(
        bw,
        px(body_top),
        px(logical_width as i32) - bw * 2,
        bw,
        theme.border,
    );
    let rows_top = body_top + 1;

    if let Some(input) = app.input {
        let field_y = rows_top + 12;
        cv.fill_rounded(
            px(12),
            px(field_y),
            px(logical_width as i32 - 24),
            px(34),
            px(6),
            theme.selected,
        );
        cv.stroke_rounded(
            (px(12), px(field_y), px(logical_width as i32 - 24), px(34)),
            px(6),
            bw,
            theme.border_strong,
        );
        let color = if input.value.is_empty() {
            theme.text_muted
        } else {
            theme.text
        };
        cv.draw_text_ellipsis(
            mono_font,
            &input.display(),
            (px(22), px(field_y + 21)),
            12.0 * scale,
            color,
            px(logical_width as i32 - 44),
        );
    } else if app.view == PaletteView::Update {
        if let Some(state) = app.update_state {
            let stage_color = if state.error.is_some() {
                theme.error
            } else {
                theme.text
            };
            cv.draw_text_ellipsis(
                ui_font,
                &state.stage,
                (px(14), px(rows_top + 28)),
                13.0 * scale,
                stage_color,
                px(logical_width as i32 - 28),
            );
            let bar_x = px(14);
            let bar_y = px(rows_top + 44);
            let bar_w = px(logical_width as i32 - 28);
            let bar_h = px(6).max(3);
            cv.fill_rounded(bar_x, bar_y, bar_w, bar_h, px(3), theme.border_strong);
            let fill_ratio = if state.ready_exe.is_some() || state.up_to_date {
                1.0
            } else if let Some(total) = state.total.filter(|t| *t > 0) {
                (state.downloaded as f64 / total as f64).clamp(0.0, 1.0)
            } else if state.downloaded > 0 {
                0.35
            } else if state.error.is_some() {
                0.0
            } else {
                0.15
            };
            let fill_w = (bar_w as f64 * fill_ratio).round() as i32;
            if fill_w > 0 {
                cv.fill_rounded(
                    bar_x,
                    bar_y,
                    fill_w.min(bar_w),
                    bar_h,
                    px(3),
                    if state.error.is_some() {
                        theme.error
                    } else {
                        theme.accent
                    },
                );
            }
            let detail = if state.ready_exe.is_some() {
                format!(
                    "BitBar {} ready · Press Enter to restart BitBar & daemon",
                    state.ready_tag
                )
            } else if let Some(err) = state.error.as_deref() {
                err.to_owned()
            } else if state.up_to_date {
                "You are already on the latest release".into()
            } else if let Some(total) = state.total.filter(|t| *t > 0) {
                let pct = ((state.downloaded as f64 / total as f64) * 100.0)
                    .round()
                    .clamp(0.0, 100.0);
                format!(
                    "{} / {} · {pct:.0}%",
                    format_mb(state.downloaded),
                    format_mb(total)
                )
            } else if state.downloaded > 0 {
                format!("Downloaded {}", format_mb(state.downloaded))
            } else {
                format!("Current version: v{}", updater::current_version())
            };
            cv.draw_text_ellipsis(
                mono_font,
                &detail,
                (px(14), px(rows_top + 78)),
                10.5 * scale,
                if state.ready_exe.is_some() {
                    theme.accent
                } else if state.error.is_some() {
                    theme.error
                } else {
                    theme.text_dim
                },
                px(logical_width as i32 - 28),
            );
        }
    } else if app.view.title().is_some() {
        let matches = palette::matching_rows(app.items, app.filter);
        let visible_count = matches.len().min(VISIBLE_ROWS);
        let clip_top = px(rows_top);
        let row_h_px = px(COMMAND_ROW_HEIGHT as i32);
        let clip_bottom = clip_top + visible_count as i32 * row_h_px;
        let scroll_scaled = (scroll_px.max(0.0) * f64::from(scale)).round() as i32;
        {
            let mut list_cv = cv.clipped(clip_top, clip_bottom);
            for (item_pos, &index) in matches.iter().enumerate() {
                let row_y_px = clip_top + item_pos as i32 * row_h_px - scroll_scaled;
                if row_y_px + row_h_px <= clip_top {
                    continue;
                }
                if row_y_px >= clip_bottom {
                    break;
                }
                let item = &app.items[index];
                let active = item_pos == selected;
                let hovered = app.hover_row == Some(item_pos);
                if active {
                    list_cv.fill_rect(
                        bw,
                        row_y_px,
                        px(logical_width as i32) - bw * 2,
                        row_h_px,
                        theme.selected,
                    );
                } else if hovered {
                    list_cv.fill_rect(
                        bw,
                        row_y_px,
                        px(logical_width as i32) - bw * 2,
                        row_h_px,
                        theme.hover,
                    );
                }
                list_cv.draw_text_ellipsis(
                    mono_font,
                    &item.label,
                    (px(54), row_y_px + px(27)),
                    13.0 * scale,
                    if active { theme.text } else { theme.text_dim },
                    px(290),
                );
                let val_w = text_width(mono_font, &item.detail, 11.5 * scale).ceil() as i32;
                list_cv.draw_text(
                    mono_font,
                    &item.detail,
                    (px(logical_width as i32 - 16) - val_w, row_y_px + px(27)),
                    11.5 * scale,
                    if active {
                        theme.text_dim
                    } else {
                        theme.text_muted
                    },
                    val_w + 4,
                );
            }
        }
        draw_scrollbar(
            cv,
            ScrollbarTrack {
                right_edge_px: px(logical_width as i32),
                top_px: clip_top,
                track_h_px: clip_bottom - clip_top,
                total: matches.len(),
                visible: VISIBLE_ROWS,
                row_h: COMMAND_ROW_HEIGHT,
                scroll_px,
            },
            theme,
            scale,
            theme.text_muted,
        );
        if matches.is_empty() {
            cv.draw_text(
                ui_font,
                "No actions match",
                (px(54), px(rows_top + 27)),
                13.0 * scale,
                theme.text_dim,
                px(logical_width as i32 - 68),
            );
        }
    } else {
        let matches = match app.view {
            PaletteView::Commands => filtered_commands(query),
            PaletteView::Eq => filtered_commands("eq"),
            _ => Vec::new(),
        };
        if matches.is_empty() && app.view == PaletteView::Commands {
            cv.draw_text(
                ui_font,
                "No commands match",
                (px(54), px(rows_top + 27)),
                13.0 * scale,
                theme.text_dim,
                px(logical_width as i32 - 68),
            );
        }
        let visible_count = matches.len().min(VISIBLE_ROWS);
        let clip_top = px(rows_top);
        let row_h_px = px(COMMAND_ROW_HEIGHT as i32);
        let clip_bottom = clip_top + visible_count as i32 * row_h_px;
        let scroll_scaled = (scroll_px.max(0.0) * f64::from(scale)).round() as i32;
        {
            let mut list_cv = cv.clipped(clip_top, clip_bottom);
            for (item_pos, &command_index) in matches.iter().enumerate() {
                let row_y_px = clip_top + item_pos as i32 * row_h_px - scroll_scaled;
                if row_y_px + row_h_px <= clip_top {
                    continue;
                }
                if row_y_px >= clip_bottom {
                    break;
                }
                let command = COMMANDS[command_index];
                let active = item_pos == selected || app.view == PaletteView::Eq;
                let hovered = app.hover_row == Some(item_pos);
                if active {
                    list_cv.fill_rect(
                        bw,
                        row_y_px,
                        px(logical_width as i32) - bw * 2,
                        row_h_px,
                        theme.selected,
                    );
                } else if hovered {
                    list_cv.fill_rect(
                        bw,
                        row_y_px,
                        px(logical_width as i32) - bw * 2,
                        row_h_px,
                        theme.hover,
                    );
                }
                // Per-command logo tile (prototype `.row-art`): each command shows its
                // own icon instead of one shared glyph.
                let art_x = px(14);
                let art_y = row_y_px + px(9);
                let art_sz = px(26);
                list_cv.fill_rounded(art_x, art_y, art_sz, art_sz, px(6), theme.elevated);
                list_cv.draw_icon(
                    art_x + px(6),
                    art_y + px(6),
                    px(14),
                    command_icon(command.name),
                    if active || hovered {
                        theme.accent_lit
                    } else {
                        theme.text
                    },
                );
                list_cv.draw_text(
                    mono_font,
                    command.name,
                    (px(54), row_y_px + px(27)),
                    14.0 * scale,
                    if active { theme.text } else { theme.text_dim },
                    px(110),
                );
                let cmd_w = text_width(mono_font, command.name, 14.0 * scale).ceil() as i32;
                let dynamic_badge;
                let (badge, badge_accent) = match command.name {
                    "/theme" => (settings.theme.as_str(), false),
                    "/quality" => (settings.quality.as_str(), false),
                    "/eq" => (settings.preset_label(), false),
                    "/scrobble" => {
                        let st = scrobble::status();
                        if st.enabled && st.configured {
                            ("on", true)
                        } else if st.configured {
                            ("paused", false)
                        } else {
                            ("off", false)
                        }
                    }
                    "/update" => {
                        if let Some(info) = app.available_update {
                            (info.tag.as_str(), true)
                        } else {
                            dynamic_badge = format!("v{}", updater::current_version());
                            (dynamic_badge.as_str(), false)
                        }
                    }
                    _ => (command.badge, false),
                };
                let val_w = text_width(mono_font, badge, 12.0 * scale).ceil() as i32;
                let val_x = px(logical_width as i32 - 16) - val_w;
                let desc_x = px(54) + cmd_w + px(12);
                list_cv.draw_text_ellipsis(
                    ui_font,
                    command.description,
                    (desc_x, row_y_px + px(27)),
                    12.0 * scale,
                    if active {
                        theme.text_dim
                    } else {
                        theme.text_muted
                    },
                    (val_x - px(16) - desc_x).max(0),
                );
                let val_col = if badge_accent {
                    theme.accent
                } else if active {
                    theme.text_dim
                } else {
                    theme.text_muted
                };
                list_cv.draw_text(
                    mono_font,
                    badge,
                    (val_x, row_y_px + px(27)),
                    12.0 * scale,
                    val_col,
                    val_w + 4,
                );
            }
        }
        draw_scrollbar(
            cv,
            ScrollbarTrack {
                right_edge_px: px(logical_width as i32),
                top_px: clip_top,
                track_h_px: clip_bottom - clip_top,
                total: matches.len(),
                visible: VISIBLE_ROWS,
                row_h: COMMAND_ROW_HEIGHT,
                scroll_px,
            },
            theme,
            scale,
            theme.text_muted,
        );
    }

    if app.view == PaletteView::Eq {
        let x = 14;
        let y = rows_top + COMMAND_ROW_HEIGHT as i32 + 6;
        let w = logical_width as i32 - 28;
        let h = 114;
        cv.fill_rounded(px(x), px(y), px(w), px(h), px(6), theme.elevated);
        cv.stroke_rounded((px(x), px(y), px(w), px(h)), px(6), bw, theme.border_strong);
        for (index, preset) in settings::EQ_PRESET_LABELS.iter().enumerate() {
            let tab_width = (w - 14) / 4;
            let tab_x = x + 7 + index as i32 * tab_width;
            if index == eq_preset {
                cv.fill_rounded(
                    px(tab_x),
                    px(y + 6),
                    px(tab_width - 3),
                    px(18),
                    px(4),
                    theme.selected,
                );
            }
            let text_x =
                px(tab_x + tab_width / 2) - text_width(mono_font, preset, 8.5 * scale) as i32 / 2;
            cv.draw_text(
                mono_font,
                preset,
                (text_x, px(y + 18)),
                8.5 * scale,
                if index == eq_preset {
                    theme.text
                } else {
                    theme.text_dim
                },
                px(tab_width - 8),
            );
        }
        for (band, label) in settings::EQ_LABELS.iter().enumerate() {
            let bx = x + 8 + (band as i32 * 2 + 1) * (w - 16) / 10;
            let track_top = y + 34;
            let track_bottom = y + 88;
            cv.fill_rect(
                px(bx),
                px(track_top),
                px(2),
                px(track_bottom - track_top),
                theme.border_strong,
            );
            let gain = i32::from(settings.eq_gains[band]);
            let knob_y = track_top + 3 + (12 - gain) * (track_bottom - track_top - 6) / 24;
            let color = if app.eq_band == Some(band) {
                theme.accent
            } else {
                theme.text
            };
            cv.fill_rounded(px(bx - 3), px(knob_y - 3), px(8), px(8), px(4), color);
            cv.draw_text(
                mono_font,
                label,
                (px(bx - 12), px(y + 104)),
                7.5 * scale,
                color,
                px(28),
            );
        }
    }

    if !message.is_empty() && app.view != PaletteView::Update {
        let foot_y = logical_height as i32 - FOOTER_HEIGHT as i32 - 1;
        cv.fill_rect(
            bw,
            px(foot_y),
            px(logical_width as i32) - bw * 2,
            bw,
            theme.border,
        );
        let col = if message.to_ascii_lowercase().contains("unavailable")
            || message.to_ascii_lowercase().contains("error")
        {
            theme.error
        } else {
            theme.text_dim
        };
        cv.draw_text_ellipsis(
            mono_font,
            message,
            (px(12), px(foot_y + 17)),
            9.0 * scale,
            col,
            px(logical_width as i32 - 24),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_mini(
    cv: &mut Canvas<'_>,
    frame: FrameMetrics,
    ui_font: &Font,
    mono_font: &Font,
    theme: &Theme,
    core: &PopupCore,
    playing_cover: Option<&Cover>,
    message: &str,
) {
    let scale = frame.scale();
    let px = |value: i32| frame.px(value);
    let bw = px(1).max(1);
    let logical_width = frame.logical_width as i32;

    cv.draw_panel_frame(px(MINI_RADIUS), bw, theme, playing_cover);

    // Header: logo, wordmark, and either a transient message or the tag.
    let logo = Rect::new(MINI_PAD + 2, 14, 22, 22);
    cv.draw_bitbar_logo(
        px(logo.x),
        px(logo.y),
        px(logo.w),
        theme.text,
        theme.accent_lit,
        scale,
    );
    cv.draw_text(
        ui_font,
        "BitBar",
        (px(logo.right() + 8), px(30)),
        13.0 * scale,
        theme.text,
        px(110),
    );
    if message.is_empty() {
        let tag = "MUSIC-FIRST";
        let tsize = 8.0 * scale;
        let tw = text_width(mono_font, tag, tsize).ceil() as i32;
        cv.draw_text(
            mono_font,
            tag,
            (px(logical_width - MINI_PAD - 2) - tw, px(28)),
            tsize,
            theme.text_muted,
            tw + 4,
        );
    } else {
        let lower = message.to_ascii_lowercase();
        let err = lower.contains("error")
            || lower.contains("failed")
            || lower.contains("could not")
            || lower.contains("no saved");
        let mw = px(logical_width - MINI_PAD - 2 - 100);
        cv.draw_text_ellipsis(
            ui_font,
            message,
            (px(logical_width - MINI_PAD - 2) - mw, px(28)),
            9.5 * scale,
            if err { theme.error } else { theme.text_dim },
            mw,
        );
    }

    let geom = now_playing_geometry(NowPlayingStyle::Mini, mini_np_rect());
    draw_now_playing(
        cv,
        &geom,
        theme,
        ui_font,
        mono_font,
        scale,
        core,
        playing_cover,
    );

    let status = core.status.as_ref();
    let slots = mini_rows_slots(status);
    draw_section_head(
        cv,
        mono_font,
        theme,
        MINI_PAD + 2,
        logical_width - MINI_PAD,
        MINI_NP_BOTTOM + MINI_SECTION_MT,
        "Up next & recent",
        scale,
        &px,
    );
    for row in 0..slots {
        let rect = mini_row_rect(row);
        let track = if row == 0 {
            status.and_then(|s| s.track.as_ref())
        } else {
            status.and_then(|s| s.up_next.get(row - 1))
        };
        let selected = row == 0;
        let hovered = core.mini_hover_row == Some(row);
        if selected {
            cv.fill_rounded(
                px(rect.x),
                px(rect.y),
                px(rect.w),
                px(rect.h),
                px(9),
                theme.selected,
            );
            cv.stroke_rounded(
                (px(rect.x), px(rect.y), px(rect.w), px(rect.h)),
                px(9),
                bw,
                theme.border_strong,
            );
        } else if hovered {
            cv.fill_rounded(
                px(rect.x),
                px(rect.y),
                px(rect.w),
                px(rect.h),
                px(9),
                theme.hover,
            );
        }
        let Some(track) = track else {
            if row == 0 {
                cv.draw_text_ellipsis(
                    ui_font,
                    "Nothing playing",
                    (px(rect.x + 12), px(rect.y + 19)),
                    12.0 * scale,
                    theme.text_dim,
                    px(rect.w - 24),
                );
                cv.draw_text(
                    ui_font,
                    "Open search to play music",
                    (px(rect.x + 12), px(rect.y + 34)),
                    10.0 * scale,
                    theme.text_muted,
                    px(rect.w - 24),
                );
            }
            continue;
        };
        let art_x = px(rect.x + 8);
        let art_y = px(rect.y + 9);
        let art_sz = px(24);
        cv.fill_rounded(art_x, art_y, art_sz, art_sz, px(6), theme.elevated);
        if let Some(bytes) = cached_cover(&track.thumbnail) {
            cv.draw_cover((art_x, art_y), art_sz, px(6), 240, &bytes);
        } else {
            draw_cover_placeholder(
                cv,
                mono_font,
                theme,
                (art_x, art_y),
                art_sz,
                px(6),
                &track.title,
                8.5 * scale,
            );
        }
        // Right-side meta: quality · duration · verb pill (selected rows).
        let mut right_x = px(rect.right()) - px(8);
        let msize = 9.5 * scale;
        if selected {
            let verb = "PLAY";
            let vw = text_width(mono_font, verb, 8.0 * scale).ceil() as i32;
            let pill_w = vw + px(10);
            let pill_h = px(14);
            let pill_x = right_x - pill_w;
            let pill_y = px(rect.y) + (px(rect.h) - pill_h) / 2;
            cv.fill_rounded(pill_x, pill_y, pill_w, pill_h, px(5), theme.text);
            cv.draw_text(
                mono_font,
                verb,
                (pill_x + px(5), pill_y + pill_h - px(4)),
                8.0 * scale,
                theme.accent_on,
                vw + 4,
            );
            right_x = pill_x - px(6);
        }
        let dur = format_clock(track.duration.map_or(0.0, |d| d as f64));
        let dw = text_width(mono_font, &dur, msize).ceil() as i32;
        cv.draw_text(
            mono_font,
            &dur,
            (right_x - dw, px(rect.y + 25)),
            msize,
            theme.text_muted,
            dw + 4,
        );
        right_x -= dw + px(6);
        if !track.quality.is_empty() {
            let q = track.quality.to_ascii_uppercase();
            let qw = text_width(mono_font, &q, msize).ceil() as i32;
            if qw + px(6) < right_x - px(110) {
                cv.draw_text(
                    mono_font,
                    &q,
                    (right_x - qw, px(rect.y + 25)),
                    msize,
                    theme.text_muted,
                    qw + 4,
                );
                right_x -= qw + px(6);
            }
        }
        let text_x = art_x + art_sz + px(9);
        let text_w = (right_x - text_x).max(px(20));
        cv.draw_text_ellipsis(
            ui_font,
            &track.title,
            (text_x, px(rect.y + 19)),
            12.0 * scale,
            theme.text,
            text_w,
        );
        cv.draw_text_ellipsis(
            ui_font,
            &track.artist,
            (text_x, px(rect.y + 34)),
            10.0 * scale,
            theme.text_dim,
            text_w,
        );
    }

    let head_top = mini_pinned_head_top(slots);
    draw_section_head(
        cv,
        mono_font,
        theme,
        MINI_PAD + 2,
        logical_width - MINI_PAD,
        head_top,
        "Pinned playlists",
        scale,
        &px,
    );
    let pills = core.mini_pills_geometry();
    if pills.is_empty() {
        cv.draw_text(
            ui_font,
            "No saved playlists yet · use /playlist save",
            (px(MINI_PAD + 4), px(mini_pills_top(slots) + 16)),
            9.5 * scale,
            theme.text_muted,
            px(logical_width - 2 * MINI_PAD - 8),
        );
    } else {
        for (rect, name) in pills {
            cv.fill_rounded(
                px(rect.x),
                px(rect.y),
                px(rect.w),
                px(rect.h),
                px(8),
                theme.drawer,
            );
            cv.stroke_rounded(
                (px(rect.x), px(rect.y), px(rect.w), px(rect.h)),
                px(8),
                bw,
                theme.border,
            );
            cv.draw_text_ellipsis(
                ui_font,
                &name,
                (px(rect.x + 9), px(rect.y + 16)),
                10.0 * scale,
                theme.text_dim,
                px(rect.w - 18),
            );
        }
    }

    if let Some(pop) = core.picker_pop_rect() {
        draw_picker_popup(
            cv,
            pop,
            &core.picker_playlists,
            theme,
            ui_font,
            mono_font,
            scale,
        );
    }
}
