use crate::win32::{CapturedRgba, ScreenPoint, ScreenRect};
use std::ffi::c_void;
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN,
};

pub fn virtual_screen_rect() -> ScreenRect {
    unsafe {
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if w > 0 && h > 0 {
            ScreenRect {
                x: GetSystemMetrics(SM_XVIRTUALSCREEN),
                y: GetSystemMetrics(SM_YVIRTUALSCREEN),
                width: w,
                height: h,
            }
        } else {
            ScreenRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            }
        }
    }
}

pub fn cursor_pos() -> ScreenPoint {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    ScreenPoint { x: pt.x, y: pt.y }
}

/// Captures a rectangular region of the virtual desktop directly into a top-down BGRA8 DIB section.
pub fn capture_region(rect: ScreenRect) -> Result<CapturedRgba, String> {
    if rect.width <= 0 || rect.height <= 0 {
        return Err("Capture region must have positive dimensions".into());
    }

    unsafe {
        let hdc_screen = GetDC(None);
        if hdc_screen.0.is_null() {
            return Err("GetDC(None) failed".into());
        }
        let release_screen_dc = |dc| {
            let _ = ReleaseDC(None, dc);
        };

        let hdc_mem = CreateCompatibleDC(hdc_screen);
        if hdc_mem.is_invalid() {
            release_screen_dc(hdc_screen);
            return Err("CreateCompatibleDC failed".into());
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: rect.width,
                biHeight: -rect.height, // top-down BGRA8
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits_ptr: *mut c_void = std::ptr::null_mut();
        let hbm = match CreateDIBSection(
            hdc_screen,
            &bmi,
            DIB_RGB_COLORS,
            &mut bits_ptr,
            None,
            0,
        ) {
            Ok(b) if !b.is_invalid() && !bits_ptr.is_null() => b,
            _ => {
                let _ = DeleteDC(hdc_mem);
                release_screen_dc(hdc_screen);
                return Err("CreateDIBSection failed".into());
            }
        };

        let old_obj = SelectObject(hdc_mem, hbm);
        let mut blt_res = BitBlt(
            hdc_mem,
            0,
            0,
            rect.width,
            rect.height,
            hdc_screen,
            rect.x,
            rect.y,
            SRCCOPY | CAPTUREBLT,
        );
        if blt_res.is_err() {
            blt_res = BitBlt(
                hdc_mem,
                0,
                0,
                rect.width,
                rect.height,
                hdc_screen,
                rect.x,
                rect.y,
                SRCCOPY,
            );
        }

        let byte_len = (rect.width as usize) * (rect.height as usize) * 4;
        let mut bgra = vec![0u8; byte_len];
        if blt_res.is_ok() {
            std::ptr::copy_nonoverlapping(bits_ptr as *const u8, bgra.as_mut_ptr(), byte_len);
        }

        let _ = SelectObject(hdc_mem, old_obj);
        let _ = DeleteObject(hbm);
        let _ = DeleteDC(hdc_mem);
        release_screen_dc(hdc_screen);

        blt_res.map_err(|e| format!("Screen BitBlt failed: {e}"))?;

        Ok(CapturedRgba {
            width: rect.width as u32,
            height: rect.height as u32,
            bgra,
        })
    }
}
