use crate::color::Rgb;
use crate::win32::screen::{capture_region, cursor_pos, virtual_screen_rect};
use crate::win32::{CapturedRgba, ScreenPoint, ScreenRect};
use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, CreateCompatibleBitmap,
    CreateCompatibleDC, CreatePen, CreateSolidBrush, DIB_RGB_COLORS, DT_LEFT, DT_SINGLELINE,
    DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, GetStockObject,
    InvalidateRect, LineTo, MoveToEx, NULL_BRUSH, PAINTSTRUCT, PS_SOLID, Rectangle, RoundRect,
    SRCCOPY, SelectObject, SetBkMode, SetDIBitsToDevice, SetTextColor, StretchDIBits, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow,
    DispatchMessageW, GetMessageW, HWND_TOPMOST, IDC_CROSS, KBDLLHOOKSTRUCT, KillTimer,
    LoadCursorW, MSG, PostMessageW, PostQuitMessage, RegisterClassW, SW_SHOW, SWP_SHOWWINDOW,
    SetCursor, SetForegroundWindow, SetTimer, SetWindowPos, SetWindowsHookExW, ShowWindow,
    TranslateMessage, UnhookWindowsHookEx, UnregisterClassW, WH_KEYBOARD_LL, WM_CLOSE,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT,
    WM_RBUTTONDOWN, WM_SYSKEYDOWN, WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    WS_VISIBLE,
};
use windows::core::PCWSTR;

const VK_ESCAPE_U32: u32 = 0x1B;
const OVERLAY_ESC_TIMER_ID: usize = 77;
static CLASS_SEQ: AtomicU32 = AtomicU32::new(1);
static ACTIVE_OVERLAY_HWND: AtomicIsize = AtomicIsize::new(0);
static OVERLAY_ESC_CANCELLED: AtomicBool = AtomicBool::new(false);
static OVERLAY_ESC_ARMED: AtomicBool = AtomicBool::new(false);

enum OverlayMode {
    ColorPicker {
        zoom_radius: i32, // 0 = compact PowerToys pill; 2..14 = zoomed pixel grid
        result: Option<Rgb>,
    },
    Snip {
        drag_start: Option<ScreenPoint>,
        drag_end: Option<ScreenPoint>,
        result: Option<ScreenRect>,
    },
    ScreenRuler {
        tolerance: u8,
        drag_start: Option<ScreenPoint>,
        drag_end: Option<ScreenPoint>,
        copied: Option<String>,
    },
    ShortcutGuide,
}

struct OverlayState {
    screen_rect: ScreenRect,
    bg: CapturedRgba,
    dimmed_bg: Vec<u8>,
    mouse: ScreenPoint,
    mode: OverlayMode,
}

thread_local! {
    static OVERLAY_STATE: RefCell<Option<OverlayState>> = const { RefCell::new(None) };
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn make_dimmed_bgra(src: &[u8], factor_pct: u16) -> Vec<u8> {
    let mut out = vec![0u8; src.len()];
    for (dst, px) in out.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
        dst[0] = (px[0] as u16 * factor_pct / 100) as u8;
        dst[1] = (px[1] as u16 * factor_pct / 100) as u8;
        dst[2] = (px[2] as u16 * factor_pct / 100) as u8;
        dst[3] = 255;
    }
    out
}

