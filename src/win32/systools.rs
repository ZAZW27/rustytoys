use crate::config::AwakeMode;
use std::ffi::c_void;
use std::fs;
use std::path::Path;
use windows::Win32::Foundation::{ HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DwmSetWindowAttribute};
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_DWORD, RegCloseKey, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_CONTROL, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetForegroundWindow, GetWindowLongW, GetWindowTextW, HWND_NOTOPMOST, HWND_TOPMOST,
    SMTO_ABORTIFHUNG, SWP_NOMOVE, SWP_NOSIZE, SendMessageTimeoutW, SetWindowPos, WM_SETTINGCHANGE,
    WS_EX_TOPMOST,
};
use windows::core::PCWSTR;

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBeep(utype: u32) -> i32;
}

const DWMWA_COLOR_DEFAULT_U32: u32 = 0xFFFFFFFF;

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// PowerToys Always On Top:
/// Toggles `WS_EX_TOPMOST` on the active foreground window + applies Windows 11 DWM border tint.
pub fn toggle_always_on_top(
    tint_border: bool,
    border_rgb: [u8; 3],
    play_sound: bool,
) -> Result<(String, bool), String> {
    unsafe {
        let hwnd: HWND = GetForegroundWindow();
        if hwnd.0.is_null() {
            return Err("No active foreground window".into());
        }

        let mut title_buf = [0u16; 256];
        let len = GetWindowTextW(hwnd, &mut title_buf);
        let title = if len > 0 {
            String::from_utf16_lossy(&title_buf[..len as usize])
        } else {
            format!("Window {:?}", hwnd.0)
        };

        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let was_topmost = (ex_style & WS_EX_TOPMOST.0) != 0;
        let now_topmost = !was_topmost;

        let insert_after = if now_topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
        SetWindowPos(hwnd, insert_after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE)
            .map_err(|e| format!("SetWindowPos failed (target may be elevated): {e}"))?;

        // Tint Win11 DWM border cleanly (zero extra overlay process needed!)
        let color_val: u32 = if now_topmost && tint_border {
            (border_rgb[0] as u32) | ((border_rgb[1] as u32) << 8) | ((border_rgb[2] as u32) << 16)
        } else {
            DWMWA_COLOR_DEFAULT_U32
        };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &color_val as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );

        if play_sound {
            let _ = MessageBeep(0);
        }

        Ok((title, now_topmost))
    }
}

/// PowerToys Awake: configures thread/process power request so Windows won't sleep.
pub fn apply_awake_state(mode: AwakeMode, keep_display_on: bool) {
    unsafe {
        let mut flags = ES_CONTINUOUS;
        if !matches!(mode, AwakeMode::Off) {
            flags |= ES_SYSTEM_REQUIRED;
            if keep_display_on {
                flags |= ES_DISPLAY_REQUIRED;
            }
        }
        let _ = SetThreadExecutionState(flags);
    }
}

/// PowerToys Light Switch: toggles Windows 11 Light / Dark theme for System & Apps.
pub fn toggle_windows_light_dark() -> Result<bool, String> {
    let subkey = to_wide_null("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let val_apps = to_wide_null("AppsUseLightTheme");
    let val_sys = to_wide_null("SystemUsesLightTheme");

    unsafe {
        let mut hkey = Default::default();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ | KEY_SET_VALUE,
            &mut hkey,
        );
        if status.is_err() {
            return Err("Failed to open Personalize registry key".into());
        }

        let mut current: u32 = 0;
        let mut cb = std::mem::size_of::<u32>() as u32;
        let _ = RegQueryValueExW(
            hkey,
            PCWSTR(val_apps.as_ptr()),
            None,
            None,
            Some(&mut current as *mut u32 as *mut u8),
            Some(&mut cb),
        );

        let next_light: u32 = if current == 0 { 1 } else { 0 };
        let bytes = std::slice::from_raw_parts(
            &next_light as *const u32 as *const u8,
            std::mem::size_of::<u32>(),
        );
        let _ = RegSetValueExW(hkey, PCWSTR(val_apps.as_ptr()), 0, REG_DWORD, Some(bytes));
        let _ = RegSetValueExW(hkey, PCWSTR(val_sys.as_ptr()), 0, REG_DWORD, Some(bytes));
        let _ = RegCloseKey(hkey);

        // Broadcast theme change so taskbar & apps update immediately
        let param = to_wide_null("ImmersiveColorSet");
        let mut _res = 0usize;
        let _ = SendMessageTimeoutW(
            HWND(0xFFFF as *mut c_void), // HWND_BROADCAST
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(param.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            250,
            Some(&mut _res),
        );

        Ok(next_light == 1)
    }
}

/// PowerToys Paste as Plain Text (`Win + Ctrl + Alt + V`):
/// Re-writes clipboard text without HTML/RTF formatting and sends `Ctrl+V`.
pub fn paste_as_plain_text() -> Result<(), String> {
    let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    let plain = cb.get_text().map_err(|e| format!("Clipboard has no text: {e}"))?;
    cb.set_text(plain).map_err(|e| e.to_string())?;
    drop(cb);

    std::thread::sleep(std::time::Duration::from_millis(60));
    unsafe {
        let inputs = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT { wVk: VK_CONTROL, ..Default::default() },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT { wVk: VK_V, ..Default::default() },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_V,
                        dwFlags: KEYEVENTF_KEYUP,
                        ..Default::default()
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_CONTROL,
                        dwFlags: KEYEVENTF_KEYUP,
                        ..Default::default()
                    },
                },
            },
        ];
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Hosts File Parser (PowerToys Hosts File Editor model)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostEntry {
    pub enabled: bool,
    pub ip: String,
    pub hosts: String,
    pub comment: String,
}

