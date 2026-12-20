//! Native Wayland layer-shell host for BitBar's search popup and floating mini-player.
//! All rendering, input handling, and scroll physics delegate to `popup_core::PopupCore`.

use crate::popup_core::{
    fetch_status, load_ui_fonts, mini_logical_dim, toggle_existing_mini, KeyMods, MiniControl,
    PopupCore, PopupKey, PopupMode, MAX_HEIGHT, MINI_BAR_GAP, MINI_SCALE_DEN, MINI_SCALE_NUM,
    MINI_WIDTH, WIDTH,
};
use crate::ui::scaled_dimension;
use crate::updater;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_compositor, delegate_keyboard, delegate_layer, delegate_output, delegate_pointer,
    delegate_registry, delegate_seat, delegate_shm,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        keyboard::{KeyEvent, KeyboardHandler, Keysym},
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
        WaylandSurface,
    },
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use std::os::fd::AsFd;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc;
use wayland_client::{
    delegate_noop,
    globals::registry_queue_init,
    protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
    Connection, Dispatch, QueueHandle,
};
use wayland_protocols::wp::{
    fractional_scale::v1::client::{wp_fractional_scale_manager_v1, wp_fractional_scale_v1},
    viewporter::client::{wp_viewport, wp_viewporter},
};

pub use crate::popup_core::MiniLaunchOptions;

#[derive(Clone, Copy, PartialEq, Eq)]
enum BarEdge {
    Top,
    Bottom,
}

fn mini_bar_edge() -> BarEdge {
    let bottom = ["BITBAR_BAR_POSITION", "BITCHORD_BAR_POSITION"]
        .into_iter()
        .any(|name| std::env::var(name).is_ok_and(|value| value.eq_ignore_ascii_case("bottom")));
    if bottom {
        BarEdge::Bottom
    } else {
        BarEdge::Top
    }
}

fn mini_margins(
    edge: BarEdge,
    window_width: i32,
    options: MiniLaunchOptions,
) -> (Anchor, (i32, i32, i32, i32)) {
    if let Some(anchor_x) = options.anchor_x {
        let screen_w = options.screen_width.unwrap_or(1536).max(window_width + 16);
        let left = (anchor_x - window_width / 2).clamp(8, (screen_w - window_width - 8).max(8));
        let gap = options.anchor_y.unwrap_or(MINI_BAR_GAP).max(0);
        match edge {
            BarEdge::Top => (Anchor::TOP | Anchor::LEFT, (gap, 0, 0, left)),
            BarEdge::Bottom => (Anchor::BOTTOM | Anchor::LEFT, (0, 0, gap, left)),
        }
    } else {
        match edge {
            BarEdge::Top => (Anchor::TOP, (MINI_BAR_GAP, 0, 0, 0)),
            BarEdge::Bottom => (Anchor::BOTTOM, (0, 0, MINI_BAR_GAP, 0)),
        }
    }
}

pub fn run() -> Result<Option<String>, String> {
    run_mode(PopupMode::Search, MiniLaunchOptions::default())
}

pub fn run_mini_at(options: MiniLaunchOptions) -> Result<(), String> {
    if toggle_existing_mini()? {
        return Ok(());
    }
    run_mode(PopupMode::Mini, options).map(|_| ())
}

fn run_mode(mode: PopupMode, mini_options: MiniLaunchOptions) -> Result<Option<String>, String> {
    let (outcome, restart_exe) = run_mode_inner(mode, mini_options)?;
    if let Some(exe_path) = restart_exe {
        let error = Command::new(&exe_path).arg("popup").exec();
        return Err(format!(
            "Updated BitBar, but could not restart popup: {error}"
        ));
    }
    Ok(outcome)
}

struct MiniBackdrop {
    layer: LayerSurface,
    viewport: wp_viewport::WpViewport,
    pool: SlotPool,
    configured: bool,
}

