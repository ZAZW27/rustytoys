use crate::win32::screen::{cursor_pos, virtual_screen_rect};
use std::ffi::c_void;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, PeekMessageW, PM_REMOVE,
    RegisterClassW, ShowWindow, SW_SHOWNOACTIVATE, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    WS_POPUP, MSG,
};
use windows::core::PCWSTR;

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe extern "system" fn spotlight_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Shows a smooth, click-through Find My Mouse spotlight overlay tracking the cursor.
/// Automatically dismisses on mouse click, Escape, or after 3.5 seconds of inactivity.
pub fn run_spotlight_overlay(radius: u32, max_opacity: u8) {
    let screen = virtual_screen_rect();
    let w = screen.width;
    let h = screen.height;

    unsafe {
        let Ok(hinstance) = GetModuleHandleW(None) else {
            return;
        };
        let class_name = to_wide_null("RustyToysSpotlightClass");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(spotlight_wnd_proc),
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

        let pixel_count = (w as usize) * (h as usize);
        let pixels = std::slice::from_raw_parts_mut(bits_ptr as *mut u32, pixel_count);

        let r_inner = (radius.max(30)) as f32;
        let r_outer = r_inner + 26.0;
        let r_outer_sq = r_outer * r_outer;

        let started = Instant::now();
        let mut last_move = started;
        let mut last_cur = cursor_pos();
        let mut first_frame = true;

        let pt_dst = POINT {
            x: screen.x,
            y: screen.y,
        };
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
            // Allow 180ms grace period before click-to-dismiss
            if now.duration_since(started) > Duration::from_millis(180) {
                let clicked = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0;
                if clicked || now.duration_since(last_move) > Duration::from_secs(3) {
                    break;
                }
            }

            let cur = cursor_pos();
            if cur != last_cur {
                last_cur = cur;
                last_move = now;
            } else if !first_frame {
                std::thread::sleep(Duration::from_millis(16));
                continue;
            }
            first_frame = false;

            let cx = cur.x - screen.x;
            let cy = cur.y - screen.y;
            let bg_argb = (max_opacity as u32) << 24; // premultiplied black with alpha

            // Fast fill with dark alpha backdrop
            pixels.fill(bg_argb);

            // Carve smooth circular spotlight around (cx, cy)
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
                        let alpha = if dist <= r_inner {
                            0u32
                        } else {
                            let t = ((dist - r_inner) / (r_outer - r_inner)).clamp(0.0, 1.0);
                            // Smoothstep feather
                            let smooth = t * t * (3.0 - 2.0 * t);
                            (smooth * (max_opacity as f32)).round() as u32
                        };
                        pixels[row_off + (x as usize)] = alpha << 24;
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
                windows::Win32::Foundation::COLORREF(0),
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
    }
}
