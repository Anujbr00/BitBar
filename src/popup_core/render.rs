use super::*;

fn format_mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

impl PopupCore {
    #[allow(dead_code)]
    pub fn has_active_scroll(&self) -> bool {
        self.search_scroll.animating()
            || self.command_scroll.animating()
            || self.mini_playlist_scroll.animating()
            || self.mini_queue_scroll.animating()
    }

    pub fn step_animations(&mut self) -> bool {
        let dt = self.last_anim_tick.elapsed().as_secs_f64();
        self.last_anim_tick = Instant::now();
        let a = self.search_scroll.step(dt);
        let b = self.command_scroll.step(dt);
        let c = self.mini_playlist_scroll.step(dt);
        let d = self.mini_queue_scroll.step(dt);
        a || b || c || d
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
        let accent = ui::accent_from_cover(cover.as_deref());
        let theme = Theme::from_name(&self.settings.theme, accent);
        let tracks = if self.mode == PopupMode::Search && !self.command_palette {
            self.visible_search_tracks()
        } else {
            Vec::new()
        };
        let ghost = if self.mode == PopupMode::Search && !self.command_palette {
            self.ghost_suffix()
        } else {
            None
        };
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
            render_mini(
                &mut cv,
                frame,
                &self.font,
                &self.mono_font,
                &theme,
                MiniRender {
                    status: self.status.as_ref(),
                    cover: cover.as_ref(),
                    disc_angle: self.disc_angle,
                    drag_target: self.drag_target,
                    drag_value: self.drag_value,
                    hover: self.mini_hover,
                    hover_row: self.mini_hover_row,
                    hover_plus: self.mini_hover_plus,
                    message: flash_msg.unwrap_or(&self.message),
                    panel: self.mini_panel,
                    pipeline_stage: self.mini_pipeline_stage,
                    playlists: &self.mini_playlists,
                    account_playlists: &self.mini_account_playlists,
                    playlist_scroll_px: self.mini_playlist_scroll.current,
                    queue_scroll_px: self.mini_queue_scroll.current,
                    new_playlist_input: self.mini_new_playlist.as_deref(),
                },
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
                    cover: cover.as_deref(),
                },
            );
        } else {
            render(
                &mut cv,
                frame,
                &self.font,
                &self.mono_font,
                &theme,
                SearchRender {
                    query: &self.query,
                    ghost: ghost.as_deref(),
                    tracks: &tracks,
                    selected: self.selected,
                    scroll_px: self.search_scroll.current,
                    hover_row: self.search_hover_row,
                    strip_hover: self.search_strip_hover,
                    message: &self.message,
                    available_update: show_strip
                        .then_some(self.available_update.as_ref())
                        .flatten(),
                    update_state: show_strip.then_some(self.update_state.as_ref()).flatten(),
                    cover_bg: cover.as_deref(),
                },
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

struct SearchRender<'a> {
    query: &'a str,
    ghost: Option<&'a str>,
    tracks: &'a [Track],
    selected: usize,
    scroll_px: f64,
    hover_row: Option<usize>,
    strip_hover: Option<StripHit>,
    message: &'a str,
    available_update: Option<&'a ReleaseInfo>,
    update_state: Option<&'a UpdateUiState>,
    cover_bg: Option<&'a [u8]>,
}

fn render(
    cv: &mut Canvas<'_>,
    frame: FrameMetrics,
    ui_font: &Font,
    mono_font: &Font,
    theme: &Theme,
    app: SearchRender<'_>,
) {
    let SearchRender {
        query,
        ghost,
        tracks,
        selected,
        scroll_px,
        hover_row,
        strip_hover,
        message,
        available_update,
        update_state,
        cover_bg,
    } = app;
    let width = frame.buffer_width as usize;
    let scale = frame.scale();
    let px = |value: i32| frame.px(value);
    let bw = px(1).max(1);
    let logical_width = frame.logical_width;
    let _ = frame.logical_height;

    cv.draw_panel_frame(px(POPUP_RADIUS), bw, theme, cover_bg);

    let hints: &[(&str, &str)] = &[
        ("tab", "accept"),
        ("enter", "play"),
        ("/", "commands"),
        ("esc", "close"),
    ];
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
    let query_size = 14.0 * scale;
    let baseline = px(29);
    let caret_w = (1.5 * scale).ceil().max(1.0) as i32;
    if query.is_empty() {
        cv.fill_rect(px(12), px(16), caret_w, px(16), theme.accent);
        cv.draw_text(
            ui_font,
            "Search songs",
            (px(12) + caret_w + px(1), baseline),
            query_size,
            theme.text_muted,
            field_max_w - caret_w - px(2),
        );
    } else {
        let q_w = text_width(ui_font, query, query_size).ceil() as i32;
        cv.draw_text(
            ui_font,
            query,
            (px(12), baseline),
            query_size,
            theme.text,
            field_max_w,
        );
        if q_w < field_max_w - px(6) {
            let caret_x = px(12) + q_w + px(2);
            cv.fill_rect(caret_x, px(16), caret_w, px(16), theme.accent);
            if let Some(suffix) = ghost {
                let ghost_x = caret_x + caret_w + px(1);
                let ghost_budget = field_max_w - (ghost_x - px(12));
                if ghost_budget > px(8) {
                    cv.draw_text(
                        ui_font,
                        suffix,
                        (ghost_x, baseline),
                        query_size,
                        theme.ghost_text(),
                        ghost_budget,
                    );
                }
            }
        }
    }

    let mut cur_y = 1 + INPUT_HEIGHT as i32;
    let show_strip = update_state.is_some() || available_update.is_some();
    if show_strip {
        cv.fill_rect(
            bw,
            px(cur_y),
            px(logical_width as i32) - bw * 2,
            bw,
            theme.border,
        );
        let strip_base = px(cur_y + 20);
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
                px(logical_width as i32 - 60),
            );
        } else if ready {
            let tag = update_state.map(|s| s.ready_tag.as_str()).unwrap_or("");
            let prefix = "Updated to";
            cv.draw_text(
                ui_font,
                prefix,
                (px(12), strip_base),
                12.0 * scale,
                theme.text_dim,
                px(80),
            );
            let pw = text_width(ui_font, prefix, 12.0 * scale).ceil() as i32;
            cv.draw_text(
                mono_font,
                tag,
                (px(12) + pw + px(8), strip_base),
                11.0 * scale,
                theme.text,
                px(80),
            );
            let tw = text_width(mono_font, tag, 11.0 * scale).ceil() as i32;
            let dot_x = px(12) + pw + px(8) + tw + px(8);
            cv.draw_text(
                ui_font,
                "·",
                (dot_x, strip_base),
                12.0 * scale,
                theme.text_muted,
                px(12),
            );
            cv.draw_text(
                ui_font,
                "restart to apply",
                (dot_x + px(14), strip_base),
                12.0 * scale,
                theme.text_dim,
                px(140),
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
                (px(12), strip_base),
                12.0 * scale,
                theme.text_dim,
                px(logical_width as i32 - 60),
            );
        } else if let Some(info) = available_update {
            let prefix = "Update available";
            cv.draw_text(
                ui_font,
                prefix,
                (px(12), strip_base),
                12.0 * scale,
                theme.text_dim,
                px(120),
            );
            let pw = text_width(ui_font, prefix, 12.0 * scale).ceil() as i32;
            let dot_x = px(12) + pw + px(8);
            cv.draw_text(
                ui_font,
                "·",
                (dot_x, strip_base),
                12.0 * scale,
                theme.text_muted,
                px(12),
            );
            cv.draw_text(
                mono_font,
                &info.tag,
                (dot_x + px(14), strip_base),
                11.0 * scale,
                theme.text,
                px(80),
            );
        }

        let x_box_x = px(logical_width as i32 - 28);
        cv.draw_icon(
            x_box_x + px(3),
            px(cur_y + 11),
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
                    px(cur_y + 6),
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
                (cluster_x + px(6), px(cur_y + 19)),
                10.0 * scale,
                k_col,
                kw + 4,
            );
            cv.draw_text(
                mono_font,
                act_label,
                (cluster_x + px(6) + kw + px(5), px(cur_y + 19)),
                10.0 * scale,
                l_col,
                aw + 4,
            );
        }
        cur_y += STRIP_HEIGHT as i32;
    }

    if tracks.is_empty() {
        if !message.is_empty() && message != "Type a song, artist, or album" {
            cv.fill_rect(
                bw,
                px(cur_y),
                px(logical_width as i32) - bw * 2,
                bw,
                theme.border,
            );
            let lower = message.to_ascii_lowercase();
            let color = if lower.contains("error")
                || lower.contains("failed")
                || lower.contains("offline")
                || lower.contains("no results")
            {
                theme.error
            } else {
                theme.text_dim
            };
            cv.draw_text_ellipsis(
                ui_font,
                message,
                (px(12), px(cur_y + 20)),
                12.0 * scale,
                color,
                px(logical_width as i32 - 24),
            );
        }
        return;
    }

    cv.fill_rect(
        bw,
        px(cur_y),
        px(logical_width as i32) - bw * 2,
        bw,
        theme.border,
    );
    cur_y += 1;

    let visible_count = tracks.len().min(VISIBLE_ROWS);
    let clip_top = px(cur_y);
    let row_h_px = px(SONG_ROW_HEIGHT as i32);
    let clip_bottom = clip_top + visible_count as i32 * row_h_px;
    let scroll_scaled = (scroll_px.max(0.0) * f64::from(scale)).round() as i32;

    {
        let mut list_cv = cv.clipped(clip_top, clip_bottom);
        for (track_idx, track) in tracks.iter().enumerate() {
            let row_y_px = clip_top + track_idx as i32 * row_h_px - scroll_scaled;
            if row_y_px + row_h_px <= clip_top {
                continue;
            }
            if row_y_px >= clip_bottom {
                break;
            }
            let is_sel = track_idx == selected;
            let is_hov = hover_row == Some(track_idx);
            if is_sel {
                list_cv.fill_rect(
                    bw,
                    row_y_px,
                    px(logical_width as i32) - bw * 2,
                    row_h_px,
                    theme.selected,
                );
            } else if is_hov {
                list_cv.fill_rect(
                    bw,
                    row_y_px,
                    px(logical_width as i32) - bw * 2,
                    row_h_px,
                    theme.hover,
                );
            }

            let art_x = px(12);
            let art_y = row_y_px + px(6);
            let art_sz = px(32);
            list_cv.fill_rounded(art_x, art_y, art_sz, art_sz, px(4), theme.elevated);
            if let Some(bytes) = cached_cover(&track.thumbnail) {
                list_cv.draw_cover(
                    (art_x, art_y),
                    art_sz,
                    px(4),
                    if is_sel { 255 } else { 230 },
                    &bytes,
                );
            } else {
                list_cv.draw_text(
                    mono_font,
                    &initials(&track.title),
                    (art_x + px(4), art_y + px(21)),
                    10.0 * scale,
                    theme.text_muted,
                    px(24),
                );
            }
            list_cv.stroke_rounded((art_x, art_y, art_sz, art_sz), px(4), bw, theme.border);

            let dur_str = track.display_duration();
            let dur_w = text_width(mono_font, &dur_str, 11.0 * scale).ceil() as i32;
            let dur_x = px(logical_width as i32 - 16) - dur_w;
            list_cv.draw_text(
                mono_font,
                &dur_str,
                (dur_x, row_y_px + px(26)),
                11.0 * scale,
                if is_sel {
                    theme.text_dim
                } else {
                    theme.text_muted
                },
                dur_w + 4,
            );

            let meta_x = px(12 + 32 + 10);
            let meta_max_x = dur_x - px(14);
            let baseline = row_y_px + px(27);
            let t_col = if is_sel { theme.text } else { theme.text_dim };
            let a_col = if is_sel {
                theme.text_dim
            } else {
                theme.text_muted
            };
            let mut cursor_x = meta_x;
            let title_budget = px(230).min((meta_max_x - cursor_x).max(0));
            let title_w = text_width(ui_font, &track.title, 14.0 * scale).ceil() as i32;
            list_cv.draw_text_ellipsis(
                ui_font,
                &track.title,
                (cursor_x, baseline),
                14.0 * scale,
                t_col,
                title_budget,
            );
            cursor_x += title_w.min(title_budget);

            if !track.artist.is_empty() && cursor_x + px(24) < meta_max_x {
                list_cv.draw_text(
                    ui_font,
                    "·",
                    (cursor_x + px(6), baseline),
                    12.0 * scale,
                    theme.border_strong,
                    px(12),
                );
                cursor_x += px(14);
                let artist_budget = (meta_max_x - cursor_x).max(0);
                let artist_w = text_width(ui_font, &track.artist, 12.0 * scale).ceil() as i32;
                list_cv.draw_text_ellipsis(
                    ui_font,
                    &track.artist,
                    (cursor_x, baseline),
                    12.0 * scale,
                    a_col,
                    artist_budget,
                );
                cursor_x += artist_w.min(artist_budget);
            }

            if !track.album.is_empty() && cursor_x + px(30) < meta_max_x {
                list_cv.draw_text(
                    ui_font,
                    "·",
                    (cursor_x + px(6), baseline),
                    12.0 * scale,
                    theme.border_strong,
                    px(12),
                );
                cursor_x += px(14);
                let album_budget = (meta_max_x - cursor_x).max(0);
                list_cv.draw_text_ellipsis(
                    ui_font,
                    &track.album,
                    (cursor_x, baseline),
                    12.0 * scale,
                    theme.text_muted,
                    album_budget,
                );
            }
        }
    }

    draw_scrollbar(
        cv,
        ScrollbarTrack {
            right_edge_px: px(logical_width as i32),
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

    if tracks.len() > VISIBLE_ROWS {
        let foot_y = cur_y + VISIBLE_ROWS as i32 * SONG_ROW_HEIGHT as i32;
        cv.fill_rect(
            bw,
            px(foot_y),
            px(logical_width as i32) - bw * 2,
            bw,
            theme.border,
        );
        let first_visible = (scroll_px.max(0.0) / f64::from(SONG_ROW_HEIGHT)).round() as usize;
        let remaining = tracks.len().saturating_sub(first_visible + VISIBLE_ROWS);
        let label = if remaining > 0 {
            format!("{remaining} more")
        } else {
            format!("{} total", tracks.len())
        };
        let lw = text_width(mono_font, &label, 10.0 * scale).ceil() as i32;
        cv.draw_text(
            mono_font,
            &label,
            ((width as i32 - lw) / 2, px(foot_y + 17)),
            10.0 * scale,
            theme.text_muted,
            lw + 4,
        );
    }
}

struct PaletteRender<'a> {
    ui_font: &'a Font,
    mono_font: &'a Font,
    query: &'a str,
    selected: usize,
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
    cover: Option<&'a [u8]>,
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
                if active {
                    list_cv.fill_rect(
                        bw,
                        row_y_px,
                        px(logical_width as i32) - bw * 2,
                        row_h_px,
                        theme.selected,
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
                if active {
                    list_cv.fill_rect(
                        bw,
                        row_y_px,
                        px(logical_width as i32) - bw * 2,
                        row_h_px,
                        theme.selected,
                    );
                }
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

struct MiniRender<'a> {
    status: Option<&'a daemon::Status>,
    cover: Option<&'a Vec<u8>>,
    disc_angle: f32,
    drag_target: Option<MiniDrag>,
    drag_value: f64,
    hover: Option<MiniButton>,
    hover_row: Option<usize>,
    hover_plus: bool,
    message: &'a str,
    panel: MiniPanel,
    pipeline_stage: usize,
    playlists: &'a [playlist::Playlist],
    account_playlists: &'a [account_library::Playlist],
    playlist_scroll_px: f64,
    queue_scroll_px: f64,
    new_playlist_input: Option<&'a str>,
}

fn channel_label(count: u8) -> &'static str {
    match count {
        1 => "Mono",
        2 => "Stereo",
        _ => "Multi-ch",
    }
}

fn khz_label(hz: u32) -> String {
    if hz == 0 {
        "—".into()
    } else {
        format!("{:.1} kHz", f64::from(hz) / 1000.0)
    }
}

fn bit_exact_label(status: &daemon::Status, info: &daemon::AudioPipelineInfo) -> String {
    if info.resampler_quality != "Passthrough" {
        "No — resampled".into()
    } else if status.eq_gains != [0; 5] {
        "No — equalizer".into()
    } else if (status.volume - 100.0).abs() > 0.5 {
        "No — volume".into()
    } else if info.transport == "MPV" {
        "No — mixed path".into()
    } else {
        "Yes — passthrough".into()
    }
}

fn pipeline_stage_summary(status: Option<&daemon::Status>, stage: usize) -> (&'static str, String) {
    let Some(status) = status else {
        return match stage {
            0 => ("TRACK INFO", "Idle".into()),
            1 => ("DECODER", "—".into()),
            2 => ("RESAMPLER", "—".into()),
            3 => ("DSP", "EQ Flat".into()),
            _ => ("OUTPUT", "Default".into()),
        };
    };
    let Some(info) = status.audio_pipeline.as_ref() else {
        let eq = if status.eq_preset.is_empty() {
            "Flat"
        } else {
            status.eq_preset.as_str()
        };
        return match stage {
            0 => (
                "TRACK INFO",
                if status.pipeline.is_empty() {
                    "Waiting for stream".into()
                } else {
                    status.pipeline.clone()
                },
            ),
            1 => ("DECODER", status.audio_backend.clone()),
            2 => ("RESAMPLER", "Pending".into()),
            3 => ("DSP", format!("Float32 · EQ {eq}")),
            _ => ("OUTPUT", "System output".into()),
        };
    };
    match stage {
        0 => (
            "TRACK INFO",
            format!(
                "{} {} · {}",
                info.format,
                info.bit_depth,
                khz_label(info.sample_rate_in)
            ),
        ),
        1 => (
            "DECODER",
            format!("{} · {}", info.decoder_name, info.decoder_format),
        ),
        2 => (
            "RESAMPLER",
            format!(
                "{} -> {} · {}",
                khz_label(info.sample_rate_in),
                khz_label(info.sample_rate_out),
                info.resampler_quality
            ),
        ),
        3 => {
            let eq = if status.eq_preset.is_empty() {
                "Flat"
            } else {
                status.eq_preset.as_str()
            };
            let exact = if bit_exact_label(status, info).starts_with("Yes") {
                "Bit-exact"
            } else {
                "Mixed"
            };
            ("DSP", format!("{} · EQ {eq} · {exact}", info.dsp_format))
        }
        _ => (
            "OUTPUT",
            format!("{} · {}", info.transport, info.device_name),
        ),
    }
}

fn pipeline_stage_pairs(
    status: Option<&daemon::Status>,
    stage: usize,
) -> Vec<(&'static str, String)> {
    let Some(status) = status else {
        return vec![("State", "Start a track to inspect signal path".into())];
    };
    let Some(info) = status.audio_pipeline.as_ref() else {
        return vec![
            ("Backend", status.audio_backend.clone()),
            (
                "Pipeline",
                if status.pipeline.is_empty() {
                    "Idle".into()
                } else {
                    status.pipeline.clone()
                },
            ),
        ];
    };
    let eq = if status.eq_preset.is_empty() {
        "Flat"
    } else {
        status.eq_preset.as_str()
    };
    let bitrate = info
        .bitrate_kbps
        .map(|k| format!("{k} kbps"))
        .unwrap_or_else(|| "—".into());
    let pcm_rate = info
        .pcm_kbps
        .map(|k| format!("{k} kbps"))
        .unwrap_or_else(|| "—".into());
    match stage {
        0 => vec![
            (
                "Source",
                if info.source.is_empty() {
                    "YouTube Music".into()
                } else {
                    info.source.clone()
                },
            ),
            ("Format", info.format.clone()),
            ("Bit Depth", info.bit_depth.clone()),
            ("Rate", khz_label(info.sample_rate_in)),
            ("Bitrate", bitrate),
            ("PCM Rate", pcm_rate),
            ("Channels", channel_label(info.channels_in).into()),
            (
                "Status",
                if status.paused {
                    "Paused".into()
                } else {
                    "Playing".into()
                },
            ),
        ],
        1 => vec![
            ("Decoder", info.decoder_name.clone()),
            ("Backend", status.audio_backend.clone()),
            ("Format", info.decoder_format.clone()),
            ("Bit Depth", info.bit_depth.clone()),
            ("Channels", channel_label(info.channels_in).into()),
            ("Rate", khz_label(info.sample_rate_in)),
        ],
        2 => vec![
            (
                "I/O Rate",
                format!(
                    "{} -> {}",
                    khz_label(info.sample_rate_in),
                    khz_label(info.sample_rate_out)
                ),
            ),
            ("Type", info.resampler_type.clone()),
            ("Quality", info.resampler_quality.clone()),
            (
                "Channels",
                format!("{}ch -> {}ch", info.channels_in, info.channels_out),
            ),
        ],
        3 => vec![
            ("PCM", info.dsp_format.clone()),
            ("Rate", khz_label(info.sample_rate_out)),
            (
                "Gain",
                if (status.volume - 100.0).abs() <= 0.5 {
                    "Off (100%)".into()
                } else {
                    format!("{:.0}%", status.volume)
                },
            ),
            ("EQ", eq.into()),
            ("Buffers", info.buffer_info.clone()),
            ("API", info.output_api.clone()),
            ("Bit-exact", bit_exact_label(status, info)),
            ("Channels", channel_label(info.channels_out).into()),
        ],
        _ => vec![
            ("Device", info.device_name.clone()),
            ("Transport", info.transport.clone()),
            ("Output", info.output_format.clone()),
            ("API", info.output_api.clone()),
            ("Volume", format!("{:.0}%", status.volume)),
            (
                "Direct",
                if bit_exact_label(status, info).starts_with("Yes") {
                    "Passthrough".into()
                } else {
                    "Mixed Path".into()
                },
            ),
        ],
    }
}

fn draw_centered_text(
    cv: &mut Canvas<'_>,
    font: &Font,
    text: &str,
    pos: (i32, i32),
    size: f32,
    color: ui::Color,
    max_w_px: i32,
) {
    let (cx_px, baseline_px) = pos;
    let w = text_width(font, text, size).ceil() as i32;
    if w <= max_w_px {
        cv.draw_text(
            font,
            text,
            (cx_px - w / 2, baseline_px),
            size,
            color,
            max_w_px,
        );
    } else {
        cv.draw_text_ellipsis(
            font,
            text,
            (cx_px - max_w_px / 2, baseline_px),
            size,
            color,
            max_w_px,
        );
    }
}

fn render_mini(
    cv: &mut Canvas<'_>,
    frame: FrameMetrics,
    ui_font: &Font,
    mono_font: &Font,
    theme: &Theme,
    app: MiniRender<'_>,
) {
    let MiniRender {
        status,
        cover,
        disc_angle,
        drag_target,
        drag_value,
        hover,
        hover_row,
        hover_plus,
        message,
        panel,
        pipeline_stage,
        playlists,
        account_playlists,
        playlist_scroll_px,
        queue_scroll_px,
        new_playlist_input,
    } = app;
    let scale = frame.scale();
    let px = |value: i32| frame.px(value);
    let bw = px(1).max(1);
    let logical_width = frame.logical_width;
    let logical_height = frame.logical_height;

    cv.draw_panel_frame(px(MINI_RADIUS), bw, theme, cover.map(|c| c.as_slice()));

    let track = status.and_then(|s| s.track.as_ref());
    let init_lbl = initials(track.map(|t| t.title.as_str()).unwrap_or("BitBar"));
    cv.draw_disc_cover(
        DiscLayout {
            cx: px(MINI_DISC_CX),
            cy: px(MINI_DISC_CY),
            diameter: px(MINI_DISC_D),
            groove_d: px(MINI_GROOVE_D),
            hole_d: px(MINI_HOLE_D),
            angle_rad: disc_angle,
        },
        cover.map(|c| c.as_slice()),
        &init_lbl,
        mono_font,
        scale,
        theme,
    );

    let title = track.map(|t| t.title.as_str()).unwrap_or("Nothing playing");
    let artist = track
        .map(|t| t.artist.as_str())
        .unwrap_or("Open popup to search");
    let album = track
        .map(|t| {
            if t.album.is_empty() {
                "Single"
            } else {
                t.album.as_str()
            }
        })
        .unwrap_or("");
    let error = if !message.is_empty() && panel != MiniPanel::Playlists {
        Some(message)
    } else {
        status
            .filter(|s| !s.playing && !s.audio_backend_reason.is_empty())
            .map(|s| s.audio_backend_reason.as_str())
    };
    let pipeline_line = status
        .map(|s| s.pipeline.as_str())
        .filter(|p| !p.is_empty());
    let detail_line = error.or(pipeline_line).unwrap_or(album);
    let detail_color = if error.is_some() {
        theme.error
    } else if pipeline_line
        .is_some_and(|p| p.contains('…') || p.contains("flac") || p.contains("HiRes"))
    {
        theme.accent
    } else {
        theme.text_muted
    };

    let cx = px(MINI_DISC_CX);
    draw_centered_text(
        cv,
        ui_font,
        title,
        (cx, px(152)),
        15.0 * scale,
        theme.text,
        px(320),
    );
    draw_centered_text(
        cv,
        ui_font,
        artist,
        (cx, px(168)),
        11.0 * scale,
        theme.text_dim,
        px(320),
    );
    draw_centered_text(
        cv,
        ui_font,
        detail_line,
        (cx, px(182)),
        10.0 * scale,
        detail_color,
        px(320),
    );

    let duration = status.map(|s| s.duration.max(0.0)).unwrap_or(0.0);
    let actual_pos = status.map(|s| s.position.max(0.0)).unwrap_or(0.0);
    let pos = if drag_target == Some(MiniDrag::Scrub) {
        drag_value
    } else {
        actual_pos
    };
    let time_size = 10.0 * scale;
    let pos_text = format_clock(pos);
    let dur_text = format_clock(duration);
    let pos_w = text_width(mono_font, &pos_text, time_size).ceil() as i32;
    let dur_w = text_width(mono_font, &dur_text, time_size).ceil() as i32;
    cv.draw_text(
        mono_font,
        &pos_text,
        (px(MINI_PROGRESS_GUTTER), px(MINI_SCRUB_Y + 9)),
        time_size,
        theme.text_dim,
        pos_w + 4,
    );
    cv.draw_text(
        mono_font,
        &dur_text,
        (
            px(logical_width as i32 - MINI_PROGRESS_GUTTER) - dur_w,
            px(MINI_SCRUB_Y + 9),
        ),
        time_size,
        theme.text_dim,
        dur_w + 4,
    );
    let scrub_x = px(MINI_PROGRESS_GUTTER) + pos_w + px(10);
    let scrub_end = px(logical_width as i32 - MINI_PROGRESS_GUTTER) - dur_w - px(10);
    let scrub_w = (scrub_end - scrub_x).max(px(20));
    let scrub_y = px(MINI_SCRUB_Y + 5);
    cv.fill_rect(scrub_x, scrub_y, scrub_w, px(2).max(1), theme.border_strong);
    let scrub_ratio = if duration > 0.0 {
        (pos / duration).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let scrub_fill = (scrub_w as f64 * scrub_ratio).round() as i32;
    if scrub_fill > 0 {
        cv.fill_rect(scrub_x, scrub_y, scrub_fill, px(2).max(1), theme.accent);
    }
    if duration > 0.0 {
        cv.fill_rounded(
            scrub_x + scrub_fill - px(4),
            scrub_y - px(3),
            px(8),
            px(8),
            px(4),
            theme.accent,
        );
    }

    let play_icon = if mini_play_label(status) == "PLAY" {
        Icon::Play
    } else {
        Icon::Pause
    };
    let center_y = MINI_TRANSPORT_Y + MINI_TRANSPORT_SIZE / 2;
    for button in MiniButton::ALL {
        let (icon, icon_sz, base_col) = match button {
            MiniButton::Prev => (Icon::Previous, 18, theme.text_dim),
            MiniButton::Toggle => (play_icon, 15, theme.text),
            MiniButton::Next => (Icon::Next, 18, theme.text_dim),
            MiniButton::Shuffle => (
                Icon::Shuffle,
                15,
                if status.is_some_and(|s| s.shuffle) {
                    theme.accent
                } else {
                    theme.text_muted
                },
            ),
            MiniButton::Repeat => (
                Icon::Repeat,
                15,
                if status.is_some_and(|s| s.repeat) {
                    theme.accent
                } else {
                    theme.text_muted
                },
            ),
        };
        let cx_btn = button.center(logical_width as i32);
        let hovered = hover == Some(button);
        if button == MiniButton::Toggle {
            let r = MINI_TRANSPORT_SIZE / 2;
            if theme.is_glass {
                cv.fill_rounded(
                    px(cx_btn - r),
                    px(MINI_TRANSPORT_Y),
                    px(MINI_TRANSPORT_SIZE),
                    px(MINI_TRANSPORT_SIZE),
                    px(r),
                    theme.elevated,
                );
            }
            cv.stroke_rounded(
                (
                    px(cx_btn - r),
                    px(MINI_TRANSPORT_Y),
                    px(MINI_TRANSPORT_SIZE),
                    px(MINI_TRANSPORT_SIZE),
                ),
                px(r),
                bw,
                if hovered {
                    theme.accent
                } else {
                    theme.border_strong
                },
            );
        }
        let col = if hovered { theme.accent } else { base_col };
        let draw_sz = px(icon_sz);
        cv.draw_icon(
            px(cx_btn) - draw_sz / 2,
            px(center_y) - draw_sz / 2,
            draw_sz,
            icon,
            col,
        );
    }

    let volume = if drag_target == Some(MiniDrag::Volume) {
        drag_value
    } else {
        status.map(|s| s.volume).unwrap_or(100.0)
    };
    cv.draw_icon(
        px(14),
        px(MINI_VOLUME_Y - 1),
        px(15),
        Icon::Volume,
        theme.text_dim,
    );
    let vol_x = px(MINI_VOLUME_LEFT);
    let vol_w = px(logical_width as i32 - MINI_VOLUME_LEFT - MINI_VOLUME_RIGHT);
    let vol_y = px(MINI_VOLUME_Y + 5);
    cv.fill_rect(vol_x, vol_y, vol_w, px(2).max(1), theme.border_strong);
    let vol_ratio = volume.clamp(0.0, 130.0) / 130.0;
    let vol_fill = (vol_w as f64 * vol_ratio).round() as i32;
    if vol_fill > 0 {
        cv.fill_rect(vol_x, vol_y, vol_fill, px(2).max(1), theme.accent);
    }
    cv.fill_rect(
        (vol_x + vol_fill - px(1)).clamp(vol_x, vol_x + vol_w - px(2)),
        px(MINI_VOLUME_Y + 1),
        px(2).max(1),
        px(10),
        theme.text,
    );
    let vol_txt = format!("{volume:.0}%");
    let vol_tw = text_width(mono_font, &vol_txt, 10.0 * scale).ceil() as i32;
    cv.draw_text(
        mono_font,
        &vol_txt,
        (
            px(logical_width as i32 - 14) - vol_tw,
            px(MINI_VOLUME_Y + 9),
        ),
        10.0 * scale,
        theme.text_dim,
        vol_tw + 4,
    );

    let q_count = status.map(|s| s.up_next.len()).unwrap_or(0);
    let autoplay_on = status.is_some_and(|s| s.autoplay);
    for tab in MiniTab::ALL {
        let (tx, ty, tw, th) = tab.rect();
        if tab == MiniTab::Autoplay {
            cv.stroke_rounded((px(tx), px(ty), px(tw), px(th)), px(4), bw, theme.border);
            cv.draw_text(
                mono_font,
                "Auto",
                (px(tx + 6), px(ty + 14)),
                7.5 * scale,
                theme.text_dim,
                px(24),
            );
            let sw_x = px(tx + tw - 26);
            let sw_y = px(ty + 5);
            let sw_w = px(22);
            let sw_h = px(12);
            cv.fill_rounded(
                sw_x,
                sw_y,
                sw_w,
                sw_h,
                px(6),
                if autoplay_on {
                    theme.accent
                } else {
                    theme.selected
                },
            );
            cv.stroke_rounded(
                (sw_x, sw_y, sw_w, sw_h),
                px(6),
                bw,
                if autoplay_on {
                    theme.accent
                } else {
                    theme.border_strong
                },
            );
            let knob_x = if autoplay_on {
                sw_x + sw_w - px(11)
            } else {
                sw_x + px(1)
            };
            cv.fill_rounded(
                knob_x,
                sw_y + px(1),
                px(10),
                px(10),
                px(5),
                if autoplay_on {
                    theme.accent_on
                } else {
                    theme.text_dim
                },
            );
        } else {
            let (label, active) = match tab {
                MiniTab::Queue => (format!("Queue ({q_count})"), panel == MiniPanel::Queue),
                MiniTab::Playlists => ("Playlists".into(), panel == MiniPanel::Playlists),
                MiniTab::Pipeline => ("Pipeline".into(), panel == MiniPanel::Pipeline),
                MiniTab::Autoplay => unreachable!(),
            };
            if active {
                cv.fill_rounded(px(tx), px(ty), px(tw), px(th), px(4), theme.selected);
            }
            cv.stroke_rounded(
                (px(tx), px(ty), px(tw), px(th)),
                px(4),
                bw,
                if active { theme.accent } else { theme.border },
            );
            let col = if active { theme.accent } else { theme.text_dim };
            let lw = text_width(mono_font, &label, 7.5 * scale).ceil() as i32;
            cv.draw_text(
                mono_font,
                &label,
                (px(tx) + ((px(tw) - lw).max(0) / 2), px(ty + 14)),
                7.5 * scale,
                col,
                px(tw - 6),
            );
        }
    }

    match panel {
        MiniPanel::Collapsed => {}
        MiniPanel::Queue => {
            cv.fill_rect(
                bw,
                px(MINI_DRAWER_Y as i32),
                px(logical_width as i32) - bw * 2,
                bw,
                theme.border,
            );
            let heading = if status.is_some_and(|s| s.autoplay && !s.repeat) {
                "Up next · autoplay"
            } else {
                "Up next"
            };
            cv.draw_text(
                ui_font,
                heading,
                (px(12), px(MINI_DRAWER_HEAD_Y + 9)),
                9.5 * scale,
                theme.text_dim,
                px(190),
            );
            if let Some(status) = status {
                let q_lbl = format!("{} queued", status.up_next.len());
                let qw = text_width(mono_font, &q_lbl, 9.0 * scale).ceil() as i32;
                cv.draw_text(
                    mono_font,
                    &q_lbl,
                    (
                        px(logical_width as i32 - 12) - qw,
                        px(MINI_DRAWER_HEAD_Y + 9),
                    ),
                    9.0 * scale,
                    theme.text_muted,
                    qw + 4,
                );
                if status.up_next.is_empty() {
                    cv.draw_text(
                        ui_font,
                        "Queue is empty",
                        (px(12), px(MINI_QUEUE_START as i32 + 16)),
                        10.0 * scale,
                        theme.text_muted,
                        px(logical_width as i32 - 24),
                    );
                } else {
                    let visible_q = status.up_next.len().min(MINI_MAX_QUEUE_ROWS);
                    let clip_top = px(MINI_QUEUE_START as i32);
                    let row_h_px = px(MINI_QUEUE_ROW_HEIGHT as i32);
                    let clip_bottom = clip_top + visible_q as i32 * row_h_px;
                    let scroll_scaled =
                        (queue_scroll_px.max(0.0) * f64::from(scale)).round() as i32;
                    {
                        let mut q_cv = cv.clipped(clip_top, clip_bottom);
                        for (row_idx, next) in status.up_next.iter().enumerate() {
                            let y_px = clip_top + row_idx as i32 * row_h_px - scroll_scaled;
                            if y_px + row_h_px <= clip_top {
                                continue;
                            }
                            if y_px >= clip_bottom {
                                break;
                            }
                            let thumb_x = px(12);
                            let thumb_y = y_px + px(3);
                            let thumb_s = px(20);
                            q_cv.fill_rounded(
                                thumb_x,
                                thumb_y,
                                thumb_s,
                                thumb_s,
                                px(4),
                                theme.elevated,
                            );
                            if let Some(bytes) = cached_cover(&next.thumbnail) {
                                q_cv.draw_cover((thumb_x, thumb_y), thumb_s, px(4), 255, &bytes);
                            }
                            q_cv.stroke_rounded(
                                (thumb_x, thumb_y, thumb_s, thumb_s),
                                px(4),
                                bw,
                                theme.border,
                            );

                            let dur = next.display_duration();
                            let dw = text_width(mono_font, &dur, 9.0 * scale).ceil() as i32;
                            let dx = px(logical_width as i32 - 12) - dw;
                            q_cv.draw_text(
                                mono_font,
                                &dur,
                                (dx, y_px + px(16)),
                                9.0 * scale,
                                theme.text_muted,
                                dw + 4,
                            );

                            let tx = px(40);
                            let max_tx = dx - px(10);
                            let tw = text_width(ui_font, &next.title, 10.0 * scale).ceil() as i32;
                            let title_budget = px(172).min((max_tx - tx).max(0));
                            q_cv.draw_text_ellipsis(
                                ui_font,
                                &next.title,
                                (tx, y_px + px(16)),
                                10.0 * scale,
                                theme.text,
                                title_budget,
                            );
                            let mut cx_meta = tx + tw.min(title_budget);
                            if !next.artist.is_empty() && cx_meta + px(20) < max_tx {
                                q_cv.draw_text(
                                    ui_font,
                                    "·",
                                    (cx_meta + px(5), y_px + px(16)),
                                    10.0 * scale,
                                    theme.text_muted,
                                    px(10),
                                );
                                cx_meta += px(12);
                                q_cv.draw_text_ellipsis(
                                    ui_font,
                                    &next.artist,
                                    (cx_meta, y_px + px(16)),
                                    10.0 * scale,
                                    theme.text_dim,
                                    (max_tx - cx_meta).max(0),
                                );
                            }
                        }
                    }
                    draw_scrollbar(
                        cv,
                        ScrollbarTrack {
                            right_edge_px: px(logical_width as i32),
                            top_px: clip_top,
                            track_h_px: clip_bottom - clip_top,
                            total: status.up_next.len(),
                            visible: MINI_MAX_QUEUE_ROWS,
                            row_h: MINI_QUEUE_ROW_HEIGHT,
                            scroll_px: queue_scroll_px,
                        },
                        theme,
                        scale,
                        theme.text_dim,
                    );
                }
            } else {
                cv.draw_text(
                    ui_font,
                    "Queue is empty",
                    (px(12), px(MINI_QUEUE_START as i32 + 16)),
                    10.0 * scale,
                    theme.text_muted,
                    px(logical_width as i32 - 24),
                );
            }
        }
        MiniPanel::Playlists => {
            cv.fill_rect(
                bw,
                px(MINI_DRAWER_Y as i32),
                px(logical_width as i32) - bw * 2,
                bw,
                theme.border,
            );
            let total_rows = playlists.len() + account_playlists.len();
            if !message.is_empty() {
                let col = if message.to_ascii_lowercase().contains("error")
                    || message.contains("first")
                    || message.contains("cannot")
                {
                    theme.error
                } else {
                    theme.accent
                };
                cv.draw_text_ellipsis(
                    ui_font,
                    message,
                    (px(12), px(MINI_DRAWER_HEAD_Y + 9)),
                    9.5 * scale,
                    col,
                    px(262),
                );
            } else if let Some(t) = track {
                let prefix = "Add ";
                let pw = text_width(ui_font, prefix, 9.5 * scale).ceil() as i32;
                cv.draw_text(
                    ui_font,
                    prefix,
                    (px(12), px(MINI_DRAWER_HEAD_Y + 9)),
                    9.5 * scale,
                    theme.text_dim,
                    pw + 2,
                );
                let suffix = " to a playlist";
                let sw = text_width(ui_font, suffix, 9.5 * scale).ceil() as i32;
                let max_tw = (px(262) - pw - sw).max(px(40));
                let tw = text_width(ui_font, &t.title, 9.5 * scale).ceil() as i32;
                cv.draw_text_ellipsis(
                    ui_font,
                    &t.title,
                    (px(12) + pw, px(MINI_DRAWER_HEAD_Y + 9)),
                    9.5 * scale,
                    theme.text,
                    max_tw,
                );
                cv.draw_text(
                    ui_font,
                    suffix,
                    (px(12) + pw + tw.min(max_tw), px(MINI_DRAWER_HEAD_Y + 9)),
                    9.5 * scale,
                    theme.text_dim,
                    sw + 4,
                );
            } else {
                cv.draw_text(
                    ui_font,
                    "Playlists · Click to play",
                    (px(12), px(MINI_DRAWER_HEAD_Y + 9)),
                    9.5 * scale,
                    theme.text_dim,
                    px(220),
                );
            }
            let total_lbl = format!("{total_rows} total");
            let tw_total = text_width(mono_font, &total_lbl, 9.0 * scale).ceil() as i32;
            cv.draw_text(
                mono_font,
                &total_lbl,
                (
                    px(logical_width as i32 - 12) - tw_total,
                    px(MINI_DRAWER_HEAD_Y + 9),
                ),
                9.0 * scale,
                theme.text_muted,
                tw_total + 4,
            );

            let visible_lists = total_rows.clamp(1, MINI_MAX_PLAYLIST_ROWS);
            if total_rows == 0 {
                cv.draw_text(
                    ui_font,
                    "No saved playlists yet",
                    (px(12), px(MINI_QUEUE_START as i32 + 16)),
                    10.0 * scale,
                    theme.text_muted,
                    px(logical_width as i32 - 24),
                );
            } else {
                let mut combined: Vec<(bool, String, String)> = Vec::with_capacity(total_rows);
                for p in playlists {
                    combined.push((true, p.name.clone(), format!("{} tracks", p.tracks.len())));
                }
                for a in account_playlists {
                    combined.push((false, a.title.clone(), "YTM".into()));
                }
                let clip_top = px(MINI_QUEUE_START as i32);
                let row_h_px = px(MINI_QUEUE_ROW_HEIGHT as i32);
                let clip_bottom = clip_top + visible_lists as i32 * row_h_px;
                let scroll_scaled = (playlist_scroll_px.max(0.0) * f64::from(scale)).round() as i32;
                {
                    let mut p_cv = cv.clipped(clip_top, clip_bottom);
                    for (row_idx, (is_local, name, badge)) in combined.iter().enumerate() {
                        let y_px = clip_top + row_idx as i32 * row_h_px - scroll_scaled;
                        if y_px + row_h_px <= clip_top {
                            continue;
                        }
                        if y_px >= clip_bottom {
                            break;
                        }
                        let hovered = hover_row == Some(row_idx);
                        if hovered {
                            p_cv.fill_rect(
                                bw,
                                y_px,
                                px(logical_width as i32) - bw * 2,
                                row_h_px,
                                theme.hover,
                            );
                        }
                        let play_col = if *is_local {
                            theme.accent
                        } else {
                            theme.text_muted
                        };
                        p_cv.draw_icon(px(12), y_px + px(7), px(12), Icon::Play, play_col);
                        p_cv.draw_text_ellipsis(
                            ui_font,
                            name,
                            (px(32), y_px + px(16)),
                            10.0 * scale,
                            theme.text,
                            px(196),
                        );
                        let bw_txt = text_width(mono_font, badge, 9.0 * scale).ceil() as i32;
                        p_cv.draw_text(
                            mono_font,
                            badge,
                            (px(324) - bw_txt, y_px + px(16)),
                            9.0 * scale,
                            theme.text_muted,
                            bw_txt + 4,
                        );
                        let plus_col = if hovered && hover_plus {
                            theme.accent
                        } else if hovered {
                            theme.text
                        } else {
                            theme.text_muted
                        };
                        p_cv.draw_icon(px(336), y_px + px(7), px(12), Icon::Plus, plus_col);
                    }
                }
                draw_scrollbar(
                    cv,
                    ScrollbarTrack {
                        right_edge_px: px(logical_width as i32),
                        top_px: clip_top,
                        track_h_px: clip_bottom - clip_top,
                        total: total_rows,
                        visible: MINI_MAX_PLAYLIST_ROWS,
                        row_h: MINI_QUEUE_ROW_HEIGHT,
                        scroll_px: playlist_scroll_px,
                    },
                    theme,
                    scale,
                    theme.text_dim,
                );
            }

            let new_y =
                MINI_QUEUE_START as i32 + visible_lists as i32 * MINI_QUEUE_ROW_HEIGHT as i32;
            if let Some(typed) = new_playlist_input {
                cv.fill_rect(
                    bw,
                    px(new_y),
                    px(logical_width as i32) - bw * 2,
                    px(MINI_QUEUE_ROW_HEIGHT as i32),
                    theme.selected,
                );
                cv.draw_icon(px(12), px(new_y + 7), px(12), Icon::Plus, theme.accent);
                let display = if typed.is_empty() {
                    "Name playlist · Enter to save"
                } else {
                    typed
                };
                let col = if typed.is_empty() {
                    theme.text_muted
                } else {
                    theme.text
                };
                cv.draw_text_ellipsis(
                    ui_font,
                    display,
                    (px(32), px(new_y + 16)),
                    10.0 * scale,
                    col,
                    px(logical_width as i32 - 48),
                );
                if !typed.is_empty() {
                    let tw = text_width(ui_font, typed, 10.0 * scale).ceil() as i32;
                    cv.fill_rect(
                        px(32) + tw.min(px(290)) + px(1),
                        px(new_y + 7),
                        px(1).max(1),
                        px(12),
                        theme.accent,
                    );
                }
            } else {
                if hover_row == Some(total_rows) {
                    cv.fill_rect(
                        bw,
                        px(new_y),
                        px(logical_width as i32) - bw * 2,
                        px(MINI_QUEUE_ROW_HEIGHT as i32),
                        theme.hover,
                    );
                }
                cv.draw_icon(px(12), px(new_y + 7), px(12), Icon::Plus, theme.text_muted);
                cv.draw_text(
                    ui_font,
                    "New playlist",
                    (px(32), px(new_y + 16)),
                    10.0 * scale,
                    theme.text_dim,
                    px(180),
                );
            }
        }
        MiniPanel::Pipeline => {
            cv.fill_rect(
                bw,
                px(MINI_DRAWER_Y as i32),
                px(logical_width as i32) - bw * 2,
                bw,
                theme.border,
            );
            cv.draw_text(
                ui_font,
                "Audio Pipeline",
                (px(12), px(MINI_DRAWER_HEAD_Y + 9)),
                9.5 * scale,
                theme.text,
                px(140),
            );
            let hint = "1-5 / Click stage";
            let hw = text_width(mono_font, hint, 9.0 * scale).ceil() as i32;
            cv.draw_text(
                mono_font,
                hint,
                (
                    px(logical_width as i32 - 12) - hw,
                    px(MINI_DRAWER_HEAD_Y + 9),
                ),
                9.0 * scale,
                theme.text_muted,
                hw + 4,
            );

            let rects = mini_pipeline_stage_rects(pipeline_stage);
            let rail_x = px(20);
            let first_cy = px(rects[0].1 + 11);
            let last_cy = px(rects[4].1 + 11);
            cv.fill_rect(
                rail_x,
                first_cy,
                px(1).max(1),
                last_cy - first_cy,
                theme.border_strong,
            );
            let active_cy = px(rects[pipeline_stage.min(4)].1 + 11);
            if active_cy > first_cy {
                cv.fill_rect(
                    rail_x,
                    first_cy,
                    px(1).max(1),
                    active_cy - first_cy,
                    theme.accent,
                );
            }

            for (stage, sy, sh) in rects {
                let expanded = stage == pipeline_stage;
                let (title_lbl, summary) = pipeline_stage_summary(status, stage);
                let node_cy = sy + 11;
                cv.fill_rounded(
                    px(16),
                    px(node_cy - 5),
                    px(10),
                    px(10),
                    px(5),
                    if expanded {
                        theme.accent
                    } else {
                        theme.elevated
                    },
                );
                cv.stroke_rounded(
                    (px(16), px(node_cy - 5), px(10), px(10)),
                    px(5),
                    bw,
                    if expanded {
                        theme.accent
                    } else {
                        theme.border_strong
                    },
                );

                if expanded {
                    cv.fill_rounded(
                        px(34),
                        px(sy + 1),
                        px(logical_width as i32 - 44),
                        px(sh - 2),
                        px(5),
                        theme.elevated,
                    );
                    cv.stroke_rounded(
                        (
                            px(34),
                            px(sy + 1),
                            px(logical_width as i32 - 44),
                            px(sh - 2),
                        ),
                        px(5),
                        bw,
                        theme.border_strong,
                    );
                    cv.draw_text(
                        mono_font,
                        title_lbl,
                        (px(42), px(sy + 14)),
                        7.5 * scale,
                        theme.accent,
                        px(76),
                    );
                    cv.draw_text_ellipsis(
                        mono_font,
                        &summary,
                        (px(120), px(sy + 14)),
                        7.5 * scale,
                        theme.text_dim,
                        px(logical_width as i32 - 134),
                    );
                    let pairs = pipeline_stage_pairs(status, stage);
                    for (idx, (k, v)) in pairs.iter().take(8).enumerate() {
                        let row = idx / 2;
                        let col = idx % 2;
                        let col_x = if col == 0 { 42 } else { 198 };
                        let col_w = if col == 0 { 150 } else { 148 };
                        let ry = sy + 30 + row as i32 * 15;
                        let line = format!("{k}: {v}");
                        cv.draw_text_ellipsis(
                            ui_font,
                            &line,
                            (px(col_x), ry_px(ry, scale)),
                            8.2 * scale,
                            theme.text,
                            px(col_w),
                        );
                    }
                } else {
                    cv.draw_text(
                        mono_font,
                        title_lbl,
                        (px(36), px(sy + 14)),
                        7.5 * scale,
                        theme.text_dim,
                        px(80),
                    );
                    cv.draw_text_ellipsis(
                        mono_font,
                        &summary,
                        (px(120), px(sy + 14)),
                        7.5 * scale,
                        theme.text_muted,
                        px(logical_width as i32 - 132),
                    );
                }
            }
        }
    }

    let viz_y = px(logical_height as i32 - 3);
    let viz_h = px(2).max(1);
    let playing_now = status.is_some_and(|s| s.playing && !s.paused);
    let step_x = px(4).max(2);
    let mut vx = px(8);
    let end_vx = px(logical_width as i32 - 8);
    let mut idx = 0usize;
    while vx + step_x <= end_vx {
        let wave = if playing_now {
            let phase = disc_angle * 10.0 + idx as f32 * 0.42;
            0.22 + 0.35 * (phase.sin() * 0.5 + 0.5)
        } else {
            0.18
        };
        let alpha = (wave * 255.0).round() as u8;
        let seg_col = bgra_a(theme.accent[2], theme.accent[1], theme.accent[0], alpha);
        cv.fill_rect(vx, viz_y, (step_x - 1).max(1), viz_h, seg_col);
        vx += step_x;
        idx += 1;
    }
}

fn ry_px(value: i32, scale: f32) -> i32 {
    (value as f32 * scale).round() as i32
}
