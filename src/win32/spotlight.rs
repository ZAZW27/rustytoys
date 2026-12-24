use crate::win32::screen::{cursor_pos, virtual_screen_rect};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
    RegisterClassW, SW_SHOWNOACTIVATE, ShowWindow, TranslateMessage, ULW_ALPHA, UnregisterClassW,
    UpdateLayeredWindow, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::PCWSTR;

static LAYER_SEQ: AtomicU32 = AtomicU32::new(1);
static CROSSHAIRS_ACTIVE: AtomicBool = AtomicBool::new(false);
static HIGHLIGHTER_ACTIVE: AtomicBool = AtomicBool::new(false);

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe extern "system" fn layered_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// PowerToys v1.1 Find My Mouse:
/// Smooth animated zoom-in (`initial_zoom` -> `1.0x` over `anim_ms`) at `opacity_pct`% darkness!
pub fn run_spotlight_overlay(
    radius: u32,
    opacity_pct: u8,
    anim_ms: u64,
    initial_zoom: f32,
) {
    let screen = virtual_screen_rect();
    let w = screen.width;
    let h = screen.height;
    let max_alpha = ((opacity_pct.clamp(15, 95) as u32) * 255 / 100) as u8;

    unsafe {
        let Ok(hinstance) = GetModuleHandleW(None) else {
            return;
        };
        let seq = LAYER_SEQ.fetch_add(1, Ordering::Relaxed);
        let class_name = to_wide_null(&format!("RustyToysSpotlight_{seq}"));
        let wc = WNDCLASSW {
            lpfnWndProc: Some(layered_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let Ok(hwnd) = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(class_name.as_ptr()),
            PCWSTR::null(),
            WS_POPUP,
            screen.x,
            screen.y,
            w,
            h,
            None,
            None,
            hinstance,
            None,
        ) else {
            let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), hinstance);
            return;
        };

        let hdc_screen = GetDC(None);
        let hdc_mem = CreateCompatibleDC(hdc_screen);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits_ptr: *mut c_void = std::ptr::null_mut();
        let Ok(hbm) = CreateDIBSection(hdc_mem, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) else {
            let _ = DeleteDC(hdc_mem);
            let _ = ReleaseDC(None, hdc_screen);
            let _ = DestroyWindow(hwnd);
            let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), hinstance);
            return;
        };
        let old_bm = SelectObject(hdc_mem, hbm);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);

        let pixels = std::slice::from_raw_parts_mut(bits_ptr as *mut u32, (w as usize) * (h as usize));
        let base_r = (radius.max(30)) as f32;
        let zoom0 = initial_zoom.clamp(1.0, 12.0);
        let anim_dur = Duration::from_millis(anim_ms.clamp(100, 1500));

        let started = Instant::now();
        let mut last_move = started;
        let mut last_cur = cursor_pos();

        let pt_dst = POINT { x: screen.x, y: screen.y };
        let size = SIZE { cx: w, cy: h };
        let pt_src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };

        loop {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            let now = Instant::now();
            let elapsed = now.duration_since(started);
            if elapsed > Duration::from_millis(180) {
                let clicked = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0;
                if clicked || now.duration_since(last_move) > Duration::from_millis(2800) {
                    break;
                }
            }

            let cur = cursor_pos();
            if cur != last_cur {
                last_cur = cur;
                last_move = now;
            }

            // Cubic ease-out from `zoom0 * base_r` -> `base_r`
            let t_anim = (elapsed.as_secs_f32() / anim_dur.as_secs_f32()).clamp(0.0, 1.0);
            let ease = 1.0 - (1.0 - t_anim).powi(3);
            let r_inner = base_r * (zoom0 - (zoom0 - 1.0) * ease);
            let r_outer = r_inner + 28.0;
            let r_outer_sq = r_outer * r_outer;

            let cx = cur.x - screen.x;
            let cy = cur.y - screen.y;
            pixels.fill((max_alpha as u32) << 24);

            let y0 = (cy - r_outer as i32 - 1).clamp(0, h - 1);
            let y1 = (cy + r_outer as i32 + 1).clamp(0, h - 1);
            let x0 = (cx - r_outer as i32 - 1).clamp(0, w - 1);
            let x1 = (cx + r_outer as i32 + 1).clamp(0, w - 1);

            for y in y0..=y1 {
                let dy = (y - cy) as f32;
                let dy_sq = dy * dy;
                let row_off = (y as usize) * (w as usize);
                for x in x0..=x1 {
                    let dx = (x - cx) as f32;
                    let dist_sq = dx * dx + dy_sq;
                    if dist_sq < r_outer_sq {
                        let dist = dist_sq.sqrt();
                        let a = if dist <= r_inner {
                            0u32
                        } else {
                            let u = ((dist - r_inner) / (r_outer - r_inner)).clamp(0.0, 1.0);
                            let s = u * u * (3.0 - 2.0 * u);
                            (s * (max_alpha as f32)).round() as u32
                        };
                        pixels[row_off + (x as usize)] = a << 24;
                    }
                }
            }

            let _ = UpdateLayeredWindow(
                hwnd,
                hdc_screen,
                Some(&pt_dst),
                Some(&size),
                hdc_mem,
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );

            std::thread::sleep(Duration::from_millis(16));
        }

        SelectObject(hdc_mem, old_bm);
        let _ = DeleteObject(hbm);
        let _ = DeleteDC(hdc_mem);
        let _ = ReleaseDC(None, hdc_screen);
        let _ = DestroyWindow(hwnd);
        let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), hinstance);
    }
}

