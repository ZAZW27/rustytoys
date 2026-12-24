pub mod hotkeys;
pub mod locksmith;
pub mod ocr;
pub mod picker_overlay;
pub mod screen;
pub mod spotlight;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenPoint {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl ScreenRect {
    pub fn from_points(a: ScreenPoint, b: ScreenPoint) -> Self {
        let x1 = a.x.min(b.x);
        let y1 = a.y.min(b.y);
        let x2 = a.x.max(b.x);
        let y2 = a.y.max(b.y);
        Self {
            x: x1,
            y: y1,
            width: (x2 - x1).max(1),
            height: (y2 - y1).max(1),
        }
    }
}

#[derive(Debug, Clone)]
pub struct CapturedRgba {
    pub width: u32,
    pub height: u32,
    /// BGRA8 pixel buffer (top-down) — directly compatible with WinRT SoftwareBitmap & GDI.
    pub bgra: Vec<u8>,
}

impl CapturedRgba {
    pub fn pixel_rgb(&self, x: u32, y: u32) -> [u8; 3] {
        let idx = ((y * self.width + x) * 4) as usize;
        if idx + 2 < self.bgra.len() {
            [self.bgra[idx + 2], self.bgra[idx + 1], self.bgra[idx]]
        } else {
            [0, 0, 0]
        }
    }
}