pub fn parse_hosts_content(raw: &str) -> Vec<HostEntry> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (enabled, body) = if let Some(rest) = trimmed.strip_prefix('#') {
            (false, rest.trim())
        } else {
            (true, trimmed)
        };
        let (main_part, comment) = match body.split_once('#') {
            Some((m, c)) => (m.trim(), c.trim().to_string()),
            None => (body, String::new()),
        };
        let mut tokens = main_part.split_whitespace();
        let Some(ip) = tokens.next() else { continue };
        // Heuristic: first token must look like an IPv4 or IPv6 literal
        if !(ip.contains('.') || ip.contains(':'))
            || !ip.chars().all(|ch| ch.is_ascii_hexdigit() || ch == '.' || ch == ':')
        {
            continue;
        }
        let hosts: Vec<&str> = tokens.collect();
        if hosts.is_empty() {
            continue;
        }
        out.push(HostEntry {
            enabled,
            ip: ip.to_string(),
            hosts: hosts.join(" "),
            comment,
        });
    }
    out
}

pub fn serialize_hosts_entries(entries: &[HostEntry]) -> String {
    let mut lines = vec![
        "# Generated by RustyToys Hosts File Editor".to_string(),
        String::new(),
    ];
    for e in entries {
        let prefix = if e.enabled { "" } else { "# " };
        let suffix = if e.comment.trim().is_empty() {
            String::new()
        } else {
            format!(" # {}", e.comment.trim())
        };
        lines.push(format!("{prefix}{:<18} {}{suffix}", e.ip.trim(), e.hosts.trim()));
    }
    lines.join("\r\n")
}

pub fn read_system_hosts() -> Result<Vec<HostEntry>, String> {
    let path = Path::new(r"C:\Windows\System32\drivers\etc\hosts");
    let raw = fs::read_to_string(path).map_err(|e| format!("Failed reading hosts: {e}"))?;
    Ok(parse_hosts_content(&raw))
}

// ---------------------------------------------------------------------------
// Registry Preview (.reg file parser)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegKeySection {
    pub key_path: String,
    pub values: Vec<(String, String)>,
}

pub fn parse_reg_content(raw: &str) -> Vec<RegKeySection> {
    let mut sections: Vec<RegKeySection> = Vec::new();
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with(';') || t.starts_with("Windows Registry Editor") || t.starts_with("REGEDIT4") {
            continue;
        }
        if t.starts_with('[') && t.ends_with(']') {
            sections.push(RegKeySection {
                key_path: t[1..t.len() - 1].to_string(),
                values: Vec::new(),
            });
        } else if let Some((k, v)) = t.split_once('=') {
            if let Some(sec) = sections.last_mut() {
                let name = k.trim().trim_matches('"');
                let display_name = if name == "@" { "(Default)" } else { name };
                sec.values.push((display_name.to_string(), v.trim().to_string()));
            }
        }
    }
    sections
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_parser_handles_active_and_commented_ip_rows() {
        let sample = "\
# Copyright header
127.0.0.1       localhost # loopback
# 0.0.0.0       telemetry.example.com # blocked
";
        let entries = parse_hosts_content(sample);
        assert_eq!(entries.len(), 2);
        assert!(entries[0].enabled);
        assert_eq!(entries[0].ip, "127.0.0.1");
        assert_eq!(entries[0].hosts, "localhost");
        assert!(!entries[1].enabled);
        assert_eq!(entries[1].hosts, "telemetry.example.com");
    }

    #[test]
    fn reg_parser_extracts_keys_and_values() {
        let reg = "Windows Registry Editor Version 5.00\r\n\r\n[HKEY_CURRENT_USER\\Test]\r\n\"Foo\"=dword:00000001\r\n@=\"Bar\"\r\n";
        let parsed = parse_reg_content(reg);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].key_path, "HKEY_CURRENT_USER\\Test");
        assert_eq!(parsed[0].values.len(), 2);
        assert_eq!(parsed[0].values[0].0, "Foo");
        assert_eq!(parsed[0].values[1].0, "(Default)");
    }
}
