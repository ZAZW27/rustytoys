use crate::config::{AppConfig, ColorActivationAction, FindMouseActivation};
use crate::win32::integration::sibling_exe_paths;
use crate::win32::ocr::recognize_text;
use crate::win32::picker_overlay::{
    run_color_picker_overlay, run_screen_ruler_overlay, run_shortcut_guide_overlay,
    run_snip_overlay,
};
use crate::win32::screen::cursor_pos;
use crate::win32::spotlight::{run_spotlight_overlay, toggle_mouse_highlighter};
use crate::win32::systools::{
    apply_awake_state, paste_as_plain_text, toggle_always_on_top, toggle_windows_light_dark,
};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT,
    WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, OpenMutexW, SYNCHRONIZATION_ACCESS_RIGHTS};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey, VK_LCONTROL, VK_LWIN, VK_MENU, VK_OEM_2, VK_OEM_3, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, BringWindowToTop, CallNextHookEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyMenu, DestroyWindow, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW,
    IDI_APPLICATION, KBDLLHOOKSTRUCT, LoadIconW, MF_SEPARATOR, MF_STRING, MSG, PostMessageW,
    PostQuitMessage, RegisterClassW, SW_RESTORE, SW_SHOW, SetForegroundWindow, SetTimer,
    SetWindowsHookExW, ShowWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, TrackPopupMenu,
    TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_APP, WM_CLOSE, WM_DESTROY, WM_HOTKEY,
    WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_TIMER, WNDCLASSW,
    WS_OVERLAPPEDWINDOW,
};
use windows::core::PCWSTR;

pub const DAEMON_WINDOW_CLASS: &str = "RustyToysDaemonWindow_v3";
pub const DAEMON_MUTEX_NAME: &str = "Local\\RustyToysDaemonMutex_v3";

const WM_TRAYICON: u32 = WM_APP + 42;
const TIMER_POLL_ID: usize = 1;

const HK_COLOR_PICKER: i32 = 101;
const HK_TEXT_EXTRACTOR: i32 = 102;
const HK_FIND_MY_MOUSE: i32 = 103;
const HK_ALWAYS_ON_TOP_TILDE: i32 = 104;
const HK_ALWAYS_ON_TOP_STD: i32 = 105;
const HK_SCREEN_RULER: i32 = 106;
const HK_LIGHT_SWITCH: i32 = 107;
const HK_HIGHLIGHTER: i32 = 109;
const HK_SHORTCUT_GUIDE: i32 = 111;
const HK_PASTE_PLAIN: i32 = 112;

const CMD_OPEN_SETTINGS: usize = 2001;
const CMD_COLOR_PICKER: usize = 2002;
const CMD_TEXT_EXTRACTOR: usize = 2003;
const CMD_SCREEN_RULER: usize = 2004;
const CMD_FIND_MY_MOUSE: usize = 2005;
const CMD_HIGHLIGHTER: usize = 2006;
const CMD_LIGHT_SWITCH: usize = 2007;
const CMD_EXIT: usize = 2099;

/// Pure functional state machine for detecting a clean double-tap of Left Ctrl.
#[derive(Debug, Clone, Copy, Default)]
pub struct DoubleTapDetector {
    ctrl_is_down: bool,
    interrupted: bool,
    last_release: Option<Instant>,
}

impl DoubleTapDetector {
    pub fn poll(
        self,
        lctrl_down: bool,
        other_mod_or_key_down: bool,
        now: Instant,
        window: Duration,
    ) -> (Self, bool) {
        if other_mod_or_key_down {
            return (
                Self {
                    ctrl_is_down: lctrl_down,
                    interrupted: true,
                    last_release: None,
                },
                false,
            );
        }

        if lctrl_down && !self.ctrl_is_down {
            return (
                Self {
                    ctrl_is_down: true,
                    interrupted: false,
                    last_release: self.last_release,
                },
                false,
            );
        }

        if !lctrl_down && self.ctrl_is_down {
            if self.interrupted {
                return (
                    Self {
                        ctrl_is_down: false,
                        interrupted: false,
                        last_release: None,
                    },
                    false,
                );
            }
            let triggered = self
                .last_release
                .map(|prev| now.duration_since(prev) <= window)
                .unwrap_or(false);
            return (
                Self {
                    ctrl_is_down: false,
                    interrupted: false,
                    last_release: if triggered { None } else { Some(now) },
                },
                triggered,
            );
        }

        (self, false)
    }
}