/// Toggles persistent click-through Mouse Pointer Crosshairs (`Win + Alt + P`).
pub fn toggle_mouse_crosshairs() -> bool {
    let was = CROSSHAIRS_ACTIVE.load(Ordering::Relaxed);
    if was {
        CROSSHAIRS_ACTIVE.store(false, Ordering::Relaxed);
        return false;
    }
    CROSSHAIRS_ACTIVE.store(true, Ordering::Relaxed);
    std::thread::spawn(|| run_crosshairs_loop());
    true
}

pub fn is_crosshairs_active() -> bool {
    CROSSHAIRS_ACTIVE.load(Ordering::Relaxed)
}

fn run_crosshairs_loop() {
    let screen = virtual_screen_rect();
    let w = screen.width;
    let h = screen.height;
    unsafe {
        let Ok(hinstance) = GetModuleHandleW(None) else { return };
        let seq = LAYER_SEQ.fetch_add(1, Ordering::Relaxed);
        let class_name = to_wide_null(&format!("RustyToysCrosshairs_{seq}"));
        let wc = WNDCLASSW {
            lpfnWndProc: Some(layered_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(class_name.as_ptr()),
            PCWSTR::null(),
            WS_POPUP,
            screen.x,
            screen.y,
            w,
            h,
            None,
            None,
            hinstance,
            None,
        ) else {
            return;
        };
        let hdc_screen = GetDC(None);
        let hdc_mem = CreateCompatibleDC(hdc_screen);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits_ptr: *mut c_void = std::ptr::null_mut();
        let Ok(hbm) = CreateDIBSection(hdc_mem, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) else {
            let _ = DeleteDC(hdc_mem);
            let _ = ReleaseDC(None, hdc_screen);
            let _ = DestroyWindow(hwnd);
            return;
        };
        let old_bm = SelectObject(hdc_mem, hbm);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let pixels = std::slice::from_raw_parts_mut(bits_ptr as *mut u32, (w as usize) * (h as usize));
        let pt_dst = POINT { x: screen.x, y: screen.y };
        let size = SIZE { cx: w, cy: h };
        let pt_src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // Premultiplied ARGB cyan/red crosshair (`alpha=190`)
        let line_px: u32 = (190u32 << 24) | (0x40 << 16) | (0xA8 << 8) | 0xEA;

        while CROSSHAIRS_ACTIVE.load(Ordering::Relaxed) {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let cur = cursor_pos();
            let cx = (cur.x - screen.x).clamp(0, w - 1);
            let cy = (cur.y - screen.y).clamp(0, h - 1);
            pixels.fill(0);
            for dy in -1..=1 {
                let yy = (cy + dy).clamp(0, h - 1) as usize;
                for x in 0..(w as usize) {
                    if (x as i32 - cx).abs() > 14 {
                        pixels[yy * (w as usize) + x] = line_px;
                    }
                }
            }
            for dx in -1..=1 {
                let xx = (cx + dx).clamp(0, w - 1) as usize;
                for y in 0..(h as usize) {
                    if (y as i32 - cy).abs() > 14 {
                        pixels[y * (w as usize) + xx] = line_px;
                    }
                }
            }
            let _ = UpdateLayeredWindow(
                hwnd, hdc_screen, Some(&pt_dst), Some(&size), hdc_mem, Some(&pt_src), COLORREF(0), Some(&blend), ULW_ALPHA,
            );
            std::thread::sleep(Duration::from_millis(16));
        }

        SelectObject(hdc_mem, old_bm);
        let _ = DeleteObject(hbm);
        let _ = DeleteDC(hdc_mem);
        let _ = ReleaseDC(None, hdc_screen);
        let _ = DestroyWindow(hwnd);
        let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), hinstance);
    }
}

