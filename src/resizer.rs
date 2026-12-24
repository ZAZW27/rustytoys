use image::imageops::FilterType;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizePreset {
    Small,  // 854 x 480
    Medium, // 1366 x 768
    Large,  // 1920 x 1080
    Phone,  // 320 x 568
    Custom,
}

impl ResizePreset {
    pub const ALL: [ResizePreset; 5] = [
        ResizePreset::Small,
        ResizePreset::Medium,
        ResizePreset::Large,
        ResizePreset::Phone,
        ResizePreset::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ResizePreset::Small => "Small (854 x 480)",
            ResizePreset::Medium => "Medium (1366 x 768)",
            ResizePreset::Large => "Large (1920 x 1080)",
            ResizePreset::Phone => "Phone (320 x 568)",
            ResizePreset::Custom => "Custom",
        }
    }

    pub fn suffix(self) -> &'static str {
        match self {
            ResizePreset::Small => "small",
            ResizePreset::Medium => "medium",
            ResizePreset::Large => "large",
            ResizePreset::Phone => "phone",
            ResizePreset::Custom => "custom",
        }
    }

    pub fn dimensions(self) -> Option<(u32, u32)> {
        match self {
            ResizePreset::Small => Some((854, 480)),
            ResizePreset::Medium => Some((1366, 768)),
            ResizePreset::Large => Some((1920, 1080)),
            ResizePreset::Phone => Some((320, 568)),
            ResizePreset::Custom => None,
        }
    }
}

/// Pure function computing aspect-preserving fit dimensions inside `(max_w, max_h)`.
pub fn compute_target_dimensions(
    src_w: u32,
    src_h: u32,
    max_w: u32,
    max_h: u32,
    keep_aspect: bool,
) -> (u32, u32) {
    if src_w == 0 || src_h == 0 || max_w == 0 || max_h == 0 {
        return (src_w.max(1), src_h.max(1));
    }
    if !keep_aspect {
        return (max_w, max_h);
    }
    let scale = (max_w as f64 / src_w as f64).min(max_h as f64 / src_h as f64);
    let w = ((src_w as f64) * scale).round().max(1.0) as u32;
    let h = ((src_h as f64) * scale).round().max(1.0) as u32;
    (w, h)
}

/// Pure function producing the resized sibling output path (never overwrites original).
pub fn output_path_for(input: &Path, suffix: &str) -> PathBuf {
    let stem = input
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "image".into());
    let ext = input
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_else(|| "png".into());
    let file_name = format!("{stem}_{suffix}.{ext}");
    input.with_file_name(file_name)
}

pub fn resize_batch(
    files: &[PathBuf],
    max_w: u32,
    max_h: u32,
    keep_aspect: bool,
    suffix: &str,
) -> Vec<Result<PathBuf, String>> {
    files
        .iter()
        .map(|path| {
            let img = image::open(path)
                .map_err(|e| format!("{}: open failed ({e})", path.display()))?;
            let (tw, th) =
                compute_target_dimensions(img.width(), img.height(), max_w, max_h, keep_aspect);
            let resized = img.resize_exact(tw, th, FilterType::Lanczos3);
            let out = output_path_for(path, suffix);
            resized
                .save(&out)
                .map_err(|e| format!("{}: save failed ({e})", out.display()))?;
            Ok(out)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aspect_fit_preserves_ratio() {
        assert_eq!(compute_target_dimensions(3840, 2160, 1920, 1080, true), (1920, 1080));
        assert_eq!(compute_target_dimensions(1000, 500, 500, 500, true), (500, 250));
        assert_eq!(compute_target_dimensions(1000, 500, 500, 500, false), (500, 500));
    }

    #[test]
    fn output_path_appends_suffix_safely() {
        let p = Path::new("D:/photos/hero.png");
        assert_eq!(output_path_for(p, "medium"), PathBuf::from("D:/photos/hero_medium.png"));
    }
}
