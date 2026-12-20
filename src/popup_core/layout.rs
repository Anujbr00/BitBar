//! Shared coordinate geometry for the Search popup and Music-First mini-player.
//! Rendering and pointer hit-testing both use these base (1x logical) rectangles.

use super::{MINI_WIDTH, STRIP_HEIGHT, WIDTH};
use crate::daemon;
use crate::ui::{text_width, Font};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn right(self) -> i32 {
        self.x + self.w
    }

    pub const fn bottom(self) -> i32 {
        self.y + self.h
    }

    pub const fn center(self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }

    pub fn contains(self, x: f64, y: f64) -> bool {
        x >= f64::from(self.x)
            && x < f64::from(self.right())
            && y >= f64::from(self.y)
            && y < f64::from(self.bottom())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportButton {
    Prev,
    Toggle,
    Next,
    Add,
    Volume,
}

impl TransportButton {
    pub fn command(self) -> Option<&'static str> {
        match self {
            Self::Prev => Some("prev"),
            Self::Toggle => Some("toggle"),
            Self::Next => Some("next"),
            Self::Add | Self::Volume => None,
        }
    }
}

pub type MiniButton = TransportButton;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchHover {
    Help,
    Grid,
    Transport(TransportButton),
    Action(usize),
    GridTile(usize),
}

// ---------- Search popup (Variant A) ----------

pub const SEARCH_PAD_X: i32 = 16;
pub const SEARCH_HEADER_TOP: i32 = 12;
pub const SEARCH_HEADER_H: i32 = 46;
pub const SEARCH_DIVIDER_Y: i32 = SEARCH_HEADER_TOP + SEARCH_HEADER_H + 4;
pub const SEARCH_STRIP_TOP: u32 = (SEARCH_DIVIDER_Y + 1) as u32;
pub const SEARCH_CONTENT_TOP: u32 = (SEARCH_DIVIDER_Y + 1 + 10) as u32;
pub const SEARCH_HERO_H: i32 = 106;
pub const SEARCH_HERO_GAP: i32 = 10;
pub const SEARCH_NP_H: i32 = 142;
pub const SEARCH_SECTION_MT: u32 = 8;
pub const SEARCH_SECTION_HEAD_H: u32 = 20;
pub const SEARCH_SECTION_MB: u32 = 2;
pub const SEARCH_ROW_H: i32 = 42;
pub const SEARCH_ROW_PITCH: u32 = 44;
pub const SEARCH_FOOTER_H: u32 = 47;
pub const SEARCH_EMPTY_BODY_H: u32 = 56;
pub const SEARCH_HELP_BODY_H: u32 = 170;
pub const SEARCH_ACTION_ROW_H: i32 = 30;
pub const SEARCH_ACTION_W: i32 = 220;
pub const SEARCH_ACTION_HEAD_H: i32 = 28;
pub const SEARCH_PICKER_W: i32 = 220;
pub const SEARCH_PICKER_HEAD_H: i32 = 24;
pub const SEARCH_PICKER_ROW_H: i32 = 26;
pub const SEARCH_PICKER_MAX_ROWS: usize = 3;
pub const SEARCH_GRID_TILE_H: i32 = 98;
pub const SEARCH_GRID_GAP: i32 = 8;

pub fn search_content_top(has_strip: bool) -> u32 {
    SEARCH_CONTENT_TOP + if has_strip { STRIP_HEIGHT + 1 } else { 0 }
}

pub fn search_hero_rect(content_top: u32) -> Rect {
    Rect::new(
        SEARCH_PAD_X,
        content_top as i32,
        WIDTH as i32 - 2 * SEARCH_PAD_X,
        SEARCH_HERO_H,
    )
}

pub fn search_np_rect(content_top: u32) -> Rect {
    Rect::new(
        SEARCH_PAD_X,
        content_top as i32 + SEARCH_HERO_H + SEARCH_HERO_GAP,
        WIDTH as i32 - 2 * SEARCH_PAD_X,
        SEARCH_NP_H,
    )
}

pub fn search_rows_top(content_top: u32) -> i32 {
    content_top as i32 + (SEARCH_SECTION_MT + SEARCH_SECTION_HEAD_H + SEARCH_SECTION_MB) as i32
}

pub fn search_row_rect(content_top: u32, index: usize) -> Rect {
    Rect::new(
        SEARCH_PAD_X,
        search_rows_top(content_top) + index as i32 * SEARCH_ROW_PITCH as i32,
        WIDTH as i32 - 2 * SEARCH_PAD_X,
        SEARCH_ROW_H,
    )
}

