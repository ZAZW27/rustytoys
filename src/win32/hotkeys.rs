use crate::color::Rgb;
use crate::config::{AppConfig, ColorActivationAction, FindMouseActivation};
use crate::win32::ocr::recognize_text;
use crate::win32::picker_overlay::{
    run_color_picker_overlay, run_screen_ruler_overlay, run_shortcut_guide_overlay,
    run_snip_overlay,
};
use crate::win32::screen::{cursor_pos, virtual_screen_rect};
use crate::win32::spotlight::{
    run_spotlight_overlay, toggle_mouse_crosshairs, toggle_mouse_highlighter,
};
use crate::win32::systools::{
    paste_as_plain_text, toggle_always_on_top, toggle_windows_light_dark,
};
use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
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
    IDI_APPLICATION, KBDLLHOOKSTRUCT, LoadIconW, MF_SEPARATOR, MF_STRING, MSG, PostQuitMessage,
    RegisterClassW, SW_RESTORE, SW_SHOW, SetForegroundWindow, SetTimer, SetWindowsHookExW,
    ShowWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, TrackPopupMenu, TranslateMessage,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_APP, WM_DESTROY, WM_HOTKEY, WM_KEYDOWN,
    WM_LBUTTONDBLCLK, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_TIMER, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};
use windows::core::PCWSTR;

const WM_TRAYICON: u32 = WM_APP + 42;
const TIMER_POLL_ID: usize = 1;

const HK_COLOR_PICKER: i32 = 101;
const HK_TEXT_EXTRACTOR: i32 = 102;
const HK_FIND_MY_MOUSE: i32 = 103;
const HK_ALWAYS_ON_TOP_TILDE: i32 = 104;
const HK_ALWAYS_ON_TOP_STD: i32 = 105;
const HK_SCREEN_RULER: i32 = 106;
const HK_LIGHT_SWITCH: i32 = 107;
const HK_CROSSHAIRS: i32 = 108;
const HK_HIGHLIGHTER: i32 = 109;
const HK_CURSOR_WRAP: i32 = 110;
const HK_SHORTCUT_GUIDE: i32 = 111;
const HK_PASTE_PLAIN: i32 = 112;

const CMD_OPEN_SETTINGS: usize = 2001;
const CMD_COLOR_PICKER: usize = 2002;
const CMD_TEXT_EXTRACTOR: usize = 2003;
const CMD_SCREEN_RULER: usize = 2004;
const CMD_FIND_MY_MOUSE: usize = 2005;
const CMD_LIGHT_SWITCH: usize = 2006;
const CMD_EXIT: usize = 2099;

/// Events pushed from the native Win32 Runner directly into the UI after background execution.
#[derive(Debug, Clone)]
pub enum UiNotification {
    OpenSettings,
    ColorPicked { rgb: Rgb, open_editor: bool, copied: String },
    OcrExtracted(String),
    RulerMeasured(String),
    Toast(String),
    CursorWrapToggled(bool),
    ExitApp,
}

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

struct RunnerShared {
    tx: mpsc::Sender<UiNotification>,
    egui_ctx: Mutex<Option<egui::Context>>,
    live_cfg: Mutex<AppConfig>,
    registrations: Mutex<Vec<(String, bool)>>,
    double_tap: Mutex<DoubleTapDetector>,
    shake: Mutex<ShakeDetector>,
}

static RUNNER: OnceLock<Arc<RunnerShared>> = OnceLock::new();
static OVERLAY_BUSY: AtomicBool = AtomicBool::new(false);
static SPOTLIGHT_BUSY: AtomicBool = AtomicBool::new(false);
static FALLBACK_CP: AtomicBool = AtomicBool::new(false);
static FALLBACK_TE: AtomicBool = AtomicBool::new(false);
static PREV_CP_DOWN: AtomicBool = AtomicBool::new(false);
static PREV_TE_DOWN: AtomicBool = AtomicBool::new(false);