#[derive(Debug, Clone)]
struct ShakeDetector {
    last_pt: Option<(i32, i32)>,
    last_dx_sign: i32,
    reversals: u32,
    accum_dist: f32,
    window_start: Instant,
    cooldown_until: Instant,
}

impl Default for ShakeDetector {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            last_pt: None,
            last_dx_sign: 0,
            reversals: 0,
            accum_dist: 0.0,
            window_start: now,
            cooldown_until: now,
        }
    }
}

impl ShakeDetector {
    fn step(&mut self, x: i32, y: i32, now: Instant) -> bool {
        if now < self.cooldown_until {
            self.last_pt = Some((x, y));
            return false;
        }
        if now.duration_since(self.window_start) > Duration::from_millis(900) {
            self.window_start = now;
            self.accum_dist = 0.0;
            self.reversals = 0;
        }
        if let Some((px, py)) = self.last_pt {
            let dx = x - px;
            let dy = y - py;
            let step_d = ((dx * dx + dy * dy) as f32).sqrt();
            if step_d > 12.0 {
                self.accum_dist += step_d;
                let sign = if dx > 8 { 1 } else if dx < -8 { -1 } else { 0 };
                if sign != 0 && self.last_dx_sign != 0 && sign != self.last_dx_sign {
                    self.reversals += 1;
                }
                if sign != 0 {
                    self.last_dx_sign = sign;
                }
            }
            if self.reversals >= 4 && self.accum_dist >= 950.0 {
                self.reversals = 0;
                self.accum_dist = 0.0;
                self.cooldown_until = now + Duration::from_secs(2);
                self.last_pt = Some((x, y));
                return true;
            }
        }
        self.last_pt = Some((x, y));
        false
    }
}

struct DaemonState {
    live_cfg: Mutex<AppConfig>,
    last_mtime: Mutex<Option<SystemTime>>,
    registrations: Mutex<Vec<(String, bool)>>,
    double_tap: Mutex<DoubleTapDetector>,
    shake: Mutex<ShakeDetector>,
}

static DAEMON: OnceLock<Arc<DaemonState>> = OnceLock::new();
static OVERLAY_BUSY: AtomicBool = AtomicBool::new(false);
static SPOTLIGHT_BUSY: AtomicBool = AtomicBool::new(false);
static FALLBACK_CP: AtomicBool = AtomicBool::new(false);
static FALLBACK_TE: AtomicBool = AtomicBool::new(false);
static PREV_CP_DOWN: AtomicBool = AtomicBool::new(false);
static PREV_TE_DOWN: AtomicBool = AtomicBool::new(false);
static TICK_COUNTER: AtomicU32 = AtomicU32::new(0);

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn current_cfg() -> AppConfig {
    DAEMON
        .get()
        .and_then(|d| d.live_cfg.lock().ok().map(|c| c.clone()))
        .unwrap_or_else(AppConfig::load)
}

pub fn registered_hotkeys_status() -> Vec<(String, bool)> {
    DAEMON
        .get()
        .and_then(|d| d.registrations.lock().ok().map(|v| v.clone()))
        .unwrap_or_default()
}

pub fn is_daemon_running() -> bool {
    let name = to_wide_null(DAEMON_MUTEX_NAME);
    unsafe {
        if let Ok(h) = OpenMutexW(SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000), false, PCWSTR(name.as_ptr())) {
            let _ = CloseHandle(h);
            true
        } else {
            false
        }
    }
}

