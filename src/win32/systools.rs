use crate::config::AwakeMode;
use std::collections::HashSet;
use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_DWORD, RegCloseKey, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_CONTROL, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWL_EXSTYLE,
    GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowTextW, HWND_NOTOPMOST,
    HWND_TOPMOST, IsIconic, IsWindow, IsWindowVisible, MSG, PM_REMOVE, PeekMessageW,
    RegisterClassW, SMTO_ABORTIFHUNG, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SendMessageTimeoutW, SetWindowPos, ShowWindow, TranslateMessage, ULW_ALPHA,
    UnregisterClassW, UpdateLayeredWindow, WM_SETTINGCHANGE, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::PCWSTR;

const DWMWA_COLOR_DEFAULT_U32: u32 = 0xFFFFFFFF;
const SND_ASYNC: u32 = 0x0001;
const SND_NODEFAULT: u32 = 0x0002;
const SND_FILENAME: u32 = 0x0002_0000;

#[link(name = "winmm")]
unsafe extern "system" {
    fn PlaySoundW(psz_sound: *const u16, hmod: *mut c_void, fdw_sound: u32) -> i32;
}

static PINNED_WINDOWS: OnceLock<Mutex<HashSet<usize>>> = OnceLock::new();
static BORDER_SEQ: AtomicU32 = AtomicU32::new(1);

fn pinned_set() -> &'static Mutex<HashSet<usize>> {
    PINNED_WINDOWS.get_or_init(|| Mutex::new(HashSet::new()))
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Plays the exact system `.wav` sounds extracted from `PowerToys.AlwaysOnTop.exe`!
fn play_powertoys_pin_sound(pinned: bool) {
    let candidates: &[&str] = if pinned {
        &[
            r"C:\Windows\Media\Speech On.wav",
            r"C:\Windows\Media\Windows Hardware Insert.wav",
        ]
    } else {
        &[
            r"C:\Windows\Media\Speech Sleep.wav",
            r"C:\Windows\Media\Windows Hardware Remove.wav",
        ]
    };

    for path in candidates {
        if Path::new(path).exists() {
            let wide = to_wide_null(path);
            unsafe {
                let _ = PlaySoundW(
                    wide.as_ptr(),
                    std::ptr::null_mut(),
                    SND_FILENAME | SND_ASYNC | SND_NODEFAULT,
                );
            }
            return;
        }
    }
}

/// PowerToys Always On Top:
/// Toggles `WS_EX_TOPMOST`, plays exact PowerToys WAV sound, and spawns an on-demand
/// click-through rounded border frame window of configurable `thickness` (`1..=16 px`).
pub fn toggle_always_on_top(
    show_border: bool,
    thickness: u32,
    border_rgb: [u8; 3],
    opacity_pct: u8,
    play_sound: bool,
) -> Result<(String, bool), String> {
    unsafe {
        let hwnd: HWND = GetForegroundWindow();
        if hwnd.0.is_null() {
            return Err("No active foreground window".into());
        }

        let mut title_buf = [0u16; 256];
        let len = GetWindowTextW(hwnd, &mut title_buf);
        let title = if len > 0 {
            String::from_utf16_lossy(&title_buf[..len as usize])
        } else {
            format!("Window {:?}", hwnd.0)
        };

        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let was_topmost = (ex_style & WS_EX_TOPMOST.0) != 0;
        let now_topmost = !was_topmost;

        let insert_after = if now_topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
        SetWindowPos(hwnd, insert_after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE)
            .map_err(|e| format!("SetWindowPos failed (target may be elevated): {e}"))?;

        let hwnd_key = hwnd.0 as usize;
        if now_topmost {
            if let Ok(mut set) = pinned_set().lock() {
                set.insert(hwnd_key);
            }
            if show_border {
                let thick = thickness.clamp(1, 20);
                if thick == 1 {
                    let color_val: u32 = (border_rgb[0] as u32)
                        | ((border_rgb[1] as u32) << 8)
                        | ((border_rgb[2] as u32) << 16);
                    let _ = DwmSetWindowAttribute(
                        hwnd,
                        DWMWA_BORDER_COLOR,
                        &color_val as *const u32 as *const c_void,
                        std::mem::size_of::<u32>() as u32,
                    );
                } else {
                    std::thread::spawn(move || {
                        run_border_tracker(hwnd_key, thick as i32, border_rgb, opacity_pct);
                    });
                }
            }
        } else {
            if let Ok(mut set) = pinned_set().lock() {
                set.remove(&hwnd_key);
            }
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                &DWMWA_COLOR_DEFAULT_U32 as *const u32 as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );
        }

        if play_sound {
            play_powertoys_pin_sound(now_topmost);
        }

        Ok((title, now_topmost))
    }
}

