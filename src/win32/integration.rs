use std::path::{Path, PathBuf};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW,
};
use windows::core::PCWSTR;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VAL: &str = "RustyToys";

const LOCKSMITH_KEYS: [&str; 3] = [
    r"Software\Classes\*\shell\RustyToysLocksmith",
    r"Software\Classes\Directory\shell\RustyToysLocksmith",
    r"Software\Classes\Directory\Background\shell\RustyToysLocksmith",
];

const RESIZER_KEYS: [&str; 5] = [
    r"Software\Classes\SystemFileAssociations\.png\shell\RustyToysResizer",
    r"Software\Classes\SystemFileAssociations\.jpg\shell\RustyToysResizer",
    r"Software\Classes\SystemFileAssociations\.jpeg\shell\RustyToysResizer",
    r"Software\Classes\SystemFileAssociations\.webp\shell\RustyToysResizer",
    r"Software\Classes\SystemFileAssociations\.bmp\shell\RustyToysResizer",
];

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn sibling_exe_paths() -> Result<(PathBuf, PathBuf), String> {
    let curr = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = curr.parent().ok_or("Missing executable parent dir")?;
    Ok((dir.join("rustytoysd.exe"), dir.join("rustytoys.exe")))
}

pub fn is_startup_enabled() -> bool {
    let sub = to_wide_null(RUN_KEY);
    let val = to_wide_null(RUN_VAL);
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), 0, KEY_READ, &mut hkey).is_err() {
            return false;
        }
        let mut cb: u32 = 0;
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(val.as_ptr()),
            None,
            None,
            None,
            Some(&mut cb),
        )
        .is_ok()
            && cb > 2;
        let _ = RegCloseKey(hkey);
        ok
    }
}

pub fn set_startup_enabled(enable: bool, daemon_exe: &Path) -> Result<(), String> {
    let sub = to_wide_null(RUN_KEY);
    let val = to_wide_null(RUN_VAL);
    unsafe {
        let mut hkey = HKEY::default();
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            0,
            KEY_READ | KEY_WRITE,
            &mut hkey,
        )
        .ok()
        .map_err(|e| format!("Failed opening HKCU Run key: {e}"))?;

        let res = if enable {
            let cmd = format!("\"{}\"", daemon_exe.display());
            let w = to_wide_null(&cmd);
            let bytes = std::slice::from_raw_parts(w.as_ptr() as *const u8, w.len() * 2);
            RegSetValueExW(hkey, PCWSTR(val.as_ptr()), 0, REG_SZ, Some(bytes))
                .ok()
                .map_err(|e| format!("Failed setting Startup entry: {e}"))
        } else {
            let _ = RegDeleteValueW(hkey, PCWSTR(val.as_ptr()));
            Ok(())
        };
        let _ = RegCloseKey(hkey);
        res
    }
}

pub fn is_context_menu_enabled() -> bool {
    let sub = to_wide_null(LOCKSMITH_KEYS[0]);
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), 0, KEY_READ, &mut hkey).is_ok() {
            let _ = RegCloseKey(hkey);
            true
        } else {
            false
        }
    }
}

unsafe fn write_reg_sz(hkey: HKEY, name: Option<&str>, value: &str) -> Result<(), String> {
    unsafe {
        let name_w = name.map(to_wide_null);
        let name_ptr = name_w
            .as_ref()
            .map(|v| PCWSTR(v.as_ptr()))
            .unwrap_or(PCWSTR::null());
        let val_w = to_wide_null(value);
        let bytes = std::slice::from_raw_parts(val_w.as_ptr() as *const u8, val_w.len() * 2);
        RegSetValueExW(hkey, name_ptr, 0, REG_SZ, Some(bytes))
            .ok()
            .map_err(|e| e.to_string())
    }
}

unsafe fn register_verb(
    base_key: &str,
    menu_title: &str,
    icon_exe: &Path,
    command_line: &str,
) -> Result<(), String> {
    unsafe {
        let base_w = to_wide_null(base_key);
        let mut hkey = HKEY::default();
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(base_w.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
        .ok()
        .map_err(|e| format!("RegCreateKeyExW({base_key}) failed: {e}"))?;

        write_reg_sz(hkey, None, menu_title)?;
        let icon_str = format!("\"{}\",0", icon_exe.display());
        write_reg_sz(hkey, Some("Icon"), &icon_str)?;
        let _ = RegCloseKey(hkey);

        let cmd_key = format!(r"{base_key}\command");
        let cmd_w = to_wide_null(&cmd_key);
        let mut hcmd = HKEY::default();
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(cmd_w.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hcmd,
            None,
        )
        .ok()
        .map_err(|e| format!("RegCreateKeyExW({cmd_key}) failed: {e}"))?;
        let r = write_reg_sz(hcmd, None, command_line);
        let _ = RegCloseKey(hcmd);
        r
    }
}

/// Registers or removes per-user File Explorer right-click menu items for File Locksmith & Image Resizer.
pub fn set_context_menu_enabled(enable: bool, gui_exe: &Path) -> Result<(), String> {
    unsafe {
        if enable {
            for (idx, key) in LOCKSMITH_KEYS.iter().enumerate() {
                let arg_placeholder = if idx == 2 { "%V" } else { "%1" };
                let cmd = format!("\"{}\" --locksmith \"{}\"", gui_exe.display(), arg_placeholder);
                register_verb(key, "Unlock with File Locksmith", gui_exe, &cmd)?;
            }
            for key in RESIZER_KEYS {
                let cmd = format!("\"{}\" --resize \"%1\"", gui_exe.display());
                register_verb(key, "Resize with Image Resizer", gui_exe, &cmd)?;
            }
            Ok(())
        } else {
            for key in LOCKSMITH_KEYS.into_iter().chain(RESIZER_KEYS) {
                let w = to_wide_null(key);
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(w.as_ptr()));
            }
            Ok(())
        }
    }
}
