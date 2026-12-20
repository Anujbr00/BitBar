# Arena CI fix report

| step | outcome |
|---|---|
| clippy default | failure |
| clippy opus-rust | failure |
| test default | success |
| test opus-rust | success |

<details><summary>clippy-default (last 300 lines)</summary>

```text
  --> src/popup_core/mod.rs:63:11
   |
63 | pub const LIST_HEIGHT: u32 = VISIBLE_ROWS as u32 * SONG_ROW_HEIGHT;
   |           ^^^^^^^^^^^

error: variants `MiniAccountPlaylists` and `AddedAccountPlaylist` are never constructed
   --> src/popup_core/mod.rs:246:5
    |
239 | pub enum PaletteCompletion {
    |          ----------------- variants in this enum
...
246 |     MiniAccountPlaylists(Vec<account_library::Playlist>),
    |     ^^^^^^^^^^^^^^^^^^^^
247 |     MiniPlayTracks(Vec<Track>),
248 |     AddedAccountPlaylist(String),
    |     ^^^^^^^^^^^^^^^^^^^^

error: method `search_list_top` is never used
   --> src/popup_core/mod.rs:558:12
    |
445 | impl PopupCore {
    | -------------- method in this implementation
...
558 |     pub fn search_list_top(&self) -> u32 {
    |            ^^^^^^^^^^^^^^^

error: method `command` is never used
  --> src/popup_core/layout.rs:51:12
   |
50 | impl TransportButton {
   | -------------------- method in this implementation
51 |     pub fn command(self) -> Option<&'static str> {
   |            ^^^^^^^

error: constant `SEARCH_STRIP_TOP` is never used
  --> src/popup_core/layout.rs:78:11
   |
78 | pub const SEARCH_STRIP_TOP: u32 = (SEARCH_DIVIDER_Y + 1) as u32;
   |           ^^^^^^^^^^^^^^^^

error: constant `MINI_PANEL_TOP` is never used
   --> src/popup_core/layout.rs:427:11
    |
427 | pub const MINI_PANEL_TOP: i32 = MINI_NP_BOTTOM + 8;
    |           ^^^^^^^^^^^^^^

error: constant `MINI_PANEL_HEAD_H` is never used
   --> src/popup_core/layout.rs:428:11
    |
428 | pub const MINI_PANEL_HEAD_H: i32 = 20;
    |           ^^^^^^^^^^^^^^^^^

error: constant `MINI_PANEL_ROWS_TOP` is never used
   --> src/popup_core/layout.rs:429:11
    |
429 | pub const MINI_PANEL_ROWS_TOP: i32 = MINI_PANEL_TOP + MINI_PANEL_HEAD_H + 8;
    |           ^^^^^^^^^^^^^^^^^^^

error: constant `MINI_PANEL_ROW_H` is never used
   --> src/popup_core/layout.rs:430:11
    |
430 | pub const MINI_PANEL_ROW_H: i32 = 26;
    |           ^^^^^^^^^^^^^^^^

error: constant `MINI_MAX_PLAYLIST_ROWS` is never used
   --> src/popup_core/layout.rs:431:11
    |
431 | pub const MINI_MAX_PLAYLIST_ROWS: usize = 4;
    |           ^^^^^^^^^^^^^^^^^^^^^^

error: constant `MINI_PLAYLIST_ADD_X` is never used
   --> src/popup_core/layout.rs:432:11
    |
432 | pub const MINI_PLAYLIST_ADD_X: f64 = 322.0;
    |           ^^^^^^^^^^^^^^^^^^^

error: function `mini_play_label` is never used
  --> src/popup_core/queue.rs:94:8
   |
94 | pub fn mini_play_label(status: Option<&daemon::Status>) -> &'static str {
   |        ^^^^^^^^^^^^^^^

error: method `seek_ratio` is never used
   --> src/popup_core/queue.rs:347:12
    |
102 | impl PopupCore {
    | -------------- method in this implementation
...
347 |     pub fn seek_ratio(&self) -> f32 {
    |            ^^^^^^^^^^

error: struct `DiscLayout` is never constructed
   --> src/ui.rs:308:12
    |
308 | pub struct DiscLayout {
    |            ^^^^^^^^^^

error: methods `draw_disc_cover` and `stroke_ring_aa` are never used
    --> src/ui.rs:1144:12
     |
 317 | impl<'a> Canvas<'a> {
     | ------------------- methods in this implementation
...
1144 |     pub fn draw_disc_cover(
     |            ^^^^^^^^^^^^^^^
...
1250 |     fn stroke_ring_aa(&mut self, cx: f32, cy: f32, radius: f32, thickness: f32, color: Color) {
     |        ^^^^^^^^^^^^^^

error: this function has too many arguments (8/7)
    --> src/native_audio.rs:1057:5
     |
1057 | /     pub fn start_stream_on_engine(
1058 | |         engine: Option<Arc<WarmAudioEngine>>,
1059 | |         source: Box<dyn MediaSource>,
1060 | |         hint_ext: Option<&'static str>,
...    |
1065 | |         timing: Option<Arc<PlayTiming>>,
1066 | |     ) -> Result<Self, String> {
     | |_____________________________^
     |
     = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#too_many_arguments
     = note: `-D clippy::too-many-arguments` implied by `-D warnings`
     = help: to override `-D warnings` add `#[allow(clippy::too_many_arguments)]`

error: this function has too many arguments (9/7)
   --> src/popup_core/render.rs:244:1
    |