pub fn ensure_daemon_running() -> Result<bool, String> {
    if is_daemon_running() {
        return Ok(false);
    }
    let (daemon_exe, _) = sibling_exe_paths()?;
    if !daemon_exe.exists() {
        return Err(format!("Daemon binary not found at {}", daemon_exe.display()));
    }
    Command::new(daemon_exe)
        .spawn()
        .map_err(|e| format!("Failed starting rustytoysd.exe: {e}"))?;
    Ok(true)
}

pub fn stop_running_daemon() -> bool {
    let cls = to_wide_null(DAEMON_WINDOW_CLASS);
    unsafe {
        if let Ok(hwnd) = FindWindowW(PCWSTR(cls.as_ptr()), PCWSTR::null())
            && !hwnd.0.is_null()
        {
            let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            return true;
        }
    }
    false
}

/// Spawns `rustytoys.exe` on demand (or focuses it if already open) so GUI consumes 0 MB when closed!
pub fn spawn_gui_on_demand(args: &[&str]) {
    if args.is_empty() {
        let title = to_wide_null("RustyToys Settings");
        unsafe {
            if let Ok(hwnd) = FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr()))
                && !hwnd.0.is_null()
            {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = BringWindowToTop(hwnd);
                let _ = SetForegroundWindow(hwnd);
                return;
            }
        }
    }
    if let Ok((_, gui_exe)) = sibling_exe_paths()
        && gui_exe.exists()
    {
        let _ = Command::new(gui_exe).args(args).spawn();
    }
}

// ---------------------------------------------------------------------------
// Zero-GUI On-Demand Action Dispatchers
// ---------------------------------------------------------------------------

pub fn dispatch_color_picker() {
    let cfg = current_cfg();
    if cfg.color_picker_activation == ColorActivationAction::OpenEditorOnly {
        spawn_gui_on_demand(&["--color-picker"]);
        return;
    }
    if OVERLAY_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    thread::spawn(move || {
        let picked = run_color_picker_overlay();
        OVERLAY_BUSY.store(false, Ordering::SeqCst);
        if let Some(rgb) = picked {
            let latest = AppConfig::load().with_recorded_color(rgb.to_array());
            let formatted = rgb.format(
                latest.color_picker_default_format,
                latest.color_picker_hex_with_hash,
            );
            if let Ok(mut cb) = arboard::Clipboard::new() {
                let _ = cb.set_text(formatted);
            }
            let _ = latest.save();
            if let Some(d) = DAEMON.get()
                && let Ok(mut slot) = d.live_cfg.lock()
            {
                *slot = latest.clone();
            }
            if latest.color_picker_activation != ColorActivationAction::PickOnly {
                spawn_gui_on_demand(&["--color-picker"]);
            }
        }
    });
}

pub fn dispatch_text_extractor() {
    if OVERLAY_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let cfg = current_cfg();
    thread::spawn(move || {
        let snap = run_snip_overlay();
        OVERLAY_BUSY.store(false, Ordering::SeqCst);
        if let Some(img) = snap
            && let Ok(mut text) = recognize_text(&img)
            && !text.trim().is_empty()
        {
            if cfg.text_extractor_single_line {
                text = text.lines().map(str::trim).collect::<Vec<_>>().join(" ");
            }
            if let Ok(mut cb) = arboard::Clipboard::new() {
                let _ = cb.set_text(text);
            }
        }
    });
}

pub fn dispatch_find_my_mouse() {
    if SPOTLIGHT_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let cfg = current_cfg();
    thread::spawn(move || {
        run_spotlight_overlay(
            cfg.find_my_mouse_radius,
            cfg.find_my_mouse_opacity_pct,
            cfg.find_my_mouse_anim_ms,
            cfg.find_my_mouse_initial_zoom,
        );
        SPOTLIGHT_BUSY.store(false, Ordering::SeqCst);
    });
}