struct Spotlight {
    registry_state: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
    shm: Shm,
    layer: LayerSurface,
    backdrop: Option<MiniBackdrop>,
    pool: SlotPool,
    mini_control: Option<MiniControl>,
    _viewporter: wp_viewporter::WpViewporter,
    viewport: wp_viewport::WpViewport,
    _fractional_scale_manager: Option<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1>,
    _fractional_scale: Option<wp_fractional_scale_v1::WpFractionalScaleV1>,
    scale_120: u32,
    configured: bool,
    frame_pending: bool,
    want_exclusive_kb: bool,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    modifiers: KeyMods,
    core: PopupCore,
}

fn run_mode_inner(
    mode: PopupMode,
    mini_options: MiniLaunchOptions,
) -> Result<(Option<String>, Option<PathBuf>), String> {
    let initial_status = fetch_status();
    let available_update = if mode == PopupMode::Search {
        updater::cached_update()
    } else {
        None
    };
    let update_check_rx = if mode == PopupMode::Search {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(updater::check_for_update().ok().flatten());
        });
        Some(rx)
    } else {
        None
    };
    let mini_control = if mode == PopupMode::Mini {
        Some(MiniControl::bind()?)
    } else {
        None
    };
    let connection = Connection::connect_to_env()
        .map_err(|_| "Wayland display connection is unavailable".to_owned())?;
    let (globals, mut event_queue) = registry_queue_init(&connection)
        .map_err(|_| "could not read Wayland globals".to_owned())?;
    let qh = event_queue.handle();
    let compositor = CompositorState::bind(&globals, &qh)
        .map_err(|_| "Wayland compositor is unavailable".to_owned())?;
    let layer_shell = LayerShell::bind(&globals, &qh)
        .map_err(|_| "Wayland layer-shell is unavailable".to_owned())?;
    let viewporter: wp_viewporter::WpViewporter = globals
        .bind(&qh, 1..=1, ())
        .map_err(|_| "Wayland viewporter is unavailable".to_owned())?;
    let fractional_scale_manager: Option<
        wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    > = globals.bind(&qh, 1..=1, ()).ok();
    let shm = Shm::bind(&globals, &qh)
        .map_err(|_| "Wayland shared-memory buffers are unavailable".to_owned())?;
    let (font, mono_font) = load_ui_fonts()?;
    let core = PopupCore::new(
        mode,
        font,
        mono_font,
        initial_status,
        available_update,
        update_check_rx,
    );
    let (width, height) = core.desired_logical_size();

    let backdrop = if mode == PopupMode::Mini {
        // Transparent click-catcher layer below `bitbar-mini` so clicking anywhere outside closes it.
        let b_surface = compositor.create_surface(&qh);
        let b_viewport = viewporter.get_viewport(&b_surface, &qh, ());
        b_surface.set_buffer_scale(1);
        let b_layer = layer_shell.create_layer_surface(
            &qh,
            b_surface,
            Layer::Overlay,
            Some("bitbar-mini-backdrop"),
            None,
        );
        b_layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        b_layer.set_exclusive_zone(-1);
        b_layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        b_layer.set_size(0, 0);
        b_layer.commit();
        let b_pool = SlotPool::new(16, &shm)
            .map_err(|_| "could not allocate mini-player backdrop buffer".to_owned())?;
        Some(MiniBackdrop {
            layer: b_layer,
            viewport: b_viewport,
            pool: b_pool,
            configured: false,
        })
    } else {
        None
    };

    let surface = compositor.create_surface(&qh);
    let viewport = viewporter.get_viewport(&surface, &qh, ());
    let fractional_scale = fractional_scale_manager
        .as_ref()
        .map(|mgr| mgr.get_fractional_scale(&surface, &qh, ()));
    surface.set_buffer_scale(1);
    viewport.set_destination(width as i32, height as i32);
    let namespace = if mode == PopupMode::Mini {
        "bitbar-mini"
    } else {
        "bitbar-popup"
    };
    let bar_edge = if mode == PopupMode::Mini {
        Some(mini_bar_edge())
    } else {
        None
    };
    let layer =
        layer_shell.create_layer_surface(&qh, surface, Layer::Overlay, Some(namespace), None);
    if mini_options.anchor_x.is_some() || mini_options.anchor_y.is_some() {
        layer.set_exclusive_zone(-1);
    }
    let (anchor, margins) = match bar_edge {
        Some(edge) => mini_margins(edge, width as i32, mini_options),
        None => (Anchor::TOP, (96, 0, 0, 0)),
    };
    let want_exclusive_kb = core.wants_exclusive_keyboard();
    layer.set_anchor(anchor);
    layer.set_margin(margins.0, margins.1, margins.2, margins.3);
    layer.set_keyboard_interactivity(if want_exclusive_kb {
        KeyboardInteractivity::Exclusive
    } else {
        KeyboardInteractivity::OnDemand
    });
    layer.set_size(width, height);
    layer.commit();

    let pool_width = if mode == PopupMode::Mini {
        mini_logical_dim(MINI_WIDTH)
    } else {
        WIDTH
    };
    let pool = SlotPool::new((pool_width * MAX_HEIGHT.max(600) * 4 * 2) as usize, &shm)
        .map_err(|_| "could not allocate the popup drawing buffer".to_owned())?;

    let mut app = Spotlight {
        registry_state: RegistryState::new(&globals),
        seat_state: SeatState::new(&globals, &qh),
        output_state: OutputState::new(&globals, &qh),
        shm,
        layer,
        backdrop,
        pool,
        mini_control,
        _viewporter: viewporter,
        viewport,
        _fractional_scale_manager: fractional_scale_manager,
        _fractional_scale: fractional_scale,
        scale_120: 120,
        configured: false,
        frame_pending: false,
        want_exclusive_kb,
        keyboard: None,
        pointer: None,
        modifiers: KeyMods::default(),
        core,
    };

    while !app.core.exit {
        let needs_poll = app.core.needs_background_tick();
        if !needs_poll {
            event_queue
                .blocking_dispatch(&mut app)
                .map_err(|_| "Wayland event loop failed".to_owned())?;
            continue;
        }
        event_queue
            .dispatch_pending(&mut app)
            .map_err(|_| "Wayland event loop failed".to_owned())?;
        if app.core.tick_background() {
            app.request_redraw(&qh);
        }
        if !app.core.needs_background_tick() {
            continue;
        }
        let _ = connection.flush();
        let Some(read_guard) = event_queue.prepare_read() else {
            continue;
        };
        use std::os::fd::AsRawFd;
        let mut poll_fds = [
            libc::pollfd {
                fd: connection.as_fd().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: app
                    .mini_control
                    .as_ref()
                    .map(|c| c.listener.as_raw_fd())
                    .unwrap_or(-1),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        let fd_count = if app.mini_control.is_some() { 2 } else { 1 };
        let is_actively_playing = mode == PopupMode::Mini
            && app
                .core
                .status
                .as_ref()
                .is_some_and(|s| s.playing && !s.paused);
        let timeout_ms = if app.core.has_active_scroll() || app.core.dirty {
            6
        } else if is_actively_playing {
            80
        } else {
            50
        };
        let ready = unsafe { libc::poll(poll_fds.as_mut_ptr(), fd_count, timeout_ms) };
        if ready < 0 {
            let error = std::io::Error::last_os_error();
            drop(read_guard);
            if error.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err("Wayland event polling failed".into());
        }
        if fd_count == 2 && poll_fds[1].revents & libc::POLLIN != 0 {
            if let Some(control) = app.mini_control.as_ref() {
                let _ = control.listener.accept();
            }
            app.core.exit = true;
        }
        if ready > 0 && poll_fds[0].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
            match read_guard.read() {
                Ok(_) => {
                    event_queue
                        .dispatch_pending(&mut app)
                        .map_err(|_| "Wayland event loop failed".to_owned())?;
                }
                Err(wayland_client::backend::WaylandError::Io(error))
                    if error.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(format!("Wayland event read failed: {error}")),
            }
        } else {
            drop(read_guard);
        }
    }
    Ok((app.core.outcome, app.core.restart_on_exit))
}

