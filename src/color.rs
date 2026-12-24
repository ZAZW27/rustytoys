use serde::{Deserialize, Serialize};

/// All 16 color formats supported by Microsoft PowerToys Color Picker v2.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ColorFormat {
    Hex,
    Rgb,
    Hsl,
    Hsv,
    Cmyk,
    Hsb,
    Hsi,
    Hwb,
    NCol,
    CieXyz,
    CieLab,
    Oklab,
    Oklch,
    Vec4,
    Decimal,
    HexInt,
}

impl ColorFormat {
    pub const ALL: [ColorFormat; 16] = [
        ColorFormat::Hex,
        ColorFormat::Rgb,
        ColorFormat::Hsl,
        ColorFormat::Hsv,
        ColorFormat::Cmyk,
        ColorFormat::Hsb,
        ColorFormat::Hsi,
        ColorFormat::Hwb,
        ColorFormat::NCol,
        ColorFormat::CieXyz,
        ColorFormat::CieLab,
        ColorFormat::Oklab,
        ColorFormat::Oklch,
        ColorFormat::Vec4,
        ColorFormat::Decimal,
        ColorFormat::HexInt,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ColorFormat::Hex => "HEX",
            ColorFormat::Rgb => "RGB",
            ColorFormat::Hsl => "HSL",
            ColorFormat::Hsv => "HSV",
            ColorFormat::Cmyk => "CMYK",
            ColorFormat::Hsb => "HSB",
            ColorFormat::Hsi => "HSI",
            ColorFormat::Hwb => "HWB",
            ColorFormat::NCol => "NCol",
            ColorFormat::CieXyz => "CIEXYZ",
            ColorFormat::CieLab => "CIELAB",
            ColorFormat::Oklab => "Oklab",
            ColorFormat::Oklch => "Oklch",
            ColorFormat::Vec4 => "VEC4",
            ColorFormat::Decimal => "Decimal",
            ColorFormat::HexInt => "HEX Int",
        }
    }

    pub fn default_enabled(self) -> bool {
        matches!(self, ColorFormat::Hex | ColorFormat::Rgb | ColorFormat::Hsl)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hsl {
    pub h: f32, // 0..360
    pub s: f32, // 0..100
    pub l: f32, // 0..100
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hsv {
    pub h: f32, // 0..360
    pub s: f32, // 0..100
    pub v: f32, // 0..100
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cmyk {
    pub c: f32,
    pub m: f32,
    pub y: f32,
    pub k: f32,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub const fn from_array([r, g, b]: [u8; 3]) -> Self {
        Self { r, g, b }
    }

    pub const fn to_array(self) -> [u8; 3] {
        [self.r, self.g, self.b]
    }

    /// Parses PowerToys `colorHistory.json` entry `"255|R|G|B"`.
    pub fn from_powertoys_pipe(s: &str) -> Option<Self> {
        let mut parts = s.trim().split('|');
        let _a: u8 = parts.next()?.parse().ok()?;
        let r: u8 = parts.next()?.parse().ok()?;
        let g: u8 = parts.next()?.parse().ok()?;
        let b: u8 = parts.next()?.parse().ok()?;
        Some(Self { r, g, b })
    }

    pub fn from_hex(input: &str) -> Option<Self> {
        let hex = input.trim().trim_start_matches('#').trim_start_matches("0x");
        if hex.len() != 6 {
            return None;
        }
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some(Self { r, g, b })
    }

    pub fn to_hex_lower_bare(self) -> String {
        format!("{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    pub fn to_hsl(self) -> Hsl {
        let r = self.r as f32 / 255.0;
        let g = self.g as f32 / 255.0;
        let b = self.b as f32 / 255.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let d = max - min;
        let l = (max + min) * 0.5;

        let (h, s) = if d.abs() < f32::EPSILON {
            (0.0, 0.0)
        } else {
            let s = d / (1.0 - (2.0 * l - 1.0).abs());
            let mut h = if (max - r).abs() < f32::EPSILON {
                ((g - b) / d) % 6.0
            } else if (max - g).abs() < f32::EPSILON {
                (b - r) / d + 2.0
            } else {
                (r - g) / d + 4.0
            };
            h *= 60.0;
            if h < 0.0 {
                h += 360.0;
            }
            (h, s)
        };
        Hsl {
            h,
            s: (s * 100.0).clamp(0.0, 100.0),
            l: (l * 100.0).clamp(0.0, 100.0),
        }
    }

    pub fn from_hsl(hsl: Hsl) -> Self {
        let h = hsl.h.rem_euclid(360.0);
        let s = (hsl.s / 100.0).clamp(0.0, 1.0);
        let l = (hsl.l / 100.0).clamp(0.0, 1.0);
        let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
        let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
        let m = l - c * 0.5;
        let (r1, g1, b1) = hue_sector(h, c, x);
        Self {
            r: ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
            g: ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
            b: ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        }
    }

    pub fn to_hsv(self) -> Hsv {
        let r = self.r as f32 / 255.0;
        let g = self.g as f32 / 255.0;
        let b = self.b as f32 / 255.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let d = max - min;
        let h = if d.abs() < f32::EPSILON {
            0.0
        } else {
            let mut h = if (max - r).abs() < f32::EPSILON {
                ((g - b) / d) % 6.0
            } else if (max - g).abs() < f32::EPSILON {
                (b - r) / d + 2.0
            } else {
                (r - g) / d + 4.0
            };
            h *= 60.0;
            if h < 0.0 {
                h += 360.0;
            }
            h
        };
        let s = if max.abs() < f32::EPSILON { 0.0 } else { d / max };
        Hsv {
            h,
            s: (s * 100.0).clamp(0.0, 100.0),
            v: (max * 100.0).clamp(0.0, 100.0),
        }
    }

    pub fn from_hsv(hsv: Hsv) -> Self {
        let h = hsv.h.rem_euclid(360.0);
        let s = (hsv.s / 100.0).clamp(0.0, 1.0);
        let v = (hsv.v / 100.0).clamp(0.0, 1.0);
        let c = v * s;
        let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
        let m = v - c;
        let (r1, g1, b1) = hue_sector(h, c, x);
        Self {
            r: ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
            g: ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
            b: ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        }
    }

    pub fn to_cmyk(self) -> Cmyk {
        let r = self.r as f32 / 255.0;
        let g = self.g as f32 / 255.0;
        let b = self.b as f32 / 255.0;
        let k = 1.0 - r.max(g).max(b);
        if (1.0 - k).abs() < f32::EPSILON {
            return Cmyk { c: 0.0, m: 0.0, y: 0.0, k: 100.0 };
        }
        let d = 1.0 - k;
        Cmyk {
            c: ((1.0 - r - k) / d * 100.0).clamp(0.0, 100.0),
            m: ((1.0 - g - k) / d * 100.0).clamp(0.0, 100.0),
            y: ((1.0 - b - k) / d * 100.0).clamp(0.0, 100.0),
            k: (k * 100.0).clamp(0.0, 100.0),
        }
    }

    fn linear_rgb(self) -> (f32, f32, f32) {
        fn to_lin(c: u8) -> f32 {
            let v = c as f32 / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        }
        (to_lin(self.r), to_lin(self.g), to_lin(self.b))
    }

    pub fn to_xyz(self) -> (f32, f32, f32) {
        let (r, g, b) = self.linear_rgb();
        let x = r * 0.4124564 + g * 0.3575761 + b * 0.1804375;
        let y = r * 0.2126729 + g * 0.7151522 + b * 0.0721750;
        let z = r * 0.0193339 + g * 0.1191920 + b * 0.9503041;
        (x * 100.0, y * 100.0, z * 100.0)
    }

    pub fn to_cielab(self) -> (f32, f32, f32) {
        let (x, y, z) = self.to_xyz();
        fn f(t: f32) -> f32 {
            let d = 6.0 / 29.0;
            if t > d * d * d {
                t.cbrt()
            } else {
                t / (3.0 * d * d) + 4.0 / 29.0
            }
        }
        let fx = f(x / 95.047);
        let fy = f(y / 100.000);
        let fz = f(z / 108.883);
        (116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz))
    }

    pub fn to_oklab(self) -> (f32, f32, f32) {
        let (r, g, b) = self.linear_rgb();
        let l = (0.41222146 * r + 0.53633255 * g + 0.051445995 * b).cbrt();
        let m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
        let s = (0.08830246 * r + 0.28171885 * g + 0.6299787 * b).cbrt();
        (
            0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
            1.9779985 * l - 2.4285922 * m + 0.4505937 * s,
            0.025904037 * l + 0.78277177 * m - 0.80867577 * s,
        )
    }

    pub fn format(self, fmt: ColorFormat, hex_with_hash: bool) -> String {
        match fmt {
            ColorFormat::Hex => {
                if hex_with_hash {
                    self.to_hex()
                } else {
                    self.to_hex_lower_bare()
                }
            }
            ColorFormat::Rgb => format!("rgb({}, {}, {})", self.r, self.g, self.b),
            ColorFormat::Hsl => {
                let c = self.to_hsl();
                format!("hsl({}, {}%, {}%)", c.h.round() as i32, c.s.round() as i32, c.l.round() as i32)
            }
            ColorFormat::Hsv => {
                let c = self.to_hsv();
                format!("hsv({}, {}%, {}%)", c.h.round() as i32, c.s.round() as i32, c.v.round() as i32)
            }
            ColorFormat::Hsb => {
                let c = self.to_hsv();
                format!("hsb({}, {}%, {}%)", c.h.round() as i32, c.s.round() as i32, c.v.round() as i32)
            }
            ColorFormat::Cmyk => {
                let c = self.to_cmyk();
                format!(
                    "cmyk({}%, {}%, {}%, {}%)",
                    c.c.round() as i32,
                    c.m.round() as i32,
                    c.y.round() as i32,
                    c.k.round() as i32
                )
            }
            ColorFormat::Hsi => {
                let hsv = self.to_hsv();
                let i = ((self.r as f32 + self.g as f32 + self.b as f32) / (3.0 * 255.0) * 100.0).round() as i32;
                let min_c = self.r.min(self.g).min(self.b) as f32 / 255.0;
                let sum = (self.r as f32 + self.g as f32 + self.b as f32) / 255.0;
                let s = if sum < f32::EPSILON { 0 } else { ((1.0 - 3.0 * min_c / sum) * 100.0).round() as i32 };
                format!("hsi({}, {}%, {}%)", hsv.h.round() as i32, s.clamp(0, 100), i)
            }
            ColorFormat::Hwb => {
                let hsv = self.to_hsv();
                let w = (self.r.min(self.g).min(self.b) as f32 / 255.0 * 100.0).round() as i32;
                let b = ((1.0 - self.r.max(self.g).max(self.b) as f32 / 255.0) * 100.0).round() as i32;
                format!("hwb({}, {}%, {}%)", hsv.h.round() as i32, w, b)
            }
            ColorFormat::NCol => {
                let hsv = self.to_hsv();
                let w = (self.r.min(self.g).min(self.b) as f32 / 255.0 * 100.0).round() as i32;
                let b = ((1.0 - self.r.max(self.g).max(self.b) as f32 / 255.0) * 100.0).round() as i32;
                let letters = ['R', 'Y', 'G', 'C', 'B', 'M'];
                let sector = ((hsv.h / 60.0).floor() as usize) % 6;
                let pct = (((hsv.h % 60.0) / 60.0) * 100.0).round() as i32;
                format!("{}{}, {}%, {}%", letters[sector], pct, w, b)
            }
            ColorFormat::CieXyz => {
                let (x, y, z) = self.to_xyz();
                format!("XYZ({:.2}, {:.2}, {:.2})", x, y, z)
            }
            ColorFormat::CieLab => {
                let (l, a, b) = self.to_cielab();
                format!("CIELab({:.2}, {:.2}, {:.2})", l, a, b)
            }
            ColorFormat::Oklab => {
                let (l, a, b) = self.to_oklab();
                format!("oklab({:.3}, {:.3}, {:.3})", l, a, b)
            }
            ColorFormat::Oklch => {
                let (l, a, b) = self.to_oklab();
                let c = (a * a + b * b).sqrt();
                let mut h = b.atan2(a).to_degrees();
                if h < 0.0 {
                    h += 360.0;
                }
                format!("oklch({:.3} {:.3} {:.1})", l, c, h)
            }
            ColorFormat::Vec4 => format!(
                "({:.3}f, {:.3}f, {:.3}f, 1f)",
                self.r as f32 / 255.0,
                self.g as f32 / 255.0,
                self.b as f32 / 255.0
            ),
            ColorFormat::Decimal => {
                let dec = ((self.r as u32) << 16) | ((self.g as u32) << 8) | (self.b as u32);
                format!("{dec}")
            }
            ColorFormat::HexInt => format!("0xFF{:02X}{:02X}{:02X}", self.r, self.g, self.b),
        }
    }

    /// PowerToys ColorPickerUI 6-shade tonal strip around the selected color.
    pub fn shades_6(self) -> [Rgb; 6] {
        let base = self.to_hsl();
        let deltas = [26.0, 14.0, 0.0, -10.0, -20.0, -30.0];
        deltas.map(|dl| {
            if dl == 0.0 {
                self
            } else {
                Rgb::from_hsl(Hsl {
                    h: base.h,
                    s: base.s,
                    l: (base.l + dl).clamp(3.0, 97.0),
                })
            }
        })
    }

    pub fn prefers_dark_text(self) -> bool {
        let lum = 0.2126 * (self.r as f32) + 0.7152 * (self.g as f32) + 0.0722 * (self.b as f32);
        lum > 145.0
    }
}

fn hue_sector(h: f32, c: f32, x: f32) -> (f32, f32, f32) {
    match h {
        h if h < 60.0 => (c, x, 0.0),
        h if h < 120.0 => (x, c, 0.0),
        h if h < 180.0 => (0.0, c, x),
        h if h < 240.0 => (0.0, x, c),
        h if h < 300.0 => (x, 0.0, c),
        _ => (c, 0.0, x),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_powertoys_pipe_history_entry() {
        assert_eq!(
            Rgb::from_powertoys_pipe("255|41|158|222"),
            Some(Rgb::new(41, 158, 222))
        );
    }

    #[test]
    fn all_16_formats_produce_non_empty_output() {
        let c = Rgb::new(41, 158, 222);
        for fmt in ColorFormat::ALL {
            assert!(!c.format(fmt, true).is_empty());
        }
        assert_eq!(c.format(ColorFormat::HexInt, true), "0xFF299EDE");
    }

    #[test]
    fn hsv_and_hsl_roundtrip() {
        let c = Rgb::new(244, 147, 90);
        let a = Rgb::from_hsv(c.to_hsv());
        let b = Rgb::from_hsl(c.to_hsl());
        assert!((c.r as i16 - a.r as i16).abs() <= 1);
        assert!((c.g as i16 - b.g as i16).abs() <= 1);
    }
}