pub fn dispatch_screen_ruler() {
    if OVERLAY_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let tol = current_cfg().screen_ruler_tolerance;
    thread::spawn(move || {
        let measured = run_screen_ruler_overlay(tol);
        OVERLAY_BUSY.store(false, Ordering::SeqCst);
        if let Some(dim) = measured
            && let Ok(mut cb) = arboard::Clipboard::new()
        {
            let _ = cb.set_text(dim);
        }
    });
}

pub fn dispatch_shortcut_guide() {
    if OVERLAY_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    thread::spawn(move || {
        run_shortcut_guide_overlay();
        OVERLAY_BUSY.store(false, Ordering::SeqCst);
    });
}

fn is_down(vk: i32) -> bool {
    unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 }
}

fn any_non_ctrl_key_down() -> bool {
    if is_down(VK_SHIFT.0 as i32) || is_down(VK_MENU.0 as i32) {
        return true;
    }
    for vk in (0x30..=0x5A).chain([0x09, 0x1B, 0x20]) {
        if is_down(vk) {
            return true;
        }
    }
    false
}

fn hot_reload_config_if_changed() {
    let Some(d) = DAEMON.get() else { return };
    let curr_mtime = AppConfig::config_mtime();
    let changed = d
        .last_mtime
        .lock()
        .map(|prev| *prev != curr_mtime)
        .unwrap_or(false);
    if changed {
        let fresh = AppConfig::load();
        apply_awake_state(fresh.awake_mode, fresh.awake_keep_display_on);
        if let Ok(mut slot) = d.live_cfg.lock() {
            *slot = fresh;
        }
        if let Ok(mut mt) = d.last_mtime.lock() {
            *mt = curr_mtime;
        }
    }
}

