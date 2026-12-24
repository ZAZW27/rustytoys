use crate::config::{AppConfig, HighlighterStyle};
use crate::win32::screen::{cursor_pos, virtual_screen_rect};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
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
    RegisterClassW, SW_SHOWNOACTIVATE, ShowWindow, TranslateMessage, ULW_ALPHA,
    UPDATELAYEREDWINDOWINFO, UnregisterClassW, UpdateLayeredWindow, UpdateLayeredWindowIndirect,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    WS_POPUP,
};
use windows::core::PCWSTR;

static LAYER_SEQ: AtomicU32 = AtomicU32::new(1);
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

fn union_rect(a: RECT, b: RECT) -> RECT {
    RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

/// Pure dirty-rect spotlight carver (exposed for micro-benchmarking!).
/// Restores `prev_box` to `bg_argb` and carves the new feathered spotlight around `(cx, cy)`.
pub fn render_spotlight_dirty_patch(
    pixels: &mut [u32],
    w: i32,
    h: i32,
    prev_box: Option<RECT>,
    cx: i32,
    cy: i32,
    r_inner: f32,
    max_alpha: u8,
) -> RECT {
    let bg_argb = (max_alpha as u32) << 24;

    if let Some(pb) = prev_box {
        let wu = w as usize;
        for y in pb.top.max(0)..pb.bottom.min(h) {
            let row_start = (y as usize) * wu + (pb.left.max(0) as usize);
            let row_end = (y as usize) * wu + (pb.right.min(w) as usize);
            pixels[row_start..row_end].fill(bg_argb);
        }
    }

    let feather = 24.0_f32;
    let r_outer = r_inner + feather;
    let r_inner_sq = r_inner * r_inner;
    let r_outer_sq = r_outer * r_outer;
    let inv_feather = 1.0 / feather;

    let x0 = (cx - r_outer as i32 - 2).clamp(0, w);
    let x1 = (cx + r_outer as i32 + 2).clamp(0, w);
    let y0 = (cy - r_outer as i32 - 2).clamp(0, h);
    let y1 = (cy + r_outer as i32 + 2).clamp(0, h);

    let wu = w as usize;
    for y in y0..y1 {
        let dy = (y - cy) as f32;
        let dy_sq = dy * dy;
        let row_off = (y as usize) * wu;
        for x in x0..x1 {
            let dx = (x - cx) as f32;
            let dist_sq = dx * dx + dy_sq;
            if dist_sq <= r_inner_sq {
                // Fast branch: zero sqrt inside the clear spotlight core!
                pixels[row_off + (x as usize)] = 0;
            } else if dist_sq < r_outer_sq {
                let u = ((dist_sq.sqrt() - r_inner) * inv_feather).clamp(0.0, 1.0);
                let s = u * u * (3.0 - 2.0 * u);
                let a = (s * (max_alpha as f32)) as u32;
                pixels[row_off + (x as usize)] = a << 24;
            }
        }
    }

    RECT {
        left: x0,
        top: y0,
        right: x1,
        bottom: y1,
    }
}

/// 144 Hz+ Dirty-Rect Find My Mouse Spotlight (`UpdateLayeredWindowIndirect` with `prcDirty`).
/// Only composites the small dirty patch around the cursor instead of uploading 16.6 MB per frame!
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
        let Ok(hinstance) = GetModuleHandleW(None) else { return };
        let seq = LAYER_SEQ.fetch_add(1, Ordering::Relaxed);
        let class_name = to_wide_null(&format!("RustyToysFastSpotlight_{seq}"));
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
        let Ok(hbm) = CreateDIBSection(hdc_screen, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) else {
            let _ = DeleteDC(hdc_mem);
            let _ = ReleaseDC(None, hdc_screen);
            let _ = DestroyWindow(hwnd);
            let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), hinstance);
            return;
        };
        let old_bm = SelectObject(hdc_mem, hbm);

        let pixels = std::slice::from_raw_parts_mut(bits_ptr as *mut u32, (w as usize) * (h as usize));
        // Fill backdrop ONCE at start!
        pixels.fill((max_alpha as u32) << 24);

        let base_r = (radius.max(30)) as f32;
        let zoom0 = initial_zoom.clamp(1.0, 10.0);
        let anim_dur_s = (anim_ms.clamp(40, 1200) as f32) / 1000.0;

        let pt_dst = POINT { x: screen.x, y: screen.y };
        let size = SIZE { cx: w, cy: h };
        let pt_src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };

        let started = Instant::now();
        let mut last_move = started;
        let mut last_cur = cursor_pos();
        let mut prev_box: Option<RECT> = None;
        let mut first_upload = true;

        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);

        loop {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            let now = Instant::now();
            let elapsed = now.duration_since(started);
            if elapsed > Duration::from_millis(140) {
                let clicked = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0;
                if clicked || now.duration_since(last_move) > Duration::from_millis(2400) {
                    break;
                }
            }

            let cur = cursor_pos();
            let animating = elapsed.as_secs_f32() <= anim_dur_s + 0.02;
            if cur == last_cur && !animating && !first_upload {
                // Zero CPU & zero GDI calls while cursor rests!
                std::thread::sleep(Duration::from_millis(4));
                continue;
            }
            if cur != last_cur {
                last_cur = cur;
                last_move = now;
            }

            let t_anim = (elapsed.as_secs_f32() / anim_dur_s).clamp(0.0, 1.0);
            let ease = 1.0 - (1.0 - t_anim).powi(3);
            let r_inner = base_r * (zoom0 - (zoom0 - 1.0) * ease);

            let cx = cur.x - screen.x;
            let cy = cur.y - screen.y;
            let curr_box = render_spotlight_dirty_patch(
                pixels, w, h, prev_box, cx, cy, r_inner, max_alpha,
            );

            if first_upload {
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
                first_upload = false;
            } else {
                let dirty = match prev_box {
                    Some(pb) => union_rect(pb, curr_box),
                    None => curr_box,
                };
                let info = UPDATELAYEREDWINDOWINFO {
                    cbSize: std::mem::size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                    hdcDst: hdc_screen,
                    pptDst: &pt_dst,
                    psize: &size,
                    hdcSrc: hdc_mem,
                    pptSrc: &pt_src,
                    crKey: COLORREF(0),
                    pblend: &blend,
                    dwFlags: ULW_ALPHA,
                    prcDirty: &dirty,
                };
                let _ = UpdateLayeredWindowIndirect(hwnd, &info);
            }

            prev_box = Some(curr_box);
            // 4ms (~240 Hz cap) -> native 144 Hz silky cursor tracking!
            std::thread::sleep(Duration::from_millis(4));
        }

        SelectObject(hdc_mem, old_bm);
        let _ = DeleteObject(hbm);
        let _ = DeleteDC(hdc_mem);
        let _ = ReleaseDC(None, hdc_screen);
        let _ = DestroyWindow(hwnd);
        let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), hinstance);
    }
}