244 | / fn draw_title_highlight(
245 | |     cv: &mut Canvas<'_>,
246 | |     ui_font: &Font,
247 | |     title: &str,
...   |
253 | |     highlight: crate::ui::Color,
254 | | ) {
    | |_^
    |
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#too_many_arguments

error: this function has too many arguments (9/7)
   --> src/popup_core/render.rs:311:1
    |
311 | / fn draw_section_head(
312 | |     cv: &mut Canvas<'_>,
313 | |     mono_font: &Font,
314 | |     theme: &Theme,
...   |
320 | |     px: &dyn Fn(i32) -> i32,
321 | | ) {
    | |_^
    |
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#too_many_arguments

error: this expression creates a reference which is immediately dereferenced by the compiler
   --> src/stream.rs:623:65
    |
623 |     if let Some(cached_stream) = url_cache_get(&track.video_id, &quality) {
    |                                                                 ^^^^^^^^ help: change this to: `quality`
    |
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#needless_borrow
    = note: `-D clippy::needless-borrow` implied by `-D warnings`
    = help: to override `-D warnings` add `#[allow(clippy::needless_borrow)]`

error: this expression creates a reference which is immediately dereferenced by the compiler
   --> src/stream.rs:637:47
    |
637 |         url_cache_invalidate(&track.video_id, &quality);
    |                                               ^^^^^^^^ help: change this to: `quality`
    |
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#needless_borrow

error: this expression creates a reference which is immediately dereferenced by the compiler
   --> src/stream.rs:642:61
    |
642 |             resolve_stream_ready(resolver, &track.video_id, &quality)
    |                                                             ^^^^^^^^ help: change this to: `quality`
    |
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#needless_borrow

error: this expression creates a reference which is immediately dereferenced by the compiler
   --> src/stream.rs:644:66
    |
644 |             resolve_stream_deciphered(resolver, &track.video_id, &quality)
    |                                                                  ^^^^^^^^ help: change this to: `quality`
    |
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#needless_borrow

error: this expression creates a reference which is immediately dereferenced by the compiler
   --> src/stream.rs:649:40
    |
649 |         url_cache_put(&track.video_id, &quality, stream.clone());
    |                                        ^^^^^^^^ help: change this to: `quality`
    |
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#needless_borrow

error: this expression creates a reference which is immediately dereferenced by the compiler
   --> src/stream.rs:673:47
    |
673 |         url_cache_invalidate(&track.video_id, &quality);
    |                                               ^^^^^^^^ help: change this to: `quality`
    |
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#needless_borrow

error: this expression creates a reference which is immediately dereferenced by the compiler
   --> src/stream.rs:677:67
    |
677 |     let path = download_ytdlp(&watch, directory, &track.video_id, &quality)?;
    |                                                                   ^^^^^^^^ help: change this to: `quality`
    |
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#needless_borrow

error: this `if` has identical blocks
   --> src/stream_source.rs:627:70
    |
627 |                       let len = if cursor == 0 && !guard.headers_ready {
    |  ______________________________________________________________________^
628 | |                         initial_chunk
629 | |                     } else if cursor < CHUNK_RAMP_BYTES {
    | |_____________________^
    |
note: same as this
   --> src/stream_source.rs:629:57
    |
629 |                       } else if cursor < CHUNK_RAMP_BYTES {
    |  _________________________________________________________^
630 | |                         initial_chunk
631 | |                     } else {
    | |_____________________^
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#if_same_then_else
    = note: `-D clippy::if-same-then-else` implied by `-D warnings`
    = help: to override `-D warnings` add `#[allow(clippy::if_same_then_else)]`

error: this function has too many arguments (8/7)
    --> src/ui.rs:1328:5
     |
1328 | /     pub fn draw_horizon_wave(
1329 | |         &mut self,
1330 | |         x: i32,
1331 | |         y: i32,
...    |
1336 | |         scale: f32,
1337 | |     ) {
     | |_____^
     |
     = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#too_many_arguments

error: this `if` has identical blocks
    --> src/ui.rs:1351:38
     |
1351 |           let fill = if theme.is_light {
     |  ______________________________________^
1352 | |             theme.text
1353 | |         } else {
     | |_________^
     |
note: same as this
    --> src/ui.rs:1353:16
     |
1353 |           } else {
     |  ________________^
1354 | |             theme.text
1355 | |         };
     | |_________^
     = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#if_same_then_else

error: casting to the same type is unnecessary (`f32` -> `f32`)
    --> src/ui.rs:1547:25
     |
1547 |             let d_acc = (((u - acc_c.0).powi(2) + (v - acc_c.1).powi(2)).sqrt() / acc_r) as f32;
     |                         ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ help: try: `(((u - acc_c.0).powi(2) + (v - acc_c.1).powi(2)).sqrt() / acc_r)`
     |
     = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#unnecessary_cast
     = note: `-D clippy::unnecessary-cast` implied by `-D warnings`
     = help: to override `-D warnings` add `#[allow(clippy::unnecessary_cast)]`

error: casting to the same type is unnecessary (`f32` -> `f32`)
    --> src/ui.rs:1549:25
     |
1549 |             let d_sun = (((u - sun_c.0).powi(2) + (v - sun_c.1).powi(2)).sqrt() / sun_r) as f32;
     |                         ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ help: try: `(((u - sun_c.0).powi(2) + (v - sun_c.1).powi(2)).sqrt() / sun_r)`
     |
     = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#unnecessary_cast

error: this function has too many arguments (8/7)
    --> src/ui.rs:1583:5
     |
1583 | /     pub fn draw_np_bleed_veil(
1584 | |         &mut self,
1585 | |         x: i32,
1586 | |         y: i32,
...    |
1591 | |         accent: Color,
1592 | |     ) {
     | |_____^
     |
     = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#too_many_arguments

error: could not compile `bitbar` (bin "bitbar") due to 34 previous errors
warning: build failed, waiting for other jobs to finish...
error: could not compile `bitbar` (bin "bitbar" test) due to 34 previous errors
```
</details>

<details><summary>clippy-opus (last 300 lines)</summary>

```text
  --> src/popup_core/mod.rs:63:11
   |
63 | pub const LIST_HEIGHT: u32 = VISIBLE_ROWS as u32 * SONG_ROW_HEIGHT;
   |           ^^^^^^^^^^^

error: variants `MiniAccountPlaylists` and `AddedAccountPlaylist` are never constructed
   --> src/popup_core/mod.rs:246:5
    |
239 | pub enum PaletteCompletion {
    |          ----------------- variants in this enum
...
246 |     MiniAccountPlaylists(Vec<account_library::Playlist>),
    |     ^^^^^^^^^^^^^^^^^^^^
247 |     MiniPlayTracks(Vec<Track>),
248 |     AddedAccountPlaylist(String),
    |     ^^^^^^^^^^^^^^^^^^^^

error: method `search_list_top` is never used
   --> src/popup_core/mod.rs:558:12
    |
445 | impl PopupCore {
    | -------------- method in this implementation
...
558 |     pub fn search_list_top(&self) -> u32 {
    |            ^^^^^^^^^^^^^^^

error: method `command` is never used
  --> src/popup_core/layout.rs:51:12
   |
50 | impl TransportButton {
   | -------------------- method in this implementation
51 |     pub fn command(self) -> Option<&'static str> {
   |            ^^^^^^^

error: constant `SEARCH_STRIP_TOP` is never used
  --> src/popup_core/layout.rs:78:11
   |
78 | pub const SEARCH_STRIP_TOP: u32 = (SEARCH_DIVIDER_Y + 1) as u32;
   |           ^^^^^^^^^^^^^^^^

error: constant `MINI_PANEL_TOP` is never used
   --> src/popup_core/layout.rs:427:11
    |
427 | pub const MINI_PANEL_TOP: i32 = MINI_NP_BOTTOM + 8;
    |           ^^^^^^^^^^^^^^

error: constant `MINI_PANEL_HEAD_H` is never used
   --> src/popup_core/layout.rs:428:11
    |
428 | pub const MINI_PANEL_HEAD_H: i32 = 20;
    |           ^^^^^^^^^^^^^^^^^

error: constant `MINI_PANEL_ROWS_TOP` is never used
   --> src/popup_core/layout.rs:429:11
    |
429 | pub const MINI_PANEL_ROWS_TOP: i32 = MINI_PANEL_TOP + MINI_PANEL_HEAD_H + 8;
    |           ^^^^^^^^^^^^^^^^^^^

error: constant `MINI_PANEL_ROW_H` is never used
   --> src/popup_core/layout.rs:430:11
    |
430 | pub const MINI_PANEL_ROW_H: i32 = 26;
    |           ^^^^^^^^^^^^^^^^

error: constant `MINI_MAX_PLAYLIST_ROWS` is never used
   --> src/popup_core/layout.rs:431:11
    |
431 | pub const MINI_MAX_PLAYLIST_ROWS: usize = 4;
    |           ^^^^^^^^^^^^^^^^^^^^^^

error: constant `MINI_PLAYLIST_ADD_X` is never used
   --> src/popup_core/layout.rs:432:11
    |
432 | pub const MINI_PLAYLIST_ADD_X: f64 = 322.0;
    |           ^^^^^^^^^^^^^^^^^^^

error: function `mini_play_label` is never used
  --> src/popup_core/queue.rs:94:8
   |
94 | pub fn mini_play_label(status: Option<&daemon::Status>) -> &'static str {
   |        ^^^^^^^^^^^^^^^

error: method `seek_ratio` is never used
   --> src/popup_core/queue.rs:347:12
    |
102 | impl PopupCore {
    | -------------- method in this implementation
...
347 |     pub fn seek_ratio(&self) -> f32 {
    |            ^^^^^^^^^^

error: struct `DiscLayout` is never constructed
   --> src/ui.rs:308:12
    |
308 | pub struct DiscLayout {
    |            ^^^^^^^^^^

error: methods `draw_disc_cover` and `stroke_ring_aa` are never used
    --> src/ui.rs:1144:12
     |
 317 | impl<'a> Canvas<'a> {
     | ------------------- methods in this implementation
...
1144 |     pub fn draw_disc_cover(
     |            ^^^^^^^^^^^^^^^
...
1250 |     fn stroke_ring_aa(&mut self, cx: f32, cy: f32, radius: f32, thickness: f32, color: Color) {
     |        ^^^^^^^^^^^^^^

error: this function has too many arguments (8/7)
    --> src/native_audio.rs:1057:5
     |
1057 | /     pub fn start_stream_on_engine(
1058 | |         engine: Option<Arc<WarmAudioEngine>>,
1059 | |         source: Box<dyn MediaSource>,
1060 | |         hint_ext: Option<&'static str>,
...    |
1065 | |         timing: Option<Arc<PlayTiming>>,
1066 | |     ) -> Result<Self, String> {
     | |_____________________________^
     |
     = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#too_many_arguments
     = note: `-D clippy::too-many-arguments` implied by `-D warnings`
     = help: to override `-D warnings` add `#[allow(clippy::too_many_arguments)]`

error: this function has too many arguments (9/7)
   --> src/popup_core/render.rs:244:1
    |
244 | / fn draw_title_highlight(
245 | |     cv: &mut Canvas<'_>,
246 | |     ui_font: &Font,
247 | |     title: &str,
...   |
253 | |     highlight: crate::ui::Color,
254 | | ) {
    | |_^
    |
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#too_many_arguments

error: this function has too many arguments (9/7)
   --> src/popup_core/render.rs:311:1
    |
311 | / fn draw_section_head(
312 | |     cv: &mut Canvas<'_>,
313 | |     mono_font: &Font,
314 | |     theme: &Theme,
...   |
320 | |     px: &dyn Fn(i32) -> i32,
321 | | ) {
    | |_^
    |
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#too_many_arguments

error: this expression creates a reference which is immediately dereferenced by the compiler
   --> src/stream.rs:623:65
    |
623 |     if let Some(cached_stream) = url_cache_get(&track.video_id, &quality) {
    |                                                                 ^^^^^^^^ help: change this to: `quality`
    |
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#needless_borrow
    = note: `-D clippy::needless-borrow` implied by `-D warnings`
    = help: to override `-D warnings` add `#[allow(clippy::needless_borrow)]`

error: this expression creates a reference which is immediately dereferenced by the compiler
   --> src/stream.rs:637:47
    |
637 |         url_cache_invalidate(&track.video_id, &quality);
    |                                               ^^^^^^^^ help: change this to: `quality`
    |
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#needless_borrow

error: this expression creates a reference which is immediately dereferenced by the compiler
   --> src/stream.rs:642:61
    |
642 |             resolve_stream_ready(resolver, &track.video_id, &quality)
    |                                                             ^^^^^^^^ help: change this to: `quality`
    |
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#needless_borrow

error: this expression creates a reference which is immediately dereferenced by the compiler
   --> src/stream.rs:644:66
    |
644 |             resolve_stream_deciphered(resolver, &track.video_id, &quality)
    |                                                                  ^^^^^^^^ help: change this to: `quality`
    |
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#needless_borrow

error: this expression creates a reference which is immediately dereferenced by the compiler
   --> src/stream.rs:649:40
    |
649 |         url_cache_put(&track.video_id, &quality, stream.clone());
    |                                        ^^^^^^^^ help: change this to: `quality`
    |
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#needless_borrow

error: this expression creates a reference which is immediately dereferenced by the compiler
   --> src/stream.rs:673:47
    |
673 |         url_cache_invalidate(&track.video_id, &quality);
    |                                               ^^^^^^^^ help: change this to: `quality`
    |
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#needless_borrow

error: this expression creates a reference which is immediately dereferenced by the compiler
   --> src/stream.rs:677:67
    |
677 |     let path = download_ytdlp(&watch, directory, &track.video_id, &quality)?;
    |                                                                   ^^^^^^^^ help: change this to: `quality`
    |
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#needless_borrow

error: this `if` has identical blocks
   --> src/stream_source.rs:627:70
    |
627 |                       let len = if cursor == 0 && !guard.headers_ready {
    |  ______________________________________________________________________^
628 | |                         initial_chunk
629 | |                     } else if cursor < CHUNK_RAMP_BYTES {
    | |_____________________^
    |
note: same as this
   --> src/stream_source.rs:629:57
    |
629 |                       } else if cursor < CHUNK_RAMP_BYTES {
    |  _________________________________________________________^
630 | |                         initial_chunk
631 | |                     } else {
    | |_____________________^
    = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#if_same_then_else
    = note: `-D clippy::if-same-then-else` implied by `-D warnings`
    = help: to override `-D warnings` add `#[allow(clippy::if_same_then_else)]`

error: this function has too many arguments (8/7)
    --> src/ui.rs:1328:5
     |
1328 | /     pub fn draw_horizon_wave(
1329 | |         &mut self,
1330 | |         x: i32,
1331 | |         y: i32,
...    |
1336 | |         scale: f32,
1337 | |     ) {
     | |_____^
     |
     = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#too_many_arguments

error: this `if` has identical blocks
    --> src/ui.rs:1351:38
     |
1351 |           let fill = if theme.is_light {
     |  ______________________________________^
1352 | |             theme.text
1353 | |         } else {
     | |_________^
     |
note: same as this
    --> src/ui.rs:1353:16
     |
1353 |           } else {
     |  ________________^
1354 | |             theme.text
1355 | |         };
     | |_________^
     = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#if_same_then_else

error: casting to the same type is unnecessary (`f32` -> `f32`)
    --> src/ui.rs:1547:25
     |
1547 |             let d_acc = (((u - acc_c.0).powi(2) + (v - acc_c.1).powi(2)).sqrt() / acc_r) as f32;
     |                         ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ help: try: `(((u - acc_c.0).powi(2) + (v - acc_c.1).powi(2)).sqrt() / acc_r)`
     |
     = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#unnecessary_cast
     = note: `-D clippy::unnecessary-cast` implied by `-D warnings`
     = help: to override `-D warnings` add `#[allow(clippy::unnecessary_cast)]`

error: casting to the same type is unnecessary (`f32` -> `f32`)
    --> src/ui.rs:1549:25
     |
1549 |             let d_sun = (((u - sun_c.0).powi(2) + (v - sun_c.1).powi(2)).sqrt() / sun_r) as f32;
     |                         ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ help: try: `(((u - sun_c.0).powi(2) + (v - sun_c.1).powi(2)).sqrt() / sun_r)`
     |
     = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#unnecessary_cast

error: this function has too many arguments (8/7)
    --> src/ui.rs:1583:5
     |
1583 | /     pub fn draw_np_bleed_veil(
1584 | |         &mut self,
1585 | |         x: i32,
1586 | |         y: i32,
...    |
1591 | |         accent: Color,
1592 | |     ) {
     | |_____^
     |
     = help: for further information visit https://rust-lang.github.io/rust-clippy/rust-1.100.0/index.html#too_many_arguments

error: could not compile `bitbar` (bin "bitbar") due to 34 previous errors
warning: build failed, waiting for other jobs to finish...
error: could not compile `bitbar` (bin "bitbar" test) due to 34 previous errors
```
</details>

<details><summary>test-default (last 300 lines)</summary>

```text
22 |     MINI_PLAYLIST_ADD_X, MINI_RADIUS as MINI_PLAYER_RADIUS, MINI_ROW_H, MINI_ROW_PITCH,
   |     ^^^^^^^^^^^^^^^^^^^  ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^              ^^^^^^^^^^^^^^
23 |     MINI_SECTION_H, MINI_SECTION_MB, MINI_SECTION_MT, SEARCH_ACTION_HEAD_H, SEARCH_ACTION_ROW_H,
   |     ^^^^^^^^^^^^^^  ^^^^^^^^^^^^^^^                   ^^^^^^^^^^^^^^^^^^^^  ^^^^^^^^^^^^^^^^^^^
24 |     SEARCH_ACTION_W, SEARCH_CONTENT_TOP, SEARCH_DIVIDER_Y, SEARCH_EMPTY_BODY_H, SEARCH_FOOTER_H,
   |     ^^^^^^^^^^^^^^^  ^^^^^^^^^^^^^^^^^^
25 |     SEARCH_GRID_GAP, SEARCH_GRID_TILE_H, SEARCH_HEADER_H, SEARCH_HEADER_TOP, SEARCH_HELP_BODY_H,
   |     ^^^^^^^^^^^^^^^  ^^^^^^^^^^^^^^^^^^
26 |     SEARCH_HERO_GAP, SEARCH_HERO_H, SEARCH_NP_H, SEARCH_PAD_X, SEARCH_PICKER_HEAD_H,
   |                                                                ^^^^^^^^^^^^^^^^^^^^
27 |     SEARCH_PICKER_MAX_ROWS, SEARCH_PICKER_ROW_H, SEARCH_PICKER_W, SEARCH_ROW_H, SEARCH_ROW_PITCH,
   |                             ^^^^^^^^^^^^^^^^^^^  ^^^^^^^^^^^^^^^  ^^^^^^^^^^^^
28 |     SEARCH_SECTION_HEAD_H, SEARCH_SECTION_MB, SEARCH_SECTION_MT, SEARCH_STRIP_TOP,
   |                                                                  ^^^^^^^^^^^^^^^^
   |
   = note: `#[warn(unused_imports)]` (part of `#[warn(unused)]`) on by default

warning: constant `EDIT_PLAYLIST` is never used
  --> src/account_library.rs:16:7
   |
16 | const EDIT_PLAYLIST: &str =
   |       ^^^^^^^^^^^^^
   |
   = note: `#[warn(dead_code)]` (part of `#[warn(unused)]`) on by default

warning: function `add_to_playlist` is never used
   --> src/account_library.rs:493:8
    |
493 | pub fn add_to_playlist(id: &str, video_id: &str) -> Result<(), String> {
    |        ^^^^^^^^^^^^^^^

warning: constant `LIST_HEIGHT` is never used
  --> src/popup_core/mod.rs:63:11
   |
63 | pub const LIST_HEIGHT: u32 = VISIBLE_ROWS as u32 * SONG_ROW_HEIGHT;
   |           ^^^^^^^^^^^

warning: variants `MiniAccountPlaylists` and `AddedAccountPlaylist` are never constructed
   --> src/popup_core/mod.rs:246:5
    |
239 | pub enum PaletteCompletion {
    |          ----------------- variants in this enum
...
246 |     MiniAccountPlaylists(Vec<account_library::Playlist>),
    |     ^^^^^^^^^^^^^^^^^^^^
247 |     MiniPlayTracks(Vec<Track>),
248 |     AddedAccountPlaylist(String),
    |     ^^^^^^^^^^^^^^^^^^^^

warning: method `search_list_top` is never used
   --> src/popup_core/mod.rs:558:12
    |
445 | impl PopupCore {
    | -------------- method in this implementation
...
558 |     pub fn search_list_top(&self) -> u32 {
    |            ^^^^^^^^^^^^^^^

warning: method `command` is never used
  --> src/popup_core/layout.rs:51:12
   |
50 | impl TransportButton {
   | -------------------- method in this implementation
51 |     pub fn command(self) -> Option<&'static str> {
   |            ^^^^^^^

warning: constant `SEARCH_STRIP_TOP` is never used
  --> src/popup_core/layout.rs:78:11
   |
78 | pub const SEARCH_STRIP_TOP: u32 = (SEARCH_DIVIDER_Y + 1) as u32;
   |           ^^^^^^^^^^^^^^^^

warning: constant `MINI_PANEL_TOP` is never used
   --> src/popup_core/layout.rs:427:11
    |
427 | pub const MINI_PANEL_TOP: i32 = MINI_NP_BOTTOM + 8;
    |           ^^^^^^^^^^^^^^

warning: constant `MINI_PANEL_HEAD_H` is never used
   --> src/popup_core/layout.rs:428:11
    |
428 | pub const MINI_PANEL_HEAD_H: i32 = 20;
    |           ^^^^^^^^^^^^^^^^^

warning: constant `MINI_PANEL_ROWS_TOP` is never used
   --> src/popup_core/layout.rs:429:11
    |
429 | pub const MINI_PANEL_ROWS_TOP: i32 = MINI_PANEL_TOP + MINI_PANEL_HEAD_H + 8;
    |           ^^^^^^^^^^^^^^^^^^^

warning: constant `MINI_PANEL_ROW_H` is never used
   --> src/popup_core/layout.rs:430:11
    |
430 | pub const MINI_PANEL_ROW_H: i32 = 26;
    |           ^^^^^^^^^^^^^^^^

warning: constant `MINI_MAX_PLAYLIST_ROWS` is never used
   --> src/popup_core/layout.rs:431:11
    |
431 | pub const MINI_MAX_PLAYLIST_ROWS: usize = 4;
    |           ^^^^^^^^^^^^^^^^^^^^^^

warning: constant `MINI_PLAYLIST_ADD_X` is never used
   --> src/popup_core/layout.rs:432:11
    |
432 | pub const MINI_PLAYLIST_ADD_X: f64 = 322.0;
    |           ^^^^^^^^^^^^^^^^^^^

warning: function `mini_play_label` is never used
  --> src/popup_core/queue.rs:94:8
   |
94 | pub fn mini_play_label(status: Option<&daemon::Status>) -> &'static str {
   |        ^^^^^^^^^^^^^^^

warning: method `seek_ratio` is never used
   --> src/popup_core/queue.rs:347:12
    |
102 | impl PopupCore {
    | -------------- method in this implementation
...
347 |     pub fn seek_ratio(&self) -> f32 {
    |            ^^^^^^^^^^

warning: struct `DiscLayout` is never constructed
   --> src/ui.rs:308:12
    |
308 | pub struct DiscLayout {
    |            ^^^^^^^^^^

warning: methods `draw_disc_cover` and `stroke_ring_aa` are never used
    --> src/ui.rs:1144:12
     |
 317 | impl<'a> Canvas<'a> {
     | ------------------- methods in this implementation
...
1144 |     pub fn draw_disc_cover(
     |            ^^^^^^^^^^^^^^^
...
1250 |     fn stroke_ring_aa(&mut self, cx: f32, cy: f32, radius: f32, thickness: f32, color: Color) {
     |        ^^^^^^^^^^^^^^

warning: `bitbar` (bin "bitbar" test) generated 18 warnings (18 duplicates)
warning: `bitbar` (bin "bitbar") generated 18 warnings (run `cargo fix --bin "bitbar" -p bitbar` to apply 1 suggestion)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 45.91s
     Running unittests src/main.rs (target/debug/build/bitbar/40b25b04ad887dec/out/bitbar-40b25b04ad887dec)

running 97 tests
test account_library::tests::accepts_metadata_only_terminal_continuation ... ok
test account_library::tests::continuation_loops_are_bounded_and_marked_partial ... ok
test account_library::tests::authorization_is_origin_bound_and_redacted ... ok
test account_library::tests::discovers_secondary_and_brand_identities_but_not_disabled_accounts ... ok
test account_library::tests::distinguishes_empty_library_from_an_unexpected_response ... ok
test addon::tests::close_match_rejects_unrequested_remix_or_slowed_variants ... ok
test account_library::tests::playlist_tracks_keep_order_and_skip_unplayable_rows ... ok
test account_library::tests::library_includes_owned_private_titles_and_follows_grid_continuation ... ok
test addon::tests::display_mask_only_shows_addon_host ... ok
test addon::tests::manifest_builder_keeps_unknown_fields_and_private_token_out_of_summary ... ok
test addon::tests::match_requires_title_artist_and_close_duration ... ok
test auth::tests::cookie_validation_rejects_bad_input_without_echoing_it ... ok
test bar::tests::idle_or_queued_status_is_silent ... ok
test bar::tests::json_output_carries_waybar_fields_and_bounded_tooltip ... ok
test bar::tests::pango_markup_is_escaped_and_keeps_the_progress_bar ... ok
test bar::tests::plain_text_supports_any_bar_and_icon_styles ... ok
test bar::tests::progress_is_omitted_without_a_known_duration ... ok
test cipher::tests::extracts_classic_cipher_ops_and_deciphers_format_url ... ok
test addon::tests::addon_management_preserves_entries_and_writes_private_file ... ok
test cipher::tests::extracts_string_table_cipher_ops_without_c_engine ... ok
test cipher::tests::unsupported_player_vm_fails_cleanly_for_ytdlp_fallback ... ok
test cli::tests::help_documents_the_phase_one_commands ... ok
test auth::tests::fallback_file_is_private_and_round_trips ... ok
test daemon::tests::append_similar_tracks_deduplicates_queue_and_recent_history ... ok
test daemon::tests::bad_json_request_gets_safe_error_response ... ok
test daemon::tests::decode_panic_recovery_advances_to_next_track ... ok
test daemon::tests::mini_queue_rows_and_repeat_share_the_same_indices ... ok
test daemon::tests::natural_end_advances_wraps_and_preserves_position_on_failure ... ok
test daemon::tests::repeat_wraps_next_and_previous_queue_indices ... ok
test daemon::tests::shuffle_keeps_the_current_track_and_toggles_status ... ok
test daemon::tests::shuffle_and_repeat_commands_toggle_status_flags ... ok
test daemon::tests::status_includes_the_upcoming_track_for_the_mini_player ... ok
test eq::tests::band_above_nyquist_is_safely_ignored ... ok
test eq::tests::flat_preset_passes_samples_through_unchanged ... ok
test eq::tests::large_boost_and_noise_stay_clamped_and_finite ... ok
test mpris::imp::tests::loop_status_maps_between_mpris_and_daemon_repeat ... ok
test mpris::imp::tests::mpris_metadata_contains_public_track_data_only ... ok
test daemon::tests::follow_stream_emits_initial_and_wakes_on_state_change ... ok
test mpris::imp::tests::mpris_reflects_and_controls_daemon_shuffle_and_repeat ... ok
test mpris::imp::tests::mpris_track_paths_do_not_alias_dash_and_underscore_ids ... ok
test native_audio::tests::bench_decode_opus_env ... ignored, CPU benchmark requiring BITBAR_BENCH_FILE path
test native_audio::tests::decode_worker_catches_panic_drops_stream_and_marks_finished ... ok
test native_audio::tests::native_eq_boosts_samples_and_keeps_output_bounded ... ok
test mpv::tests::mpv_null_output_distinguishes_file_loaded_eof_and_load_failure ... ok
test native_audio::tests::resampler_matches_device_rate_and_duplicates_mono_to_stereo ... ok
test native_audio::tests::spsc_ring_handles_underrun_overrun_and_wraparound ... ok
test native_audio::tests::symphonia_decodes_a_local_pcm_wav ... ok
test eq::tests::bass_preset_boosts_low_band_more_than_high_band ... ok
test native_audio::tests::symphonia_decodes_opus_webm_fixture ... ok
test native_popup::tests::bar_anchored_mini_margins_clamp_within_screen ... ok
test palette::tests::addon_prompt_never_displays_the_link_or_its_token ... ok
test palette::tests::manual_import_command_wins_over_similarly_named_browser_rows ... ok
test palette::tests::slash_filter_selects_a_nested_action ... ok
test palette::tests::volume_prompt_checks_range ... ok
test playlist::tests::add_track_appends_creates_and_deduplicates ... ok
test playlist::tests::malformed_playlist_file_is_ignored ... ok
test playlist::tests::playlist_names_are_validated ... ok
test native_audio::tests::symphonia_decodes_aac_m4a_fixture ... ok
test popup::tests::popup_fallback_includes_duration_for_a_single ... ok
test playlist::tests::playlist_round_trip_never_writes_stream_secrets ... ok
test popup::tests::popup_formats_track_with_album_and_sanitizes_controls ... ok
test scrobble::tests::resonance_payloads_and_thresholds_follow_spec ... ok
test scrobble::tests::url_username_and_connect_input_are_validated ... ok
test addon::tests::configured_addon_can_supply_a_matching_lossless_stream ... ok
test search::tests::parses_duration ... ok
test search::tests::parses_radio_panel_track_and_strips_noise ... ok
test search::tests::parses_song_metadata_and_thumbnail ... ok
test search::tests::rejects_empty_query_before_network ... ok
test settings::tests::defaults_are_valid_and_flat ... ok
test settings::tests::presets_and_custom_bands_stay_within_safe_range ... ok
test settings::tests::quality_and_theme_cycle_and_reject_unknown_values ... ok
test settings::tests::settings_persist_in_a_private_file_and_bad_values_are_reset ... ok
test stream::tests::decipher_fallback_resolves_signature_cipher_when_ready_url_absent ... ok
test stream::tests::fallback_order_tries_ready_then_cipher_then_ytdlp_then_mpv ... ok
test stream::tests::live_search_resolves_audio_url ... ignored, hits live YouTube Music search and player endpoints
test stream::tests::quality_mode_selects_high_or_low_bitrate ... ok
test stream::tests::selects_ranked_direct_audio_url_and_ignores_cipher_without_decoder ... ok
test stream::tests::stream_filenames_do_not_include_paths_or_query_text ... ok
test native_audio::tests::staged_initial_paused_handle_does_not_interrupt_active_warm_source ... ok
test stream::tests::url_cache_parses_expire_caps_ttl_and_evicts_lru ... ok
test stream_source::tests::live_symphonia_streams_and_seeks_dash_m4a_and_webm ... ignored, hits live YouTube Music player & CDN endpoints
test scrobble::tests::private_config_redacts_secret_and_posts_to_local_mock_resonance ... ok
test scrobble::tests::verify_api_key_uses_profile_and_handles_auth_outcomes ... ok
test stream::tests::unauthenticated_native_resolver_uses_visitor_data_without_cookie ... ok
test stream_source::tests::streaming_source_retries_transient_503_chunk ... ok
test stream_source::tests::streaming_source_decodes_local_m4a_and_webm_via_http ... ok
test timing::tests::play_timing_records_monotonic_milestones_once_without_urls ... ok
test track::tests::direct_stream_url_is_never_serialized ... ok
test ui::tests::fully_rounded_stroke_draws_a_ring_without_filling_its_center ... ok
test ui::tests::grayscale_art_uses_the_warm_neutral_fallback ... ok
test ui::tests::saturated_art_produces_a_readable_cover_accent ... ok
test stream_source::tests::streaming_prefetch_stops_at_initial_cap_and_resumes_on_demand ... ok
test updater::tests::extracts_tag_from_redirect_and_sha256_entries ... ok
test updater::tests::semver_parsing_and_comparison_ignore_v_prefix_and_bad_tags ... ok
test stream_source::tests::streaming_source_blocks_until_bytes_arrive_and_handles_200_eof ... ok
test stream_source::tests::streaming_source_supports_range_read_blocking_free_cached_seek_and_far_range_seek ... ok
test updater::tests::local_http_self_update_verifies_sha256_and_replaces_target ... ok

test result: ok. 94 passed; 0 failed; 3 ignored; 0 measured; 0 filtered out; finished in 0.15s

     Running tests/cli.rs (target/debug/build/bitbar/47add76ab7694f9e/out/cli-47add76ab7694f9e)

running 15 tests
test bar_follow_streams_json_updates_and_does_not_start_daemon ... ok
test bar_is_silent_when_idle_and_does_not_start_a_daemon ... ok
ALSA lib confmisc.c:855:(parse_card) [error.core] cannot find card '0'
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_card_inum returned error: No such file or directory
ALSA lib confmisc.c:422:(snd_func_concat) [error.core] error evaluating strings
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_concat returned error: No such file or directory
ALSA lib confmisc.c:1342:(snd_func_refer) [error.core] error evaluating name
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_refer returned error: No such file or directory
ALSA lib conf.c:5734:(snd_config_expand) [error.core] Evaluate error: No such file or directory
ALSA lib pcm.c:2722:(snd_pcm_open_noupdate) [error.pcm] Unknown PCM default
test bar_renders_plain_pango_and_json_for_any_bar ... ok
test account_playlists_require_a_signing_cookie_and_leave_local_playlists_available ... ok
ALSA lib confmisc.c:855:(parse_card) [error.core] cannot find card '0'
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_card_inum returned error: No such file or directory
ALSA lib confmisc.c:422:(snd_func_concat) [error.core] error evaluating strings
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_concat returned error: No such file or directory
ALSA lib confmisc.c:1342:(snd_func_refer) [error.core] error evaluating name
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_refer returned error: No such file or directory
ALSA lib conf.c:5734:(snd_config_expand) [error.core] Evaluate error: No such file or directory
ALSA lib pcm.c:2722:(snd_pcm_open_noupdate) [error.pcm] Unknown PCM default
ALSA lib confmisc.c:855:(parse_card) [error.core] cannot find card '0'
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_card_inum returned error: No such file or directory
ALSA lib confmisc.c:422:(snd_func_concat) [error.core] error evaluating strings
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_concat returned error: No such file or directory
ALSA lib confmisc.c:1342:(snd_func_refer) [error.core] error evaluating name
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_refer returned error: No such file or directory
ALSA lib conf.c:5734:(snd_config_expand) [error.core] Evaluate error: No such file or directory
ALSA lib pcm.c:2722:(snd_pcm_open_noupdate) [error.pcm] Unknown PCM default
test browser_import_is_explicit_private_and_keeps_prior_login_on_failure ... ok
test all_settings_and_queue_features_persist_and_round_trip ... ok
test daemon_status_identifies_an_unrelated_old_binary_and_restart_does_not_signal_it ... ok
ALSA lib confmisc.c:855:(parse_card) [error.core] cannot find card '0'
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_card_inum returned error: No such file or directory
ALSA lib confmisc.c:422:(snd_func_concat) [error.core] error evaluating strings
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_concat returned error: No such file or directory
ALSA lib confmisc.c:1342:(snd_func_refer) [error.core] error evaluating name
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_refer returned error: No such file or directory
ALSA lib conf.c:5734:(snd_config_expand) [error.core] Evaluate error: No such file or directory
ALSA lib pcm.c:2722:(snd_pcm_open_noupdate) [error.pcm] Unknown PCM default
test doctor_does_not_start_a_daemon_or_require_desktop_features ... ok
test login_detects_browsers_without_running_them_and_opens_only_when_selected ... ok
test explicit_clipboard_import_rejects_unrelated_text_and_saves_cookie_without_echoing_it ... ok
test daemon_saves_settings_and_an_idle_queue_without_starting_playback ... ok
test login_fallback_is_private_redacted_and_removed_on_logout ... ok
test logout_reports_keyring_failure_without_printing_diagnostics ... ok
test logout_finishes_without_waiting_for_the_daemon_reply ... ok
test daemon_restart_checks_the_build_and_never_discards_a_queue ... ok

test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.66s

```
</details>

<details><summary>test-opus (last 300 lines)</summary>

```text
22 |     MINI_PLAYLIST_ADD_X, MINI_RADIUS as MINI_PLAYER_RADIUS, MINI_ROW_H, MINI_ROW_PITCH,
   |     ^^^^^^^^^^^^^^^^^^^  ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^              ^^^^^^^^^^^^^^
23 |     MINI_SECTION_H, MINI_SECTION_MB, MINI_SECTION_MT, SEARCH_ACTION_HEAD_H, SEARCH_ACTION_ROW_H,
   |     ^^^^^^^^^^^^^^  ^^^^^^^^^^^^^^^                   ^^^^^^^^^^^^^^^^^^^^  ^^^^^^^^^^^^^^^^^^^
24 |     SEARCH_ACTION_W, SEARCH_CONTENT_TOP, SEARCH_DIVIDER_Y, SEARCH_EMPTY_BODY_H, SEARCH_FOOTER_H,
   |     ^^^^^^^^^^^^^^^  ^^^^^^^^^^^^^^^^^^
25 |     SEARCH_GRID_GAP, SEARCH_GRID_TILE_H, SEARCH_HEADER_H, SEARCH_HEADER_TOP, SEARCH_HELP_BODY_H,
   |     ^^^^^^^^^^^^^^^  ^^^^^^^^^^^^^^^^^^
26 |     SEARCH_HERO_GAP, SEARCH_HERO_H, SEARCH_NP_H, SEARCH_PAD_X, SEARCH_PICKER_HEAD_H,
   |                                                                ^^^^^^^^^^^^^^^^^^^^
27 |     SEARCH_PICKER_MAX_ROWS, SEARCH_PICKER_ROW_H, SEARCH_PICKER_W, SEARCH_ROW_H, SEARCH_ROW_PITCH,
   |                             ^^^^^^^^^^^^^^^^^^^  ^^^^^^^^^^^^^^^  ^^^^^^^^^^^^
28 |     SEARCH_SECTION_HEAD_H, SEARCH_SECTION_MB, SEARCH_SECTION_MT, SEARCH_STRIP_TOP,
   |                                                                  ^^^^^^^^^^^^^^^^
   |
   = note: `#[warn(unused_imports)]` (part of `#[warn(unused)]`) on by default

warning: constant `EDIT_PLAYLIST` is never used
  --> src/account_library.rs:16:7
   |
16 | const EDIT_PLAYLIST: &str =
   |       ^^^^^^^^^^^^^
   |
   = note: `#[warn(dead_code)]` (part of `#[warn(unused)]`) on by default

warning: function `add_to_playlist` is never used
   --> src/account_library.rs:493:8
    |
493 | pub fn add_to_playlist(id: &str, video_id: &str) -> Result<(), String> {
    |        ^^^^^^^^^^^^^^^

warning: constant `LIST_HEIGHT` is never used
  --> src/popup_core/mod.rs:63:11
   |
63 | pub const LIST_HEIGHT: u32 = VISIBLE_ROWS as u32 * SONG_ROW_HEIGHT;
   |           ^^^^^^^^^^^

warning: variants `MiniAccountPlaylists` and `AddedAccountPlaylist` are never constructed
   --> src/popup_core/mod.rs:246:5
    |
239 | pub enum PaletteCompletion {
    |          ----------------- variants in this enum
...
246 |     MiniAccountPlaylists(Vec<account_library::Playlist>),
    |     ^^^^^^^^^^^^^^^^^^^^
247 |     MiniPlayTracks(Vec<Track>),
248 |     AddedAccountPlaylist(String),
    |     ^^^^^^^^^^^^^^^^^^^^

warning: method `search_list_top` is never used
   --> src/popup_core/mod.rs:558:12
    |
445 | impl PopupCore {
    | -------------- method in this implementation
...
558 |     pub fn search_list_top(&self) -> u32 {
    |            ^^^^^^^^^^^^^^^

warning: method `command` is never used
  --> src/popup_core/layout.rs:51:12
   |
50 | impl TransportButton {
   | -------------------- method in this implementation
51 |     pub fn command(self) -> Option<&'static str> {
   |            ^^^^^^^

warning: constant `SEARCH_STRIP_TOP` is never used
  --> src/popup_core/layout.rs:78:11
   |
78 | pub const SEARCH_STRIP_TOP: u32 = (SEARCH_DIVIDER_Y + 1) as u32;
   |           ^^^^^^^^^^^^^^^^

warning: constant `MINI_PANEL_TOP` is never used
   --> src/popup_core/layout.rs:427:11
    |
427 | pub const MINI_PANEL_TOP: i32 = MINI_NP_BOTTOM + 8;
    |           ^^^^^^^^^^^^^^

warning: constant `MINI_PANEL_HEAD_H` is never used
   --> src/popup_core/layout.rs:428:11
    |
428 | pub const MINI_PANEL_HEAD_H: i32 = 20;
    |           ^^^^^^^^^^^^^^^^^

warning: constant `MINI_PANEL_ROWS_TOP` is never used
   --> src/popup_core/layout.rs:429:11
    |
429 | pub const MINI_PANEL_ROWS_TOP: i32 = MINI_PANEL_TOP + MINI_PANEL_HEAD_H + 8;
    |           ^^^^^^^^^^^^^^^^^^^

warning: constant `MINI_PANEL_ROW_H` is never used
   --> src/popup_core/layout.rs:430:11
    |
430 | pub const MINI_PANEL_ROW_H: i32 = 26;
    |           ^^^^^^^^^^^^^^^^

warning: constant `MINI_MAX_PLAYLIST_ROWS` is never used
   --> src/popup_core/layout.rs:431:11
    |
431 | pub const MINI_MAX_PLAYLIST_ROWS: usize = 4;
    |           ^^^^^^^^^^^^^^^^^^^^^^

warning: constant `MINI_PLAYLIST_ADD_X` is never used
   --> src/popup_core/layout.rs:432:11
    |
432 | pub const MINI_PLAYLIST_ADD_X: f64 = 322.0;
    |           ^^^^^^^^^^^^^^^^^^^

warning: function `mini_play_label` is never used
  --> src/popup_core/queue.rs:94:8
   |
94 | pub fn mini_play_label(status: Option<&daemon::Status>) -> &'static str {
   |        ^^^^^^^^^^^^^^^

warning: method `seek_ratio` is never used
   --> src/popup_core/queue.rs:347:12
    |
102 | impl PopupCore {
    | -------------- method in this implementation
...
347 |     pub fn seek_ratio(&self) -> f32 {
    |            ^^^^^^^^^^

warning: struct `DiscLayout` is never constructed
   --> src/ui.rs:308:12
    |
308 | pub struct DiscLayout {
    |            ^^^^^^^^^^

warning: methods `draw_disc_cover` and `stroke_ring_aa` are never used
    --> src/ui.rs:1144:12
     |
 317 | impl<'a> Canvas<'a> {
     | ------------------- methods in this implementation
...
1144 |     pub fn draw_disc_cover(
     |            ^^^^^^^^^^^^^^^
...
1250 |     fn stroke_ring_aa(&mut self, cx: f32, cy: f32, radius: f32, thickness: f32, color: Color) {
     |        ^^^^^^^^^^^^^^

warning: `bitbar` (bin "bitbar" test) generated 18 warnings (17 duplicates) (run `cargo fix --bin "bitbar" -p bitbar --tests` to apply 1 suggestion)
warning: `bitbar` (bin "bitbar") generated 18 warnings (1 duplicate)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 8.64s
     Running unittests src/main.rs (target/debug/build/bitbar/54d9403169bf5902/out/bitbar-54d9403169bf5902)

running 97 tests
test account_library::tests::accepts_metadata_only_terminal_continuation ... ok
test account_library::tests::discovers_secondary_and_brand_identities_but_not_disabled_accounts ... ok
test account_library::tests::authorization_is_origin_bound_and_redacted ... ok
test account_library::tests::distinguishes_empty_library_from_an_unexpected_response ... ok
test account_library::tests::continuation_loops_are_bounded_and_marked_partial ... ok
test addon::tests::close_match_rejects_unrequested_remix_or_slowed_variants ... ok
test account_library::tests::playlist_tracks_keep_order_and_skip_unplayable_rows ... ok
test account_library::tests::library_includes_owned_private_titles_and_follows_grid_continuation ... ok
test addon::tests::display_mask_only_shows_addon_host ... ok
test addon::tests::manifest_builder_keeps_unknown_fields_and_private_token_out_of_summary ... ok
test addon::tests::match_requires_title_artist_and_close_duration ... ok
test auth::tests::cookie_validation_rejects_bad_input_without_echoing_it ... ok
test bar::tests::idle_or_queued_status_is_silent ... ok
test bar::tests::json_output_carries_waybar_fields_and_bounded_tooltip ... ok
test bar::tests::pango_markup_is_escaped_and_keeps_the_progress_bar ... ok
test bar::tests::plain_text_supports_any_bar_and_icon_styles ... ok
test bar::tests::progress_is_omitted_without_a_known_duration ... ok
test cipher::tests::extracts_classic_cipher_ops_and_deciphers_format_url ... ok
test cipher::tests::extracts_string_table_cipher_ops_without_c_engine ... ok
test cipher::tests::unsupported_player_vm_fails_cleanly_for_ytdlp_fallback ... ok
test cli::tests::help_documents_the_phase_one_commands ... ok
test daemon::tests::append_similar_tracks_deduplicates_queue_and_recent_history ... ok
test daemon::tests::bad_json_request_gets_safe_error_response ... ok
test daemon::tests::decode_panic_recovery_advances_to_next_track ... ok
test daemon::tests::follow_stream_emits_initial_and_wakes_on_state_change ... ok
test daemon::tests::mini_queue_rows_and_repeat_share_the_same_indices ... ok
test daemon::tests::natural_end_advances_wraps_and_preserves_position_on_failure ... ok
test daemon::tests::repeat_wraps_next_and_previous_queue_indices ... ok
test daemon::tests::shuffle_and_repeat_commands_toggle_status_flags ... ok
test daemon::tests::shuffle_keeps_the_current_track_and_toggles_status ... ok
test daemon::tests::status_includes_the_upcoming_track_for_the_mini_player ... ok
test eq::tests::band_above_nyquist_is_safely_ignored ... ok
test eq::tests::bass_preset_boosts_low_band_more_than_high_band ... ok
test eq::tests::flat_preset_passes_samples_through_unchanged ... ok
test eq::tests::large_boost_and_noise_stay_clamped_and_finite ... ok
test mpris::imp::tests::loop_status_maps_between_mpris_and_daemon_repeat ... ok
test mpris::imp::tests::mpris_metadata_contains_public_track_data_only ... ok
test mpris::imp::tests::mpris_reflects_and_controls_daemon_shuffle_and_repeat ... ok
test mpris::imp::tests::mpris_track_paths_do_not_alias_dash_and_underscore_ids ... ok
test mpv::tests::mpv_null_output_distinguishes_file_loaded_eof_and_load_failure ... ok
test native_audio::tests::bench_decode_opus_env ... ignored, CPU benchmark requiring BITBAR_BENCH_FILE path
test native_audio::tests::decode_worker_catches_panic_drops_stream_and_marks_finished ... ok
test native_audio::tests::native_eq_boosts_samples_and_keeps_output_bounded ... ok
test native_audio::tests::resampler_matches_device_rate_and_duplicates_mono_to_stereo ... ok
test native_audio::tests::spsc_ring_handles_underrun_overrun_and_wraparound ... ok
test addon::tests::configured_addon_can_supply_a_matching_lossless_stream ... ok
test native_audio::tests::symphonia_decodes_a_local_pcm_wav ... ok
test native_audio::tests::symphonia_decodes_aac_m4a_fixture ... ok
test native_audio::tests::symphonia_decodes_opus_webm_fixture ... ok
test native_popup::tests::bar_anchored_mini_margins_clamp_within_screen ... ok
test palette::tests::addon_prompt_never_displays_the_link_or_its_token ... ok
test palette::tests::manual_import_command_wins_over_similarly_named_browser_rows ... ok
test palette::tests::slash_filter_selects_a_nested_action ... ok
test palette::tests::volume_prompt_checks_range ... ok
test playlist::tests::add_track_appends_creates_and_deduplicates ... ok
test playlist::tests::malformed_playlist_file_is_ignored ... ok
test playlist::tests::playlist_names_are_validated ... ok
test native_audio::tests::staged_initial_paused_handle_does_not_interrupt_active_warm_source ... ok
test popup::tests::popup_fallback_includes_duration_for_a_single ... ok
test popup::tests::popup_formats_track_with_album_and_sanitizes_controls ... ok
test addon::tests::addon_management_preserves_entries_and_writes_private_file ... ok
test auth::tests::fallback_file_is_private_and_round_trips ... ok
test scrobble::tests::resonance_payloads_and_thresholds_follow_spec ... ok
test scrobble::tests::url_username_and_connect_input_are_validated ... ok
test search::tests::parses_duration ... ok
test search::tests::parses_radio_panel_track_and_strips_noise ... ok
test search::tests::parses_song_metadata_and_thumbnail ... ok
test search::tests::rejects_empty_query_before_network ... ok
test settings::tests::defaults_are_valid_and_flat ... ok
test settings::tests::presets_and_custom_bands_stay_within_safe_range ... ok
test settings::tests::quality_and_theme_cycle_and_reject_unknown_values ... ok
test scrobble::tests::verify_api_key_uses_profile_and_handles_auth_outcomes ... ok
test stream::tests::decipher_fallback_resolves_signature_cipher_when_ready_url_absent ... ok
test stream::tests::fallback_order_tries_ready_then_cipher_then_ytdlp_then_mpv ... ok
test stream::tests::live_search_resolves_audio_url ... ignored, hits live YouTube Music search and player endpoints
test playlist::tests::playlist_round_trip_never_writes_stream_secrets ... ok
test stream::tests::quality_mode_selects_high_or_low_bitrate ... ok
test stream::tests::selects_ranked_direct_audio_url_and_ignores_cipher_without_decoder ... ok
test stream::tests::stream_filenames_do_not_include_paths_or_query_text ... ok
test stream::tests::url_cache_parses_expire_caps_ttl_and_evicts_lru ... ok
test stream_source::tests::live_symphonia_streams_and_seeks_dash_m4a_and_webm ... ignored, hits live YouTube Music player & CDN endpoints
test scrobble::tests::private_config_redacts_secret_and_posts_to_local_mock_resonance ... ok
test stream::tests::unauthenticated_native_resolver_uses_visitor_data_without_cookie ... ok
test settings::tests::settings_persist_in_a_private_file_and_bad_values_are_reset ... ok
test stream_source::tests::streaming_prefetch_stops_at_initial_cap_and_resumes_on_demand ... ok
test stream_source::tests::streaming_source_blocks_until_bytes_arrive_and_handles_200_eof ... ok
test timing::tests::play_timing_records_monotonic_milestones_once_without_urls ... ok
test track::tests::direct_stream_url_is_never_serialized ... ok
test ui::tests::fully_rounded_stroke_draws_a_ring_without_filling_its_center ... ok
test ui::tests::grayscale_art_uses_the_warm_neutral_fallback ... ok
test ui::tests::saturated_art_produces_a_readable_cover_accent ... ok
test updater::tests::extracts_tag_from_redirect_and_sha256_entries ... ok
test stream_source::tests::streaming_source_decodes_local_m4a_and_webm_via_http ... ok
test updater::tests::semver_parsing_and_comparison_ignore_v_prefix_and_bad_tags ... ok
test stream_source::tests::streaming_source_retries_transient_503_chunk ... ok
test updater::tests::local_http_self_update_verifies_sha256_and_replaces_target ... ok
test stream_source::tests::streaming_source_supports_range_read_blocking_free_cached_seek_and_far_range_seek ... ok

test result: ok. 94 passed; 0 failed; 3 ignored; 0 measured; 0 filtered out; finished in 0.39s

     Running tests/cli.rs (target/debug/build/bitbar/16ff5da1bc07a2af/out/cli-16ff5da1bc07a2af)

running 15 tests
ALSA lib confmisc.c:855:(parse_card) [error.core] cannot find card '0'
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_card_inum returned error: No such file or directory
ALSA lib confmisc.c:422:(snd_func_concat) [error.core] error evaluating strings
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_concat returned error: No such file or directory
ALSA lib confmisc.c:1342:(snd_func_refer) [error.core] error evaluating name
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_refer returned error: No such file or directory
ALSA lib conf.c:5734:(snd_config_expand) [error.core] Evaluate error: No such file or directory
ALSA lib pcm.c:2722:(snd_pcm_open_noupdate) [error.pcm] Unknown PCM default
test bar_follow_streams_json_updates_and_does_not_start_daemon ... ok
test bar_is_silent_when_idle_and_does_not_start_a_daemon ... ok
test account_playlists_require_a_signing_cookie_and_leave_local_playlists_available ... ok
ALSA lib confmisc.c:855:(parse_card) [error.core] cannot find card '0'
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_card_inum returned error: No such file or directory
ALSA lib confmisc.c:422:(snd_func_concat) [error.core] error evaluating strings
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_concat returned error: No such file or directory
ALSA lib confmisc.c:1342:(snd_func_refer) [error.core] error evaluating name
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_refer returned error: No such file or directory
ALSA lib conf.c:5734:(snd_config_expand) [error.core] Evaluate error: No such file or directory
ALSA lib pcm.c:2722:(snd_pcm_open_noupdate) [error.pcm] Unknown PCM default
test bar_renders_plain_pango_and_json_for_any_bar ... ok
ALSA lib confmisc.c:855:(parse_card) [error.core] cannot find card '0'
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_card_inum returned error: No such file or directory
ALSA lib confmisc.c:422:(snd_func_concat) [error.core] error evaluating strings
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_concat returned error: No such file or directory
ALSA lib confmisc.c:1342:(snd_func_refer) [error.core] error evaluating name
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_refer returned error: No such file or directory
ALSA lib conf.c:5734:(snd_config_expand) [error.core] Evaluate error: No such file or directory
ALSA lib pcm.c:2722:(snd_pcm_open_noupdate) [error.pcm] Unknown PCM default
test all_settings_and_queue_features_persist_and_round_trip ... ok
ALSA lib confmisc.c:855:(parse_card) [error.core] cannot find card '0'
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_card_inum returned error: No such file or directory
ALSA lib confmisc.c:422:(snd_func_concat) [error.core] error evaluating strings
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_concat returned error: No such file or directory
ALSA lib confmisc.c:1342:(snd_func_refer) [error.core] error evaluating name
ALSA lib conf.c:5211:(_snd_config_evaluate) [error.core] function snd_func_refer returned error: No such file or directory
ALSA lib conf.c:5734:(snd_config_expand) [error.core] Evaluate error: No such file or directory
ALSA lib pcm.c:2722:(snd_pcm_open_noupdate) [error.pcm] Unknown PCM default
test daemon_status_identifies_an_unrelated_old_binary_and_restart_does_not_signal_it ... ok
test doctor_does_not_start_a_daemon_or_require_desktop_features ... ok
test daemon_saves_settings_and_an_idle_queue_without_starting_playback ... ok
test explicit_clipboard_import_rejects_unrelated_text_and_saves_cookie_without_echoing_it ... ok
test login_fallback_is_private_redacted_and_removed_on_logout ... ok
test login_detects_browsers_without_running_them_and_opens_only_when_selected ... ok
test logout_reports_keyring_failure_without_printing_diagnostics ... ok
test logout_finishes_without_waiting_for_the_daemon_reply ... ok
test browser_import_is_explicit_private_and_keeps_prior_login_on_failure ... ok
test daemon_restart_checks_the_build_and_never_discards_a_queue ... ok

test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.62s

```
</details>