/// Toggles persistent click-through Mouse Highlighter (`Win + Shift + H`).
pub fn toggle_mouse_highlighter() -> bool {
    let was = HIGHLIGHTER_ACTIVE.load(Ordering::Relaxed);
    if was {
        HIGHLIGHTER_ACTIVE.store(false, Ordering::Relaxed);
        return false;
    }
    HIGHLIGHTER_ACTIVE.store(true, Ordering::Relaxed);
    std::thread::spawn(|| run_highlighter_loop());
    true
}

pub fn is_highlighter_active() -> bool {
    HIGHLIGHTER_ACTIVE.load(Ordering::Relaxed)
}

fn run_highlighter_loop() {
    let screen = virtual_screen_rect();
    let w = screen.width;
    let h = screen.height;
    unsafe {
        let Ok(hinstance) = GetModuleHandleW(None) else { return };
        let seq = LAYER_SEQ.fetch_add(1, Ordering::Relaxed);
        let class_name = to_wide_null(&format!("RustyToysHighlighter_{seq}"));
        let wc = WNDCLASSW {
            lpfnWndProc: Some(layered_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(class_name.as_ptr()),
            PCWSTR::null(),
            WS_POPUP,
            screen.x,
            screen.y,
            w,
            h,
            None,
            None,
            hinstance,
            None,
        ) else {
            return;
        };
        let hdc_screen = GetDC(None);
        let hdc_mem = CreateCompatibleDC(hdc_screen);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits_ptr: *mut c_void = std::ptr::null_mut();
        let Ok(hbm) = CreateDIBSection(hdc_mem, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) else {
            let _ = DeleteDC(hdc_mem);
            let _ = ReleaseDC(None, hdc_screen);
            let _ = DestroyWindow(hwnd);
            return;
        };
        let old_bm = SelectObject(hdc_mem, hbm);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let pixels = std::slice::from_raw_parts_mut(bits_ptr as *mut u32, (w as usize) * (h as usize));
        let pt_dst = POINT { x: screen.x, y: screen.y };
        let size = SIZE { cx: w, cy: h };
        let pt_src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };

        let mut ripples: Vec<(i32, i32, bool, Instant)> = Vec::new();
        let mut prev_l = false;
        let mut prev_r = false;

        while HIGHLIGHTER_ACTIVE.load(Ordering::Relaxed) {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let now = Instant::now();
            let cur = cursor_pos();
            let l_down = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0;
            let r_down = (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0;
            if l_down && !prev_l {
                ripples.push((cur.x - screen.x, cur.y - screen.y, true, now));
            }
            if r_down && !prev_r {
                ripples.push((cur.x - screen.x, cur.y - screen.y, false, now));
            }
            prev_l = l_down;
            prev_r = r_down;
            ripples.retain(|r| now.duration_since(r.3) < Duration::from_millis(550));

            pixels.fill(0);
            for &(cx, cy, is_left, t0) in &ripples {
                let prog = (now.duration_since(t0).as_secs_f32() / 0.55).clamp(0.0, 1.0);
                let rad = 26.0 + prog * 10.0;
                let rad_sq = rad * rad;
                let a = ((1.0 - prog) * 150.0) as u32;
                let (cr, cg, cb) = if is_left {
                    (255u32, 215u32, 0u32) // Gold left click
                } else {
                    (60u32, 170u32, 255u32) // Blue right click
                };
                // Premultiply RGB by alpha
                let pr = cr * a / 255;
                let pg = cg * a / 255;
                let pb = cb * a / 255;
                let px_val = (a << 24) | (pr << 16) | (pg << 8) | pb;

                let y0 = (cy - rad as i32 - 1).clamp(0, h - 1);
                let y1 = (cy + rad as i32 + 1).clamp(0, h - 1);
                let x0 = (cx - rad as i32 - 1).clamp(0, w - 1);
                let x1 = (cx + rad as i32 + 1).clamp(0, w - 1);
                for y in y0..=y1 {
                    let dy = (y - cy) as f32;
                    for x in x0..=x1 {
                        let dx = (x - cx) as f32;
                        if dx * dx + dy * dy <= rad_sq {
                            pixels[(y as usize) * (w as usize) + (x as usize)] = px_val;
                        }
                    }
                }
            }

            let _ = UpdateLayeredWindow(
                hwnd, hdc_screen, Some(&pt_dst), Some(&size), hdc_mem, Some(&pt_src), COLORREF(0), Some(&blend), ULW_ALPHA,
            );
            std::thread::sleep(Duration::from_millis(16));
        }

        SelectObject(hdc_mem, old_bm);
        let _ = DeleteObject(hbm);
        let _ = DeleteDC(hdc_mem);
        let _ = ReleaseDC(None, hdc_screen);
        let _ = DestroyWindow(hwnd);
        let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), hinstance);
    }
}
