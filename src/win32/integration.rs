use crate::win32::hotkeys::stop_running_daemon;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize, IPersistFile,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::core::{Interface, PCWSTR};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const STARTUP_APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const RUN_VAL: &str = "RustyToys";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\RustyToys";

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

pub fn default_install_dir() -> PathBuf {
    std::env::var("LOCALAPPDATA")
        .map(|p| PathBuf::from(p).join("Programs").join("RustyToys"))
        .unwrap_or_else(|_| PathBuf::from(r"C:\RustyToys"))
}

pub fn start_menu_shortcut_path() -> Option<PathBuf> {
    std::env::var("APPDATA").ok().map(|p| {
        PathBuf::from(p)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("RustyToys.lnk")
    })
}

pub fn desktop_shortcut_path() -> Option<PathBuf> {
    std::env::var("USERPROFILE")
        .ok()
        .map(|p| PathBuf::from(p).join("Desktop").join("RustyToys.lnk"))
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
            let r = RegSetValueExW(hkey, PCWSTR(val.as_ptr()), 0, REG_SZ, Some(bytes))
                .ok()
                .map_err(|e| format!("Failed setting Startup entry: {e}"));
            // Clear any stale Task Manager disabled flag in StartupApproved\Run
            let appr = to_wide_null(STARTUP_APPROVED_KEY);
            let mut happr = HKEY::default();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(appr.as_ptr()),
                0,
                KEY_WRITE,
                &mut happr,
            )
            .is_ok()
            {
                let _ = RegDeleteValueW(happr, PCWSTR(val.as_ptr()));
                let _ = RegCloseKey(happr);
            }
            r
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

unsafe fn write_reg_dword(hkey: HKEY, name: &str, value: u32) -> Result<(), String> {
    unsafe {
        let name_w = to_wide_null(name);
        let bytes = std::slice::from_raw_parts(&value as *const u32 as *const u8, 4);
        RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), 0, REG_DWORD, Some(bytes))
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

/// Creates a native Windows `.lnk` shortcut via COM `IShellLinkW` + `IPersistFile`.
pub fn create_windows_shortcut(
    target_exe: &Path,
    lnk_path: &Path,
    description: &str,
) -> Result<(), String> {
    if let Some(parent) = lnk_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let res = (|| -> Result<(), String> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("CoCreateInstance(ShellLink) failed: {e}"))?;
            let target_w = to_wide_null(&target_exe.to_string_lossy());
            link.SetPath(PCWSTR(target_w.as_ptr()))
                .map_err(|e| e.to_string())?;
            if let Some(dir) = target_exe.parent() {
                let dir_w = to_wide_null(&dir.to_string_lossy());
                let _ = link.SetWorkingDirectory(PCWSTR(dir_w.as_ptr()));
            }
            let desc_w = to_wide_null(description);
            let _ = link.SetDescription(PCWSTR(desc_w.as_ptr()));

            let persist: IPersistFile = link.cast().map_err(|e| e.to_string())?;
            let lnk_w = to_wide_null(&lnk_path.to_string_lossy());
            persist
                .Save(PCWSTR(lnk_w.as_ptr()), true)
                .map_err(|e| format!("IPersistFile::Save failed: {e}"))?;
            Ok(())
        })();
        CoUninitialize();
        res
    }
}