/// Toggles 144 Hz Dirty-Rect Customizable Mouse Highlighter (`Win + Shift + H`).
pub fn toggle_mouse_highlighter(get_cfg: fn() -> AppConfig) -> bool {
    let was = HIGHLIGHTER_ACTIVE.load(Ordering::Relaxed);
    if was {
        HIGHLIGHTER_ACTIVE.store(false, Ordering::Relaxed);
        return false;
    }
    HIGHLIGHTER_ACTIVE.store(true, Ordering::Relaxed);
    std::thread::spawn(move || run_highlighter_loop(get_cfg));
    true
}

pub fn is_highlighter_active() -> bool {
    HIGHLIGHTER_ACTIVE.load(Ordering::Relaxed)
}

fn ease_fade(prog: f32, power: u8) -> f32 {
    let rem = (1.0 - prog).clamp(0.0, 1.0);
    match power {
        1 => rem,
        2 => rem * rem,
        4 => rem * rem * rem * rem,
        _ => rem * rem * rem,
    }
}

fn run_highlighter_loop(get_cfg: fn() -> AppConfig) {
    let screen = virtual_screen_rect();
    let w = screen.width;
    let h = screen.height;
    unsafe {
        let Ok(hinstance) = GetModuleHandleW(None) else { return };
        let seq = LAYER_SEQ.fetch_add(1, Ordering::Relaxed);
        let class_name = to_wide_null(&format!("RustyToysFastHighlighter_{seq}"));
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
        let Ok(hbm) = CreateDIBSection(hdc_screen, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) else {
            let _ = DeleteDC(hdc_mem);
            let _ = ReleaseDC(None, hdc_screen);
            let _ = DestroyWindow(hwnd);
            return;
        };
        let old_bm = SelectObject(hdc_mem, hbm);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let pixels = std::slice::from_raw_parts_mut(bits_ptr as *mut u32, (w as usize) * (h as usize));
        pixels.fill(0);

        let pt_dst = POINT { x: screen.x, y: screen.y };
        let size = SIZE { cx: w, cy: h };
        let pt_src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let _ = UpdateLayeredWindow(
            hwnd, hdc_screen, Some(&pt_dst), Some(&size), hdc_mem, Some(&pt_src), COLORREF(0), Some(&blend), ULW_ALPHA,
        );

        let mut ripples: Vec<(i32, i32, bool, Instant)> = Vec::new();
        let mut prev_dirty: Option<RECT> = None;
        let mut prev_l = false;
        let mut prev_r = false;

        while HIGHLIGHTER_ACTIVE.load(Ordering::Relaxed) {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            let cfg = get_cfg();
            let fade_dur = Duration::from_millis(cfg.highlighter_fade_ms.clamp(120, 2000));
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
            ripples.retain(|r| now.duration_since(r.3) < fade_dur);

            // When idle with 0 ripples, sleep gently with zero memory/GDI traffic!
            if ripples.is_empty() && prev_dirty.is_none() {
                std::thread::sleep(Duration::from_millis(12));
                continue;
            }

            let wu = w as usize;
            if let Some(pd) = prev_dirty {
                for y in pd.top.max(0)..pd.bottom.min(h) {
                    let s = (y as usize) * wu + (pd.left.max(0) as usize);
                    let e = (y as usize) * wu + (pd.right.min(w) as usize);
                    pixels[s..e].fill(0);
                }
            }

            let mut curr_dirty: Option<RECT> = None;
            let base_rad = (cfg.highlighter_radius.clamp(10, 120)) as f32;
            let max_op = (cfg.highlighter_opacity_pct.clamp(10, 100) as f32) * 2.55;

            for &(cx, cy, is_left, t0) in &ripples {
                let prog = (now.duration_since(t0).as_secs_f32() / fade_dur.as_secs_f32()).clamp(0.0, 1.0);
                let fade = ease_fade(prog, cfg.highlighter_smoothness);
                let rad = base_rad + prog * (base_rad * 0.45);
                let rad_sq = rad * rad;
                let rgb = if is_left {
                    cfg.highlighter_left_color
                } else {
                    cfg.highlighter_right_color
                };

                let x0 = (cx - rad as i32 - 2).clamp(0, w);
                let x1 = (cx + rad as i32 + 2).clamp(0, w);
                let y0 = (cy - rad as i32 - 2).clamp(0, h);
                let y1 = (cy + rad as i32 + 2).clamp(0, h);
                let r_box = RECT { left: x0, top: y0, right: x1, bottom: y1 };
                curr_dirty = Some(match curr_dirty {
                    Some(cd) => union_rect(cd, r_box),
                    None => r_box,
                });

                for y in y0..y1 {
                    let dy = (y - cy) as f32;
                    let row_off = (y as usize) * wu;
                    for x in x0..x1 {
                        let dx = (x - cx) as f32;
                        let d_sq = dx * dx + dy * dy;
                        if d_sq <= rad_sq {
                            let dist_norm = (d_sq / rad_sq).sqrt();
                            let shape_a = match cfg.highlighter_style {
                                HighlighterStyle::FilledCircle => {
                                    ((1.0 - (dist_norm - 0.88).max(0.0) / 0.12).clamp(0.0, 1.0)) * fade
                                }
                                HighlighterStyle::SoftSpotlight => {
                                    let edge = 1.0 - dist_norm * dist_norm;
                                    edge * fade
                                }
                                HighlighterStyle::ExpandingRing => {
                                    let ring_d = ((dist_norm - 0.82).abs() / 0.18).clamp(0.0, 1.0);
                                    (1.0 - ring_d) * fade
                                }
                            };
                            let a = (shape_a * max_op).round().clamp(0.0, 255.0) as u32;
                            if a > 0 {
                                let pr = (rgb[0] as u32) * a / 255;
                                let pg = (rgb[1] as u32) * a / 255;
                                let pb = (rgb[2] as u32) * a / 255;
                                pixels[row_off + (x as usize)] = (a << 24) | (pr << 16) | (pg << 8) | pb;
                            }
                        }
                    }
                }
            }

            let upload_rect = match (prev_dirty, curr_dirty) {
                (Some(a), Some(b)) => Some(union_rect(a, b)),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            };
            if let Some(dirty) = upload_rect {
                let info = UPDATELAYEREDWINDOWINFO {
                    cbSize: std::mem::size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                    hdcDst: hdc_screen,
                    pptDst: &pt_dst,
                    psize: &size,
                    hdcSrc: hdc_mem,
                    pptSrc: &pt_src,
                    crKey: COLORREF(0),
                    pblend: &blend,
                    dwFlags: ULW_ALPHA,
                    prcDirty: &dirty,
                };
                let _ = UpdateLayeredWindowIndirect(hwnd, &info);
            }

            prev_dirty = curr_dirty;
            std::thread::sleep(Duration::from_millis(5));
        }

        SelectObject(hdc_mem, old_bm);
        let _ = DeleteObject(hbm);
        let _ = DeleteDC(hdc_mem);
        let _ = ReleaseDC(None, hdc_screen);
        let _ = DestroyWindow(hwnd);
        let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), hinstance);
    }
}