pub fn search_rows_height(count: usize) -> u32 {
    if count == 0 {
        0
    } else {
        count as u32 * SEARCH_ROW_PITCH - 2
    }
}

pub fn search_row_at(
    content_top: u32,
    x: f64,
    y: f64,
    visible: usize,
    scroll_px: f64,
    total: usize,
) -> Option<usize> {
    if total == 0
        || !(f64::from(SEARCH_PAD_X)..f64::from(WIDTH as i32 - SEARCH_PAD_X)).contains(&x)
    {
        return None;
    }
    let rows_top = search_rows_top(content_top) as f64;
    let rows_bottom = rows_top + search_rows_height(visible.min(total)) as f64;
    if y < rows_top || y >= rows_bottom {
        return None;
    }
    let index = ((y - rows_top + scroll_px.max(0.0)) / f64::from(SEARCH_ROW_PITCH)) as usize;
    (index < total).then_some(index)
}

pub fn search_grid_tile_rect(content_top: u32, index: usize) -> Rect {
    let content_w = WIDTH as i32 - 2 * SEARCH_PAD_X;
    let tile_w = (content_w - SEARCH_GRID_GAP * 2) / 3;
    let row = index / 3;
    let col = index % 3;
    Rect::new(
        SEARCH_PAD_X + col as i32 * (tile_w + SEARCH_GRID_GAP),
        search_rows_top(content_top) + row as i32 * (SEARCH_GRID_TILE_H + SEARCH_GRID_GAP),
        tile_w,
        SEARCH_GRID_TILE_H,
    )
}

pub fn search_grid_height(rows: usize) -> u32 {
    if rows == 0 {
        0
    } else {
        rows as u32 * (SEARCH_GRID_TILE_H + SEARCH_GRID_GAP) as u32 - SEARCH_GRID_GAP as u32
    }
}

pub fn search_help_button_rect() -> Rect {
    let grid = search_grid_button_rect();
    Rect::new(grid.x - 38, grid.y, 30, 30)
}

pub fn search_grid_button_rect() -> Rect {
    Rect::new(
        WIDTH as i32 - SEARCH_PAD_X - 2 - 30,
        SEARCH_HEADER_TOP + (SEARCH_HEADER_H - 30) / 2,
        30,
        30,
    )
}

pub fn search_logo_rect() -> Rect {
    Rect::new(
        SEARCH_PAD_X + 2,
        SEARCH_HEADER_TOP + (SEARCH_HEADER_H - 22) / 2,
        22,
        22,
    )
}

pub fn search_actions_rect(content_bottom: i32) -> Rect {
    let h = SEARCH_ACTION_HEAD_H + 4 * SEARCH_ACTION_ROW_H + 8;
    let w = SEARCH_ACTION_W;
    Rect::new(
        WIDTH as i32 - SEARCH_PAD_X - w,
        content_bottom + 10 - h,
        w,
        h,
    )
}

pub fn search_action_row_rect(content_bottom: i32, index: usize) -> Rect {
    let pop = search_actions_rect(content_bottom);
    Rect::new(
        pop.x + 6,
        pop.y + SEARCH_ACTION_HEAD_H + index as i32 * SEARCH_ACTION_ROW_H,
        pop.w - 12,
        SEARCH_ACTION_ROW_H,
    )
}

pub fn floating_picker_pop_rect(
    add: Rect,
    row_count: usize,
    bounds_x: i32,
    bounds_right: i32,
    min_y: i32,
) -> Rect {
    let rows = row_count.clamp(1, SEARCH_PICKER_MAX_ROWS);
    let h = SEARCH_PICKER_HEAD_H + rows as i32 * SEARCH_PICKER_ROW_H + 6;
    let x = (add.center().0 - SEARCH_PICKER_W / 2)
        .clamp(bounds_x, (bounds_right - SEARCH_PICKER_W).max(bounds_x));
    let y = (add.y - h - 4).max(min_y);
    Rect::new(x, y, SEARCH_PICKER_W, h)
}

pub fn search_picker_pop_rect(add: Rect, row_count: usize) -> Rect {
    floating_picker_pop_rect(
        add,
        row_count,
        SEARCH_PAD_X,
        WIDTH as i32 - SEARCH_PAD_X,
        SEARCH_DIVIDER_Y + 4,
    )
}