impl Spotlight {
    fn sync_keyboard_interactivity(&mut self) {
        let want = self.core.wants_exclusive_keyboard();
        if want != self.want_exclusive_kb {
            self.want_exclusive_kb = want;
            self.layer.set_keyboard_interactivity(if want {
                KeyboardInteractivity::Exclusive
            } else {
                KeyboardInteractivity::OnDemand
            });
        }
    }

    fn request_redraw(&mut self, qh: &QueueHandle<Self>) {
        if !self.configured {
            return;
        }
        if !self.frame_pending {
            self.redraw(qh);
        } else {
            self.core.dirty = true;
        }
    }

    fn redraw(&mut self, qh: &QueueHandle<Self>) {
        if !self.configured {
            return;
        }
        self.sync_keyboard_interactivity();
        let mut target = RedrawTarget {
            configured: self.configured,
            layer: &self.layer,
            viewport: &self.viewport,
            pool: &mut self.pool,
            scale_120: self.scale_120,
            frame_pending: &mut self.frame_pending,
        };
        target.draw(qh, &mut self.core);
    }
}

struct RedrawTarget<'a> {
    configured: bool,
    layer: &'a LayerSurface,
    viewport: &'a wp_viewport::WpViewport,
    pool: &'a mut SlotPool,
    scale_120: u32,
    frame_pending: &'a mut bool,
}

