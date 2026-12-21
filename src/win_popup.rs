//! Native Win32 layered surfaces (Search popup, Mini-player, System Tray & Global Hotkey).
//! Shares pixel rendering, input logic, and smooth scrolling via `popup_core::PopupCore`.

use crate::daemon;
use crate::platform;
use crate::popup_core::{
    fetch_status, load_ui_fonts, toggle_existing_mini, KeyMods, MiniControl, MiniLaunchOptions,
    PopupCore, PopupKey, PopupMode, MINI_WIDTH, WIDTH,
};
use crate::ui::scaled_dimension;
use crate::updater;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::mpsc;
use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetMonitorInfoW,
    MonitorFromPoint, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, RegisterHotKey, ReleaseCapture, SetCapture, TrackMouseEvent, UnregisterHotKey,
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_CONTROL, VK_DOWN,
    VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_MENU, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB,
    VK_UP,
};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetWindowLongPtrW,
    KillTimer, LoadCursorW, PostQuitMessage, RegisterClassExW, SetForegroundWindow, SetTimer,
    SetWindowLongPtrW, ShowWindow, TrackPopupMenu, TranslateMessage, UpdateLayeredWindow,
    GWLP_USERDATA, HICON, HTCLIENT, ICONINFO, IDC_ARROW, MF_SEPARATOR, MF_STRING, MSG, SW_SHOW,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, ULW_ALPHA, WA_INACTIVE, WM_ACTIVATE, WM_CHAR, WM_COMMAND,
    WM_DESTROY, WM_DPICHANGED, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCHITTEST, WM_RBUTTONUP, WM_TIMER, WM_USER, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const WM_MOUSELEAVE: u32 = 0x02A3;

const TIMER_TICK_ID: usize = 1;
const WM_TRAY_CALLBACK: u32 = WM_USER + 42;
const HOTKEY_SEARCH_ID: i32 = 1001;

const IDM_SEARCH: usize = 101;
const IDM_MINI: usize = 102;
const IDM_TOGGLE: usize = 103;
const IDM_NEXT: usize = 104;
const IDM_PREV: usize = 105;
const IDM_STOP: usize = 106;
const IDM_QUIT: usize = 109;

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn enable_dpi_awareness() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