pub fn search_picker_row_rect(pop: Rect, index: usize) -> Rect {
    Rect::new(
        pop.x + 4,
        pop.y + SEARCH_PICKER_HEAD_H + index as i32 * SEARCH_PICKER_ROW_H,
        pop.w - 8,
        SEARCH_PICKER_ROW_H,
    )
}

// ---------- Now Playing card (Search A & Mini B) ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NowPlayingStyle {
    Search,
    Mini,
}

#[derive(Clone, Copy, Debug)]
pub struct NowPlayingGeometry {
    pub style: NowPlayingStyle,
    pub card: Rect,
    pub cover: Rect,
    pub meta_x: i32,
    pub meta_right: i32,
    pub eyebrow_baseline: i32,
    pub title_baseline: i32,
    pub artist_baseline: i32,
    pub quality_top: i32,
    pub quality_h: i32,
    pub seek: Rect,
    pub prev: Rect,
    pub play: Rect,
    pub next: Rect,
    pub add: Rect,
    pub volume: Rect,
    pub time_baseline: i32,
    pub volume_pop: Rect,
    pub volume_slider: Rect,
    pub title_size: f32,
    pub artist_size: f32,
}

impl NowPlayingGeometry {
    pub fn transport_rect(&self, button: TransportButton) -> Rect {
        match button {
            TransportButton::Prev => self.prev,
            TransportButton::Toggle => self.play,
            TransportButton::Next => self.next,
            TransportButton::Add => self.add,
            TransportButton::Volume => self.volume,
        }
    }

    pub fn transport_at(&self, x: f64, y: f64) -> Option<TransportButton> {
        [
            TransportButton::Prev,
            TransportButton::Toggle,
            TransportButton::Next,
            TransportButton::Add,
            TransportButton::Volume,
        ]
        .into_iter()
        .find(|button| self.transport_rect(*button).contains(x, y))
    }
}

pub fn volume_slider_rect(pop: Rect) -> Rect {
    Rect::new(pop.x + 38, pop.y + 6, 70, 22)
}

pub fn now_playing_geometry(style: NowPlayingStyle, card: Rect) -> NowPlayingGeometry {
    match style {
        NowPlayingStyle::Search => {
            let cover = Rect::new(card.x + 12, card.y + 12, 116, 116);
            let meta_x = cover.right() + 14;
            let meta_right = card.right() - 12;
            let center_y = card.y + 114;
            let prev = Rect::new(meta_x, center_y - 14, 28, 28);
            let play = Rect::new(meta_x + 36, center_y - 16, 32, 32);
            let next = Rect::new(meta_x + 76, center_y - 14, 28, 28);
            let add = Rect::new(meta_x + 112, center_y - 14, 28, 28);
            let volume = Rect::new(meta_x + 148, center_y - 14, 28, 28);
            let volume_pop = volume_pop_rect(volume);
            NowPlayingGeometry {
                style,
                card,
                cover,
                meta_x,
                meta_right,
                eyebrow_baseline: card.y + 22,
                title_baseline: card.y + 45,
                artist_baseline: card.y + 62,
                quality_top: card.y + 12,
                quality_h: 16,
                seek: Rect::new(meta_x, card.y + 82, meta_right - meta_x, 16),
                prev,
                play,
                next,
                add,
                volume,
                time_baseline: card.y + 120,
                volume_pop,
                volume_slider: volume_slider_rect(volume_pop),
                title_size: 17.0,
                artist_size: 12.0,
            }
        }
        NowPlayingStyle::Mini => {
            let cover = Rect::new(card.x + 10, card.y + 10, 86, 86);
            let meta_x = cover.right() + 10;
            let meta_right = card.right() - 10;
            let center_y = card.y + 106;
            let prev = Rect::new(meta_x, center_y - 12, 24, 24);
            let play = Rect::new(meta_x + 28, center_y - 12, 29, 24);
            let next = Rect::new(meta_x + 61, center_y - 12, 24, 24);
            let add = Rect::new(meta_x + 89, center_y - 12, 24, 24);
            let volume = Rect::new(meta_x + 117, center_y - 12, 24, 24);
            let volume_pop = volume_pop_rect(volume);
            NowPlayingGeometry {
                style,
                card,
                cover,
                meta_x,
                meta_right,
                eyebrow_baseline: card.y + 20,
                title_baseline: card.y + 39,
                artist_baseline: card.y + 54,
                quality_top: card.y + 12,
                quality_h: 14,
                seek: Rect::new(meta_x, card.y + 78, meta_right - meta_x, 16),
                prev,
                play,
                next,
                add,
                volume,
                time_baseline: card.y + 109,
                volume_pop,
                volume_slider: volume_slider_rect(volume_pop),
                title_size: 14.0,
                artist_size: 11.0,
            }
        }
    }
}

