use crate::config::ColorFormat;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    pub c: f32, // 0..100
    pub m: f32, // 0..100
    pub y: f32, // 0..100
    pub k: f32, // 0..100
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

    pub fn from_hex(input: &str) -> Option<Self> {
        let hex = input.trim().trim_start_matches('#');
        if hex.len() != 6 {
            return None;
        }
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some(Self { r, g, b })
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

        let (r1, g1, b1) = match h {
            h if h < 60.0 => (c, x, 0.0),
            h if h < 120.0 => (x, c, 0.0),
            h if h < 180.0 => (0.0, c, x),
            h if h < 240.0 => (0.0, x, c),
            h if h < 300.0 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };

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

        let (r1, g1, b1) = match h {
            h if h < 60.0 => (c, x, 0.0),
            h if h < 120.0 => (x, c, 0.0),
            h if h < 180.0 => (0.0, c, x),
            h if h < 240.0 => (0.0, x, c),
            h if h < 300.0 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };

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
            return Cmyk {
                c: 0.0,
                m: 0.0,
                y: 0.0,
                k: 100.0,
            };
        }
        let denom = 1.0 - k;
        Cmyk {
            c: ((1.0 - r - k) / denom * 100.0).clamp(0.0, 100.0),
            m: ((1.0 - g - k) / denom * 100.0).clamp(0.0, 100.0),
            y: ((1.0 - b - k) / denom * 100.0).clamp(0.0, 100.0),
            k: (k * 100.0).clamp(0.0, 100.0),
        }
    }

    pub fn format(self, fmt: ColorFormat) -> String {
        match fmt {
            ColorFormat::Hex => self.to_hex(),
            ColorFormat::Rgb => format!("rgb({}, {}, {})", self.r, self.g, self.b),
            ColorFormat::Hsl => {
                let hsl = self.to_hsl();
                format!(
                    "hsl({}, {}%, {}%)",
                    hsl.h.round() as u32,
                    hsl.s.round() as u32,
                    hsl.l.round() as u32
                )
            }
            ColorFormat::Hsv => {
                let hsv = self.to_hsv();
                format!(
                    "hsv({}, {}%, {}%)",
                    hsv.h.round() as u32,
                    hsv.s.round() as u32,
                    hsv.v.round() as u32
                )
            }
            ColorFormat::Cmyk => {
                let cmyk = self.to_cmyk();
                format!(
                    "cmyk({}%, {}%, {}%, {}%)",
                    cmyk.c.round() as u32,
                    cmyk.m.round() as u32,
                    cmyk.y.round() as u32,
                    cmyk.k.round() as u32
                )
            }
        }
    }

    /// PowerToys-style 5-shade tonal strip: 2 lighter, base in center, 2 darker.
    pub fn shades(self) -> [Rgb; 5] {
        let base = self.to_hsl();
        let deltas = [22.0, 11.0, 0.0, -11.0, -22.0];
        deltas.map(|dl| {
            if dl == 0.0 {
                self
            } else {
                Rgb::from_hsl(Hsl {
                    h: base.h,
                    s: base.s,
                    l: (base.l + dl).clamp(4.0, 96.0),
                })
            }
        })
    }

    /// Returns true if dark text has better contrast on top of this color.
    pub fn prefers_dark_text(self) -> bool {
        let lum = 0.2126 * (self.r as f32) + 0.7152 * (self.g as f32) + 0.0722 * (self.b as f32);
        lum > 145.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_roundtrip() {
        let c = Rgb::from_hex("#0078D4").unwrap();
        assert_eq!(c, Rgb::new(0, 120, 212));
        assert_eq!(c.to_hex(), "#0078D4");
    }

    #[test]
    fn hsl_and_hsv_roundtrip() {
        let c = Rgb::new(46, 204, 113);
        let back_hsl = Rgb::from_hsl(c.to_hsl());
        let back_hsv = Rgb::from_hsv(c.to_hsv());
        assert!((c.r as i16 - back_hsl.r as i16).abs() <= 1);
        assert!((c.g as i16 - back_hsl.g as i16).abs() <= 1);
        assert!((c.b as i16 - back_hsl.b as i16).abs() <= 1);
        assert!((c.r as i16 - back_hsv.r as i16).abs() <= 1);
        assert!((c.g as i16 - back_hsv.g as i16).abs() <= 1);
        assert!((c.b as i16 - back_hsv.b as i16).abs() <= 1);
    }

    #[test]
    fn shades_keep_center_exact() {
        let c = Rgb::new(0, 120, 212);
        let s = c.shades();
        assert_eq!(s[2], c);
        assert!(s[0].to_hsl().l > s[2].to_hsl().l);
        assert!(s[4].to_hsl().l < s[2].to_hsl().l);
    }
}