/// Registers RustyToys in Windows Settings -> Apps -> Installed apps (`Add/Remove Programs`).
pub fn register_windows_uninstaller(
    install_dir: &Path,
    gui_exe: &Path,
    uninstaller_exe: &Path,
    estimated_kb: u32,
) -> Result<(), String> {
    let key_w = to_wide_null(UNINSTALL_KEY);
    unsafe {
        let mut hkey = HKEY::default();
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(key_w.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
        .ok()
        .map_err(|e| format!("Failed creating Uninstall registry key: {e}"))?;

        let uninstall_cmd = format!("\"{}\" --uninstall", uninstaller_exe.display());
        let icon_str = format!("\"{}\",0", gui_exe.display());

        let _ = write_reg_sz(hkey, Some("DisplayName"), "RustyToys");
        let _ = write_reg_sz(hkey, Some("DisplayVersion"), env!("CARGO_PKG_VERSION"));
        let _ = write_reg_sz(hkey, Some("Publisher"), "ZAZW27");
        let _ = write_reg_sz(hkey, Some("InstallLocation"), &install_dir.to_string_lossy());
        let _ = write_reg_sz(hkey, Some("DisplayIcon"), &icon_str);
        let _ = write_reg_sz(hkey, Some("UninstallString"), &uninstall_cmd);
        let _ = write_reg_dword(hkey, "NoModify", 1);
        let _ = write_reg_dword(hkey, "NoRepair", 1);
        let _ = write_reg_dword(hkey, "EstimatedSize", estimated_kb);

        let _ = RegCloseKey(hkey);
        Ok(())
    }
}

pub struct InstallOptions {
    pub install_dir: PathBuf,
    pub enable_startup: bool,
    pub enable_context_menu: bool,
    pub create_start_menu: bool,
    pub create_desktop_shortcut: bool,
    pub launch_after_install: bool,
}

/// Performs a complete per-user Windows installation from embedded payload bytes.
pub fn perform_full_install(
    opts: &InstallOptions,
    daemon_bytes: &[u8],
    gui_bytes: &[u8],
) -> Result<String, String> {
    if daemon_bytes.is_empty() || gui_bytes.is_empty() {
        return Err("Installer binary was built without embedded payload (--features bundle-installer)".into());
    }

    // 1. Stop running daemon if upgrading
    let _ = stop_running_daemon();
    thread::sleep(Duration::from_millis(350));

    // 2. Create install directory & write binaries
    fs::create_dir_all(&opts.install_dir)
        .map_err(|e| format!("Failed creating {}: {e}", opts.install_dir.display()))?;

    let daemon_path = opts.install_dir.join("rustytoysd.exe");
    let gui_path = opts.install_dir.join("rustytoys.exe");
    let uninstaller_path = opts.install_dir.join("RustyToys-Uninstall.exe");

    fs::write(&daemon_path, daemon_bytes)
        .map_err(|e| format!("Failed writing rustytoysd.exe (close RustyToys if open): {e}"))?;
    fs::write(&gui_path, gui_bytes)
        .map_err(|e| format!("Failed writing rustytoys.exe (close RustyToys if open): {e}"))?;

    if let Ok(self_exe) = std::env::current_exe() {
        let _ = fs::copy(&self_exe, &uninstaller_path);
    }

    // 3. Register Windows Installed Apps (Add/Remove Programs)
    let size_kb = ((daemon_bytes.len() + gui_bytes.len()) / 1024) as u32;
    register_windows_uninstaller(&opts.install_dir, &gui_path, &uninstaller_path, size_kb)?;

    // 4. Optional Startup, Context Menu, Start Menu, and Desktop shortcuts
    set_startup_enabled(opts.enable_startup, &daemon_path)?;
    set_context_menu_enabled(opts.enable_context_menu, &gui_path)?;

    if opts.create_start_menu
        && let Some(sm) = start_menu_shortcut_path()
    {
        create_windows_shortcut(&gui_path, &sm, "RustyToys Settings & Utilities")?;
    }
    if opts.create_desktop_shortcut
        && let Some(dk) = desktop_shortcut_path()
    {
        create_windows_shortcut(&gui_path, &dk, "RustyToys Settings & Utilities")?;
    }

    // 5. Launch background listener + Settings if requested
    if opts.launch_after_install {
        let _ = Command::new(&daemon_path).spawn();
        let _ = Command::new(&gui_path).spawn();
    }

    Ok(format!("Installed RustyToys to {}", opts.install_dir.display()))
}

pub fn perform_full_uninstall(install_dir: &Path) -> Result<String, String> {
    let _ = stop_running_daemon();
    thread::sleep(Duration::from_millis(350));

    let dummy = install_dir.join("rustytoys.exe");
    let _ = set_startup_enabled(false, &dummy);
    let _ = set_context_menu_enabled(false, &dummy);

    if let Some(sm) = start_menu_shortcut_path() {
        let _ = fs::remove_file(sm);
    }
    if let Some(dk) = desktop_shortcut_path() {
        let _ = fs::remove_file(dk);
    }

    unsafe {
        let key_w = to_wide_null(UNINSTALL_KEY);
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(key_w.as_ptr()));
    }

    let _ = fs::remove_file(install_dir.join("rustytoysd.exe"));
    let _ = fs::remove_file(install_dir.join("rustytoys.exe"));

    // Schedule self-deletion of uninstaller & directory after process exits via cmd.exe
    if install_dir.exists() {
        let cmd_line = format!(
            "/C ping 127.0.0.1 -n 2 > nul & rmdir /s /q \"{}\"",
            install_dir.display()
        );
        let _ = Command::new("cmd.exe").arg(cmd_line).spawn();
    }

    Ok("RustyToys has been uninstalled cleanly.".into())
}