impl RedrawTarget<'_> {
    fn draw(&mut self, qh: &QueueHandle<Spotlight>, core: &mut PopupCore) {
        if !self.configured {
            return;
        }
        core.dirty = false;
        let (base_w, base_h) = core.desired_base_size();
        let (logical_w, logical_h) = core.desired_logical_size();
        self.layer.set_size(logical_w, logical_h);
        self.viewport
            .set_destination(logical_w as i32, logical_h as i32);
        let scale = if core.mode == PopupMode::Mini {
            (self.scale_120.max(120) * MINI_SCALE_NUM) / MINI_SCALE_DEN
        } else {
            self.scale_120.max(120)
        };
        let buffer_width = scaled_dimension(base_w, scale);
        let buffer_height = scaled_dimension(base_h, scale);
        let stride = (buffer_width * 4) as i32;
        let Ok((buffer, canvas)) = self.pool.create_buffer(
            buffer_width as i32,
            buffer_height as i32,
            stride,
            wl_shm::Format::Argb8888,
        ) else {
            return;
        };
        core.paint(canvas, buffer_width, buffer_height, self.scale_120);
        let surface = self.layer.wl_surface();
        surface.damage_buffer(0, 0, buffer_width as i32, buffer_height as i32);
        let _ = buffer.attach_to(surface);
        if !*self.frame_pending {
            surface.frame(qh, surface.clone());
            *self.frame_pending = true;
        }
        self.layer.commit();
    }
}

fn keysym_to_popup_key(event: &KeyEvent) -> Option<PopupKey> {
    Some(match event.keysym {
        Keysym::Escape => PopupKey::Escape,
        Keysym::Return | Keysym::KP_Enter => PopupKey::Enter,
        Keysym::BackSpace => PopupKey::BackSpace,
        Keysym::Tab => PopupKey::Tab,
        Keysym::Left => PopupKey::Left,
        Keysym::Right => PopupKey::Right,
        Keysym::Up => PopupKey::Up,
        Keysym::Down => PopupKey::Down,
        Keysym::Home => PopupKey::Home,
        Keysym::End => PopupKey::End,
        Keysym::space => PopupKey::Space,
        Keysym::a => PopupKey::Char("a".into()),
        Keysym::k => PopupKey::Char("k".into()),
        Keysym::m => PopupKey::Char("m".into()),
        Keysym::v => PopupKey::Char("v".into()),
        Keysym::_1 => PopupKey::Char("1".into()),
        Keysym::_2 => PopupKey::Char("2".into()),
        Keysym::_3 => PopupKey::Char("3".into()),
        Keysym::_4 => PopupKey::Char("4".into()),
        Keysym::_5 => PopupKey::Char("5".into()),
        _ => PopupKey::Char(event.utf8.clone()?),
    })
}