pub fn volume_pop_rect(volume: Rect) -> Rect {
    let width = 152;
    let height = 34;
    let (cx, _) = volume.center();
    Rect::new(cx - width / 2, volume.y - 2 - height, width, height)
}

// ---------- Mini player (Variant B, 360px) ----------

pub const MINI_RADIUS: i32 = 16;
pub const MINI_PAD: i32 = 12;
pub const MINI_HEAD_H: i32 = 34;
pub const MINI_NP_X: i32 = 12;
pub const MINI_NP_TOP: i32 = MINI_PAD + MINI_HEAD_H;
pub const MINI_NP_W: i32 = 336;
pub const MINI_NP_H: i32 = 128;
pub const MINI_NP_BOTTOM: i32 = MINI_NP_TOP + MINI_NP_H;
pub const MINI_SECTION_MT: i32 = 8;
pub const MINI_SECTION_H: i32 = 20;
pub const MINI_SECTION_MB: i32 = 2;
pub const MINI_ROWS_TOP: i32 = MINI_NP_BOTTOM + MINI_SECTION_MT + MINI_SECTION_H + MINI_SECTION_MB;
pub const MINI_ROW_H: i32 = 42;
pub const MINI_ROW_PITCH: i32 = 44;
pub const MINI_MAX_QUEUE_ROWS: usize = 3;
pub const MINI_PILL_H: i32 = 24;
pub const MINI_PILL_GAP: i32 = 6;

pub const MINI_PANEL_TOP: i32 = MINI_NP_BOTTOM + 8;
pub const MINI_PANEL_HEAD_H: i32 = 20;
pub const MINI_PANEL_ROWS_TOP: i32 = MINI_PANEL_TOP + MINI_PANEL_HEAD_H + 8;
pub const MINI_PANEL_ROW_H: i32 = 26;
pub const MINI_MAX_PLAYLIST_ROWS: usize = 4;
pub const MINI_PLAYLIST_ADD_X: f64 = 322.0;

pub fn mini_np_rect() -> Rect {
    Rect::new(MINI_NP_X, MINI_NP_TOP, MINI_NP_W, MINI_NP_H)
}

pub fn mini_row_count(status: Option<&daemon::Status>) -> usize {
    status.map_or(0, |s| {
        if s.track.is_some() {
            1 + s.up_next.len()
        } else {
            0
        }
    })
}

pub fn mini_rows_slots(status: Option<&daemon::Status>) -> usize {
    mini_row_count(status).clamp(1, MINI_MAX_QUEUE_ROWS)
}

pub fn mini_row_at(slots: usize, x: f64, y: f64) -> Option<usize> {
    (0..slots.min(MINI_MAX_QUEUE_ROWS))
        .find(|&row| mini_row_rect(row).contains(x, y))
}

pub fn mini_rows_bottom(slots: usize) -> i32 {
    MINI_ROWS_TOP + slots.max(1) as i32 * MINI_ROW_PITCH - 2
}

pub fn mini_row_rect(row: usize) -> Rect {
    Rect::new(
        MINI_NP_X,
        MINI_ROWS_TOP + row as i32 * MINI_ROW_PITCH,
        MINI_NP_W,
        MINI_ROW_H,
    )
}

pub fn mini_pinned_head_top(slots: usize) -> i32 {
    mini_rows_bottom(slots) + MINI_SECTION_MT
}

pub fn mini_pills_top(slots: usize) -> i32 {
    mini_pinned_head_top(slots) + MINI_SECTION_H + MINI_SECTION_MB + 4
}

pub fn mini_collapsed_height(slots: usize) -> u32 {
    (mini_pills_top(slots) + MINI_PILL_H + MINI_PAD) as u32
}

pub fn mini_pill_rects(font: &Font, labels: &[String], slots: usize) -> Vec<Rect> {
    let top = mini_pills_top(slots);
    let max_right = MINI_WIDTH as i32 - MINI_PAD;
    let mut x = MINI_PAD;
    let mut rects = Vec::new();
    for label in labels.iter().take(4) {
        let tw = text_width(font, label, 10.0).ceil() as i32;
        let w = (tw + 18).clamp(40, 116);
        if x + w > max_right {
            break;
        }
        rects.push(Rect::new(x, top, w, MINI_PILL_H));
        x += w + MINI_PILL_GAP;
    }
    rects
}
