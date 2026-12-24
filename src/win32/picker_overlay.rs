use crate::color::Rgb;
use crate::win32::screen::{capture_region, cursor_pos, virtual_screen_rect};
use crate::win32::{CapturedRgba, ScreenPoint, ScreenRect};
use std::cell::RefCell;
use std::ffi::c_void;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, CreateCompatibleBitmap,
    CreateCompatibleDC, CreatePen, CreateSolidBrush, DIB_RGB_COLORS, DT_LEFT, DT_SINGLELINE,
    DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, InvalidateRect,
    PAINTSTRUCT, PS_SOLID, Rectangle, SRCCOPY, SelectObject, SetBkMode, SetDIBitsToDevice,
    SetTextColor, StretchDIBits, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, IDC_CROSS, LoadCursorW, MSG,
    PostQuitMessage, RegisterClassW, SetCursor, SetForegroundWindow, ShowWindow, SW_SHOW,
    TranslateMessage, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONDOWN, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    WS_VISIBLE, DefWindowProcW,
};
use windows::core::PCWSTR;

const VK_ESCAPE_U32: u32 = 0x1B;

enum OverlayMode {
    ColorPicker {
        zoom: i32, // pixels radius around cursor (smaller = more zoomed in)
        result: Option<Rgb>,
    },
    Snip {
        drag_start: Option<ScreenPoint>,
        drag_end: Option<ScreenPoint>,
        result: Option<ScreenRect>,
    },
}

struct OverlayState {
    screen_rect: ScreenRect,
    bg: CapturedRgba,
    dimmed_bg: Vec<u8>,
    mouse: ScreenPoint, // client coordinates
    mode: OverlayMode,
}

thread_local! {
    static OVERLAY_STATE: RefCell<Option<OverlayState>> = const { RefCell::new(None) };
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn make_dimmed_bgra(src: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; src.len()];
    for (dst, px) in out.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
        dst[0] = (px[0] as u16 * 45 / 100) as u8;
        dst[1] = (px[1] as u16 * 45 / 100) as u8;
        dst[2] = (px[2] as u16 * 45 / 100) as u8;
        dst[3] = 255;
    }
    out
}