fn current_mods() -> KeyMods {
    unsafe {
        KeyMods {
            ctrl: (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0,
            shift: (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0,
            alt: (GetKeyState(VK_MENU as i32) as u16 & 0x8000) != 0,
        }
    }
}

fn active_work_area() -> RECT {
    unsafe {
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(mon, &mut mi) != 0 {
            mi.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            }
        }
    }
}

#[repr(C)]
struct AccentPolicy {
    accent_state: u32,
    accent_flags: u32,
    gradient_color: u32,
    animation_id: u32,
}

#[repr(C)]
struct WindowCompositionAttribData {
    attrib: u32,
    data: *mut c_void,
    size_of_data: usize,
}

fn apply_dwm_glass(hwnd: HWND, enable: bool) {
    unsafe {
        // DWMWA_WINDOW_CORNER_PREFERENCE = 33 -> DWMWCP_ROUND = 2 (Windows 11)
        let corner: u32 = 2;
        let _ = DwmSetWindowAttribute(
            hwnd,
            33,
            (&corner as *const u32).cast(),
            size_of::<u32>() as u32,
        );

        let user32 = GetModuleHandleW(wide_null("user32.dll").as_ptr());
        if user32 == 0 {
            return;
        }
        let Some(proc_ptr) = GetProcAddress(user32, b"SetWindowCompositionAttribute\0".as_ptr())
        else {
            return;
        };
        type SetWcaFn = unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> i32;
        let set_wca: SetWcaFn = std::mem::transmute(proc_ptr);
        // ACCENT_ENABLE_ACRYLICBLURBEHIND (4) when Liquid Glass is active, ACCENT_DISABLED (0) otherwise.
        let mut policy = AccentPolicy {
            accent_state: if enable { 4 } else { 0 },
            accent_flags: 2,
            gradient_color: 0x0112_161E,
            animation_id: 0,
        };
        let mut data = WindowCompositionAttribData {
            attrib: 19, // WCA_ACCENT_POLICY
            data: (&mut policy as *mut AccentPolicy).cast(),
            size_of_data: size_of::<AccentPolicy>(),
        };
        let _ = set_wca(hwnd, &mut data);
    }
}

struct SurfaceState {
    hwnd: HWND,
    mini_control: Option<MiniControl>,
    mini_options: MiniLaunchOptions,
    work_area: RECT,
    scale_120: u32,
    tracking_mouse: bool,
    glass_applied: Option<bool>,
    dib_w: u32,
    dib_h: u32,
    hbm: isize,
    bits: *mut u8,
}

struct WindowHost {
    surface: SurfaceState,
    core: PopupCore,
}

impl SurfaceState {
    fn ensure_dib(&mut self, w: u32, h: u32) -> bool {
        if self.hbm != 0 && self.dib_w == w && self.dib_h == h && !self.bits.is_null() {
            return true;
        }
        unsafe {
            if self.hbm != 0 {
                DeleteObject(self.hbm);
                self.hbm = 0;
                self.bits = null_mut();
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32), // top-down BGRA
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [zeroed()],
            };
            let mut ptr: *mut c_void = null_mut();
            let hdc = CreateCompatibleDC(0);
            let hbm = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut ptr, 0, 0);
            DeleteDC(hdc);
            if hbm == 0 || ptr.is_null() {
                return false;
            }
            self.hbm = hbm;
            self.bits = ptr.cast::<u8>();
            self.dib_w = w;
            self.dib_h = h;
            true
        }
    }

    fn window_position(&self, mode: PopupMode, phys_w: i32, phys_h: i32) -> (i32, i32) {
        let scale = f64::from(self.scale_120.max(120)) / 120.0;
        let wa = self.work_area;
        if mode == PopupMode::Mini {
            if let (Some(ax), Some(ay)) = (self.mini_options.anchor_x, self.mini_options.anchor_y) {
                let x =
                    (ax - phys_w / 2).clamp(wa.left + 8, (wa.right - phys_w - 8).max(wa.left + 8));
                let y = ay.clamp(wa.top + 8, (wa.bottom - phys_h - 8).max(wa.top + 8));
                return (x, y);
            }
            let pad = (14.0 * scale).round() as i32;
            let x = (wa.right - phys_w - pad).max(wa.left + pad);
            let y = (wa.bottom - phys_h - pad).max(wa.top + pad);
            (x, y)
        } else {
            let x = wa.left + ((wa.right - wa.left - phys_w) / 2).max(0);
            let y = wa.top + (96.0 * scale).round() as i32;
            (x, y)
        }
    }

    fn paint_now(&mut self, core: &mut PopupCore) {
        if self.hwnd == 0 {
            return;
        }
        unsafe {
            let dpi = GetDpiForWindow(self.hwnd);
            if dpi >= 96 {
                self.scale_120 = (dpi * 120 + 48) / 96;
            }
        }
        let is_glass = core.settings.theme == "glass";
        if self.glass_applied != Some(is_glass) {
            apply_dwm_glass(self.hwnd, is_glass);
            self.glass_applied = Some(is_glass);
        }
        let (base_w, base_h) = core.desired_base_size();
        let draw_scale = if core.mode == PopupMode::Mini {
            (self.scale_120.max(120) * 5) / 4
        } else {
            self.scale_120.max(120)
        };
        let buf_w = scaled_dimension(base_w, draw_scale);
        let buf_h = scaled_dimension(base_h, draw_scale);
        if !self.ensure_dib(buf_w, buf_h) {
            return;
        }
        let slice =
            unsafe { std::slice::from_raw_parts_mut(self.bits, (buf_w * buf_h * 4) as usize) };
        core.paint(slice, buf_w, buf_h, self.scale_120);

        let (wx, wy) = self.window_position(core.mode, buf_w as i32, buf_h as i32);
        unsafe {
            let hdc_mem = CreateCompatibleDC(0);
            let old = SelectObject(hdc_mem, self.hbm);
            let dst_pt = POINT { x: wx, y: wy };
            let src_pt = POINT { x: 0, y: 0 };
            let sz = SIZE {
                cx: buf_w as i32,
                cy: buf_h as i32,
            };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                self.hwnd, 0, &dst_pt, &sz, hdc_mem, &src_pt, 0, &blend, ULW_ALPHA,
            );
            SelectObject(hdc_mem, old);
            DeleteDC(hdc_mem);
        }
        core.dirty = false;
    }

    fn physical_to_logical(&self, px_x: i32, px_y: i32) -> (f64, f64) {
        let s = f64::from(self.scale_120.max(120)) / 120.0;
        (f64::from(px_x) / s, f64::from(px_y) / s)
    }
}

