#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod color;
mod config;
mod power_rename;
mod resizer;
mod ui;
mod win32;

use eframe::egui;
use std::path::PathBuf;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

fn main() -> eframe::Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    // Parse optional CLI flags (`--self-test`, `--locksmith <path>`, `--resize <paths...>`, `--color-picker`)
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    if raw_args.iter().any(|a| a == "--self-test") {
        run_live_self_test();
        return Ok(());
    }

    let mut args = raw_args.into_iter();
    let mut initial_page = ui::Page::Dashboard;
    let mut initial_locksmith: Option<PathBuf> = None;
    let mut initial_resize: Vec<PathBuf> = Vec::new();

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--color-picker" => initial_page = ui::Page::ColorPicker,
            "--locksmith" => {
                if let Some(p) = args.next() {
                    initial_page = ui::Page::FileLocksmith;
                    initial_locksmith = Some(PathBuf::from(p));
                }
            }
            "--resize" => {
                initial_page = ui::Page::ImageResizer;
                for p in args.by_ref() {
                    initial_resize.push(PathBuf::from(p));
                }
            }
            _ => {}
        }
    }

    let initial_cfg = config::AppConfig::load();
    let hotkey_rx = win32::hotkeys::spawn_runner(initial_cfg.clone());

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RustyToys Settings")
            .with_inner_size([880.0, 610.0])
            .with_min_inner_size([720.0, 480.0]),
        ..Default::default()
    };

    eframe::run_native(
        "RustyToys",
        options,
        Box::new(move |cc| {
            Ok(Box::new(ui::RustyToysApp::new(
                cc,
                initial_cfg,
                hotkey_rx,
                initial_page,
                initial_locksmith,
                initial_resize,
            )))
        }),
    )
}

fn run_live_self_test() {
    let mut report = Vec::new();
    let cfg = config::AppConfig::default();
    report.push(format!(
        "1. PowerToys Color History Imported: {} colors",
        cfg.color_history.len()
    ));

    let _rx = win32::hotkeys::spawn_runner(cfg);
    std::thread::sleep(std::time::Duration::from_millis(250));
    let regs = win32::hotkeys::registered_hotkeys_status();
    let ok_n = regs.iter().filter(|(_, ok)| *ok).count();
    report.push(format!(
        "2. Win32 Runner Global Hotkeys Registered: {}/{}",
        ok_n,
        regs.len()
    ));
    for (name, ok) in &regs {
        report.push(format!("   - [{}] {}", if *ok { "OK" } else { "CONFLICT" }, name));
    }

    let screen = win32::screen::virtual_screen_rect();
    let cap = win32::screen::capture_region(win32::ScreenRect {
        x: screen.x,
        y: screen.y,
        width: 64.min(screen.width),
        height: 64.min(screen.height),
    });
    match cap {
        Ok(ref img) => {
            report.push(format!(
                "3. Virtual Screen Capture: OK (Virtual desktop {}x{} at {},{})",
                screen.width, screen.height, screen.x, screen.y
            ));
            let ocr_probe = win32::ocr::recognize_text(img);
            report.push(format!(
                "4. Windows.Media.Ocr Engine Probe: {}",
                if ocr_probe.is_ok() { "OK" } else { "ERROR" }
            ));
        }
        Err(e) => {
            report.push(format!(
                "3. Virtual Screen Capture: Non-interactive session ({e})"
            ));
            let dummy = win32::CapturedRgba {
                width: 64,
                height: 64,
                bgra: vec![255u8; 64 * 64 * 4],
            };
            let ocr_probe = win32::ocr::recognize_text(&dummy);
            report.push(format!(
                "4. Windows.Media.Ocr Engine Probe: {}",
                match ocr_probe {
                    Ok(_) => "OK".to_string(),
                    Err(err) => format!("ERROR ({err})"),
                }
            ));
        }
    }

    let hosts_res = win32::systools::read_system_hosts();
    report.push(format!(
        "5. Hosts Parser Probe: {}",
        match hosts_res {
            Ok(list) => format!("OK ({} entries)", list.len()),
            Err(e) => format!("ERROR ({e})"),
        }
    ));

    let out = report.join("\r\n");
    println!("{out}");
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let _ = std::fs::write(dir.join("self_test_report.txt"), &out);
    }
}