unsafe fn draw_text_line(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    text: &str,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    color: COLORREF,
) {
    unsafe {
        let _ = SetBkMode(hdc, TRANSPARENT);
        let _ = SetTextColor(hdc, color);
        let mut rc = RECT { left, top, right, bottom };
        let mut buf = to_wide_null(text);
        let n = buf.len().saturating_sub(1);
        let _ = DrawTextW(hdc, &mut buf[..n], &mut rc, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
    }
}

/// PowerToys v2.1 Color Picker cursor follower:
/// Sleek rounded dark card (`#2B2B2B` / `#454545` border) with circular/rounded swatch + HEX + RGB,
/// expanding smoothly into a crisp gridded pixel loupe when scrolled with the mouse wheel!
fn draw_color_picker_hud(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    st: &OverlayState,
    zoom_radius: i32,
) {
    let w = st.screen_rect.width;
    let h = st.screen_rect.height;
    let mx = st.mouse.x.clamp(0, w - 1);
    let my = st.mouse.y.clamp(0, h - 1);
    let rgb = Rgb::from_array(st.bg.pixel_rgb(mx as u32, my as u32));

    let show_loupe = zoom_radius <= 12;
    let span = (zoom_radius * 2 + 1).clamp(3, 25);
    let cell = (140 / span).max(6);
    let loupe_px = if show_loupe { span * cell } else { 0 };
    let card_w = loupe_px.max(176);
    let pill_h = 54;
    let total_h = if show_loupe { loupe_px + pill_h + 6 } else { pill_h };

    let mut hx = mx + 20;
    let mut hy = my + 20;
    if hx + card_w + 10 > w {
        hx = (mx - card_w - 20).max(8);
    }
    if hy + total_h + 10 > h {
        hy = (my - total_h - 20).max(8);
    }

    unsafe {
        let mut pill_top = hy;

        if show_loupe {
            let src_x = (mx - zoom_radius).clamp(0, (w - span).max(0));
            let src_y = (my - zoom_radius).clamp(0, (h - span).max(0));

            // Build an exact zoomed pixel grid buffer (guaranteed 1:1 top-down coordinates!)
            let mut grid_bgra = vec![0u8; (loupe_px as usize) * (loupe_px as usize) * 4];
            for gy in 0..span {
                for gx in 0..span {
                    let prgb = st.bg.pixel_rgb((src_x + gx) as u32, (src_y + gy) as u32);
                    for py in 0..cell {
                        for px in 0..cell {
                            let is_grid_line = cell >= 8 && (px == 0 || py == 0);
                            let idx = (((gy * cell + py) * loupe_px + (gx * cell + px)) * 4) as usize;
                            if is_grid_line {
                                grid_bgra[idx] = prgb[2].saturating_sub(22);
                                grid_bgra[idx + 1] = prgb[1].saturating_sub(22);
                                grid_bgra[idx + 2] = prgb[0].saturating_sub(22);
                            } else {
                                grid_bgra[idx] = prgb[2];
                                grid_bgra[idx + 1] = prgb[1];
                                grid_bgra[idx + 2] = prgb[0];
                            }
                            grid_bgra[idx + 3] = 255;
                        }
                    }
                }
            }

            let l_bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: loupe_px,
                    biHeight: -loupe_px,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let _ = SetDIBitsToDevice(
                hdc,
                hx,
                hy,
                loupe_px as u32,
                loupe_px as u32,
                0,
                0,
                0,
                loupe_px as u32,
                grid_bgra.as_ptr() as *const c_void,
                &l_bmi,
                DIB_RGB_COLORS,
            );

            // Outer border & center pixel box
            let null_brush = GetStockObject(NULL_BRUSH);
            let old_brush = SelectObject(hdc, null_brush);
            let border_pen = CreatePen(PS_SOLID, 2, COLORREF(0x004A4A4A));
            let old_pen = SelectObject(hdc, border_pen);
            let _ = Rectangle(hdc, hx, hy, hx + loupe_px, hy + loupe_px);

            let cx_idx = mx - src_x;
            let cy_idx = my - src_y;
            let rx0 = hx + cx_idx * cell;
            let ry0 = hy + cy_idx * cell;
            let ret_col = if rgb.prefers_dark_text() {
                COLORREF(0x00101010)
            } else {
                COLORREF(0x00FFFFFF)
            };
            let ret_pen = CreatePen(PS_SOLID, 2, ret_col);
            SelectObject(hdc, ret_pen);
            let _ = Rectangle(hdc, rx0, ry0, rx0 + cell + 1, ry0 + cell + 1);

            SelectObject(hdc, old_pen);
            SelectObject(hdc, old_brush);
            let _ = DeleteObject(border_pen);
            let _ = DeleteObject(ret_pen);

            pill_top = hy + loupe_px + 6;
        }

        // Rounded Fluent dark pill (`#2B2B2B` fill, `#484848` stroke)
        let card_brush = CreateSolidBrush(COLORREF(0x002B2B2B));
        let card_pen = CreatePen(PS_SOLID, 1, COLORREF(0x00484848));
        let old_b = SelectObject(hdc, card_brush);
        let old_p = SelectObject(hdc, card_pen);
        let _ = RoundRect(hdc, hx, pill_top, hx + card_w, pill_top + pill_h, 12, 12);

        // Rounded color swatch
        let sw_col = COLORREF((rgb.r as u32) | ((rgb.g as u32) << 8) | ((rgb.b as u32) << 16));
        let sw_brush = CreateSolidBrush(sw_col);
        let sw_pen = CreatePen(PS_SOLID, 1, COLORREF(0x00666666));
        SelectObject(hdc, sw_brush);
        SelectObject(hdc, sw_pen);
        let _ = RoundRect(hdc, hx + 10, pill_top + 10, hx + 44, pill_top + 44, 8, 8);

        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(card_brush);
        let _ = DeleteObject(card_pen);
        let _ = DeleteObject(sw_brush);
        let _ = DeleteObject(sw_pen);

        draw_text_line(
            hdc,
            &rgb.to_hex(),
            hx + 54,
            pill_top + 7,
            hx + card_w - 8,
            pill_top + 27,
            COLORREF(0x00FFFFFF),
        );
        draw_text_line(
            hdc,
            &format!("rgb({}, {}, {})", rgb.r, rgb.g, rgb.b),
            hx + 54,
            pill_top + 26,
            hx + card_w - 8,
            pill_top + 47,
            COLORREF(0x00B0B0B0),
        );
    }
}

/// PowerToys Screen Ruler (Measure Tool):
/// Live pixel-tolerance raycast in 4 directions (`#FF4500` crosshair + feet) OR drag-box measurement!
fn measure_crosshair_bounds(bg: &CapturedRgba, mx: i32, my: i32, tol: u8) -> (i32, i32, i32, i32) {
    let w = bg.width as i32;
    let h = bg.height as i32;
    let base = bg.pixel_rgb(mx as u32, my as u32);
    let within = |x: i32, y: i32| -> bool {
        let p = bg.pixel_rgb(x as u32, y as u32);
        let dr = (p[0] as i16 - base[0] as i16).unsigned_abs() as u8;
        let dg = (p[1] as i16 - base[1] as i16).unsigned_abs() as u8;
        let db = (p[2] as i16 - base[2] as i16).unsigned_abs() as u8;
        dr <= tol && dg <= tol && db <= tol
    };
    let mut left = mx;
    while left > 0 && within(left - 1, my) {
        left -= 1;
    }
    let mut right = mx;
    while right + 1 < w && within(right + 1, my) {
        right += 1;
    }
    let mut top = my;
    while top > 0 && within(mx, top - 1) {
        top -= 1;
    }
    let mut bottom = my;
    while bottom + 1 < h && within(mx, bottom + 1) {
        bottom += 1;
    }
    (left, right, top, bottom)
}

fn draw_screen_ruler_hud(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    st: &OverlayState,
    tol: u8,
    drag_start: Option<ScreenPoint>,
    drag_end: Option<ScreenPoint>,
) -> String {
    let w = st.screen_rect.width;
    let h = st.screen_rect.height;
    let mx = st.mouse.x.clamp(0, w - 1);
    let my = st.mouse.y.clamp(0, h - 1);

    unsafe {
        // PowerToys MeasureCrossColor = #FF4500 -> BGR = 0x000045FF
        let pen = CreatePen(PS_SOLID, 2, COLORREF(0x000045FF));
        let old_pen = SelectObject(hdc, pen);
        let null_brush = GetStockObject(NULL_BRUSH);
        let old_brush = SelectObject(hdc, null_brush);

        let label = if let (Some(a), Some(b)) = (drag_start, drag_end) {
            let r = ScreenRect::from_points(a, b);
            let _ = Rectangle(hdc, r.x, r.y, r.x + r.width, r.y + r.height);
            format!("{} x {} px", r.width, r.height)
        } else {
            let (l, r, t, b) = measure_crosshair_bounds(&st.bg, mx, my, tol);
            // Horizontal ray + end feet
            let _ = MoveToEx(hdc, l, my, None);
            let _ = LineTo(hdc, r + 1, my);
            let _ = MoveToEx(hdc, l, my - 7, None);
            let _ = LineTo(hdc, l, my + 8);
            let _ = MoveToEx(hdc, r, my - 7, None);
            let _ = LineTo(hdc, r, my + 8);
            // Vertical ray + end feet
            let _ = MoveToEx(hdc, mx, t, None);
            let _ = LineTo(hdc, mx, b + 1);
            let _ = MoveToEx(hdc, mx - 7, t, None);
            let _ = LineTo(hdc, mx + 8, t);
            let _ = MoveToEx(hdc, mx - 7, b, None);
            let _ = LineTo(hdc, mx + 8, b);
            format!("{} x {} px", (r - l + 1), (b - t + 1))
        };

        SelectObject(hdc, old_pen);
        SelectObject(hdc, old_brush);
        let _ = DeleteObject(pen);

        let hx = (mx + 18).min(w - 155);
        let hy = (my + 18).min(h - 42);
        let bg_b = CreateSolidBrush(COLORREF(0x00262626));
        let rc = RECT { left: hx, top: hy, right: hx + 145, bottom: hy + 32 };
        let _ = FillRect(hdc, &rc, bg_b);
        let _ = DeleteObject(bg_b);
        draw_text_line(hdc, &label, hx + 10, hy, hx + 140, hy + 32, COLORREF(0x00FFFFFF));
        label
    }
}

fn draw_shortcut_guide_hud(hdc: windows::Win32::Graphics::Gdi::HDC, st: &OverlayState) {
    let cx = st.screen_rect.width / 2;
    let cy = st.screen_rect.height / 2;
    let box_w = 560;
    let box_h = 420;
    let x0 = (cx - box_w / 2).max(20);
    let y0 = (cy - box_h / 2).max(20);

    let rows = [
        "RustyToys & Windows 11 Shortcut Guide  (Press Esc or Click to close)",
        "",
        "Win + Shift + C          Color Picker (Scroll wheel zooms pixel loupe)",
        "Win + Shift + T          Text Extractor (Drag region for Windows OCR)",
        "2x Left Ctrl / Win+Shift+F  Find My Mouse (144Hz dirty-rect spotlight)",
        "Win + ~  or  Win+Ctrl+T  Always On Top (Pin/unpin + custom border & sound)",
        "Win + Ctrl + Shift + M   Screen Ruler (Edge-detect & box pixel measure)",
        "Win + Ctrl + Shift + D   Light Switch (Toggle Windows Dark/Light mode)",
        "Win + Shift + H          Mouse Highlighter (Customizable click ripples)",
        "Win + Ctrl + Alt + V     Paste as Plain Text",
        "Right-Click in Explorer  Unlock with File Locksmith / Resize Images",
        "Win + Left / Right / Up  Snap active window",
        "Win + D / E / L / V      Desktop / Explorer / Lock / Clipboard History",
    ];

    unsafe {
        let card_b = CreateSolidBrush(COLORREF(0x00242424));
        let card_p = CreatePen(PS_SOLID, 2, COLORREF(0x00484848));
        let ob = SelectObject(hdc, card_b);
        let op = SelectObject(hdc, card_p);
        let _ = RoundRect(hdc, x0, y0, x0 + box_w, y0 + box_h, 14, 14);
        SelectObject(hdc, ob);
        SelectObject(hdc, op);
        let _ = DeleteObject(card_b);
        let _ = DeleteObject(card_p);

        for (i, line) in rows.iter().enumerate() {
            let ty = y0 + 18 + (i as i32) * 27;
            let col = if i == 0 {
                COLORREF(0x00FFCD60) // Fluent cyan-accent BGR
            } else {
                COLORREF(0x00EAEAEA)
            };
            draw_text_line(hdc, line, x0 + 24, ty, x0 + box_w - 20, ty + 26, col);
        }
    }
}

fn cancel_and_quit_overlay() {
    OVERLAY_ESC_CANCELLED.store(true, Ordering::SeqCst);
    OVERLAY_STATE.with(|cell| {
        if let Some(st) = cell.borrow_mut().as_mut() {
            match &mut st.mode {
                OverlayMode::ColorPicker { result, .. } => {
                    *result = None;
                }
                OverlayMode::Snip {
                    drag_start,
                    drag_end,
                    result,
                } => {
                    *drag_start = None;
                    *drag_end = None;
                    *result = None;
                }
                OverlayMode::ScreenRuler {
                    drag_start,
                    drag_end,
                    copied,
                    ..
                } => {
                    *drag_start = None;
                    *drag_end = None;
                    *copied = None;
                }
                OverlayMode::ShortcutGuide => {}
            }
        }
    });
    unsafe {
        let _ = ReleaseCapture();
        PostQuitMessage(0);
    }
}

unsafe extern "system" fn overlay_esc_hook_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code >= 0 {
        let msg = wparam.0 as u32;
        if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
            let kb = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
            if kb.vkCode == VK_ESCAPE_U32 {
                OVERLAY_ESC_CANCELLED.store(true, Ordering::SeqCst);
                let raw_hwnd = ACTIVE_OVERLAY_HWND.load(Ordering::SeqCst);
                if raw_hwnd != 0 {
                    unsafe {
                        let _ = PostMessageW(
                            HWND(raw_hwnd as *mut c_void),
                            WM_CLOSE,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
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
                    match &mut st.mode {
                        OverlayMode::Snip { drag_start: Some(_), drag_end, .. }
                        | OverlayMode::ScreenRuler { drag_start: Some(_), drag_end, .. } => {
                            *drag_end = Some(st.mouse);
                        }
                        _ => {}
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
                    if let OverlayMode::ColorPicker { zoom_radius, .. } = &mut st.mode {
                        if delta > 0 {
                            *zoom_radius = (*zoom_radius - 2).max(2);
                        } else {
                            *zoom_radius = (*zoom_radius + 2).min(15);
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
                        OverlayMode::Snip { drag_start, drag_end, .. }
                        | OverlayMode::ScreenRuler { drag_start, drag_end, .. } => {
                            *drag_start = Some(ScreenPoint { x, y });
                            *drag_end = Some(ScreenPoint { x, y });
                            unsafe {
                                let _ = SetCapture(hwnd);
                            }
                        }
                        OverlayMode::ShortcutGuide => {
                            should_close = true;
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
                    match &mut st.mode {
                        OverlayMode::Snip {
                            drag_start: Some(a),
                            drag_end: Some(b),
                            result,
                        } => {
                            let rect = ScreenRect::from_points(*a, *b);
                            if rect.width >= 4 && rect.height >= 4 {
                                *result = Some(rect);
                            }
                            should_close = true;
                        }
                        OverlayMode::ScreenRuler {
                            tolerance,
                            drag_start,
                            drag_end,
                            copied,
                        } => {
                            if let (Some(a), Some(b)) = (*drag_start, *drag_end) {
                                let rect = ScreenRect::from_points(a, b);
                                if rect.width >= 4 || rect.height >= 4 {
                                    *copied = Some(format!("{} x {}", rect.width, rect.height));
                                } else {
                                    let mx = st.mouse.x.clamp(0, st.screen_rect.width - 1);
                                    let my = st.mouse.y.clamp(0, st.screen_rect.height - 1);
                                    let (l, r, t, btm) =
                                        measure_crosshair_bounds(&st.bg, mx, my, *tolerance);
                                    *copied = Some(format!("{} x {}", r - l + 1, btm - t + 1));
                                }
                            }
                            *drag_start = None;
                            *drag_end = None;
                            should_close = true;
                        }
                        _ => {}
                    }
                }
            });
            if should_close {
                unsafe {
                    let _ = ReleaseCapture();
                    PostQuitMessage(0);
                }
            }
            return LRESULT(0);
        }
        WM_RBUTTONDOWN | WM_CLOSE => {
            cancel_and_quit_overlay();
            return LRESULT(0);
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if wparam.0 as u32 == VK_ESCAPE_U32 {
                cancel_and_quit_overlay();
                return LRESULT(0);
            }
        }
        WM_TIMER if wparam.0 == OVERLAY_ESC_TIMER_ID => {
            if OVERLAY_ESC_CANCELLED.load(Ordering::SeqCst) {
                cancel_and_quit_overlay();
                return LRESULT(0);
            }
            let esc_down = unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 };
            if !esc_down {
                OVERLAY_ESC_ARMED.store(true, Ordering::Relaxed);
            } else if OVERLAY_ESC_ARMED.load(Ordering::Relaxed) {
                // UIPI-safe hardware fallback: catches Esc even when an Admin window had focus!
                cancel_and_quit_overlay();
            }
            return LRESULT(0);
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
                            OverlayMode::ColorPicker { zoom_radius, .. } => {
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
                                draw_color_picker_hud(mem_dc, st, *zoom_radius);
                            }
                            OverlayMode::ScreenRuler {
                                tolerance,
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
                                    st.bg.bgra.as_ptr() as *const c_void,
                                    &bmi,
                                    DIB_RGB_COLORS,
                                );
                                let _ = draw_screen_ruler_hud(
                                    mem_dc,
                                    st,
                                    *tolerance,
                                    *drag_start,
                                    *drag_end,
                                );
                            }
                            OverlayMode::ShortcutGuide => {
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
                                draw_shortcut_guide_hud(mem_dc, st);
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
                                    // Blit un-dimmed cropped slice cleanly (1:1 top-down!)
                                    let sw = sel.width.min(w - sel.x).max(1);
                                    let sh = sel.height.min(h - sel.y).max(1);
                                    let mut crop = vec![0u8; (sw as usize) * (sh as usize) * 4];
                                    for row in 0..(sh as usize) {
                                        let sy = (sel.y.max(0) as usize) + row;
                                        let s_off = (sy * (w as usize) + (sel.x.max(0) as usize)) * 4;
                                        let d_off = row * (sw as usize) * 4;
                                        let bytes = (sw as usize) * 4;
                                        if s_off + bytes <= st.bg.bgra.len() {
                                            crop[d_off..d_off + bytes]
                                                .copy_from_slice(&st.bg.bgra[s_off..s_off + bytes]);
                                        }
                                    }
                                    let c_bmi = BITMAPINFO {
                                        bmiHeader: BITMAPINFOHEADER {
                                            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                                            biWidth: sw,
                                            biHeight: -sh,
                                            biPlanes: 1,
                                            biBitCount: 32,
                                            biCompression: BI_RGB.0,
                                            ..Default::default()
                                        },
                                        ..Default::default()
                                    };
                                    let _ = StretchDIBits(
                                        mem_dc,
                                        sel.x,
                                        sel.y,
                                        sw,
                                        sh,
                                        0,
                                        0,
                                        sw,
                                        sh,
                                        Some(crop.as_ptr() as *const c_void),
                                        &c_bmi,
                                        DIB_RGB_COLORS,
                                        SRCCOPY,
                                    );
                                    let pen = CreatePen(PS_SOLID, 2, COLORREF(0x00FFCD60));
                                    let old_pen = SelectObject(mem_dc, pen);
                                    let null_brush = GetStockObject(NULL_BRUSH);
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
    let dimmed_bg = match mode {
        OverlayMode::Snip { .. } => make_dimmed_bgra(&bg.bgra, 45),
        OverlayMode::ShortcutGuide => make_dimmed_bgra(&bg.bgra, 22),
        _ => Vec::new(),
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
        let seq = CLASS_SEQ.fetch_add(1, Ordering::Relaxed);
        let class_name = to_wide_null(&format!("RustyToysOverlayClass_{seq}"));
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

        OVERLAY_ESC_CANCELLED.store(false, Ordering::SeqCst);
        let esc_currently_down = (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0;
        OVERLAY_ESC_ARMED.store(!esc_currently_down, Ordering::SeqCst);
        ACTIVE_OVERLAY_HWND.store(hwnd.0 as isize, Ordering::SeqCst);

        let esc_hook =
            SetWindowsHookExW(WH_KEYBOARD_LL, Some(overlay_esc_hook_proc), None, 0).ok();
        let _ = SetTimer(hwnd, OVERLAY_ESC_TIMER_ID, 16, None);

        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            screen_rect.x,
            screen_rect.y,
            screen_rect.width,
            screen_rect.height,
            SWP_SHOWWINDOW,
        );
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let _ = InvalidateRect(hwnd, None, false);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if OVERLAY_ESC_CANCELLED.load(Ordering::SeqCst) {
                cancel_and_quit_overlay();
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        ACTIVE_OVERLAY_HWND.store(0, Ordering::SeqCst);
        let _ = KillTimer(hwnd, OVERLAY_ESC_TIMER_ID);
        if let Some(h) = esc_hook {
            let _ = UnhookWindowsHookEx(h);
        }
        let _ = DestroyWindow(hwnd);
        let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), hinstance);
    }

    OVERLAY_STATE.with(|cell| cell.borrow_mut().take())
}

/// Starts as compact PowerToys cursor card (`zoom_radius = 14`); scrolling zooms into pixel grid!
pub fn run_color_picker_overlay() -> Option<Rgb> {
    let state = run_overlay(OverlayMode::ColorPicker {
        zoom_radius: 14,
        result: None,
    })?;
    match state.mode {
        OverlayMode::ColorPicker { result, .. } => result,
        _ => None,
    }
}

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
    let w = sel.width as u32;
    let h = sel.height as u32;
    let src_w = state.bg.width as usize;
    let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
    for row in 0..(h as usize) {
        let src_y = (sel.y.max(0) as usize) + row;
        let src_off = (src_y * src_w + (sel.x.max(0) as usize)) * 4;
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

pub fn run_screen_ruler_overlay(tolerance: u8) -> Option<String> {
    let state = run_overlay(OverlayMode::ScreenRuler {
        tolerance,
        drag_start: None,
        drag_end: None,
        copied: None,
    })?;
    match state.mode {
        OverlayMode::ScreenRuler { copied, .. } => copied,
        _ => None,
    }
}

pub fn run_shortcut_guide_overlay() {
    let _ = run_overlay(OverlayMode::ShortcutGuide);
}