impl CompositorHandler for Spotlight {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_factor: i32,
    ) {
    }
    fn transform_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_transform: wl_output::Transform,
    ) {
    }
    fn frame(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
        if surface != self.layer.wl_surface() {
            return;
        }
        self.frame_pending = false;
        let moved = self.core.step_animations();
        if moved || self.core.dirty {
            self.redraw(qh);
        }
    }
    fn surface_enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }
    fn surface_leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for Spotlight {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }
    fn update_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }
    fn output_destroyed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }
}

impl LayerShellHandler for Spotlight {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, layer: &LayerSurface) {
        if layer.wl_surface() == self.layer.wl_surface() {
            self.core.exit = true;
        }
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        if let Some(backdrop) = self.backdrop.as_mut() {
            if backdrop.layer.wl_surface() == layer.wl_surface() {
                let w = configure.new_size.0.max(1);
                let h = configure.new_size.1.max(1);
                if let Ok((buffer, canvas)) =
                    backdrop
                        .pool
                        .create_buffer(1, 1, 4, wl_shm::Format::Argb8888)
                {
                    canvas.fill(0);
                    backdrop.viewport.set_destination(w as i32, h as i32);
                    let b_surface = backdrop.layer.wl_surface();
                    b_surface.damage_buffer(0, 0, 1, 1);
                    let _ = buffer.attach_to(b_surface);
                    backdrop.layer.commit();
                    backdrop.configured = true;
                }
                return;
            }
        }
        self.configured = true;
        self.redraw(qh);
    }
}

impl SeatHandler for Spotlight {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _seat: wl_seat::WlSeat) {}
    fn new_capability(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seat_state.get_keyboard(qh, &seat, None).ok();
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seat_state.get_pointer(qh, &seat).ok();
        }
    }
    fn remove_capability(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard {
            if let Some(keyboard) = self.keyboard.take() {
                keyboard.release();
            }
        }
        if capability == Capability::Pointer {
            if let Some(pointer) = self.pointer.take() {
                pointer.release();
            }
        }
    }
    fn remove_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _seat: wl_seat::WlSeat) {
    }
}

impl KeyboardHandler for Spotlight {
    fn enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _surface: &wl_surface::WlSurface,
        _serial: u32,
        _raw: &[u32],
        _keysyms: &[Keysym],
    ) {
    }
    fn leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _surface: &wl_surface::WlSurface,
        _serial: u32,
    ) {
    }
    fn press_key(
        &mut self,
        conn: &Connection,
        qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        event: KeyEvent,
    ) {
        let Some(key) = keysym_to_popup_key(&event) else {
            return;
        };
        let mut target = RedrawTarget {
            configured: self.configured,
            layer: &self.layer,
            viewport: &self.viewport,
            pool: &mut self.pool,
            scale_120: self.scale_120,
            frame_pending: &mut self.frame_pending,
        };
        let changed = self.core.handle_key(key, self.modifiers, &mut |core| {
            target.draw(qh, core);
            let _ = conn.flush();
        });
        if changed {
            self.redraw(qh);
        }
    }
    fn release_key(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        _event: KeyEvent,
    ) {
    }
    fn update_modifiers(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        modifiers: smithay_client_toolkit::seat::keyboard::Modifiers,
        _layout: u32,
    ) {
        self.modifiers = KeyMods {
            ctrl: modifiers.ctrl,
            shift: modifiers.shift,
            alt: modifiers.alt,
        };
    }
}

