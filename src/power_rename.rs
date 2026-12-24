use regex::RegexBuilder;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenameScope {
    FilenameAndExtension,
    FilenameOnly,
    ExtensionOnly,
}

impl RenameScope {
    pub const ALL: [RenameScope; 3] = [
        RenameScope::FilenameAndExtension,
        RenameScope::FilenameOnly,
        RenameScope::ExtensionOnly,
    ];

    pub fn label(self) -> &'static str {
        match self {
            RenameScope::FilenameAndExtension => "Filename + extension",
            RenameScope::FilenameOnly => "Filename only",
            RenameScope::ExtensionOnly => "Extension only",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseTransform {
    None,
    Lowercase,
    Uppercase,
    TitleCase,
}

impl CaseTransform {
    pub const ALL: [CaseTransform; 4] = [
        CaseTransform::None,
        CaseTransform::Lowercase,
        CaseTransform::Uppercase,
        CaseTransform::TitleCase,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CaseTransform::None => "None",
            CaseTransform::Lowercase => "lowercase",
            CaseTransform::Uppercase => "UPPERCASE",
            CaseTransform::TitleCase => "Title Case",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PowerRenameOptions {
    pub search: String,
    pub replace: String,
    pub use_regex: bool,
    pub match_all: bool,
    pub case_sensitive: bool,
    pub scope: RenameScope,
    pub enumerate: bool,
    pub case_transform: CaseTransform,
}

impl Default for PowerRenameOptions {
    fn default() -> Self {
        Self {
            search: String::new(),
            replace: String::new(),
            use_regex: false,
            match_all: true,
            case_sensitive: false,
            scope: RenameScope::FilenameOnly,
            enumerate: false,
            case_transform: CaseTransform::None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenamePlan {
    pub original: PathBuf,
    pub renamed: PathBuf,
    pub changed: bool,
}

fn transform_case(s: &str, mode: CaseTransform) -> String {
    match mode {
        CaseTransform::None => s.to_string(),
        CaseTransform::Lowercase => s.to_lowercase(),
        CaseTransform::Uppercase => s.to_uppercase(),
        CaseTransform::TitleCase => s
            .split_inclusive(|c: char| !c.is_alphanumeric())
            .map(|word| {
                let mut chars = word.chars();
                match chars.next() {
                    None => String::new(),
                    Some(first) => {
                        first.to_uppercase().collect::<String>()
                            + &chars.as_str().to_lowercase()
                    }
                }
            })
            .collect(),
    }
}

pub fn preview_renames(
    files: &[PathBuf],
    opts: &PowerRenameOptions,
) -> Result<Vec<RenamePlan>, String> {
    if opts.search.is_empty() && opts.case_transform == CaseTransform::None {
        return Ok(files
            .iter()
            .map(|p| RenamePlan {
                original: p.clone(),
                renamed: p.clone(),
                changed: false,
            })
            .collect());
    }

    let pattern = if opts.use_regex {
        opts.search.clone()
    } else {
        regex::escape(&opts.search)
    };

    let compiled = if opts.search.is_empty() {
        None
    } else {
        Some(
            RegexBuilder::new(&pattern)
                .case_insensitive(!opts.case_sensitive)
                .build()
                .map_err(|e| format!("Invalid regex: {e}"))?,
        )
    };

    let mut match_index = 1usize;
    let mut plans = Vec::with_capacity(files.len());

    for path in files {
        let Some(file_name) = path.file_name().map(|f| f.to_string_lossy().into_owned()) else {
            continue;
        };
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().into_owned());

        let apply_part = |part: &str| -> String {
            let replaced = if let Some(ref re) = compiled {
                if opts.match_all {
                    re.replace_all(part, opts.replace.as_str()).into_owned()
                } else {
                    re.replace(part, opts.replace.as_str()).into_owned()
                }
            } else {
                part.to_string()
            };
            transform_case(&replaced, opts.case_transform)
        };

        let mut new_name = match (opts.scope, ext) {
            (RenameScope::FilenameAndExtension, _) => apply_part(&file_name),
            (RenameScope::FilenameOnly, Some(e)) => format!("{}.{e}", apply_part(&stem)),
            (RenameScope::FilenameOnly, None) => apply_part(&stem),
            (RenameScope::ExtensionOnly, Some(e)) => format!("{stem}.{}", apply_part(&e)),
            (RenameScope::ExtensionOnly, None) => file_name.clone(),
        };

        let mut changed = new_name != file_name;
        if changed && opts.enumerate {
            let p_tmp = PathBuf::from(&new_name);
            let s = p_tmp
                .file_stem()
                .map(|v| v.to_string_lossy().into_owned())
                .unwrap_or(new_name.clone());
            new_name = match p_tmp.extension() {
                Some(e) => format!("{s} ({match_index}).{}", e.to_string_lossy()),
                None => format!("{s} ({match_index})"),
            };
            match_index += 1;
            changed = new_name != file_name;
        }

        let renamed = path.with_file_name(&new_name);
        plans.push(RenamePlan {
            original: path.clone(),
            renamed,
            changed,
        });
    }

    Ok(plans)
}

pub fn apply_renames(plans: &[RenamePlan]) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let mut applied = Vec::new();
    for plan in plans.iter().filter(|p| p.changed) {
        fs::rename(&plan.original, &plan.renamed).map_err(|e| {
            format!(
                "Failed renaming {} -> {}: {e}",
                plan.original.display(),
                plan.renamed.display()
            )
        })?;
        applied.push((plan.original.clone(), plan.renamed.clone()));
    }
    Ok(applied)
}

pub fn undo_renames(applied: &[(PathBuf, PathBuf)]) -> Result<usize, String> {
    let mut count = 0usize;
    for (orig, curr) in applied.iter().rev() {
        fs::rename(curr, orig)
            .map_err(|e| format!("Undo failed {} -> {}: {e}", curr.display(), orig.display()))?;
        count += 1;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_rename_regex_and_enumeration() {
        let files = vec![
            PathBuf::from("D:/tmp/IMG_001.PNG"),
            PathBuf::from("D:/tmp/IMG_002.PNG"),
        ];
        let opts = PowerRenameOptions {
            search: r"IMG_\d+".into(),
            replace: "photo".into(),
            use_regex: true,
            match_all: true,
            case_sensitive: false,
            scope: RenameScope::FilenameOnly,
            enumerate: true,
            case_transform: CaseTransform::None,
        };
        let plans = preview_renames(&files, &opts).unwrap();
        assert_eq!(plans[0].renamed, PathBuf::from("D:/tmp/photo (1).PNG"));
        assert_eq!(plans[1].renamed, PathBuf::from("D:/tmp/photo (2).PNG"));
    }
}