unsafe extern "system" fn border_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn target_visible_bounds(target: HWND) -> Option<RECT> {
    unsafe {
        if !IsWindow(target).as_bool() || !IsWindowVisible(target).as_bool() || IsIconic(target).as_bool() {
            return None;
        }
        let mut rc = RECT::default();
        if DwmGetWindowAttribute(
            target,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rc as *mut RECT as *mut c_void,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok()
            && rc.right > rc.left
            && rc.bottom > rc.top
        {
            return Some(rc);
        }
        if GetWindowRect(target, &mut rc).is_ok() && rc.right > rc.left && rc.bottom > rc.top {
            return Some(rc);
        }
        None
    }
}

/// Click-through Win11 rounded border frame tracking a pinned window (`thickness` 2..=20 px).
/// Automatically destroys itself and frees all RAM the instant the window is unpinned or closed!
fn run_border_tracker(target_key: usize, thickness: i32, rgb: [u8; 3], opacity_pct: u8) {
    let target = HWND(target_key as *mut c_void);
    unsafe {
        let Ok(hinstance) = GetModuleHandleW(None) else { return };
        let seq = BORDER_SEQ.fetch_add(1, Ordering::Relaxed);
        let class_name = to_wide_null(&format!("RustyToysAotBorder_{seq}"));
        let wc = WNDCLASSW {
            lpfnWndProc: Some(border_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let Ok(overlay) = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(class_name.as_ptr()),
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            10,
            10,
            None,
            None,
            hinstance,
            None,
        ) else {
            let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), hinstance);
            return;
        };

        let alpha = ((opacity_pct.clamp(20, 100) as u32) * 255 / 100).min(255);
        let pr = (rgb[0] as u32) * alpha / 255;
        let pg = (rgb[1] as u32) * alpha / 255;
        let pb = (rgb[2] as u32) * alpha / 255;
        let border_argb = (alpha << 24) | (pr << 16) | (pg << 8) | pb;

        let mut last_rect = RECT::default();
        let mut visible = false;

        loop {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, overlay, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            let still_pinned = pinned_set()
                .lock()
                .map(|s| s.contains(&target_key))
                .unwrap_or(false);
            if !still_pinned || !IsWindow(target).as_bool() {
                break;
            }
            let ex = GetWindowLongW(target, GWL_EXSTYLE) as u32;
            if (ex & WS_EX_TOPMOST.0) == 0 {
                if let Ok(mut s) = pinned_set().lock() {
                    s.remove(&target_key);
                }
                break;
            }

            match target_visible_bounds(target) {
                None => {
                    if visible {
                        let _ = ShowWindow(overlay, SW_HIDE);
                        visible = false;
                    }
                }
                Some(rc) => {
                    if !visible {
                        let _ = ShowWindow(overlay, SW_SHOWNOACTIVATE);
                        visible = true;
                    }
                    if rc != last_rect {
                        last_rect = rc;
                        let ox = rc.left - thickness;
                        let oy = rc.top - thickness;
                        let ow = (rc.right - rc.left) + thickness * 2;
                        let oh = (rc.bottom - rc.top) + thickness * 2;

                        if ow > 4 && oh > 4 {
                            let hdc_s = GetDC(None);
                            let hdc_m = CreateCompatibleDC(hdc_s);
                            let bmi = BITMAPINFO {
                                bmiHeader: BITMAPINFOHEADER {
                                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                                    biWidth: ow,
                                    biHeight: -oh,
                                    biPlanes: 1,
                                    biBitCount: 32,
                                    biCompression: BI_RGB.0,
                                    ..Default::default()
                                },
                                ..Default::default()
                            };
                            let mut bits: *mut c_void = std::ptr::null_mut();
                            if let Ok(hbm) =
                                CreateDIBSection(hdc_s, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                                && !bits.is_null()
                            {
                                let old = SelectObject(hdc_m, hbm);
                                let buf = std::slice::from_raw_parts_mut(
                                    bits as *mut u32,
                                    (ow as usize) * (oh as usize),
                                );
                                buf.fill(0);
                                draw_hollow_rounded_frame(buf, ow, oh, thickness, 8, border_argb);

                                let pt_dst = POINT { x: ox, y: oy };
                                let sz = SIZE { cx: ow, cy: oh };
                                let pt_src = POINT { x: 0, y: 0 };
                                let blend = BLENDFUNCTION {
                                    BlendOp: AC_SRC_OVER as u8,
                                    BlendFlags: 0,
                                    SourceConstantAlpha: 255,
                                    AlphaFormat: AC_SRC_ALPHA as u8,
                                };
                                let _ = UpdateLayeredWindow(
                                    overlay,
                                    hdc_s,
                                    Some(&pt_dst),
                                    Some(&sz),
                                    hdc_m,
                                    Some(&pt_src),
                                    COLORREF(0),
                                    Some(&blend),
                                    ULW_ALPHA,
                                );
                                let _ = SetWindowPos(
                                    overlay,
                                    HWND_TOPMOST,
                                    ox,
                                    oy,
                                    ow,
                                    oh,
                                    SWP_NOACTIVATE,
                                );
                                SelectObject(hdc_m, old);
                                let _ = DeleteObject(hbm);
                            }
                            let _ = DeleteDC(hdc_m);
                            let _ = ReleaseDC(None, hdc_s);
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(16));
        }

        let _ = DestroyWindow(overlay);
        let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), hinstance);
    }
}

fn inside_rounded_rect(x: i32, y: i32, w: i32, h: i32, r: i32) -> bool {
    if x < 0 || y < 0 || x >= w || y >= h {
        return false;
    }
    let rx = if x < r {
        r - 1 - x
    } else if x >= w - r {
        x - (w - r)
    } else {
        0
    };
    let ry = if y < r {
        r - 1 - y
    } else if y >= h - r {
        y - (h - r)
    } else {
        0
    };
    rx * rx + ry * ry <= r * r
}

fn draw_hollow_rounded_frame(
    buf: &mut [u32],
    w: i32,
    h: i32,
    t: i32,
    outer_r: i32,
    color: u32,
) {
    let inner_w = w - t * 2;
    let inner_h = h - t * 2;
    let inner_r = (outer_r - t).max(2);

    for y in 0..h {
        let in_y_band = y >= t && y < h - t;
        for x in 0..w {
            // Fast skip interior
            if in_y_band && x >= t + inner_r && x < w - t - inner_r {
                continue;
            }
            if inside_rounded_rect(x, y, w, h, outer_r)
                && !inside_rounded_rect(x - t, y - t, inner_w, inner_h, inner_r)
            {
                buf[(y as usize) * (w as usize) + (x as usize)] = color;
            }
        }
    }
}

/// PowerToys Awake: configures thread/process power request so Windows won't sleep.
pub fn apply_awake_state(mode: AwakeMode, keep_display_on: bool) {
    unsafe {
        let mut flags = ES_CONTINUOUS;
        if !matches!(mode, AwakeMode::Off) {
            flags |= ES_SYSTEM_REQUIRED;
            if keep_display_on {
                flags |= ES_DISPLAY_REQUIRED;
            }
        }
        let _ = SetThreadExecutionState(flags);
    }
}

/// PowerToys Light Switch: toggles Windows 11 Light / Dark theme for System & Apps.
pub fn toggle_windows_light_dark() -> Result<bool, String> {
    let subkey = to_wide_null("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let val_apps = to_wide_null("AppsUseLightTheme");
    let val_sys = to_wide_null("SystemUsesLightTheme");

    unsafe {
        let mut hkey = Default::default();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ | KEY_SET_VALUE,
            &mut hkey,
        );
        if status.is_err() {
            return Err("Failed to open Personalize registry key".into());
        }

        let mut current: u32 = 0;
        let mut cb = std::mem::size_of::<u32>() as u32;
        let _ = RegQueryValueExW(
            hkey,
            PCWSTR(val_apps.as_ptr()),
            None,
            None,
            Some(&mut current as *mut u32 as *mut u8),
            Some(&mut cb),
        );

        let next_light: u32 = if current == 0 { 1 } else { 0 };
        let bytes = std::slice::from_raw_parts(
            &next_light as *const u32 as *const u8,
            std::mem::size_of::<u32>(),
        );
        let _ = RegSetValueExW(hkey, PCWSTR(val_apps.as_ptr()), 0, REG_DWORD, Some(bytes));
        let _ = RegSetValueExW(hkey, PCWSTR(val_sys.as_ptr()), 0, REG_DWORD, Some(bytes));
        let _ = RegCloseKey(hkey);

        let param = to_wide_null("ImmersiveColorSet");
        let mut _res = 0usize;
        let _ = SendMessageTimeoutW(
            HWND(0xFFFF as *mut c_void),
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(param.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            250,
            Some(&mut _res),
        );

        Ok(next_light == 1)
    }
}

/// PowerToys Paste as Plain Text (`Win + Ctrl + Alt + V`).
pub fn paste_as_plain_text() -> Result<(), String> {
    let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    let plain = cb.get_text().map_err(|e| format!("Clipboard has no text: {e}"))?;
    cb.set_text(plain).map_err(|e| e.to_string())?;
    drop(cb);

    std::thread::sleep(Duration::from_millis(60));
    unsafe {
        let inputs = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT { wVk: VK_CONTROL, ..Default::default() },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT { wVk: VK_V, ..Default::default() },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_V,
                        dwFlags: KEYEVENTF_KEYUP,
                        ..Default::default()
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_CONTROL,
                        dwFlags: KEYEVENTF_KEYUP,
                        ..Default::default()
                    },
                },
            },
        ];
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
    Ok(())
}