pub fn register_egui_context(ctx: egui::Context) {
    if let Some(r) = RUNNER.get()
        && let Ok(mut slot) = r.egui_ctx.lock()
    {
        *slot = Some(ctx);
    }
}

pub fn sync_runner_config(cfg: &AppConfig) {
    if let Some(r) = RUNNER.get()
        && let Ok(mut slot) = r.live_cfg.lock()
    {
        *slot = cfg.clone();
    }
}

pub fn registered_hotkeys_status() -> Vec<(String, bool)> {
    RUNNER
        .get()
        .and_then(|r| r.registrations.lock().ok().map(|v| v.clone()))
        .unwrap_or_default()
}

fn current_cfg() -> AppConfig {
    RUNNER
        .get()
        .and_then(|r| r.live_cfg.lock().ok().map(|c| c.clone()))
        .unwrap_or_default()
}

fn notify_ui(note: UiNotification, unhide_window: bool) {
    if unhide_window {
        unhide_settings_hwnd();
    }
    if let Some(r) = RUNNER.get() {
        let _ = r.tx.send(note);
        if let Ok(guard) = r.egui_ctx.lock()
            && let Some(ref ctx) = *guard
        {
            if unhide_window {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            ctx.request_repaint();
        }
    }
}

/// Explicitly unhides & focuses the Settings `HWND` via Win32 even if `winit` was hidden to tray!
pub fn unhide_settings_hwnd() {
    let title = to_wide_null("RustyToys Settings");
    unsafe {
        if let Ok(hwnd) = FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr()))
            && !hwnd.0.is_null()
        {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

// ---------------------------------------------------------------------------
// Direct Win32 Action Dispatchers (Work 100% independently of UI window!)
// ---------------------------------------------------------------------------

pub fn dispatch_color_picker() {
    let cfg = current_cfg();
    if cfg.color_picker_activation == ColorActivationAction::OpenEditorOnly {
        notify_ui(
            UiNotification::ColorPicked {
                rgb: cfg
                    .color_history
                    .first()
                    .copied()
                    .map(Rgb::from_array)
                    .unwrap_or(Rgb::new(41, 158, 222)),
                open_editor: true,
                copied: String::new(),
            },
            true,
        );
        return;
    }
    if OVERLAY_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    thread::spawn(move || {
        let picked = run_color_picker_overlay();
        OVERLAY_BUSY.store(false, Ordering::SeqCst);
        if let Some(rgb) = picked {
            let formatted = rgb.format(
                cfg.color_picker_default_format,
                cfg.color_picker_hex_with_hash,
            );
            if let Ok(mut cb) = arboard::Clipboard::new() {
                let _ = cb.set_text(formatted.clone());
            }
            let open_editor = cfg.color_picker_activation != ColorActivationAction::PickOnly;
            notify_ui(
                UiNotification::ColorPicked {
                    rgb,
                    open_editor,
                    copied: formatted,
                },
                open_editor,
            );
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
        if let Some(img) = snap {
            match recognize_text(&img) {
                Ok(mut text) if !text.trim().is_empty() => {
                    if cfg.text_extractor_single_line {
                        text = text.lines().map(str::trim).collect::<Vec<_>>().join(" ");
                    }
                    if let Ok(mut cb) = arboard::Clipboard::new() {
                        let _ = cb.set_text(text.clone());
                    }
                    notify_ui(UiNotification::OcrExtracted(text), false);
                }
                Ok(_) => notify_ui(
                    UiNotification::Toast("No text detected in snipped region".into()),
                    false,
                ),
                Err(e) => notify_ui(UiNotification::Toast(format!("OCR error: {e}")), false),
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
        if let Some(dim) = measured {
            if let Ok(mut cb) = arboard::Clipboard::new() {
                let _ = cb.set_text(dim.clone());
            }
            notify_ui(UiNotification::RulerMeasured(dim), false);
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

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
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

fn apply_cursor_wrap() {
    let rect = virtual_screen_rect();
    let cur = cursor_pos();
    let right = rect.x + rect.width - 1;
    let bottom = rect.y + rect.height - 1;
    let mut nx = cur.x;
    let mut ny = cur.y;
    if cur.x <= rect.x {
        nx = right - 2;
    } else if cur.x >= right {
        nx = rect.x + 2;
    }
    if cur.y <= rect.y {
        ny = bottom - 2;
    } else if cur.y >= bottom {
        ny = rect.y + 2;
    }
    if nx != cur.x || ny != cur.y {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::SetCursorPos(nx, ny);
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
            (CMD_LIGHT_SWITCH, "Light Switch (Toggle Dark/Light)"),
            (0, ""),
            (CMD_EXIT, "Exit RustyToys"),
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
            CMD_OPEN_SETTINGS => notify_ui(UiNotification::OpenSettings, true),
            CMD_COLOR_PICKER => dispatch_color_picker(),
            CMD_TEXT_EXTRACTOR => dispatch_text_extractor(),
            CMD_SCREEN_RULER => dispatch_screen_ruler(),
            CMD_FIND_MY_MOUSE => dispatch_find_my_mouse(),
            CMD_LIGHT_SWITCH => {
                if let Ok(light) = toggle_windows_light_dark() {
                    notify_ui(
                        UiNotification::Toast(format!(
                            "Windows theme: {}",
                            if light { "Light" } else { "Dark" }
                        )),
                        false,
                    );
                }
            }
            CMD_EXIT => notify_ui(UiNotification::ExitApp, true),
            _ => {}
        }
    }
}

unsafe extern "system" fn runner_wnd_proc(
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
                    if let Ok((title, pinned)) = toggle_always_on_top(
                        cfg.always_on_top_border,
                        cfg.always_on_top_color,
                        cfg.always_on_top_sound,
                    ) {
                        notify_ui(
                            UiNotification::Toast(format!(
                                "{}: {title}",
                                if pinned { "Pinned" } else { "Unpinned" }
                            )),
                            false,
                        );
                    }
                }
                HK_SCREEN_RULER if cfg.screen_ruler_enabled => dispatch_screen_ruler(),
                HK_LIGHT_SWITCH if cfg.light_switch_enabled => {
                    if let Ok(light) = toggle_windows_light_dark() {
                        notify_ui(
                            UiNotification::Toast(format!(
                                "Windows theme: {}",
                                if light { "Light" } else { "Dark" }
                            )),
                            false,
                        );
                    }
                }
                HK_CROSSHAIRS => {
                    let on = toggle_mouse_crosshairs();
                    notify_ui(
                        UiNotification::Toast(format!(
                            "Pointer Crosshairs {}",
                            if on { "ON" } else { "OFF" }
                        )),
                        false,
                    );
                }
                HK_HIGHLIGHTER => {
                    let on = toggle_mouse_highlighter();
                    notify_ui(
                        UiNotification::Toast(format!(
                            "Mouse Highlighter {}",
                            if on { "ON" } else { "OFF" }
                        )),
                        false,
                    );
                }
                HK_CURSOR_WRAP => {
                    let mut next = cfg.clone();
                    next.cursor_wrap_enabled = !next.cursor_wrap_enabled;
                    sync_runner_config(&next);
                    notify_ui(
                        UiNotification::CursorWrapToggled(next.cursor_wrap_enabled),
                        false,
                    );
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
            let cfg = current_cfg();
            if cfg.find_my_mouse_enabled {
                let now = Instant::now();
                match cfg.find_my_mouse_activation {
                    FindMouseActivation::DoubleLeftCtrl => {
                        let lctrl = is_down(VK_LCONTROL.0 as i32);
                        let other = lctrl && any_non_ctrl_key_down();
                        if let Some(r) = RUNNER.get()
                            && let Ok(mut dt) = r.double_tap.lock()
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
                        if let Some(r) = RUNNER.get()
                            && let Ok(mut sh) = r.shake.lock()
                            && sh.step(cur.x, cur.y, now)
                        {
                            dispatch_find_my_mouse();
                        }
                    }
                    FindMouseActivation::ShortcutOnly => {}
                }
            }
            if cfg.cursor_wrap_enabled {
                apply_cursor_wrap();
            }
            // Hardware-state fallback if another app (e.g. lingering PowerToys helper) held RegisterHotKey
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
                notify_ui(UiNotification::OpenSettings, true);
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
                    return LRESULT(1); // swallow explorer.exe shortcut
                }
                if kb.vkCode == 'T' as u32
                    && FALLBACK_TE.load(Ordering::Relaxed)
                    && current_cfg().text_extractor_enabled
                {
                    PREV_TE_DOWN.store(true, Ordering::Relaxed);
                    dispatch_text_extractor();
                    return LRESULT(1); // swallow explorer.exe taskbar cycle
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

pub fn spawn_runner(initial_cfg: AppConfig) -> mpsc::Receiver<UiNotification> {
    let (tx, rx) = mpsc::channel();
    let shared = Arc::new(RunnerShared {
        tx,
        egui_ctx: Mutex::new(None),
        live_cfg: Mutex::new(initial_cfg),
        registrations: Mutex::new(Vec::new()),
        double_tap: Mutex::new(DoubleTapDetector::default()),
        shake: Mutex::new(ShakeDetector::default()),
    });
    let _ = RUNNER.set(shared.clone());

    thread::spawn(move || unsafe {
        let Ok(hinstance) = GetModuleHandleW(None) else { return };
        let class_name = to_wide_null("RustyToysRunnerHiddenWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(runner_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let Ok(hwnd) = CreateWindowExW(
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
        ) else {
            return;
        };

        let specs = [
            (HK_COLOR_PICKER, MOD_WIN | MOD_SHIFT | MOD_NOREPEAT, 'C' as u32, "Win+Shift+C (Color Picker)"),
            (HK_TEXT_EXTRACTOR, MOD_WIN | MOD_SHIFT | MOD_NOREPEAT, 'T' as u32, "Win+Shift+T (Text Extractor)"),
            (HK_FIND_MY_MOUSE, MOD_WIN | MOD_SHIFT | MOD_NOREPEAT, 'F' as u32, "Win+Shift+F (Find My Mouse)"),
            (HK_ALWAYS_ON_TOP_TILDE, MOD_WIN | MOD_NOREPEAT, VK_OEM_3.0 as u32, "Win+~ (Always On Top)"),
            (HK_ALWAYS_ON_TOP_STD, MOD_WIN | MOD_CONTROL | MOD_NOREPEAT, 'T' as u32, "Win+Ctrl+T (Always On Top)"),
            (HK_SCREEN_RULER, MOD_WIN | MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, 'M' as u32, "Win+Ctrl+Shift+M (Screen Ruler)"),
            (HK_LIGHT_SWITCH, MOD_WIN | MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, 'D' as u32, "Win+Ctrl+Shift+D (Light Switch)"),
            (HK_CROSSHAIRS, MOD_WIN | MOD_ALT | MOD_NOREPEAT, 'P' as u32, "Win+Alt+P (Pointer Crosshairs)"),
            (HK_HIGHLIGHTER, MOD_WIN | MOD_SHIFT | MOD_NOREPEAT, 'H' as u32, "Win+Shift+H (Mouse Highlighter)"),
            (HK_CURSOR_WRAP, MOD_WIN | MOD_ALT | MOD_NOREPEAT, 'U' as u32, "Win+Alt+U (Cursor Wrap)"),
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
                format!("{label} [Fallback Active]")
            };
            reg_status.push((status_label, true));
        }
        if let Ok(mut slot) = shared.registrations.lock() {
            *slot = reg_status;
        }

        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAYICON,
            hIcon: LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
            ..Default::default()
        };
        let tip = "RustyToys — Running (Double-click or Right-click)";
        for (dst, src) in nid.szTip.iter_mut().zip(tip.encode_utf16()) {
            *dst = src;
        }
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
        let _ = SetTimer(hwnd, TIMER_POLL_ID, 25, None);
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
    });

    rx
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
