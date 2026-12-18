use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PopupKey {
    Escape,
    Enter,
    BackSpace,
    Tab,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Space,
    Char(String),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct KeyMods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl PopupCore {
    #[allow(dead_code)]
    pub fn wants_exclusive_keyboard(&self) -> bool {
        self.mode == PopupMode::Search || self.mini_new_playlist.is_some()
    }

    pub(super) fn click_palette(&mut self, y: f64) {
        let list_top = 1 + INPUT_HEIGHT + 1;
        let list_bottom = list_top + VISIBLE_ROWS as u32 * COMMAND_ROW_HEIGHT;
        if self.palette_job.is_some()
            || self.palette_input.is_some()
            || self.palette_view == PaletteView::Eq
            || y < f64::from(list_top)
            || y >= f64::from(list_bottom)
        {
            return;
        }
        let index = ((y - f64::from(list_top) + self.command_scroll.current.max(0.0))
            / f64::from(COMMAND_ROW_HEIGHT)) as usize;
        if self.palette_view == PaletteView::Commands {
            if index < self.matching_commands().len() {
                self.command_selected = index;
                self.activate_command();
            }
        } else if index < self.matching_rows().len() {
            self.command_selected = index;
            self.activate_selected_menu();
        }
    }

    pub(super) fn handle_command_key(&mut self, key: &PopupKey, mods: KeyMods) -> bool {
        if self.palette_job.is_some() {
            return false;
        }
        if let Some(input) = self.palette_input.as_mut() {
            match key {
                PopupKey::Escape => {
                    self.palette_input = None;
                    self.message.clear();
                }
                PopupKey::Enter => self.message = self.submit_input().unwrap_or_else(|error| error),
                PopupKey::BackSpace => {
                    input.value.pop();
                    self.message.clear();
                }
                PopupKey::Char(ch) if mods.ctrl && ch.eq_ignore_ascii_case("a") => {
                    input.value.clear();
                    self.message.clear();
                }
                PopupKey::Char(ch) if mods.ctrl && ch.eq_ignore_ascii_case("v") => {
                    self.message = crate::clipboard::read_text(16_384)
                        .and_then(|text| input.append(&text))
                        .err()
                        .unwrap_or_default();
                }
                PopupKey::Space if !mods.ctrl && !mods.alt => {
                    self.message = input.append(" ").err().unwrap_or_default();
                }
                PopupKey::Char(text) if !mods.ctrl && !mods.alt => {
                    self.message = input.append(text).err().unwrap_or_default();
                }
                _ => {}
            }
            return true;
        }
        if self.palette_view != PaletteView::Commands {
            if self.palette_view == PaletteView::Update {
                match key {
                    PopupKey::Escape => {
                        self.back_page();
                    }
                    PopupKey::Enter => {
                        let ready = self
                            .update_state
                            .as_ref()
                            .is_some_and(|s| s.ready_exe.is_some());
                        let failed = self
                            .update_state
                            .as_ref()
                            .is_some_and(|s| s.error.is_some());
                        let up_to_date = self.update_state.as_ref().is_some_and(|s| s.up_to_date);
                        if ready {
                            if let Err(err) = self.restart_after_update() {
                                self.message = err;
                                if let Some(st) = self.update_state.as_mut() {
                                    st.error = Some(self.message.clone());
                                }
                            }
                        } else if failed {
                            self.start_update_view();
                        } else if up_to_date {
                            self.back_page();
                        }
                    }
                    _ => {}
                }
                return true;
            }
            let mut result = Ok(());
            let total = self.matching_rows().len();
            match (self.palette_view, key) {
                (_, PopupKey::Escape) => {
                    if self.page_filter.take().is_some() {
                        self.command_selected = 0;
                        self.command_scroll.reset();
                        self.message.clear();
                    } else {
                        self.back_page();
                    }
                }
                (PaletteView::Eq, PopupKey::Tab) => {
                    self.eq_band = Some(self.eq_band.map_or(0, |band| (band + 1) % 5))
                }
                (PaletteView::Eq, PopupKey::Left | PopupKey::Right) => {
                    let step = if *key == PopupKey::Left { 3 } else { 1 };
                    let preset = settings::EQ_PRESETS
                        [(self.settings.preset_index() + step) % settings::EQ_PRESETS.len()];
                    result = self.send_palette("eq-set", preset, None, 0);
                    self.eq_band = None;
                }
                (PaletteView::Eq, PopupKey::Up | PopupKey::Down) => {
                    let band = *self.eq_band.get_or_insert(0);
                    let step = if *key == PopupKey::Up { 1 } else { -1 };
                    result = self.send_palette(
                        "eq-band",
                        "",
                        Some(f64::from(self.settings.eq_gains[band] + step)),
                        band,
                    );
                }
                (_, PopupKey::Up) => {
                    self.command_selected = self.command_selected.saturating_sub(1);
                    self.adjust_command_scroll(total);
                }
                (_, PopupKey::Down) => {
                    self.command_selected =
                        (self.command_selected + 1).min(total.saturating_sub(1));
                    self.adjust_command_scroll(total);
                }
                (_, PopupKey::Home) => {
                    self.command_selected = 0;
                    self.command_scroll.reset();
                }
                (_, PopupKey::End) => {
                    self.command_selected = total.saturating_sub(1);
                    self.adjust_command_scroll(total);
                }
                (PaletteView::Eq, _) => {}
                (_, PopupKey::Enter) => self.activate_selected_menu(),
                (_, PopupKey::BackSpace) => {
                    if let Some(filter) = self.page_filter.as_mut() {
                        if filter.pop().is_none() {
                            self.page_filter = None;
                        }
                        self.command_selected = 0;
                        self.command_scroll.reset();
                    }
                }
                (_, PopupKey::Char(text))
                    if !mods.ctrl && !mods.alt && !text.chars().any(char::is_control) =>
                {
                    let filter = self.page_filter.get_or_insert_with(String::new);
                    if filter.len() + text.len() <= 128 {
                        filter.push_str(text);
                    }
                    self.command_selected = 0;
                    self.command_scroll.reset();
                    self.message.clear();
                }
                _ => {}
            }
            if let Err(error) = result {
                self.message = error;
            }
            return true;
        }
        match key {
            PopupKey::Escape => {
                self.command_palette = false;
                self.command_query.clear();
                self.command_scroll.reset();
                self.message.clear();
            }
            PopupKey::Enter => self.activate_command(),
            PopupKey::Up => {
                let count = self.matching_commands().len();
                self.command_selected = self.command_selected.saturating_sub(1);
                self.adjust_command_scroll(count);
            }
            PopupKey::Down => {
                let count = self.matching_commands().len();
                if count > 0 {
                    self.command_selected = (self.command_selected + 1).min(count - 1);
                    self.adjust_command_scroll(count);
                }
            }
            PopupKey::BackSpace => {
                self.command_query.pop();
                self.command_selected = 0;
                self.command_scroll.reset();
                if self.command_query.is_empty() {
                    self.command_palette = false;
                }
            }
            PopupKey::Space if !mods.ctrl && !mods.alt => {
                self.command_query.push(' ');
                self.command_selected = 0;
                self.command_scroll.reset();
                self.message.clear();
            }
            PopupKey::Char(text)
                if !mods.ctrl && !mods.alt && !text.chars().any(char::is_control) =>
            {
                self.command_query.push_str(text);
                self.command_selected = 0;
                self.command_scroll.reset();
                self.message.clear();
            }
            _ => {}
        }
        true
    }

    pub fn handle_key(
        &mut self,
        key: PopupKey,
        mods: KeyMods,
        flush_wait: &mut dyn FnMut(&mut PopupCore),
    ) -> bool {
        let changed = self.handle_key_inner(key, mods, flush_wait);
        self.sync_highlight_prefetch();
        changed
    }

    pub(super) fn handle_key_inner(
        &mut self,
        key: PopupKey,
        mods: KeyMods,
        flush_wait: &mut dyn FnMut(&mut PopupCore),
    ) -> bool {
        if self.mode == PopupMode::Mini {
            if let Some(input) = self.mini_new_playlist.as_mut() {
                match key {
                    PopupKey::Escape => {
                        self.mini_new_playlist = None;
                        return true;
                    }
                    PopupKey::Enter => {
                        self.submit_mini_new_playlist();
                        return true;
                    }
                    PopupKey::BackSpace => {
                        input.pop();
                        return true;
                    }
                    PopupKey::Space if !mods.ctrl && !mods.alt => {
                        if input.len() < 64 {
                            input.push(' ');
                            return true;
                        }
                    }
                    PopupKey::Char(ref text)
                        if !mods.ctrl
                            && !mods.alt
                            && !text.chars().any(char::is_control)
                            && input.len() + text.len() <= 64 =>
                    {
                        input.push_str(text);
                        return true;
                    }
                    _ => {}
                }
                return false;
            }
            match key {
                PopupKey::Escape => self.exit = true,
                PopupKey::Space => self.mini_command("toggle", None),
                PopupKey::Left => self.mini_command("prev", None),
                PopupKey::Right => self.mini_command("next", None),
                PopupKey::Char(ref s) if s.eq_ignore_ascii_case("q") => {
                    self.toggle_mini_panel(MiniPanel::Queue)
                }
                PopupKey::Char(ref s) if s.eq_ignore_ascii_case("l") => {
                    self.toggle_mini_panel(MiniPanel::Playlists)
                }
                PopupKey::Char(ref s) if s.eq_ignore_ascii_case("p") => {
                    self.toggle_mini_panel(MiniPanel::Pipeline)
                }
                PopupKey::Char(ref s) if s.eq_ignore_ascii_case("a") => {
                    self.mini_request("autoplay-set", "toggle", None, Vec::new(), 0)
                }
                PopupKey::Tab if self.mini_panel == MiniPanel::Pipeline => {
                    self.mini_pipeline_stage = (self.mini_pipeline_stage + 1) % 5;
                }
                PopupKey::Up => {
                    if self.mini_panel == MiniPanel::Pipeline {
                        self.mini_pipeline_stage = self.mini_pipeline_stage.saturating_sub(1);
                    } else {
                        let volume = self
                            .status
                            .as_ref()
                            .map(|status| status.volume)
                            .unwrap_or(100.0);
                        self.mini_command("mpris-volume", Some((volume + 5.0).min(130.0)));
                    }
                }
                PopupKey::Down => {
                    if self.mini_panel == MiniPanel::Pipeline {
                        self.mini_pipeline_stage = (self.mini_pipeline_stage + 1).min(4);
                    } else {
                        let volume = self
                            .status
                            .as_ref()
                            .map(|status| status.volume)
                            .unwrap_or(100.0);
                        self.mini_command("mpris-volume", Some((volume - 5.0).max(0.0)));
                    }
                }
                PopupKey::Char(ref s) if matches!(s.as_str(), "1" | "2" | "3" | "4" | "5") => {
                    self.mini_panel = MiniPanel::Pipeline;
                    self.mini_pipeline_stage = s.as_bytes()[0].saturating_sub(b'1') as usize;
                }
                _ => return false,
            }
            return true;
        }
        if self.command_palette {
            return self.handle_command_key(&key, mods);
        }
        match key {
            PopupKey::Escape => {
                if self.has_update_strip() {
                    self.dismiss_update_strip();
                    return true;
                }
                self.exit = true;
                false
            }
            PopupKey::Enter if mods.ctrl && self.has_update_strip() => {
                if self
                    .update_state
                    .as_ref()
                    .is_some_and(|s| s.ready_exe.is_some())
                {
                    if let Err(err) = self.restart_after_update() {
                        self.message = err;
                        if let Some(st) = self.update_state.as_mut() {
                            st.error = Some(self.message.clone());
                        }
                    }
                } else {
                    self.start_inline_update();
                }
                true
            }
            PopupKey::Tab => {
                if let Some(suffix) = self.ghost_suffix() {
                    self.query.push_str(&suffix);
                    self.results.clear();
                    self.covers.clear();
                    self.searched_query.clear();
                    self.selected = 0;
                    self.search_scroll.reset();
                    return true;
                }
                false
            }
            PopupKey::Enter => {
                self.submit(mods, flush_wait);
                true
            }
            PopupKey::BackSpace => {
                self.query.pop();
                self.reset_home_view();
                true
            }
            PopupKey::Up => {
                let count = self.visible_search_count();
                if count > 0 {
                    self.selected = self.selected.saturating_sub(1);
                    self.adjust_search_scroll();
                    return true;
                }
                false
            }
            PopupKey::Down => {
                let count = self.visible_search_count();
                if count > 0 {
                    self.selected = (self.selected + 1).min(count - 1);
                    self.adjust_search_scroll();
                    return true;
                }
                false
            }
            PopupKey::Char(ref ch) if mods.ctrl && ch.eq_ignore_ascii_case("a") => {
                self.query.clear();
                self.reset_home_view();
                true
            }
            PopupKey::Char(ref ch) if mods.ctrl && ch.eq_ignore_ascii_case("m") => {
                if let Err(error) = spawn_mini() {
                    self.message = error;
                    true
                } else {
                    self.exit = true;
                    false
                }
            }
            PopupKey::Space if !mods.ctrl && !mods.alt => {
                self.query.push(' ');
                self.results.clear();
                self.covers.clear();
                self.searched_query.clear();
                self.selected = 0;
                self.search_scroll.reset();
                self.message.clear();
                true
            }
            PopupKey::Char(ref text)
                if !mods.ctrl && !mods.alt && !text.chars().any(char::is_control) =>
            {
                if text == "/" && self.query.is_empty() {
                    self.command_palette = true;
                    self.command_query.clear();
                    self.command_selected = 0;
                    self.command_scroll.reset();
                    self.palette_view = PaletteView::Commands;
                    self.palette_history.clear();
                    self.page_filter = None;
                    self.palette_input = None;
                    self.message.clear();
                } else {
                    self.query.push_str(text);
                    self.results.clear();
                    self.covers.clear();
                    self.searched_query.clear();
                    self.selected = 0;
                    self.search_scroll.reset();
                    self.message.clear();
                }
                true
            }
            _ => false,
        }
    }

    pub fn handle_left_down(
        &mut self,
        x: f64,
        y: f64,
        mods: KeyMods,
        flush_wait: &mut dyn FnMut(&mut PopupCore),
    ) -> bool {
        if self.mode == PopupMode::Mini {
            self.click_mini(mini_base_coord(x), mini_base_coord(y));
            return true;
        }
        if self.command_palette {
            self.click_palette(y);
            return true;
        }
        if self.has_update_strip() {
            if let Some(hit) = update_strip_hit(WIDTH, x, y, 1 + INPUT_HEIGHT) {
                match hit {
                    StripHit::Dismiss => self.dismiss_update_strip(),
                    StripHit::Action => {
                        if self
                            .update_state
                            .as_ref()
                            .is_some_and(|s| s.ready_exe.is_some())
                        {
                            if let Err(err) = self.restart_after_update() {
                                self.message = err;
                                if let Some(st) = self.update_state.as_mut() {
                                    st.error = Some(self.message.clone());
                                }
                            }
                        } else {
                            self.start_inline_update();
                        }
                    }
                }
                return true;
            }
        }
        let total = self.visible_search_count();
        let list_top = self.search_list_top();
        if let Some(index) = search_result_at(
            WIDTH,
            x,
            y,
            list_top,
            VISIBLE_ROWS,
            self.search_scroll.current,
            total,
        ) {
            self.selected = index;
            self.submit(mods, flush_wait);
            return true;
        }
        false
    }

    pub fn handle_mouse_move(&mut self, x: f64, y: f64) -> bool {
        if self.drag_target.is_some() {
            return self.update_mini_drag(mini_base_coord(x), false);
        }
        if self.mode == PopupMode::Mini {
            let bx = mini_base_coord(x);
            let by = mini_base_coord(y);
            let hover = mini_button_at(MINI_WIDTH as i32, bx, by);
            let (hover_row, hover_plus) = if self.mini_panel == MiniPanel::Playlists
                && by >= f64::from(MINI_QUEUE_START)
            {
                let total_lists = self.mini_playlist_rows_len();
                let visible_lists = total_lists.clamp(1, MINI_MAX_PLAYLIST_ROWS);
                let list_bottom =
                    f64::from(MINI_QUEUE_START + visible_lists as u32 * MINI_QUEUE_ROW_HEIGHT);
                if by >= list_bottom && by < list_bottom + f64::from(MINI_QUEUE_ROW_HEIGHT) {
                    (Some(total_lists), false)
                } else if total_lists > 0 && by < list_bottom {
                    let row = ((by - f64::from(MINI_QUEUE_START)
                        + self.mini_playlist_scroll.current.max(0.0))
                        / f64::from(MINI_QUEUE_ROW_HEIGHT)) as usize;
                    if row < total_lists {
                        (Some(row), bx >= MINI_PLAYLIST_ADD_X)
                    } else {
                        (None, false)
                    }
                } else {
                    (None, false)
                }
            } else {
                (None, false)
            };
            if hover != self.mini_hover
                || hover_row != self.mini_hover_row
                || hover_plus != self.mini_hover_plus
            {
                self.mini_hover = hover;
                self.mini_hover_row = hover_row;
                self.mini_hover_plus = hover_plus;
                return true;
            }
            return false;
        }
        if !self.command_palette {
            let strip_hit = if self.has_update_strip() {
                update_strip_hit(WIDTH, x, y, 1 + INPUT_HEIGHT)
            } else {
                None
            };
            let list_top = self.search_list_top();
            let hover_row = search_result_at(
                WIDTH,
                x,
                y,
                list_top,
                VISIBLE_ROWS,
                self.search_scroll.current,
                self.visible_search_count(),
            );
            if strip_hit != self.search_strip_hover || hover_row != self.search_hover_row {
                self.search_strip_hover = strip_hit;
                self.search_hover_row = hover_row;
                return true;
            }
        }
        false
    }

    pub fn handle_left_up(&mut self, x: f64) -> bool {
        if self.drag_target.is_some() {
            return self.update_mini_drag(mini_base_coord(x), true);
        }
        false
    }

    pub fn handle_mouse_leave(&mut self) -> bool {
        self.mini_hover.take().is_some()
            || self.mini_hover_row.take().is_some()
            || std::mem::take(&mut self.mini_hover_plus)
            || self.search_hover_row.take().is_some()
            || self.search_strip_hover.take().is_some()
    }

    pub fn handle_scroll(&mut self, absolute: f64, discrete: i32) -> bool {
        let row_h = if self.mode == PopupMode::Mini {
            MINI_QUEUE_ROW_HEIGHT
        } else if self.command_palette {
            COMMAND_ROW_HEIGHT
        } else {
            SONG_ROW_HEIGHT
        };
        let Some((delta_px, immediate)) = scroll_delta_for_wheel(absolute, discrete, row_h) else {
            return false;
        };
        if self.mode == PopupMode::Mini {
            if self.mini_panel == MiniPanel::Playlists {
                let max_px = ScrollState::max_px(
                    self.mini_playlist_rows_len(),
                    MINI_MAX_PLAYLIST_ROWS,
                    MINI_QUEUE_ROW_HEIGHT,
                );
                self.mini_playlist_scroll
                    .scroll_by(delta_px, max_px, immediate);
                return true;
            } else if self.mini_panel == MiniPanel::Queue {
                let q_len = self.status.as_ref().map(|s| s.up_next.len()).unwrap_or(0);
                let max_px = ScrollState::max_px(q_len, MINI_MAX_QUEUE_ROWS, MINI_QUEUE_ROW_HEIGHT);
                self.mini_queue_scroll
                    .scroll_by(delta_px, max_px, immediate);
                return true;
            }
            return false;
        }
        if !self.command_palette {
            let max_px =
                ScrollState::max_px(self.visible_search_count(), VISIBLE_ROWS, SONG_ROW_HEIGHT);
            self.search_scroll.scroll_by(delta_px, max_px, immediate);
            return true;
        }
        let total = if self.palette_view == PaletteView::Commands {
            self.matching_commands().len()
        } else {
            self.matching_rows().len()
        };
        let max_px = ScrollState::max_px(total, VISIBLE_ROWS, COMMAND_ROW_HEIGHT);
        self.command_scroll.scroll_by(delta_px, max_px, immediate);
        true
    }
}
