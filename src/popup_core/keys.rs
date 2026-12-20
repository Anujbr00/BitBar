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

/// True when the cursor is over the volume button or its popover (the small
/// bridge around the popover keeps the 2px gap from flickering it closed).
fn hover_over_volume(geom: &NowPlayingGeometry, x: f64, y: f64) -> bool {
    if geom.volume.contains(x, y) {
        return true;
    }
    let r = geom.volume_pop;
    x >= f64::from(r.x - 4)
        && x < f64::from(r.right() + 4)
        && y >= f64::from(r.y - 4)
        && y < f64::from(r.bottom() + 4)
}

impl PopupCore {
    #[allow(dead_code)]
    pub fn wants_exclusive_keyboard(&self) -> bool {
        self.mode == PopupMode::Search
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
            match key {
                PopupKey::Escape => self.exit = true,
                PopupKey::Space => self.mini_command("toggle", None),
                PopupKey::Left => self.mini_command("prev", None),
                PopupKey::Right => self.mini_command("next", None),
                PopupKey::Char(ref s) if s.eq_ignore_ascii_case("a") => {
                    self.mini_request("autoplay-set", "toggle", None, Vec::new(), 0)
                }
                PopupKey::Up => {
                    let volume = self
                        .status
                        .as_ref()
                        .map(|status| status.volume)
                        .unwrap_or(100.0);
                    self.mini_command("mpris-volume", Some((volume + 5.0).min(130.0)));
                }
                PopupKey::Down => {
                    let volume = self
                        .status
                        .as_ref()
                        .map(|status| status.volume)
                        .unwrap_or(100.0);
                    self.mini_command("mpris-volume", Some((volume - 5.0).max(0.0)));
                }
                _ => return false,
            }
            return true;
        }
        if self.command_palette {
            return self.handle_command_key(&key, mods);
        }
        // Ctrl+K actions popover consumes its own keys; anything else closes it
        // and falls through to normal handling (prototype input behavior).
        if self.search_actions_open {
            let action_key = match &key {
                PopupKey::Escape => Some(-1),
                PopupKey::Up => Some(-2),
                PopupKey::Down => Some(-3),
                PopupKey::Enter if mods.shift => Some(1),
                PopupKey::Enter => Some(self.search_action_selected.min(3) as i32),
                PopupKey::Char(ch) if mods.ctrl && ch.eq_ignore_ascii_case("k") => Some(-1),
                PopupKey::Char(ch)
                    if !mods.ctrl && !mods.alt && ch.eq_ignore_ascii_case("q") =>
                {
                    Some(2)
                }
                PopupKey::Char(ch)
                    if !mods.ctrl && !mods.alt && ch.eq_ignore_ascii_case("p") =>
                {
                    Some(3)
                }
                _ => None,
            };
            match action_key {
                Some(-1) => {
                    self.search_actions_open = false;
                    return true;
                }
                Some(-2) => {
                    self.search_action_selected = self.search_action_selected.saturating_sub(1);
                    return true;
                }
                Some(-3) => {
                    self.search_action_selected = (self.search_action_selected + 1).min(3);
                    return true;
                }
                Some(n) => {
                    self.run_search_action(n as usize, flush_wait);
                    return true;
                }
                None => {
                    self.search_actions_open = false;
                }
            }
        }
        match key {
            PopupKey::Escape => {
                if self.picker_open {
                    self.close_picker();
                    return true;
                }
                if self.search_actions_open {
                    self.search_actions_open = false;
                    return true;
                }
                if self.search_help_open {
                    self.search_help_open = false;
                    return true;
                }
                if self.search_grid_open {
                    self.search_grid_open = false;
                    return true;
                }
                if self.has_update_strip() {
                    self.dismiss_update_strip();
                    return true;
                }
                if !self.query.is_empty() {
                    self.query.clear();
                    self.reset_home_view();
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
                if self.showing_result_rows() {
                    let count = self.visible_search_count();
                    if count > 0 {
                        self.selected = self.selected.saturating_sub(1);
                        self.adjust_search_scroll();
                        return true;
                    }
                }
                false
            }
            PopupKey::Down => {
                if self.showing_result_rows() {
                    let count = self.visible_search_count();
                    if count > 0 {
                        self.selected = (self.selected + 1).min(count - 1);
                        self.adjust_search_scroll();
                        return true;
                    }
                }
                false
            }
            PopupKey::Char(ref ch) if mods.ctrl && ch.eq_ignore_ascii_case("k") => {
                self.toggle_search_actions();
                true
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
        // Floating picker popover (Add to playlist…).
        if self.picker_open {
            if let Some(pop) = self.picker_pop_rect() {
                if pop.contains(x, y) {
                    for row in 0..self.picker_row_count() {
                        if search_picker_row_rect(pop, row).contains(x, y) {
                            self.add_picker_row(row);
                        }
                    }
                    return true;
                }
                self.close_picker();
            }
        }
        // Ctrl+K actions popover.
        if self.search_actions_open {
            let content_bottom = self.search_content_bottom();
            let pop = search_actions_rect(content_bottom);
            if pop.contains(x, y) {
                for i in 0..4 {
                    if search_action_row_rect(content_bottom, i).contains(x, y) {
                        self.search_action_selected = i;
                        self.run_search_action(i, flush_wait);
                        break;
                    }
                }
                return true;
            }
            self.search_actions_open = false;
            return true;
        }
        // Volume popover (clicks outside close it).
        if self.volume_pop_open() {
            let geom = self.np_geometry();
            let pop = geom.volume_pop;
            if pop.contains(x, y) {
                if geom.volume_slider.contains(x, y) {
                    self.drag_target = Some(MiniDrag::Volume);
                    self.update_drag(x, false);
                }
                return true;
            }
            self.volume_pop_hover = false;
        }
        // Now Playing transport + seek (search dashboard).
        let dashboard =
            self.query.trim().is_empty() && !self.search_help_open && !self.search_grid_open;
        if dashboard {
            let geom = self.np_geometry();
            if let Some(button) = geom.transport_at(x, y) {
                match button {
                    TransportButton::Prev => self.mini_command("prev", None),
                    TransportButton::Toggle => self.mini_command("toggle", None),
                    TransportButton::Next => self.mini_command("next", None),
                    TransportButton::Add => self.open_picker(None),
                    TransportButton::Volume => self.volume_pop_hover = true,
                }
                return true;
            }
            if geom.seek.contains(x, y) {
                self.drag_target = Some(MiniDrag::Scrub);
                self.update_drag(x, false);
                return true;
            }
        }
        // Header buttons: help sheet and playlists grid.
        if search_help_button_rect().contains(x, y) {
            self.search_help_open = !self.search_help_open;
            self.search_grid_open = false;
            self.search_actions_open = false;
            return true;
        }
        if search_grid_button_rect().contains(x, y) {
            self.search_grid_open = !self.search_grid_open;
            self.search_help_open = false;
            self.search_actions_open = false;
            self.query.clear();
            self.reset_home_view();
            return true;
        }
        // Playlists grid tiles.
        if self.search_grid_open {
            let count = self.search_playlists.len().min(6);
            for i in 0..count {
                if search_grid_tile_rect(self.search_content_top(), i).contains(x, y) {
                    if let Some(item) = self.search_playlists.get(i).cloned() {
                        self.send_search_or_mini_command("playlist-open", &item.name, None);
                    }
                    return true;
                }
            }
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
        if self.showing_result_rows() {
            let total = self.visible_search_count();
            if let Some(index) = search_row_at(
                self.search_content_top(),
                x,
                y,
                VISIBLE_ROWS,
                self.search_scroll.current,
                total,
            ) {
                self.selected = index;
                self.submit(mods, flush_wait);
                return true;
            }
        }
        false
    }

    pub fn handle_mouse_move(&mut self, x: f64, y: f64) -> bool {
        if self.drag_target.is_some() {
            let drag_x = if self.mode == PopupMode::Mini {
                mini_base_coord(x)
            } else {
                x
            };
            return self.update_drag(drag_x, false);
        }
        if self.mode == PopupMode::Mini {
            let bx = mini_base_coord(x);
            let by = mini_base_coord(y);
            let geom = now_playing_geometry(NowPlayingStyle::Mini, mini_np_rect());
            let transport = geom.transport_at(bx, by);
            let hover_row = mini_row_at(mini_rows_slots(self.status.as_ref()), bx, by);
            let over_volume = hover_over_volume(&geom, bx, by);
            let mut changed = false;
            if self.volume_pop_hover != over_volume {
                self.volume_pop_hover = over_volume;
                changed = true;
            }
            if transport != self.mini_hover || hover_row != self.mini_hover_row {
                self.mini_hover = transport;
                self.mini_hover_row = hover_row;
                changed = true;
            }
            return changed;
        }
        if !self.command_palette {
            let mut changed = false;
            let hover = self.search_hover_at(x, y);
            if hover != self.search_hover {
                self.search_hover = hover;
                changed = true;
            }
            let dashboard =
                self.query.trim().is_empty() && !self.search_help_open && !self.search_grid_open;
            let over_volume = if dashboard {
                hover_over_volume(&self.np_geometry(), x, y)
            } else {
                false
            };
            if self.volume_pop_hover != over_volume {
                self.volume_pop_hover = over_volume;
                changed = true;
            }
            let strip_hit = if self.has_update_strip() {
                update_strip_hit(WIDTH, x, y, 1 + INPUT_HEIGHT)
            } else {
                None
            };
            let hover_row = if self.showing_result_rows() {
                search_row_at(
                    self.search_content_top(),
                    x,
                    y,
                    VISIBLE_ROWS,
                    self.search_scroll.current,
                    self.visible_search_count(),
                )
            } else {
                None
            };
            if strip_hit != self.search_strip_hover || hover_row != self.search_hover_row {
                self.search_strip_hover = strip_hit;
                self.search_hover_row = hover_row;
                changed = true;
            }
            return changed;
        }
        // Palette mode: hover feedback for rows (clicks activate via click_palette).
        let list_top = 1 + INPUT_HEIGHT + 1;
        let list_bottom = list_top + VISIBLE_ROWS as u32 * COMMAND_ROW_HEIGHT;
        let mut hover = None;
        if self.palette_job.is_none()
            && self.palette_input.is_none()
            && self.palette_view != PaletteView::Eq
            && y >= f64::from(list_top)
            && y < f64::from(list_bottom)
        {
            let index = ((y - f64::from(list_top) + self.command_scroll.current.max(0.0))
                / f64::from(COMMAND_ROW_HEIGHT)) as usize;
            let count = if self.palette_view == PaletteView::Commands {
                self.matching_commands().len()
            } else {
                self.matching_rows().len()
            };
            if index < count {
                hover = Some(index);
            }
        }
        if hover != self.palette_hover_row {
            self.palette_hover_row = hover;
            return true;
        }
        false
    }

    /// Hover target for the search surface with popover/button priority.
    fn search_hover_at(&self, x: f64, y: f64) -> Option<SearchHover> {
        if self.search_actions_open {
            let content_bottom = self.search_content_bottom();
            if search_actions_rect(content_bottom).contains(x, y) {
                for i in 0..4 {
                    if search_action_row_rect(content_bottom, i).contains(x, y) {
                        return Some(SearchHover::Action(i));
                    }
                }
                return None;
            }
        }
        if search_help_button_rect().contains(x, y) {
            return Some(SearchHover::Help);
        }
        if search_grid_button_rect().contains(x, y) {
            return Some(SearchHover::Grid);
        }
        if self.search_grid_open {
            let count = self.search_playlists.len().min(6);
            for i in 0..count {
                if search_grid_tile_rect(self.search_content_top(), i).contains(x, y) {
                    return Some(SearchHover::GridTile(i));
                }
            }
            return None;
        }
        if self.query.trim().is_empty() && !self.search_help_open {
            if let Some(button) = self.np_geometry().transport_at(x, y) {
                return Some(SearchHover::Transport(button));
            }
        }
        None
    }

    pub fn handle_left_up(&mut self, x: f64) -> bool {
        if self.drag_target.is_some() {
            let drag_x = if self.mode == PopupMode::Mini {
                mini_base_coord(x)
            } else {
                x
            };
            return self.update_drag(drag_x, true);
        }
        false
    }

    pub fn handle_mouse_leave(&mut self) -> bool {
        let mut changed = false;
        changed |= self.mini_hover.take().is_some();
        changed |= self.mini_hover_row.take().is_some();
        changed |= self.search_hover_row.take().is_some();
        changed |= self.palette_hover_row.take().is_some();
        changed |= self.search_strip_hover.take().is_some();
        changed |= self.search_hover.take().is_some();
        if self.volume_pop_hover {
            self.volume_pop_hover = false;
            changed = true;
        }
        changed
    }

    pub fn handle_scroll(&mut self, absolute: f64, discrete: i32) -> bool {
        let row_h = if self.mode == PopupMode::Mini {
            MINI_ROW_H
        } else if self.command_palette {
            COMMAND_ROW_HEIGHT as i32
        } else {
            SONG_ROW_HEIGHT as i32
        };
        let Some((delta_px, immediate)) = scroll_delta_for_wheel(absolute, discrete, row_h as u32) else {
            return false;
        };
        if self.mode == PopupMode::Mini {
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