impl PointerHandler for Spotlight {
    fn pointer_frame(
        &mut self,
        conn: &Connection,
        qh: &QueueHandle<Self>,
        _pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            let is_backdrop = self
                .backdrop
                .as_ref()
                .is_some_and(|b| &event.surface == b.layer.wl_surface());
            if is_backdrop {
                if matches!(event.kind, PointerEventKind::Press { .. })
                    && self.core.drag_target.is_none()
                {
                    self.core.exit = true;
                    return;
                }
                if self.core.drag_target.is_none() {
                    continue;
                }
            }
            if &event.surface != self.layer.wl_surface() && self.core.drag_target.is_none() {
                continue;
            }
            match event.kind {
                PointerEventKind::Motion { .. } if self.core.drag_target.is_some() => {
                    if self
                        .core
                        .handle_mouse_move(event.position.0, event.position.1)
                    {
                        self.request_redraw(qh);
                    }
                }
                PointerEventKind::Release { button, .. }
                    if button == 0x110 && self.core.drag_target.is_some() =>
                {
                    if self.core.handle_left_up(event.position.0) {
                        self.redraw(qh);
                    }
                }
                PointerEventKind::Press { button: 0x110, .. } => {
                    let mut target = RedrawTarget {
                        configured: self.configured,
                        layer: &self.layer,
                        viewport: &self.viewport,
                        pool: &mut self.pool,
                        scale_120: self.scale_120,
                        frame_pending: &mut self.frame_pending,
                    };
                    let changed = self.core.handle_left_down(
                        event.position.0,
                        event.position.1,
                        self.modifiers,
                        &mut |core| {
                            target.draw(qh, core);
                            let _ = conn.flush();
                        },
                    );
                    if changed {
                        self.redraw(qh);
                    }
                }
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    if self
                        .core
                        .handle_mouse_move(event.position.0, event.position.1)
                    {
                        self.request_redraw(qh);
                    }
                }
                PointerEventKind::Leave { .. } => {
                    if self.core.handle_mouse_leave() {
                        self.request_redraw(qh);
                    }
                }
                PointerEventKind::Axis { vertical, .. }
                    if self
                        .core
                        .handle_scroll(vertical.absolute, vertical.discrete) =>
                {
                    self.request_redraw(qh);
                }
                _ => {}
            }
        }
    }
}

impl ShmHandler for Spotlight {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

delegate_compositor!(Spotlight);
delegate_output!(Spotlight);
delegate_shm!(Spotlight);
delegate_seat!(Spotlight);
delegate_keyboard!(Spotlight);
delegate_pointer!(Spotlight);
delegate_layer!(Spotlight);
delegate_registry!(Spotlight);
delegate_noop!(Spotlight: wp_viewporter::WpViewporter);
delegate_noop!(Spotlight: wp_viewport::WpViewport);
delegate_noop!(Spotlight: wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1);

impl Dispatch<wp_fractional_scale_v1::WpFractionalScaleV1, ()> for Spotlight {
    fn event(
        state: &mut Self,
        _proxy: &wp_fractional_scale_v1::WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _data: &(),
        _conn: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            if scale > 0 && state.scale_120 != scale {
                state.scale_120 = scale;
                state.redraw(qh);
            }
        }
    }
}

impl ProvidesRegistryState for Spotlight {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_anchored_mini_margins_clamp_within_screen() {
        let (anchor, (top, _, _, left)) = mini_margins(
            BarEdge::Top,
            450,
            MiniLaunchOptions {
                anchor_x: Some(768),
                anchor_y: Some(46),
                screen_width: Some(1536),
            },
        );
        assert_eq!((top, left), (46, 543));
        assert!(anchor.contains(Anchor::LEFT));
    }
}