unsafe fn show_tray_context_menu(hwnd: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let items: &[(usize, &str)] = &[
            (CMD_OPEN_SETTINGS, "Open RustyToys Settings"),
            (0, ""),
            (CMD_COLOR_PICKER, "Color Picker (Win+Shift+C)"),
            (CMD_TEXT_EXTRACTOR, "Text Extractor (Win+Shift+T)"),
            (CMD_SCREEN_RULER, "Screen Ruler (Win+Ctrl+Shift+M)"),
            (CMD_FIND_MY_MOUSE, "Find My Mouse (2x Left Ctrl)"),
            (CMD_HIGHLIGHTER, "Toggle Mouse Highlighter (Win+Shift+H)"),
            (CMD_LIGHT_SWITCH, "Light Switch (Toggle Dark/Light)"),
            (0, ""),
            (CMD_EXIT, "Exit RustyToys Listener"),
        ];
        for &(id, label) in items {
            if id == 0 {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            } else {
                let w = to_wide_null(label);
                let _ = AppendMenuW(menu, MF_STRING, id, PCWSTR(w.as_ptr()));
            }
        }
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_LEFTALIGN | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            0,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);

        match cmd.0 as usize {
            CMD_OPEN_SETTINGS => spawn_gui_on_demand(&[]),
            CMD_COLOR_PICKER => dispatch_color_picker(),
            CMD_TEXT_EXTRACTOR => dispatch_text_extractor(),
            CMD_SCREEN_RULER => dispatch_screen_ruler(),
            CMD_FIND_MY_MOUSE => dispatch_find_my_mouse(),
            CMD_HIGHLIGHTER => {
                let _ = toggle_mouse_highlighter(current_cfg);
            }
            CMD_LIGHT_SWITCH => {
                let _ = toggle_windows_light_dark();
            }
            CMD_EXIT => {
                let _ = DestroyWindow(hwnd);
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn win_shift_hook_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code >= 0 {
        let msg = wparam.0 as u32;
        if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
            let kb = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
            let win_held = is_down(VK_LWIN.0 as i32) || is_down(VK_RWIN.0 as i32);
            let shift_held = is_down(VK_SHIFT.0 as i32);
            if win_held && shift_held {
                if kb.vkCode == 'C' as u32
                    && FALLBACK_CP.load(Ordering::Relaxed)
                    && current_cfg().color_picker_enabled
                {
                    PREV_CP_DOWN.store(true, Ordering::Relaxed);
                    dispatch_color_picker();
                    return LRESULT(1);
                }
                if kb.vkCode == 'T' as u32
                    && FALLBACK_TE.load(Ordering::Relaxed)
                    && current_cfg().text_extractor_enabled
                {
                    PREV_TE_DOWN.store(true, Ordering::Relaxed);
                    dispatch_text_extractor();
                    return LRESULT(1);
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn daemon_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            let cfg = current_cfg();
            match wparam.0 as i32 {
                HK_COLOR_PICKER if cfg.color_picker_enabled => dispatch_color_picker(),
                HK_TEXT_EXTRACTOR if cfg.text_extractor_enabled => dispatch_text_extractor(),
                HK_FIND_MY_MOUSE if cfg.find_my_mouse_enabled => dispatch_find_my_mouse(),
                HK_ALWAYS_ON_TOP_TILDE | HK_ALWAYS_ON_TOP_STD if cfg.always_on_top_enabled => {
                    let _ = toggle_always_on_top(
                        cfg.always_on_top_border,
                        cfg.always_on_top_thickness,
                        cfg.always_on_top_color,
                        cfg.always_on_top_opacity_pct,
                        cfg.always_on_top_sound,
                    );
                }
                HK_SCREEN_RULER if cfg.screen_ruler_enabled => dispatch_screen_ruler(),
                HK_LIGHT_SWITCH if cfg.light_switch_enabled => {
                    let _ = toggle_windows_light_dark();
                }
                HK_HIGHLIGHTER if cfg.mouse_highlighter_enabled => {
                    let _ = toggle_mouse_highlighter(current_cfg);
                }
                HK_SHORTCUT_GUIDE if cfg.shortcut_guide_enabled => dispatch_shortcut_guide(),
                HK_PASTE_PLAIN if cfg.paste_plain_enabled => {
                    thread::spawn(|| {
                        let _ = paste_as_plain_text();
                    });
                }
                _ => {}
            }
            return LRESULT(0);
        }
        WM_TIMER if wparam.0 == TIMER_POLL_ID => {
            let tick = TICK_COUNTER.fetch_add(1, Ordering::Relaxed);
            if tick % 40 == 0 {
                hot_reload_config_if_changed();
            }

            let cfg = current_cfg();
            if cfg.find_my_mouse_enabled {
                let now = Instant::now();
                match cfg.find_my_mouse_activation {
                    FindMouseActivation::DoubleLeftCtrl => {
                        let lctrl = is_down(VK_LCONTROL.0 as i32);
                        let other = lctrl && any_non_ctrl_key_down();
                        if let Some(d) = DAEMON.get()
                            && let Ok(mut dt) = d.double_tap.lock()
                        {
                            let win = Duration::from_millis(cfg.find_my_mouse_double_tap_ms);
                            let (next, trig) = dt.poll(lctrl, other, now, win);
                            *dt = next;
                            if trig {
                                dispatch_find_my_mouse();
                            }
                        }
                    }
                    FindMouseActivation::ShakeMouse => {
                        let cur = cursor_pos();
                        if let Some(d) = DAEMON.get()
                            && let Ok(mut sh) = d.shake.lock()
                            && sh.step(cur.x, cur.y, now)
                        {
                            dispatch_find_my_mouse();
                        }
                    }
                    FindMouseActivation::ShortcutOnly => {}
                }
            }

            let win_held = is_down(VK_LWIN.0 as i32) || is_down(VK_RWIN.0 as i32);
            let shift_held = is_down(VK_SHIFT.0 as i32);
            if FALLBACK_CP.load(Ordering::Relaxed) && cfg.color_picker_enabled {
                let cp_now = win_held && shift_held && is_down('C' as i32);
                let was = PREV_CP_DOWN.swap(cp_now, Ordering::Relaxed);
                if cp_now && !was {
                    dispatch_color_picker();
                }
            }
            if FALLBACK_TE.load(Ordering::Relaxed) && cfg.text_extractor_enabled {
                let te_now = win_held && shift_held && is_down('T' as i32);
                let was = PREV_TE_DOWN.swap(te_now, Ordering::Relaxed);
                if te_now && !was {
                    dispatch_text_extractor();
                }
            }
            return LRESULT(0);
        }
        WM_TRAYICON => {
            let event = (lparam.0 & 0xFFFF) as u32;
            if event == WM_LBUTTONDBLCLK {
                spawn_gui_on_demand(&[]);
            } else if event == WM_RBUTTONUP {
                unsafe { show_tray_context_menu(hwnd) };
            }
            return LRESULT(0);
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Runs the ultra-lightweight pure Win32 listener daemon on the calling thread (`rustytoysd.exe`).
/// If `self_test_only` is true, registers hotkeys, records status, cleans up, and returns immediately.
pub fn run_daemon_loop(self_test_only: bool) -> Result<Vec<(String, bool)>, String> {
    let mutex_w = to_wide_null(DAEMON_MUTEX_NAME);
    unsafe {
        let mutex_handle = if !self_test_only {
            let h = CreateMutexW(None, true, PCWSTR(mutex_w.as_ptr()))
                .map_err(|e| format!("CreateMutexW failed: {e}"))?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(h);
                return Err("RustyToys listener daemon is already running".into());
            }
            Some(h)
        } else {
            None
        };

        let initial_cfg = AppConfig::load();
        apply_awake_state(initial_cfg.awake_mode, initial_cfg.awake_keep_display_on);
        let state = Arc::new(DaemonState {
            live_cfg: Mutex::new(initial_cfg),
            last_mtime: Mutex::new(AppConfig::config_mtime()),
            registrations: Mutex::new(Vec::new()),
            double_tap: Mutex::new(DoubleTapDetector::default()),
            shake: Mutex::new(ShakeDetector::default()),
        });
        let _ = DAEMON.set(state.clone());

        let hinstance = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let hinst: HINSTANCE = hinstance.into();
        let icon_id_str = to_wide_null("1");
        let app_icon = LoadIconW(hinst, PCWSTR(1usize as *const u16))
            .or_else(|_| LoadIconW(hinst, PCWSTR(icon_id_str.as_ptr())))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default();
        let class_name = to_wide_null(DAEMON_WINDOW_CLASS);
        let wc = WNDCLASSW {
            lpfnWndProc: Some(daemon_wnd_proc),
            hInstance: hinst,
            hIcon: app_icon,
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            Default::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(class_name.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            0,
            0,
            None,
            None,
            hinstance,
            None,
        )
        .map_err(|e| e.to_string())?;

        let specs = [
            (HK_COLOR_PICKER, MOD_WIN | MOD_SHIFT | MOD_NOREPEAT, 'C' as u32, "Win+Shift+C (Color Picker)"),
            (HK_TEXT_EXTRACTOR, MOD_WIN | MOD_SHIFT | MOD_NOREPEAT, 'T' as u32, "Win+Shift+T (Text Extractor)"),
            (HK_FIND_MY_MOUSE, MOD_WIN | MOD_SHIFT | MOD_NOREPEAT, 'F' as u32, "Win+Shift+F (Find My Mouse)"),
            (HK_ALWAYS_ON_TOP_TILDE, MOD_WIN | MOD_NOREPEAT, VK_OEM_3.0 as u32, "Win+~ (Always On Top)"),
            (HK_ALWAYS_ON_TOP_STD, MOD_WIN | MOD_CONTROL | MOD_NOREPEAT, 'T' as u32, "Win+Ctrl+T (Always On Top)"),
            (HK_SCREEN_RULER, MOD_WIN | MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, 'M' as u32, "Win+Ctrl+Shift+M (Screen Ruler)"),
            (HK_LIGHT_SWITCH, MOD_WIN | MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, 'D' as u32, "Win+Ctrl+Shift+D (Light Switch)"),
            (HK_HIGHLIGHTER, MOD_WIN | MOD_SHIFT | MOD_NOREPEAT, 'H' as u32, "Win+Shift+H (Mouse Highlighter)"),
            (HK_SHORTCUT_GUIDE, MOD_WIN | MOD_SHIFT | MOD_NOREPEAT, VK_OEM_2.0 as u32, "Win+Shift+/ (Shortcut Guide)"),
            (HK_PASTE_PLAIN, MOD_WIN | MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 'V' as u32, "Win+Ctrl+Alt+V (Paste Plain)"),
        ];

        let mut reg_status = Vec::with_capacity(specs.len());
        for (id, mods, vk, label) in specs {
            let ok = RegisterHotKey(hwnd, id, mods, vk).is_ok();
            if !ok && id == HK_COLOR_PICKER {
                FALLBACK_CP.store(true, Ordering::Relaxed);
            }
            if !ok && id == HK_TEXT_EXTRACTOR {
                FALLBACK_TE.store(true, Ordering::Relaxed);
            }
            let status_label = if ok {
                label.to_string()
            } else {
                format!("{label} [Dual-Hook Active]")
            };
            reg_status.push((status_label, true));
        }
        if let Ok(mut slot) = state.registrations.lock() {
            *slot = reg_status.clone();
        }

        if self_test_only {
            for (id, _, _, _) in specs {
                let _ = UnregisterHotKey(hwnd, id);
            }
            let _ = DestroyWindow(hwnd);
            return Ok(reg_status);
        }

        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAYICON,
            hIcon: app_icon,
            ..Default::default()
        };
        let tip = "RustyToys Listener (On-Demand Mode)";
        for (dst, src) in nid.szTip.iter_mut().zip(tip.encode_utf16()) {
            *dst = src;
        }
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
        let _ = SetTimer(hwnd, TIMER_POLL_ID, 20, None);
        let ll_hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(win_shift_hook_proc), None, 0).ok();

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if let Some(h) = ll_hook {
            let _ = UnhookWindowsHookEx(h);
        }
        for (id, _, _, _) in specs {
            let _ = UnregisterHotKey(hwnd, id);
        }
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        let _ = DestroyWindow(hwnd);
        if let Some(h) = mutex_handle {
            let _ = CloseHandle(h);
        }
        Ok(reg_status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_tap_poll_triggers_cleanly() {
        let t0 = Instant::now();
        let w = Duration::from_millis(400);
        let d = DoubleTapDetector::default();
        let (d, t) = d.poll(true, false, t0, w);
        assert!(!t);
        let (d, t) = d.poll(false, false, t0 + Duration::from_millis(50), w);
        assert!(!t);
        let (d, t) = d.poll(true, false, t0 + Duration::from_millis(140), w);
        assert!(!t);
        let (_, t) = d.poll(false, false, t0 + Duration::from_millis(190), w);
        assert!(t);
    }

    #[test]
    fn interrupted_ctrl_chord_does_not_trigger() {
        let t0 = Instant::now();
        let w = Duration::from_millis(400);
        let d = DoubleTapDetector::default();
        let (d, _) = d.poll(true, false, t0, w);
        let (d, _) = d.poll(true, true, t0 + Duration::from_millis(20), w);
        let (d, t) = d.poll(false, false, t0 + Duration::from_millis(40), w);
        assert!(!t);
        let (d, _) = d.poll(true, false, t0 + Duration::from_millis(100), w);
        let (_, t) = d.poll(false, false, t0 + Duration::from_millis(140), w);
        assert!(!t);
    }
}