fn draw_color_picker_hud(hdc: windows::Win32::Graphics::Gdi::HDC, st: &OverlayState, zoom: i32) {
    let w = st.screen_rect.width;
    let h = st.screen_rect.height;
    let mx = st.mouse.x.clamp(0, w - 1);
    let my = st.mouse.y.clamp(0, h - 1);
    let rgb = Rgb::from_array(st.bg.pixel_rgb(mx as u32, my as u32));

    let loupe_size = 132;
    let pill_w = 132;
    let pill_h = 44;
    let total_h = loupe_size + pill_h + 6;

    // Keep HUD on screen near cursor
    let mut hx = mx + 22;
    let mut hy = my + 22;
    if hx + pill_w + 8 > w {
        hx = (mx - pill_w - 22).max(8);
    }
    if hy + total_h + 8 > h {
        hy = (my - total_h - 22).max(8);
    }

    unsafe {
        // 1. Zoomed pixel loupe
        let sample_span = (zoom * 2 + 1).max(3);
        let src_x = (mx - zoom).clamp(0, (w - sample_span).max(0));
        let src_y = (my - zoom).clamp(0, (h - sample_span).max(0));

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: st.bg.width as i32,
                biHeight: -(st.bg.height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let _ = StretchDIBits(
            hdc,
            hx,
            hy,
            loupe_size,
            loupe_size,
            src_x,
            (st.bg.height as i32) - src_y - sample_span,
            sample_span,
            sample_span,
            Some(st.bg.bgra.as_ptr() as *const c_void),
            &bmi,
            DIB_RGB_COLORS,
            SRCCOPY,
        );

        // Border around loupe
        let pen_border = CreatePen(PS_SOLID, 2, COLORREF(0x003A3A3A));
        let old_pen = SelectObject(hdc, pen_border);
        let null_brush = windows::Win32::Graphics::Gdi::GetStockObject(
            windows::Win32::Graphics::Gdi::NULL_BRUSH,
        );
        let old_brush = SelectObject(hdc, null_brush);
        let _ = Rectangle(hdc, hx, hy, hx + loupe_size, hy + loupe_size);

        // Center pixel reticle
        let cell = (loupe_size / sample_span).max(6);
        let cx = hx + loupe_size / 2;
        let cy = hy + loupe_size / 2;
        let reticle_color = if rgb.prefers_dark_text() {
            COLORREF(0x00111111)
        } else {
            COLORREF(0x00FFFFFF)
        };
        let pen_reticle = CreatePen(PS_SOLID, 2, reticle_color);
        SelectObject(hdc, pen_reticle);
        let _ = Rectangle(
            hdc,
            cx - cell / 2,
            cy - cell / 2,
            cx + cell / 2,
            cy + cell / 2,
        );

        SelectObject(hdc, old_pen);
        SelectObject(hdc, old_brush);
        let _ = DeleteObject(pen_border);
        let _ = DeleteObject(pen_reticle);

        // 2. PowerToys-style dark pill with color swatch + HEX
        let py = hy + loupe_size + 4;
        let bg_brush = CreateSolidBrush(COLORREF(0x00202020));
        let pill_rect = RECT {
            left: hx,
            top: py,
            right: hx + pill_w,
            bottom: py + pill_h,
        };
        let _ = FillRect(hdc, &pill_rect, bg_brush);
        let _ = DeleteObject(bg_brush);

        // Color swatch square
        let swatch_color = COLORREF(
            (rgb.r as u32) | ((rgb.g as u32) << 8) | ((rgb.b as u32) << 16),
        );
        let swatch_brush = CreateSolidBrush(swatch_color);
        let swatch_rect = RECT {
            left: hx + 8,
            top: py + 8,
            right: hx + 36,
            bottom: py + 36,
        };
        let _ = FillRect(hdc, &swatch_rect, swatch_brush);
        let _ = DeleteObject(swatch_brush);

        // HEX label
        let _ = SetBkMode(hdc, TRANSPARENT);
        let _ = SetTextColor(hdc, COLORREF(0x00F2F2F2));
        let mut text_rect = RECT {
            left: hx + 44,
            top: py,
            right: hx + pill_w - 6,
            bottom: py + pill_h,
        };
        let mut label = to_wide_null(&rgb.to_hex());
        let label_len = label.len() - 1;
        let _ = DrawTextW(
            hdc,
            &mut label[..label_len],
            &mut text_rect,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER,
        );
    }
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            OVERLAY_STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    st.mouse = ScreenPoint { x, y };
                    if let OverlayMode::Snip {
                        drag_start: Some(_),
                        drag_end,
                        ..
                    } = &mut st.mode
                    {
                        *drag_end = Some(st.mouse);
                    }
                }
            });
            unsafe {
                if let Ok(cur) = LoadCursorW(None, IDC_CROSS) {
                    let _ = SetCursor(cur);
                }
                let _ = InvalidateRect(hwnd, None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as i32;
            OVERLAY_STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    if let OverlayMode::ColorPicker { zoom, .. } = &mut st.mode {
                        if delta > 0 {
                            *zoom = (*zoom - 2).max(3);
                        } else {
                            *zoom = (*zoom + 2).min(21);
                        }
                    }
                }
            });
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut should_close = false;
            OVERLAY_STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    st.mouse = ScreenPoint { x, y };
                    match &mut st.mode {
                        OverlayMode::ColorPicker { result, .. } => {
                            let mx = x.clamp(0, st.screen_rect.width - 1) as u32;
                            let my = y.clamp(0, st.screen_rect.height - 1) as u32;
                            *result = Some(Rgb::from_array(st.bg.pixel_rgb(mx, my)));
                            should_close = true;
                        }
                        OverlayMode::Snip {
                            drag_start,
                            drag_end,
                            ..
                        } => {
                            *drag_start = Some(ScreenPoint { x, y });
                            *drag_end = Some(ScreenPoint { x, y });
                        }
                    }
                }
            });
            if should_close {
                unsafe { PostQuitMessage(0) };
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let mut should_close = false;
            OVERLAY_STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    if let OverlayMode::Snip {
                        drag_start: Some(a),
                        drag_end: Some(b),
                        result,
                    } = &mut st.mode
                    {
                        let rect = ScreenRect::from_points(*a, *b);
                        if rect.width >= 4 && rect.height >= 4 {
                            *result = Some(rect);
                        }
                        should_close = true;
                    }
                }
            });
            if should_close {
                unsafe { PostQuitMessage(0) };
            }
            return LRESULT(0);
        }
        WM_RBUTTONDOWN => {
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            if wparam.0 as u32 == VK_ESCAPE_U32 {
                unsafe { PostQuitMessage(0) };
                return LRESULT(0);
            }
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            OVERLAY_STATE.with(|cell| {
                if let Some(st) = cell.borrow().as_ref() {
                    let w = st.screen_rect.width;
                    let h = st.screen_rect.height;
                    unsafe {
                        let mem_dc = CreateCompatibleDC(hdc);
                        let mem_bm = CreateCompatibleBitmap(hdc, w, h);
                        let old_bm = SelectObject(mem_dc, mem_bm);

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

                        match &st.mode {
                            OverlayMode::ColorPicker { zoom, .. } => {
                                let _ = SetDIBitsToDevice(
                                    mem_dc,
                                    0,
                                    0,
                                    w as u32,
                                    h as u32,
                                    0,
                                    0,
                                    0,
                                    h as u32,
                                    st.bg.bgra.as_ptr() as *const c_void,
                                    &bmi,
                                    DIB_RGB_COLORS,
                                );
                                draw_color_picker_hud(mem_dc, st, *zoom);
                            }
                            OverlayMode::Snip {
                                drag_start,
                                drag_end,
                                ..
                            } => {
                                let _ = SetDIBitsToDevice(
                                    mem_dc,
                                    0,
                                    0,
                                    w as u32,
                                    h as u32,
                                    0,
                                    0,
                                    0,
                                    h as u32,
                                    st.dimmed_bg.as_ptr() as *const c_void,
                                    &bmi,
                                    DIB_RGB_COLORS,
                                );
                                if let (Some(a), Some(b)) = (*drag_start, *drag_end) {
                                    let sel = ScreenRect::from_points(a, b);
                                    // Bright un-dimmed interior
                                    let _ = StretchDIBits(
                                        mem_dc,
                                        sel.x,
                                        sel.y,
                                        sel.width,
                                        sel.height,
                                        sel.x,
                                        h - sel.y - sel.height,
                                        sel.width,
                                        sel.height,
                                        Some(st.bg.bgra.as_ptr() as *const c_void),
                                        &bmi,
                                        DIB_RGB_COLORS,
                                        SRCCOPY,
                                    );
                                    // Crisp accent selection border
                                    let pen = CreatePen(PS_SOLID, 2, COLORREF(0x00FFAA00));
                                    let old_pen = SelectObject(mem_dc, pen);
                                    let null_brush = windows::Win32::Graphics::Gdi::GetStockObject(
                                        windows::Win32::Graphics::Gdi::NULL_BRUSH,
                                    );
                                    let old_brush = SelectObject(mem_dc, null_brush);
                                    let _ = Rectangle(
                                        mem_dc,
                                        sel.x,
                                        sel.y,
                                        sel.x + sel.width,
                                        sel.y + sel.height,
                                    );
                                    SelectObject(mem_dc, old_pen);
                                    SelectObject(mem_dc, old_brush);
                                    let _ = DeleteObject(pen);
                                }
                            }
                        }

                        let _ = BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
                        SelectObject(mem_dc, old_bm);
                        let _ = DeleteObject(mem_bm);
                        let _ = DeleteDC(mem_dc);
                    }
                }
            });
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn run_overlay(mode: OverlayMode) -> Option<OverlayState> {
    let screen_rect = virtual_screen_rect();
    let bg = capture_region(screen_rect).ok()?;
    let dimmed_bg = if matches!(mode, OverlayMode::Snip { .. }) {
        make_dimmed_bgra(&bg.bgra)
    } else {
        Vec::new()
    };
    let cur = cursor_pos();
    let mouse = ScreenPoint {
        x: cur.x - screen_rect.x,
        y: cur.y - screen_rect.y,
    };

    OVERLAY_STATE.with(|cell| {
        *cell.borrow_mut() = Some(OverlayState {
            screen_rect,
            bg,
            dimmed_bg,
            mouse,
            mode,
        });
    });

    unsafe {
        let hinstance = GetModuleHandleW(None).ok()?;
        let class_name = to_wide_null("RustyToysOverlayClass");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(overlay_wnd_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            PCWSTR(class_name.as_ptr()),
            PCWSTR::null(),
            WS_POPUP | WS_VISIBLE,
            screen_rect.x,
            screen_rect.y,
            screen_rect.width,
            screen_rect.height,
            None,
            None,
            hinstance,
            None,
        )
        .ok()?;

        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = InvalidateRect(hwnd, None, false);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = DestroyWindow(hwnd);
    }

    OVERLAY_STATE.with(|cell| cell.borrow_mut().take())
}

/// Runs the interactive PowerToys-style Color Picker overlay (live loupe + scroll zoom).
pub fn run_color_picker_overlay() -> Option<Rgb> {
    let state = run_overlay(OverlayMode::ColorPicker {
        zoom: 7,
        result: None,
    })?;
    match state.mode {
        OverlayMode::ColorPicker { result, .. } => result,
        _ => None,
    }
}

/// Runs the interactive screen-snip overlay and returns the cropped BGRA image for OCR.
pub fn run_snip_overlay() -> Option<CapturedRgba> {
    let state = run_overlay(OverlayMode::Snip {
        drag_start: None,
        drag_end: None,
        result: None,
    })?;
    let sel = match state.mode {
        OverlayMode::Snip { result, .. } => result?,
        _ => return None,
    };
    let abs_rect = ScreenRect {
        x: state.screen_rect.x + sel.x,
        y: state.screen_rect.y + sel.y,
        width: sel.width,
        height: sel.height,
    };
    // Crop directly from our already-captured background buffer
    let _ = abs_rect;
    let w = sel.width as u32;
    let h = sel.height as u32;
    let src_w = state.bg.width as usize;
    let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
    for row in 0..(h as usize) {
        let src_y = (sel.y as usize) + row;
        let src_off = (src_y * src_w + (sel.x as usize)) * 4;
        let dst_off = row * (w as usize) * 4;
        let len = (w as usize) * 4;
        if src_off + len <= state.bg.bgra.len() {
            out[dst_off..dst_off + len].copy_from_slice(&state.bg.bgra[src_off..src_off + len]);
        }
    }
    Some(CapturedRgba {
        width: w,
        height: h,
        bgra: out,
    })
}