impl Drop for SurfaceState {
    fn drop(&mut self) {
        unsafe {
            if self.hbm != 0 {
                DeleteObject(self.hbm);
            }
        }
    }
}

fn lparam_coords(lp: LPARAM) -> (i32, i32) {
    let x = (lp as usize & 0xFFFF) as i16 as i32;
    let y = ((lp as usize >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

fn vk_to_popup_key(vk: u32, mods: KeyMods) -> Option<PopupKey> {
    Some(match vk {
        x if x == VK_ESCAPE as u32 => PopupKey::Escape,
        x if x == VK_RETURN as u32 => PopupKey::Enter,
        x if x == VK_BACK as u32 => PopupKey::BackSpace,
        x if x == VK_TAB as u32 => PopupKey::Tab,
        x if x == VK_LEFT as u32 => PopupKey::Left,
        x if x == VK_RIGHT as u32 => PopupKey::Right,
        x if x == VK_UP as u32 => PopupKey::Up,
        x if x == VK_DOWN as u32 => PopupKey::Down,
        x if x == VK_HOME as u32 => PopupKey::Home,
        x if x == VK_END as u32 => PopupKey::End,
        x if x == VK_SPACE as u32 => PopupKey::Space,
        0x41 if mods.ctrl => PopupKey::Char("a".into()),
        0x4B if mods.ctrl => PopupKey::Char("k".into()),
        0x4D if mods.ctrl => PopupKey::Char("m".into()),
        0x56 if mods.ctrl => PopupKey::Char("v".into()),
        _ => return None,
    })
}

unsafe extern "system" fn popup_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowHost;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let host = &mut *ptr;
    match msg {
        WM_ACTIVATE => {
            let state = (wparam & 0xFFFF) as u32;
            if state == WA_INACTIVE && host.core.drag_target.is_none() {
                host.core.exit = true;
                PostQuitMessage(0);
                return 0;
            }
            0
        }
        WM_DPICHANGED => {
            host.surface.paint_now(&mut host.core);
            0
        }
        WM_NCHITTEST => HTCLIENT as LRESULT,
        WM_TIMER if wparam == TIMER_TICK_ID => {
            if let Some(ctrl) = host.surface.mini_control.as_ref() {
                if ctrl.listener.accept().is_ok() {
                    host.core.exit = true;
                    PostQuitMessage(0);
                    return 0;
                }
            }
            if host.core.tick_background() || host.core.dirty {
                host.surface.paint_now(&mut host.core);
            }
            let next_ms = if host.core.has_active_animation() || host.core.dirty {
                16
            } else if host.core.needs_background_tick() {
                50
            } else {
                250
            };
            SetTimer(hwnd, TIMER_TICK_ID, next_ms, None);
            if host.core.exit {
                PostQuitMessage(0);
            }
            0
        }
        WM_KEYDOWN => {
            let mods = current_mods();
            if let Some(key) = vk_to_popup_key(wparam as u32, mods) {
                let surface = &mut host.surface;
                let changed = host
                    .core
                    .handle_key(key, mods, &mut |core| surface.paint_now(core));
                if host.core.exit {
                    PostQuitMessage(0);
                } else if changed {
                    host.surface.paint_now(&mut host.core);
                    if host.core.has_active_scroll() {
                        SetTimer(hwnd, TIMER_TICK_ID, 16, None);
                    }
                }
            }
            0
        }
        WM_CHAR => {
            let mods = current_mods();
            if !mods.ctrl && !mods.alt {
                if let Some(ch) = char::from_u32(wparam as u32) {
                    if !ch.is_control() && ch != ' ' {
                        let key = PopupKey::Char(ch.to_string());
                        let surface = &mut host.surface;
                        let changed = host
                            .core
                            .handle_key(key, mods, &mut |core| surface.paint_now(core));
                        if host.core.exit {
                            PostQuitMessage(0);
                        } else if changed {
                            host.surface.paint_now(&mut host.core);
                        }
                    }
                }
            }
            0
        }
        WM_LBUTTONDOWN => {
            let (px, py) = lparam_coords(lparam);
            let (lx, ly) = host.surface.physical_to_logical(px, py);
            let mods = current_mods();
            let surface = &mut host.surface;
            let changed = host
                .core
                .handle_left_down(lx, ly, mods, &mut |core| surface.paint_now(core));
            if host.core.drag_target.is_some() {
                SetCapture(hwnd);
            }
            if host.core.exit {
                PostQuitMessage(0);
            } else if changed {
                host.surface.paint_now(&mut host.core);
            }
            0
        }
        WM_LBUTTONUP => {
            if host.core.drag_target.is_some() {
                ReleaseCapture();
            }
            let (px, _) = lparam_coords(lparam);
            let (lx, _) = host.surface.physical_to_logical(px, 0);
            if host.core.handle_left_up(lx) {
                host.surface.paint_now(&mut host.core);
            }
            0
        }
        WM_MOUSEMOVE => {
            if !host.surface.tracking_mouse {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut tme);
                host.surface.tracking_mouse = true;
            }
            let (px, py) = lparam_coords(lparam);
            let (lx, ly) = host.surface.physical_to_logical(px, py);
            if host.core.handle_mouse_move(lx, ly) {
                host.surface.paint_now(&mut host.core);
            }
            0
        }
        WM_MOUSELEAVE => {
            host.surface.tracking_mouse = false;
            if host.core.handle_mouse_leave() {
                host.surface.paint_now(&mut host.core);
            }
            0
        }
        WM_MOUSEWHEEL => {
            let raw_delta = ((wparam >> 16) as i16) as f64;
            // Standard Windows wheel notch is 120; precision touchpads send finer steps.
            let discrete = if (raw_delta.abs() - 120.0).abs() < 0.5 {
                if raw_delta > 0.0 {
                    -1
                } else {
                    1
                }
            } else {
                0
            };
            let pixel_delta = if discrete == 0 {
                -(raw_delta / 120.0) * 32.0
            } else {
                0.0
            };
            if host.core.handle_scroll(pixel_delta, discrete) {
                host.surface.paint_now(&mut host.core);
                SetTimer(hwnd, TIMER_TICK_ID, 16, None);
            }
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, TIMER_TICK_ID);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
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
    enable_dpi_awareness();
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
    let (font, mono_font) = load_ui_fonts()?;
    let core = PopupCore::new(
        mode,
        font,
        mono_font,
        initial_status,
        available_update,
        update_check_rx,
    );

    let mut host = Box::new(WindowHost {
        surface: SurfaceState {
            hwnd: 0,
            mini_control,
            mini_options,
            work_area: active_work_area(),
            scale_120: 120,
            tracking_mouse: false,
            glass_applied: None,
            dib_w: 0,
            dib_h: 0,
            hbm: 0,
            bits: null_mut(),
        },
        core,
    });

    unsafe {
        let hinst = GetModuleHandleW(null());
        let class_name = wide_null(if mode == PopupMode::Mini {
            "BitBarMiniWin32"
        } else {
            "BitBarSearchWin32"
        });
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(popup_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: 0,
            hCursor: LoadCursorW(0, IDC_ARROW),
            hbrBackground: 0,
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: 0,
        };
        RegisterClassExW(&wc);

        let (init_w, init_h) = host.core.desired_logical_size();
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class_name.as_ptr(),
            wide_null("BitBar").as_ptr(),
            WS_POPUP,
            0,
            0,
            init_w.max(MINI_WIDTH).max(WIDTH) as i32,
            init_h as i32,
            0,
            0,
            hinst,
            null(),
        );
        if hwnd == 0 {
            return Err("could not create the BitBar Windows popup surface".into());
        }
        host.surface.hwnd = hwnd;
        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            (&mut *host as *mut WindowHost) as isize,
        );
        host.surface.paint_now(&mut host.core);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        SetTimer(hwnd, TIMER_TICK_ID, 16, None);

        let mut msg: MSG = zeroed();
        while !host.core.exit && GetMessageW(&mut msg, 0, 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        DestroyWindow(hwnd);
    }

    let outcome = host.core.outcome.take();
    if let Some(exe_path) = host.core.restart_on_exit.take() {
        let mut cmd = Command::new(&exe_path);
        platform::configure_detached(&mut cmd);
        cmd.arg("popup")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Updated BitBar, but could not restart popup: {e}"))?;
    }
    Ok(outcome)
}

fn spawn_self(arg: &str) {
    if let Ok(exe) = std::env::current_exe() {
        let mut cmd = Command::new(exe);
        platform::configure_detached(&mut cmd);
        let _ = cmd
            .arg(arg)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

fn create_tray_icon() -> HICON {
    // Render crisp 32x32 rounded dark square with BitBar's #8CE519 equalizer mark.
    const SZ: usize = 32;
    let mut color = vec![0u8; SZ * SZ * 4];
    let mut mask = vec![0u8; SZ * SZ / 8];
    for y in 0..SZ {
        for x in 0..SZ {
            let in_box = x >= 2 && x < 30 && y >= 2 && y < 30;
            let bar = (x >= 7 && x < 10 && y >= 13 && y < 22)
                || (x >= 12 && x < 15 && y >= 8 && y < 22)
                || (x >= 17 && x < 20 && y >= 11 && y < 22)
                || (x >= 22 && x < 25 && y >= 15 && y < 22);
            let idx = (y * SZ + x) * 4;
            if in_box {
                if bar {
                    color[idx] = 0x19;
                    color[idx + 1] = 0xE5;
                    color[idx + 2] = 0x8C;
                    color[idx + 3] = 0xFF;
                } else {
                    color[idx] = 0x1E;
                    color[idx + 1] = 0x1A;
                    color[idx + 2] = 0x18;
                    color[idx + 3] = 0xFF;
                }
            } else {
                mask[y * (SZ / 8) + (x / 8)] |= 1 << (7 - (x % 8));
            }
        }
    }
    unsafe {
        let hdc = CreateCompatibleDC(0);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SZ as i32,
                biHeight: -(SZ as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [zeroed()],
        };
        let mut ptr: *mut c_void = null_mut();
        let hbm_color = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut ptr, 0, 0);
        if hbm_color != 0 && !ptr.is_null() {
            std::ptr::copy_nonoverlapping(color.as_ptr(), ptr.cast::<u8>(), color.len());
        }
        DeleteDC(hdc);
        let hbm_mask = windows_sys::Win32::Graphics::Gdi::CreateBitmap(
            SZ as i32,
            SZ as i32,
            1,
            1,
            mask.as_ptr().cast(),
        );
        let info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let icon = CreateIconIndirect(&info);
        if hbm_color != 0 {
            DeleteObject(hbm_color);
        }
        if hbm_mask != 0 {
            DeleteObject(hbm_mask);
        }
        icon
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_HOTKEY if wparam as i32 == HOTKEY_SEARCH_ID => {
            spawn_self("popup");
            0
        }
        WM_TRAY_CALLBACK => {
            let ev = (lparam as u32) & 0xFFFF;
            if ev == WM_LBUTTONUP {
                spawn_self("mini");
            } else if ev == WM_RBUTTONUP {
                let menu = CreatePopupMenu();
                AppendMenuW(
                    menu,
                    MF_STRING,
                    IDM_SEARCH,
                    wide_null("Search  (Alt+M)").as_ptr(),
                );
                AppendMenuW(menu, MF_STRING, IDM_MINI, wide_null("Mini-player").as_ptr());
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
                AppendMenuW(
                    menu,
                    MF_STRING,
                    IDM_TOGGLE,
                    wide_null("Play / Pause").as_ptr(),
                );
                AppendMenuW(menu, MF_STRING, IDM_NEXT, wide_null("Next track").as_ptr());
                AppendMenuW(
                    menu,
                    MF_STRING,
                    IDM_PREV,
                    wide_null("Previous track").as_ptr(),
                );
                AppendMenuW(menu, MF_STRING, IDM_STOP, wide_null("Stop").as_ptr());
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
                AppendMenuW(
                    menu,
                    MF_STRING,
                    IDM_QUIT,
                    wide_null("Quit BitBar Tray").as_ptr(),
                );
                let mut pt = POINT { x: 0, y: 0 };
                GetCursorPos(&mut pt);
                SetForegroundWindow(hwnd);
                TrackPopupMenu(
                    menu,
                    TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                    pt.x,
                    pt.y,
                    0,
                    hwnd,
                    null(),
                );
                DestroyMenu(menu);
            }
            0
        }
        WM_COMMAND => {
            let cmd = (wparam & 0xFFFF) as usize;
            match cmd {
                IDM_SEARCH => spawn_self("popup"),
                IDM_MINI => spawn_self("mini"),
                IDM_TOGGLE | IDM_NEXT | IDM_PREV | IDM_STOP => {
                    let action = match cmd {
                        IDM_TOGGLE => "toggle",
                        IDM_NEXT => "next",
                        IDM_PREV => "prev",
                        _ => "stop",
                    };
                    std::thread::spawn(move || {
                        let _ = daemon::start_if_needed();
                        let _ = daemon::send(&daemon::Request {
                            cmd: action.into(),
                            query: String::new(),
                            value: None,
                            tracks: Vec::new(),
                            index: 0,
                        });
                    });
                }
                IDM_QUIT => PostQuitMessage(0),
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub fn run_tray() -> Result<(), String> {
    enable_dpi_awareness();
    unsafe {
        let mutex = CreateMutexW(null(), 0, wide_null("Local\\BitBarTrayMutex").as_ptr());
        if mutex == 0 {
            return Err("could not initialize BitBar tray mutex".into());
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(());
        }
        let hinst = GetModuleHandleW(null());
        let class_name = wide_null("BitBarTrayHost");
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(tray_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: 0,
            hCursor: 0,
            hbrBackground: 0,
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: 0,
        };
        RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            wide_null("BitBar Tray").as_ptr(),
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            hinst,
            null(),
        );
        if hwnd == 0 {
            return Err("could not create the BitBar tray host window".into());
        }

        let icon = create_tray_icon();
        let mut nid: NOTIFYICONDATAW = zeroed();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY_CALLBACK;
        nid.hIcon = icon;
        let tip = "BitBar — Search (Alt+M) · Left-click Mini";
        for (i, ch) in tip.encode_utf16().take(127).enumerate() {
            nid.szTip[i] = ch;
        }
        Shell_NotifyIconW(NIM_ADD, &nid);

        // Register Alt+M primary hotkey, falling back to Ctrl+Alt+M if Alt+M is claimed.
        let mut bound_hotkey =
            RegisterHotKey(hwnd, HOTKEY_SEARCH_ID, MOD_ALT | MOD_NOREPEAT, b'M' as u32) != 0;
        if !bound_hotkey {
            bound_hotkey = RegisterHotKey(
                hwnd,
                HOTKEY_SEARCH_ID,
                MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                b'M' as u32,
            ) != 0;
        }

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if bound_hotkey {
            UnregisterHotKey(hwnd, HOTKEY_SEARCH_ID);
        }
        Shell_NotifyIconW(NIM_DELETE, &nid);
        if icon != 0 {
            DestroyIcon(icon);
        }
        DestroyWindow(hwnd);
        let _ = mutex;
    }
    Ok(())
}
